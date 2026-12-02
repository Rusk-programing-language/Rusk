//! `rusktime` — the toast runtime, also installed as `rt`.
//!
//! The runtime prefers a prebaked image for the current OS. When a toast has
//! no matching image but carries its source closure, it writes that source to
//! a temporary directory, bakes it for the host, and runs the result. That is
//! what makes one `.tst` portable between machines with different compilers
//! and library layouts.

use crate::{diagnostics, elf, imports, toast, Target};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The target the runtime can execute on this machine.
pub fn runtime_target() -> Result<Target, String> {
    if cfg!(target_os = "macos") {
        return Err(
            "macOS native images need the Mach-O backend, which is not built yet. \
             I can still verify the toast with 'rt check' and read its source."
                .to_string(),
        );
    }
    Ok(Target::runtime_host())
}

/// The `rusktime`/`rt` command line.
pub fn run_cli(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("I need a .tst file to run — try 'rt hello.tst'".to_string());
    };
    match command {
        "version" | "--version" | "-V" => {
            println!("rusktime {VERSION} — code, baked ahead of time");
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        "check" | "verify" => {
            let Some(path) = args.get(1) else {
                return Err("check needs a .tst file after it".to_string());
            };
            check_path(Path::new(path))
        }
        "build" => {
            let (input, output, target) = parse_build(args.get(1..).unwrap_or_default())?;
            build_path(&input, output.as_deref(), target)
        }
        path if path.starts_with('-') => Err(format!("I don't know the option '{path}'")),
        path => run_path(Path::new(path), &args[1..]),
    }
}

fn print_help() {
    println!(
        "rusktime {VERSION} — run portable Rusk toast files

USAGE
  rt <file.tst|file.rk> [args...]       run a toast or source file on this host
  rt build <file.tst|file.rk> [-o <out>] [--target <arch>]
                                      write one native executable
  rt check <file.tst>                   verify a toast and describe its images
  rt version
  rt help

A toast made on any OS can carry images for every target the compiler supports,
plus the original .rk source. When there is no image for this host, rt rebuilds
the program from the embedded source and runs it. Without --target, build uses
this host; --target windows on a Linux host writes the .exe from the Windows
image or from embedded source."
    );
}

fn parse_build(args: &[String]) -> Result<(PathBuf, Option<PathBuf>, Option<Target>), String> {
    let mut input = None;
    let mut output = None;
    let mut target = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                let Some(path) = args.get(i + 1) else {
                    return Err("'-o' needs a path after it".to_string());
                };
                output = Some(PathBuf::from(path));
                i += 2;
            }
            "--target" => {
                let Some(name) = args.get(i + 1) else {
                    return Err("'--target' needs an architecture after it".to_string());
                };
                if target.is_some() {
                    return Err(
                        "build writes one executable at a time; choose one target".to_string()
                    );
                }
                let Some(parsed) = Target::parse(name) else {
                    return Err(format!(
                        "I don't know the target '{name}' — try 'aarch64', 'x86_64', or 'windows' \
                         (experimental)"
                    ));
                };
                target = Some(parsed);
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("I don't know the option '{flag}'"))
            }
            path => {
                if input.is_some() {
                    return Err("build takes one file at a time".to_string());
                }
                input = Some(PathBuf::from(path));
                i += 1;
            }
        }
    }
    let input = input.ok_or_else(|| "build needs a .tst or .rk file".to_string())?;
    Ok((input, output, target))
}

/// Verify a toast and print what it can do.
pub fn check_path(path: &Path) -> Result<(), String> {
    let toast = toast::read(path)?;
    let source = metadata(&toast.metadata, "source").unwrap_or("unknown");
    let compiler = metadata(&toast.metadata, "compiler").unwrap_or("unknown");
    println!(
        "{} is an intact toast ({}, source {}, built with rusk {})",
        path.display(),
        crate::target_list(toast.targets().collect()),
        source,
        compiler
    );
    for image in &toast.images {
        println!(
            "  {}: {} code, {} data, {} zeroed",
            image.target.name(),
            size(image.text.len()),
            size(image.rodata.len()),
            size_u64(image.bss)
        );
    }
    if let Some(bundle) = &toast.sources {
        println!(
            "  source: {} file(s) embedded, root {}",
            bundle.len(),
            bundle.root
        );
    } else {
        println!("  source: none embedded");
    }
    Ok(())
}

fn metadata<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key).then(|| value.trim())
    })
}

/// Bake or unpack an executable for one target. A missing target means the
/// host, while an explicit target can cross-build, for example a Windows `.exe`
/// from a Linux machine.
pub fn build_path(
    input: &Path,
    output: Option<&Path>,
    requested: Option<Target>,
) -> Result<(), String> {
    let target = match requested {
        Some(target) => target,
        None => runtime_target()?,
    };
    let (bytes, from_source) = executable_for_target(input, target)?;
    let out = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_output(input, target));
    crate::write_executable(&out, target, &bytes)?;
    println!(
        "baked {} -> {} ({}, native {}, 0 dependencies{})",
        input.display(),
        out.display(),
        size(bytes.len()),
        target.name(),
        if from_source {
            ", from embedded source"
        } else {
            ""
        }
    );
    Ok(())
}

/// Run a `.rk` file or a `.tst` file. Program arguments after the file are
/// passed through to the generated program.
pub fn run_path(input: &Path, program_args: &[String]) -> Result<(), String> {
    let target = runtime_target()?;
    let (bytes, _) = executable_for_target(input, target)?;
    run_executable(target, &bytes, program_args)
}

/// Choose an image, or rebuild from the embedded source when the toast has no
/// image for the requested target. The boolean says which path was used.
fn executable_for_target(input: &Path, target: Target) -> Result<(Vec<u8>, bool), String> {
    if is_toast(input) {
        let toast = toast::read(input)?;
        if toast.image_for(target).is_some() {
            let bytes = crate::executable_from_toast(&toast, target)?;
            return Ok((bytes, false));
        }
        let bundle = toast.sources.as_ref().ok_or_else(|| {
            format!(
                "this toast has no {} image and carries no source (it has: {})",
                target.name(),
                crate::target_list(toast.targets().collect())
            )
        })?;
        let (dir, root) = materialize(bundle)?;
        let result = crate::bake_path_with_target(&root, target).map(|(bytes, _)| bytes);
        let _ = fs::remove_dir_all(&dir);
        return result.map(|bytes| (bytes, true));
    }
    crate::bake_path_with_target(input, target)
        .map(|(bytes, _)| bytes)
        .map(|bytes| (bytes, true))
}

/// Write the source closure to a private temporary directory so its imports
/// resolve exactly as they did when the toast was made.
fn materialize(bundle: &imports::SourceBundle) -> Result<(PathBuf, PathBuf), String> {
    let dir = std::env::temp_dir().join(format!("rusktime-src-{}", unique_id()));
    fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    for file in &bundle.files {
        let path = safe_join(&dir, &file.path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("can't make {}: {e}", parent.display()))?;
        }
        fs::write(&path, &file.text).map_err(|e| format!("can't write {}: {e}", path.display()))?;
    }
    let root = safe_join(&dir, &bundle.root)?;
    Ok((dir, root))
}

fn safe_join(base: &Path, key: &str) -> Result<PathBuf, String> {
    if !toast::is_portable_source_path(key) {
        return Err(format!("'{key}' is not a portable source path"));
    }
    let mut out = base.to_path_buf();
    for part in key.split('/') {
        out.push(part);
    }
    Ok(out)
}

fn run_executable(target: Target, bytes: &[u8], program_args: &[String]) -> Result<(), String> {
    if target.is_windows() {
        if !cfg!(windows) {
            return Err(
                "that toast has only a Windows image. Run it on Windows, or make a toast \
                 with embedded source so rt can rebuild it here."
                    .to_string(),
            );
        }
        let path = std::env::temp_dir().join(format!("rusktime-{}.exe", unique_id()));
        fs::write(&path, bytes).map_err(|e| format!("can't write {}: {e}", path.display()))?;
        let status = Command::new(&path)
            .args(program_args)
            .status()
            .map_err(|e| format!("can't run {}: {e}", path.display()))?;
        let _ = fs::remove_file(&path);
        if !status.success() {
            std::process::exit(status.code().unwrap_or(1));
        }
        return Ok(());
    }
    if cfg!(windows) {
        return Err(
            "Rusk's Linux images can't run directly on Windows. Build a Windows \
             toast with 'rusk toast --target windows' or use WSL."
                .to_string(),
        );
    }
    let path = std::env::temp_dir().join(format!("rusktime-{}", unique_id()));
    elf::write(&path, bytes).map_err(|e| format!("can't write {}: {e}", path.display()))?;
    let status = Command::new(&path)
        .args(program_args)
        .status()
        .map_err(|e| format!("can't run {}: {e}", path.display()))?;
    let _ = fs::remove_file(&path);
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn is_toast(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tst"))
}

fn default_output(input: &Path, target: Target) -> PathBuf {
    let mut out = input.to_path_buf();
    out.set_extension("");
    if target.is_windows() {
        out.set_extension("exe");
    }
    if out.as_os_str().is_empty() {
        if target.is_windows() {
            PathBuf::from("a.exe")
        } else {
            PathBuf::from("a.out")
        }
    } else {
        out
    }
}

fn unique_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

fn size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

fn size_u64(bytes: u64) -> String {
    usize::try_from(bytes)
        .map(size)
        .unwrap_or_else(|_| format!("{bytes} B"))
}

/// Render a runtime error with the same diagnostics style as `rusk`.
pub fn report(error: &str) -> String {
    diagnostics::Reporter::new()
        .report(error, None)
        .render(true)
}
