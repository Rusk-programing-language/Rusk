//! Expands `import` statements before type checking.
//!
//! A plain `import "file.rk"` is still a textual inclusion in the one global
//! namespace. Two newer forms keep modules apart:
//!
//! ```rusk
//! import "math.rk" as math        # definitions become math.double, math.pi, ...
//! from "math.rk" import double    # pull one name in, without the prefix
//! from "math.rk" import double as twice
//! ```
//!
//! A namespaced module's own plain imports are private to it: they receive the
//! same prefix, so they do not leak into the main program. Paths resolve
//! relative to the file that writes the import, then relative to the current
//! directory, then inside a nearby `ruskmods/` folder. An import may name a
//! file directly (`import "lib/text.rk"`) or leave off the `.rk`
//! (`import "lib/text"`).

use crate::ast::{Expr, Program, Stmt};
use crate::lexer::lex;
use crate::parser::parse;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};

/// One source file captured inside a portable toast. `path` is a relative,
/// slash-separated key such as `app.rk` or `ruskmods/text/text.rk`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub text: String,
}

/// The complete import closure of a program, captured so a toast can be
/// compiled again on a different machine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceBundle {
    /// The file to compile when the toast is rebuilt.
    pub root: String,
    /// Every file that was read, including the root.
    pub files: Vec<SourceFile>,
}

impl SourceBundle {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }
}

struct Loader {
    /// A file and a namespace are loaded together at most once per bake.
    loaded: HashSet<(PathBuf, String)>,
    stack: Vec<PathBuf>,
    /// Namespace prefixes already handed out, so two files with the same stem
    /// do not quietly share one name.
    claimed: HashMap<String, PathBuf>,
    /// Every source file read while expanding, with the text still attached.
    recorded: Vec<(PathBuf, String)>,
}

/// Expand imports in a source string. `base` is the directory relative paths
/// should be resolved from; `None` means the current directory.
pub fn expand(source: &str, base: Option<&Path>) -> Result<Program, String> {
    Loader::new().expand_source(source, base, None, "")
}

/// Read a file and expand every import it reaches. Errors name the file they
/// came from.
pub fn expand_file(path: &Path) -> Result<Program, String> {
    let (program, _) = expand_file_with_sources(path)?;
    Ok(program)
}

/// Like [`expand_file`], but also capture the source text of every file that
/// was read. A toast uses this bundle to compile the same program on another
/// machine, where the original checkout or installed library tree may not
/// exist.
pub fn expand_file_with_sources(path: &Path) -> Result<(Program, SourceBundle), String> {
    let source =
        std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let canon = canonical(path);
    let root_parent = canon
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut loader = Loader::new();
    loader.recorded.push((canon.clone(), source.clone()));
    loader.stack.push(canon);
    let program = loader.expand_source(&source, path.parent(), Some(path), "")?;
    loader.stack.pop();

    let root = source_key(&canonical(path), &root_parent);
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for (file, text) in &loader.recorded {
        let key = source_key(file, &root_parent);
        if seen.insert(key.clone()) {
            files.push(SourceFile {
                path: key,
                text: text.clone(),
            });
        }
    }
    Ok((program, SourceBundle { root, files }))
}

/// Choose a portable key for one source file. Files beside the program keep
/// their relative path; bundled libraries keep their `ruskmods/`, `rusklib/`,
/// or `fastlib/` prefix. Anything else gets a hashed name so two unrelated
/// files with the same base name cannot overwrite each other.
fn source_key(path: &Path, root_parent: &Path) -> String {
    if let Ok(relative) = path.strip_prefix(root_parent) {
        let key = slash_path(relative);
        if !key.is_empty() {
            return key;
        }
    }
    let parts: Vec<String> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if let Some(index) = parts
        .iter()
        .rposition(|name| matches!(name.as_str(), "ruskmods" | "rusklib" | "fastlib"))
    {
        return parts[index..].join("/");
    }
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "source.rk".to_string());
    format!("_external/{:016x}/{name}", hasher.finish())
}

fn slash_path(path: &Path) -> String {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

impl Loader {
    fn new() -> Self {
        Loader {
            loaded: HashSet::new(),
            stack: Vec::new(),
            claimed: HashMap::new(),
            recorded: Vec::new(),
        }
    }

    fn expand_source(
        &mut self,
        source: &str,
        base: Option<&Path>,
        label: Option<&Path>,
        prefix: &str,
    ) -> Result<Program, String> {
        let parsed = parse(lex(source)?).map_err(|e| match label {
            Some(path) => format!("in {}: {e}", path.display()),
            None => e,
        })?;

        enum Item {
            Imported(Vec<Stmt>),
            Own(Stmt),
        }

        let mut items = Vec::new();
        let mut renames: HashMap<String, String> = HashMap::new();
        let mut exported: Vec<(String, usize)> = Vec::new();

        for stmt in parsed.stmts {
            let (path, alias, names, line) = match stmt {
                Stmt::Import {
                    path,
                    alias,
                    names,
                    line,
                } => (path, alias, names, line),
                Stmt::Export {
                    path: Some(path),
                    alias,
                    names,
                    line,
                } => (path, alias, names, line),
                Stmt::Export {
                    path: None,
                    names,
                    line,
                    ..
                } => {
                    for (name, alias) in names {
                        if alias.is_some() {
                            let message = "'export NAME as OTHER' needs a file: write 'export NAME from \"file\"'";
                            return Err(match label {
                                Some(file) => {
                                    format!("in {}: line {line}: {message}", file.display())
                                }
                                None => format!("line {line}: {message}"),
                            });
                        }
                        exported.push((name, line));
                    }
                    continue;
                }
                other => {
                    items.push(Item::Own(other));
                    continue;
                }
            };

            let resolved = resolve(&path, base).map_err(|e| match label {
                Some(file) => format!("in {}: line {line}: {e}", file.display()),
                None => format!("line {line}: {e}"),
            })?;
            let canon = canonical(&resolved);

            if self.stack.contains(&canon) {
                let mut chain: Vec<String> =
                    self.stack.iter().map(|p| p.display().to_string()).collect();
                chain.push(canon.display().to_string());
                let message = format!("this import makes a cycle: {}", chain.join(" -> "));
                return Err(match label {
                    Some(file) => format!("in {}: line {line}: {message}", file.display()),
                    None => format!("line {line}: {message}"),
                });
            }

            let namespace = if !names.is_empty() {
                let ns = self.namespace_for(&canon, &resolved, prefix)?;
                for (name, alias) in &names {
                    let local = alias.clone().unwrap_or_else(|| name.clone());
                    let target = format!("{ns}{name}");
                    if let Some(old) = renames.insert(local.clone(), target.clone()) {
                        if old != target {
                            let message = format!(
                                "'{local}' is already imported from another module — give one of them an 'as' name"
                            );
                            return Err(match label {
                                Some(file) => {
                                    format!("in {}: line {line}: {message}", file.display())
                                }
                                None => format!("line {line}: {message}"),
                            });
                        }
                    }
                }
                ns
            } else if let Some(alias) = alias {
                let ns = format!("{prefix}{alias}.");
                self.claim(&ns, &canon, label, line)?;
                ns
            } else {
                prefix.to_string()
            };

            let key = (canon.clone(), namespace.clone());
            if self.loaded.contains(&key) {
                continue;
            }

            let imported = std::fs::read_to_string(&resolved)
                .map_err(|e| format!("can't read {}: {e}", resolved.display()))?;
            self.recorded.push((canon.clone(), imported.clone()));
            self.stack.push(canon.clone());
            let expanded =
                self.expand_source(&imported, resolved.parent(), Some(&resolved), &namespace)?;
            self.stack.pop();
            self.loaded.insert(key);
            items.push(Item::Imported(expanded.stmts));
        }

        let mut shadow = HashSet::new();
        for item in &items {
            if let Item::Own(stmt) = item {
                if let Some(name) = top_level_name(stmt) {
                    shadow.insert(name.to_string());
                }
            }
        }

        let mut rewriter = Rewriter {
            prefix,
            renames: &renames,
            shadow: &shadow,
        };
        let mut stmts = Vec::new();
        for item in items {
            match item {
                Item::Imported(mut expanded) => stmts.append(&mut expanded),
                Item::Own(stmt) => {
                    stmts.push(rewriter.stmt(stmt, &mut HashSet::new(), true));
                }
            }
        }

        if !exported.is_empty() {
            let defined: HashSet<String> = stmts
                .iter()
                .filter_map(top_level_name)
                .map(str::to_string)
                .collect();
            for (name, line) in exported {
                let prefixed = format!("{prefix}{name}");
                let renamed = renames.get(&name).map(String::as_str).unwrap_or(&name);
                if !defined.contains(&name)
                    && !defined.contains(&prefixed)
                    && !defined.contains(renamed)
                {
                    let message = format!(
                        "'export {name}' names something that isn't defined at the top level"
                    );
                    return Err(match label {
                        Some(file) => format!("in {}: line {line}: {message}", file.display()),
                        None => format!("line {line}: {message}"),
                    });
                }
            }
        }

        Ok(Program { stmts })
    }

    fn namespace_for(
        &mut self,
        canon: &Path,
        resolved: &Path,
        prefix: &str,
    ) -> Result<String, String> {
        let stem = module_stem(resolved);
        let mut candidate = format!("{prefix}{stem}.");
        let mut n = 2;
        loop {
            match self.claimed.get(&candidate) {
                Some(old) if old == canon => return Ok(candidate),
                Some(_) => {
                    candidate = format!("{prefix}{stem}_{n}.");
                    n += 1;
                }
                None => {
                    self.claimed.insert(candidate.clone(), canon.to_path_buf());
                    return Ok(candidate);
                }
            }
        }
    }

    fn claim(
        &mut self,
        namespace: &str,
        canon: &Path,
        label: Option<&Path>,
        line: usize,
    ) -> Result<(), String> {
        if let Some(old) = self.claimed.get(namespace) {
            if old != canon {
                let name = namespace.trim_end_matches('.');
                let message = format!(
                    "the module name '{name}' is already used by {}",
                    old.display()
                );
                return Err(match label {
                    Some(file) => format!("in {}: line {line}: {message}", file.display()),
                    None => format!("line {line}: {message}"),
                });
            }
        }
        self.claimed
            .insert(namespace.to_string(), canon.to_path_buf());
        Ok(())
    }
}

struct Rewriter<'a> {
    prefix: &'a str,
    renames: &'a HashMap<String, String>,
    /// Names declared at the top level of this file. A local declaration wins
    /// over a selectively imported name with the same spelling.
    shadow: &'a HashSet<String>,
}

impl Rewriter<'_> {
    fn reference(&self, name: &str, locals: &HashSet<String>) -> String {
        if locals.contains(name) {
            return name.to_string();
        }
        if self.shadow.contains(name) {
            return format!("{}{}", self.prefix, name);
        }
        if let Some(target) = self.renames.get(name) {
            return target.clone();
        }
        format!("{}{}", self.prefix, name)
    }

    fn definition(&self, name: &str) -> String {
        format!("{}{}", self.prefix, name)
    }

    fn block(&mut self, stmts: Vec<Stmt>, locals: &HashSet<String>) -> Vec<Stmt> {
        let mut inner = locals.clone();
        stmts
            .into_iter()
            .map(|stmt| self.stmt(stmt, &mut inner, false))
            .collect()
    }

    fn stmt(&mut self, stmt: Stmt, locals: &mut HashSet<String>, top: bool) -> Stmt {
        match stmt {
            Stmt::Say(e, line) => Stmt::Say(self.expr(e, locals), line),
            Stmt::Let { name, value, line } => {
                let value = self.expr(value, locals);
                if !top {
                    locals.insert(name.clone());
                }
                Stmt::Let {
                    name: if top { self.definition(&name) } else { name },
                    value,
                    line,
                }
            }
            Stmt::Const { name, value, line } => {
                let value = self.expr(value, locals);
                if !top {
                    locals.insert(name.clone());
                }
                Stmt::Const {
                    name: if top { self.definition(&name) } else { name },
                    value,
                    line,
                }
            }
            Stmt::Set { name, value, line } => Stmt::Set {
                name: self.reference(&name, locals),
                value: self.expr(value, locals),
                line,
            },
            Stmt::SetItem {
                index,
                array,
                value,
                line,
            } => Stmt::SetItem {
                index: self.expr(index, locals),
                array: self.expr(array, locals),
                value: self.expr(value, locals),
                line,
            },
            Stmt::AddTo { value, name, line } => Stmt::AddTo {
                value: self.expr(value, locals),
                name: self.reference(&name, locals),
                line,
            },
            Stmt::Remove { index, name, line } => Stmt::Remove {
                index: index.map(|e| self.expr(e, locals)),
                name: self.reference(&name, locals),
                line,
            },
            Stmt::Warn(e, line) => Stmt::Warn(self.expr(e, locals), line),
            Stmt::Stop(e, line) => Stmt::Stop(self.expr(e, locals), line),
            Stmt::WriteFile { text, path, line } => Stmt::WriteFile {
                text: self.expr(text, locals),
                path: self.expr(path, locals),
                line,
            },
            Stmt::WriteOut { text, line } => Stmt::WriteOut {
                text: self.expr(text, locals),
                line,
            },
            Stmt::MakeDirectory { path, line } => Stmt::MakeDirectory {
                path: self.expr(path, locals),
                line,
            },
            Stmt::RemoveFile { path, line } => Stmt::RemoveFile {
                path: self.expr(path, locals),
                line,
            },
            Stmt::RemoveDirectory { path, line } => Stmt::RemoveDirectory {
                path: self.expr(path, locals),
                line,
            },
            Stmt::RenamePath { from, to, line } => Stmt::RenamePath {
                from: self.expr(from, locals),
                to: self.expr(to, locals),
                line,
            },
            Stmt::Send { text, socket, line } => Stmt::Send {
                text: self.expr(text, locals),
                socket: self.expr(socket, locals),
                line,
            },
            Stmt::Close { socket, line } => Stmt::Close {
                socket: self.expr(socket, locals),
                line,
            },
            Stmt::SetByte {
                address,
                value,
                line,
            } => Stmt::SetByte {
                address: self.expr(address, locals),
                value: self.expr(value, locals),
                line,
            },
            Stmt::SetNumber {
                address,
                value,
                line,
            } => Stmt::SetNumber {
                address: self.expr(address, locals),
                value: self.expr(value, locals),
                line,
            },
            Stmt::FlushCode {
                address,
                count,
                line,
            } => Stmt::FlushCode {
                address: self.expr(address, locals),
                count: self.expr(count, locals),
                line,
            },
            Stmt::RawTerminal { on, line } => Stmt::RawTerminal { on, line },
            Stmt::GuiShow(e, line) => Stmt::GuiShow(self.expr(e, locals), line),
            Stmt::GuiSetText {
                control,
                text,
                line,
            } => Stmt::GuiSetText {
                control: self.expr(control, locals),
                text: self.expr(text, locals),
                line,
            },
            Stmt::GuiMessage(e, line) => Stmt::GuiMessage(self.expr(e, locals), line),
            Stmt::GuiPump(line) => Stmt::GuiPump(line),
            Stmt::GuiClose(line) => Stmt::GuiClose(line),
            Stmt::If {
                cond,
                then,
                other,
                line,
            } => Stmt::If {
                cond: self.expr(cond, locals),
                then: self.block(then, locals),
                other: self.block(other, locals),
                line,
            },
            Stmt::Repeat { count, body, line } => Stmt::Repeat {
                count: self.expr(count, locals),
                body: self.block(body, locals),
                line,
            },
            Stmt::While { cond, body, line } => Stmt::While {
                cond: self.expr(cond, locals),
                body: self.block(body, locals),
                line,
            },
            Stmt::ForEach {
                name,
                from,
                to,
                body,
                line,
            } => {
                let from = self.expr(from, locals);
                let to = self.expr(to, locals);
                let mut inner = locals.clone();
                inner.insert(name.clone());
                Stmt::ForEach {
                    name,
                    from,
                    to,
                    body: self.block(body, &inner),
                    line,
                }
            }
            Stmt::ForEachIn {
                name,
                array,
                body,
                line,
            } => {
                let array = self.expr(array, locals);
                let mut inner = locals.clone();
                inner.insert(name.clone());
                Stmt::ForEachIn {
                    name,
                    array,
                    body: self.block(body, &inner),
                    line,
                }
            }
            Stmt::FuncDef {
                name,
                params,
                body,
                line,
            } => {
                let mut inner = HashSet::new();
                for param in &params {
                    inner.insert(param.name.clone());
                }
                Stmt::FuncDef {
                    name: self.definition(&name),
                    params,
                    body: self.block(body, &inner),
                    line,
                }
            }
            Stmt::KindDef {
                name,
                params,
                fields,
                line,
            } => Stmt::KindDef {
                name: self.definition(&name),
                params,
                fields,
                line,
            },
            Stmt::SetField {
                record,
                name,
                value,
                line,
            } => Stmt::SetField {
                record: self.expr(record, locals),
                name,
                value: self.expr(value, locals),
                line,
            },
            Stmt::GiveBack(e, line) => Stmt::GiveBack(self.expr(e, locals), line),
            Stmt::Break(line) => Stmt::Break(line),
            Stmt::Continue(line) => Stmt::Continue(line),
            Stmt::Expr(e, line) => Stmt::Expr(self.expr(e, locals), line),
            // Resolved imports and exports never reach here; leave one alone
            // so the normal "wasn't resolved" check can report it.
            Stmt::Import { .. } | Stmt::Export { .. } => stmt,
        }
    }

    fn expr(&mut self, expr: Expr, locals: &HashSet<String>) -> Expr {
        match expr {
            Expr::Int(_)
            | Expr::Float(_)
            | Expr::Str(_)
            | Expr::Bool(_)
            | Expr::ReadLine
            | Expr::ReadAll
            | Expr::ReadKey => expr,
            Expr::Var(name) => Expr::Var(self.reference(&name, locals)),
            Expr::Call(name, args) => Expr::Call(
                self.reference(&name, locals),
                args.into_iter().map(|e| self.expr(e, locals)).collect(),
            ),
            Expr::CallValue { func, args } => Expr::CallValue {
                func: Box::new(self.expr(*func, locals)),
                args: args.into_iter().map(|e| self.expr(e, locals)).collect(),
            },
            Expr::FuncRef(name) => Expr::FuncRef(self.reference(&name, locals)),
            Expr::Lambda { params, body } => {
                let mut inner = locals.clone();
                for param in &params {
                    inner.insert(param.name.clone());
                }
                Expr::Lambda {
                    params,
                    body: self.block(body, &inner),
                }
            }
            Expr::View(inner) => Expr::View(Box::new(self.expr(*inner, locals))),
            Expr::Length(inner) => Expr::Length(Box::new(self.expr(*inner, locals))),
            Expr::Letter(index, text) => Expr::Letter(
                Box::new(self.expr(*index, locals)),
                Box::new(self.expr(*text, locals)),
            ),
            Expr::Part { text, from, to } => Expr::Part {
                text: Box::new(self.expr(*text, locals)),
                from: Box::new(self.expr(*from, locals)),
                to: Box::new(self.expr(*to, locals)),
            },
            Expr::Array(items) => Expr::Array(
                items
                    .into_iter()
                    .map(|item| self.expr(item, locals))
                    .collect(),
            ),
            Expr::EmptyArray(elem) => Expr::EmptyArray(elem),
            Expr::Item(index, array) => Expr::Item(
                Box::new(self.expr(*index, locals)),
                Box::new(self.expr(*array, locals)),
            ),
            Expr::Copy(inner) => Expr::Copy(Box::new(self.expr(*inner, locals))),
            Expr::Field { record, name } => Expr::Field {
                record: Box::new(self.expr(*record, locals)),
                name,
            },
            Expr::Argument(index) => Expr::Argument(Box::new(self.expr(*index, locals))),
            Expr::ArgCount => Expr::ArgCount,
            Expr::Environment(name) => Expr::Environment(Box::new(self.expr(*name, locals))),
            Expr::ReadFile(path) => Expr::ReadFile(Box::new(self.expr(*path, locals))),
            Expr::ListDirectory(path) => Expr::ListDirectory(Box::new(self.expr(*path, locals))),
            Expr::FileExists(path) => Expr::FileExists(Box::new(self.expr(*path, locals))),
            Expr::AllArguments => Expr::AllArguments,
            Expr::GuiWindow {
                title,
                width,
                height,
            } => Expr::GuiWindow {
                title: Box::new(self.expr(*title, locals)),
                width: Box::new(self.expr(*width, locals)),
                height: Box::new(self.expr(*height, locals)),
            },
            Expr::GuiControl {
                window,
                kind,
                text,
                x,
                y,
                width,
                height,
            } => Expr::GuiControl {
                window: Box::new(self.expr(*window, locals)),
                kind,
                text: Box::new(self.expr(*text, locals)),
                x: Box::new(self.expr(*x, locals)),
                y: Box::new(self.expr(*y, locals)),
                width: Box::new(self.expr(*width, locals)),
                height: Box::new(self.expr(*height, locals)),
            },
            Expr::GuiNextEvent => Expr::GuiNextEvent,
            Expr::GuiEventControl => Expr::GuiEventControl,
            Expr::GuiControlText(control) => {
                Expr::GuiControlText(Box::new(self.expr(*control, locals)))
            }
            Expr::GuiConfirm(text) => Expr::GuiConfirm(Box::new(self.expr(*text, locals))),
            Expr::RunCommand(command) => Expr::RunCommand(Box::new(self.expr(*command, locals))),
            Expr::Connect { host, port } => Expr::Connect {
                host: Box::new(self.expr(*host, locals)),
                port: Box::new(self.expr(*port, locals)),
            },
            Expr::Listen(port) => Expr::Listen(Box::new(self.expr(*port, locals))),
            Expr::Accept(listener) => Expr::Accept(Box::new(self.expr(*listener, locals))),
            Expr::ReadFrom {
                socket,
                line: is_line,
            } => Expr::ReadFrom {
                socket: Box::new(self.expr(*socket, locals)),
                line: is_line,
            },
            Expr::WaitFor { socket, millis } => Expr::WaitFor {
                socket: Box::new(self.expr(*socket, locals)),
                millis: Box::new(self.expr(*millis, locals)),
            },
            Expr::ReadUpTo { socket, count } => Expr::ReadUpTo {
                socket: Box::new(self.expr(*socket, locals)),
                count: Box::new(self.expr(*count, locals)),
            },
            Expr::WaitAny {
                descriptors,
                millis,
            } => Expr::WaitAny {
                descriptors: Box::new(self.expr(*descriptors, locals)),
                millis: Box::new(self.expr(*millis, locals)),
            },
            Expr::MapCode(count) => Expr::MapCode(Box::new(self.expr(*count, locals))),
            Expr::ByteAt(address) => Expr::ByteAt(Box::new(self.expr(*address, locals))),
            Expr::ByteValue(text) => Expr::ByteValue(Box::new(self.expr(*text, locals))),
            Expr::NumberAt(address) => Expr::NumberAt(Box::new(self.expr(*address, locals))),
            Expr::ToDecimal(inner) => Expr::ToDecimal(Box::new(self.expr(*inner, locals))),
            Expr::ToWhole(inner) => Expr::ToWhole(Box::new(self.expr(*inner, locals))),
            Expr::ToRounded(inner) => Expr::ToRounded(Box::new(self.expr(*inner, locals))),
            Expr::CallForeign { address, args } => Expr::CallForeign {
                address: Box::new(self.expr(*address, locals)),
                args: args.into_iter().map(|arg| self.expr(arg, locals)).collect(),
            },
            Expr::Unary(op, inner) => Expr::Unary(op, Box::new(self.expr(*inner, locals))),
            Expr::Binary(op, left, right) => Expr::Binary(
                op,
                Box::new(self.expr(*left, locals)),
                Box::new(self.expr(*right, locals)),
            ),
        }
    }
}

fn top_level_name(stmt: &Stmt) -> Option<&str> {
    match stmt {
        Stmt::Let { name, .. } | Stmt::Const { name, .. } | Stmt::FuncDef { name, .. } => {
            Some(name)
        }
        _ => None,
    }
}

fn module_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");
    let mut out = String::new();
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("module");
    }
    out
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn resolve(raw: &str, base: Option<&Path>) -> Result<PathBuf, String> {
    let raw_path = Path::new(raw);
    let mut names = vec![raw_path.to_path_buf()];
    if raw_path.extension().is_none() {
        names.push(raw_path.with_extension("rk"));
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if raw_path.is_absolute() {
        candidates.extend(names.iter().cloned());
    } else {
        // A bare module name (`import "math"`) is searched for beside the
        // program, inside the bundled `ruskmods/`, `rusklib/`, and `fastlib/`
        // folders, and in the same folders in each parent directory. The
        // parent walk lets a program in `examples/` or `tests/` import from
        // the checkout root. Each root is checked completely before the next
        // one, so a file beside the program always wins over an unrelated
        // module in the current directory.
        let bare = !raw.contains('/') && !raw.contains('\\');
        let nested = format!("{raw}.rk");
        let leaf = raw_path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| format!("{name}.rk"))
            .unwrap_or_else(|| nested.clone());
        let mut roots: Vec<PathBuf> = Vec::new();
        fn add_root(roots: &mut Vec<PathBuf>, root: PathBuf) {
            if root.as_os_str().is_empty() || roots.contains(&root) {
                return;
            }
            roots.push(root);
        }
        if let Some(base) = base {
            add_root(&mut roots, base.to_path_buf());
            for ancestor in base.ancestors().skip(1) {
                add_root(&mut roots, ancestor.to_path_buf());
            }
        }
        add_root(&mut roots, PathBuf::from("."));
        // Installed packages live in user-chosen roots. `RUSK_PATH` is a
        // colon-separated list (semicolon on Windows) of folders searched
        // exactly like the current directory.
        if let Ok(path) = std::env::var("RUSK_PATH") {
            let separator = if cfg!(windows) { ';' } else { ':' };
            for entry in path.split(separator) {
                if !entry.is_empty() {
                    add_root(&mut roots, PathBuf::from(entry));
                }
            }
        }
        // An installed compiler should find the libraries that shipped beside
        // it, even when the program lives somewhere else. Walk up from the
        // running executable last, so a file beside the program and the current
        // directory still win over bundled copies.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                add_root(&mut roots, dir.to_path_buf());
                for ancestor in dir.ancestors().skip(1) {
                    add_root(&mut roots, ancestor.to_path_buf());
                }
            }
        }

        for root in &roots {
            for name in &names {
                candidates.push(root.join(name));
            }
            for name in &names {
                candidates.push(root.join("ruskmods").join(name));
                candidates.push(root.join("rusklib").join(name));
                candidates.push(root.join("fastlib").join(name));
            }
            if bare {
                candidates.push(root.join("ruskmods").join(raw).join(&nested));
                candidates.push(root.join("rusklib").join(raw).join(&nested));
                candidates.push(root.join("fastlib").join(raw).join(&nested));
            }
            // A path such as `rusklib/http` means the module in
            // `rusklib/http/http.rk`, just as a bare `math` means
            // `ruskmods/math/math.rk`. Try that shape after the direct files so
            // `wheat/table` and `json/json` keep working unchanged.
            candidates.push(root.join(raw_path).join(&leaf));
            candidates.push(root.join("ruskmods").join(raw_path).join(&leaf));
            candidates.push(root.join("rusklib").join(raw_path).join(&leaf));
            candidates.push(root.join("fastlib").join(raw_path).join(&leaf));
        }
    }

    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "I can't find the file '{raw}' — I looked next to the program, in the current directory, beside this compiler, and in ruskmods/, rusklib/, and fastlib/ under each"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn scratch() -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rusk-imports-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn one_file_can_import_several_others() {
        let dir = scratch();
        write(
            &dir,
            "math.rk",
            "to math_double with n as a number:\n    give back n * 2\n",
        );
        write(
            &dir,
            "text.rk",
            "to text_bang with s as text:\n    give back s + \"!\"\n",
        );
        let main = write(
            &dir,
            "main.rk",
            "import \"math\"\nimport \"text\"\nsay math_double with 3\n",
        );

        let program = expand_file(&main).unwrap();
        assert_eq!(program.stmts.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_imports_load_only_once() {
        let dir = scratch();
        write(
            &dir,
            "base.rk",
            "to base_add with a as a number and b as a number:\n    give back a + b\n",
        );
        write(
            &dir,
            "extra.rk",
            "import \"base\"\nto extra_zero:\n    give back 0\n",
        );
        let main = write(
            &dir,
            "main.rk",
            "import \"base\"\nimport \"extra\"\nsay base_add with 1 and 2\n",
        );

        let program = expand_file(&main).unwrap();
        let funcs = program
            .stmts
            .iter()
            .filter(|s| matches!(s, Stmt::FuncDef { .. }))
            .count();
        assert_eq!(funcs, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bare_module_names_find_ruskmods_and_rusklib() {
        let dir = scratch();
        write(
            &dir,
            "ruskmods/math/math.rk",
            "to math_double with n as a number:\n    give back n * 2\n",
        );
        write(
            &dir,
            "rusklib/wheat/wheat.rk",
            "to wheat_nothing:\n    give back 0\n",
        );
        let main = write(
            &dir,
            "programs/main.rk",
            "import \"math\"\nimport \"wheat\"\n",
        );

        let program = expand_file(&main).unwrap();
        let names = func_names(&program);
        assert!(names.contains(&"math_double".to_string()), "{names:?}");
        assert!(names.contains(&"wheat_nothing".to_string()), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_import_finds_a_same_named_file_inside_a_folder() {
        let dir = scratch();
        write(
            &dir,
            "rusklib/http/http.rk",
            "to http_ready:\n    give back true\n",
        );
        write(
            &dir,
            "ruskmods/json/json.rk",
            "to json_ready:\n    give back true\n",
        );
        let main = write(
            &dir,
            "main.rk",
            "import \"rusklib/http\"\nimport \"json/json\"\n",
        );

        let program = expand_file(&main).unwrap();
        let names = func_names(&program);
        assert!(names.contains(&"http_ready".to_string()), "{names:?}");
        assert!(names.contains(&"json_ready".to_string()), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_import_may_leave_off_the_extension() {
        let dir = scratch();
        write(&dir, "helper.rk", "to helper:\n    give back 1\n");
        let main = write(&dir, "main.rk", "import \"helper\"\n");
        let program = expand_file(&main).unwrap();
        assert!(matches!(program.stmts[0], Stmt::FuncDef { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_import_names_the_line_and_file() {
        let dir = scratch();
        let main = write(&dir, "main.rk", "import \"nope\"\n");
        let err = expand_file(&main).unwrap_err();
        assert!(err.contains("main.rk"), "{err}");
        assert!(err.contains("line 1"), "{err}");
        assert!(err.contains("can't find"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cycles_are_reported_with_the_chain() {
        let dir = scratch();
        write(&dir, "a.rk", "import \"b\"\n");
        write(&dir, "b.rk", "import \"a\"\n");
        let main = write(&dir, "main.rk", "import \"a\"\n");
        let err = expand_file(&main).unwrap_err();
        assert!(err.contains("cycle"), "{err}");
        assert!(err.contains("main.rk"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_inside_blocks_are_rejected() {
        let dir = scratch();
        write(&dir, "helper.rk", "to helper:\n    give back 1\n");
        let main = write(&dir, "main.rk", "if true:\n    import \"helper\"\n");
        let err = expand_file(&main).unwrap_err();
        assert!(err.contains("top level"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn func_names(program: &Program) -> Vec<String> {
        program
            .stmts
            .iter()
            .filter_map(|s| match s {
                Stmt::FuncDef { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_alias_puts_definitions_in_a_namespace() {
        let dir = scratch();
        write(
            &dir,
            "math.rk",
            "let answer be 42\nto double with n as a number:\n    give back n * 2\n",
        );
        let main = write(
            &dir,
            "main.rk",
            "import \"math\" as math\nsay math.double with 21\nsay math.answer\n",
        );
        let program = expand_file(&main).unwrap();
        assert_eq!(func_names(&program), vec!["math.double"]);
        assert!(matches!(
            &program.stmts[2],
            Stmt::Say(Expr::Call(name, _), _) if name == "math.double"
        ));
        assert!(matches!(
            &program.stmts[3],
            Stmt::Say(Expr::Var(name), _) if name == "math.answer"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_imports_pull_names_out_and_can_rename_them() {
        let dir = scratch();
        write(
            &dir,
            "math.rk",
            "to double with n as a number:\n    give back n * 2\n",
        );
        let main = write(
            &dir,
            "main.rk",
            "from \"math\" import double\nfrom \"math\" import double as twice\nsay double with 3\nsay twice with 4\n",
        );
        let program = expand_file(&main).unwrap();
        assert!(matches!(
            &program.stmts[1],
            Stmt::Say(Expr::Call(name, _), _) if name == "math.double"
        ));
        assert!(matches!(
            &program.stmts[2],
            Stmt::Say(Expr::Call(name, _), _) if name == "math.double"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_namespaced_modules_plain_imports_are_private() {
        let dir = scratch();
        write(&dir, "helper.rk", "to hidden:\n    give back 7\n");
        write(
            &dir,
            "thing.rk",
            "import \"helper\"\nto use_hidden:\n    give back hidden\n",
        );
        let main = write(
            &dir,
            "main.rk",
            "import \"thing\" as thing\nsay thing.use_hidden\n",
        );
        let program = expand_file(&main).unwrap();
        let names = func_names(&program);
        assert!(names.contains(&"thing.use_hidden".to_string()), "{names:?}");
        assert!(names.contains(&"thing.hidden".to_string()), "{names:?}");
        assert!(!names.contains(&"hidden".to_string()), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_imports_of_same_stem_files_get_distinct_namespaces() {
        let dir = scratch();
        write(&dir, "a/math.rk", "to which:\n    give back 1\n");
        write(&dir, "b/math.rk", "to which:\n    give back 2\n");
        let main = write(
            &dir,
            "main.rk",
            "from \"a/math\" import which\nfrom \"b/math\" import which as other\nsay which\nsay other\n",
        );
        let program = expand_file(&main).unwrap();
        assert!(matches!(
            &program.stmts[2],
            Stmt::Say(Expr::Var(name), _) if name == "math.which"
        ));
        assert!(matches!(
            &program.stmts[3],
            Stmt::Say(Expr::Var(name), _) if name == "math_2.which"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_selective_imports_cannot_share_a_local_name() {
        let dir = scratch();
        write(&dir, "a/math.rk", "to which:\n    give back 1\n");
        write(&dir, "b/math.rk", "to which:\n    give back 2\n");
        let main = write(
            &dir,
            "main.rk",
            "from \"a/math\" import which\nfrom \"b/math\" import which\n",
        );
        let err = expand_file(&main).unwrap_err();
        assert!(err.contains("already imported"), "{err}");
        assert!(err.contains("'as'"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_aliases_cannot_share_a_module_name() {
        let dir = scratch();
        write(&dir, "a.rk", "to one:\n    give back 1\n");
        write(&dir, "b.rk", "to two:\n    give back 2\n");
        let main = write(
            &dir,
            "main.rk",
            "import \"a\" as shared\nimport \"b\" as shared\n",
        );
        let err = expand_file(&main).unwrap_err();
        assert!(err.contains("already used"), "{err}");
        assert!(err.contains("shared"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
