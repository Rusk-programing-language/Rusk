//! End-to-end: bake a `.rk` program to a real executable and run it.
//!
//! By default the tests bake for the host architecture. Set
//! `RUSK_E2E_TARGET=x86_64` (or `aarch64`) to exercise another backend, and
//! point `RUSK_E2E_RUNNER` at a user-mode emulator such as `qemu-x86_64` when
//! that target is not the host. The runner is also found on `PATH`.

// Baked programs are Linux ELF files, so the end-to-end suite needs a Linux
// host (or an emulator on one). Other platforms still build and check them.
#![cfg(unix)]

use std::process::Command;

fn e2e_target() -> rusk::Target {
    match std::env::var("RUSK_E2E_TARGET").ok().as_deref() {
        Some("x86_64") | Some("x86-64") | Some("amd64") => rusk::Target::X86_64,
        Some("aarch64") | Some("arm64") => rusk::Target::AArch64,
        _ => rusk::Target::host(),
    }
}

fn bake_src(src: &str) -> Result<(Vec<u8>, u64), String> {
    rusk::bake_with_target(src, e2e_target())
}

fn find_in_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// A command that runs a baked program, through an emulator when the bake
/// target differs from the host.
fn program_command(path: &std::path::Path) -> Command {
    let target = e2e_target();
    if target == rusk::Target::host() {
        return Command::new(path);
    }
    let runner = std::env::var_os("RUSK_E2E_RUNNER")
        .map(std::path::PathBuf::from)
        .or_else(|| find_in_path(&format!("qemu-{}", target.name())))
        .or_else(|| find_in_path(&format!("qemu-{}-static", target.name())))
        .unwrap_or_else(|| {
            panic!(
                "set RUSK_E2E_RUNNER to a {} user-mode emulator (for example qemu-{})",
                target.name(),
                target.name()
            )
        });
    let mut command = Command::new(runner);
    command.arg(path);
    command
}

fn bake_to_disk(name: &str, src: &str) -> std::path::PathBuf {
    let (bytes, _) = bake_src(src).unwrap_or_else(|e| panic!("{name} failed to bake: {e}"));
    let dir = std::env::temp_dir().join(format!("rusk-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    rusk::elf::write(&path, &bytes).unwrap();
    path
}

/// A just-written executable can briefly report ETXTBSY while another test
/// thread is closing a descriptor or the filesystem is catching up. Retrying
/// for a moment keeps the parallel suite deterministic.
fn is_text_file_busy(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(26) // ETXTBSY on Linux
}

fn output_with_retry(command: &mut Command) -> std::process::Output {
    let mut attempts = 0;
    loop {
        match command.output() {
            Ok(out) => return out,
            Err(error) if is_text_file_busy(&error) && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => panic!("program should start: {error}"),
        }
    }
}

fn spawn_with_retry(command: &mut Command) -> std::process::Child {
    let mut attempts = 0;
    loop {
        match command.spawn() {
            Ok(child) => return child,
            Err(error) if is_text_file_busy(&error) && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => panic!("program should start: {error}"),
        }
    }
}

fn run(name: &str, src: &str) -> (String, i32) {
    let (stdout, _, code) = run_full(name, src);
    (stdout, code)
}

fn run_full(name: &str, src: &str) -> (String, String, i32) {
    let path = bake_to_disk(name, src);
    let mut command = program_command(&path);
    let out = output_with_retry(&mut command);
    let _ = std::fs::remove_file(&path);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn hello_world() {
    let (stdout, code) = run("hello", "say \"Hello, world.\"\n");
    assert_eq!(stdout, "Hello, world.\n");
    assert_eq!(code, 0);
}

#[test]
fn arithmetic_and_precedence() {
    let (stdout, _) = run(
        "arith",
        "say 1 + 2 * 3\nsay (1 + 2) * 3\nsay 100 / 3\nsay 100 / -7\nsay -15 + 3\n",
    );
    assert_eq!(stdout, "7\n9\n33\n-14\n-12\n");
}

#[test]
fn variables_keep_their_kind() {
    let (stdout, _) = run("vars", "let x be 41\nset x to x + 1\nsay x\n");
    assert_eq!(stdout, "42\n");
}

#[test]
fn english_comparisons_and_blocks() {
    let src = "\
let t be 180
if t is more than 150:
    say \"hot\"
otherwise:
    say \"mild\"
if t is at most 100:
    say \"cold\"
";
    let (stdout, _) = run("decide", src);
    assert_eq!(stdout, "hot\n");
}

#[test]
fn repeat_runs_the_body() {
    let (stdout, _) = run("loop", "repeat 3 times:\n    say \"loaf\"\n");
    assert_eq!(stdout, "loaf\nloaf\nloaf\n");
}

#[test]
fn strings_are_values_too() {
    let (stdout, _) = run("strs", "let who be \"world\"\nsay who\nsay \"hello\"\n");
    assert_eq!(stdout, "world\nhello\n");
}

#[test]
fn and_or_short_circuit() {
    let src = "\
to noisy with value as a truth value:
    say \"checked\"
    give back value

say false and noisy with true
say true or noisy with false
say true and noisy with true
say false or noisy with true
";
    let (stdout, _) = run("and_or", src);
    assert_eq!(stdout, "false\ntrue\nchecked\ntrue\nchecked\ntrue\n");
}

#[test]
fn and_binds_tighter_than_or() {
    let src = "\
say true and false or true
say false or false and true
say not false and not false
";
    let (stdout, _) = run("and_or_precedence", src);
    assert_eq!(stdout, "true\nfalse\ntrue\n");
}

#[test]
fn and_still_separates_call_arguments() {
    let src = "\
to both with a as a truth value and b as a truth value:
    give back a and b

say both with true and true
say both with true and false
";
    let (stdout, _) = run("and_args", src);
    assert_eq!(stdout, "true\nfalse\n");
}

#[test]
fn and_needs_truth_values() {
    let err = bake_src("say 1 and 2\n").unwrap_err();
    assert!(err.contains("joins truth values"), "{err}");
}

#[test]
fn booleans_print_as_words() {
    let (stdout, _) = run("bools", "say 1 is less than 2\nsay not true\n");
    assert_eq!(stdout, "true\nfalse\n");
}

#[test]
fn big_and_small_numbers() {
    let (stdout, _) = run("big", "say 0\nsay -1\nsay 9223372036854775807\n");
    assert_eq!(stdout, "0\n-1\n9223372036854775807\n");
}

#[test]
fn syntax_errors_point_at_a_line() {
    let err = bake_src("let x 5\n").unwrap_err();
    assert!(err.contains("line 1"), "{err}");
    assert!(err.contains("expected 'be'"), "{err}");
}

#[test]
fn unknown_names_are_explained() {
    let err = bake_src("say nope\n").unwrap_err();
    assert!(err.contains("let nope be"), "{err}");
}

// ---- functions -------------------------------------------------------

#[test]
fn a_function_gives_back_a_value() {
    let src = "\
to double with n as a number:
    give back n * 2
say double with 21
";
    let (stdout, code) = run("fn_double", src);
    assert_eq!(stdout, "42\n");
    assert_eq!(code, 0);
}

#[test]
fn two_parameters_and_a_local() {
    let src = "\
to add with a as a number and b as a number:
    let sum be a + b
    give back sum
say add with 2 and 40
";
    let (stdout, _) = run("fn_add", src);
    assert_eq!(stdout, "42\n");
}

#[test]
fn a_return_value_can_be_part_of_a_bigger_expression() {
    let src = "\
to double with n as a number:
    give back n * 2
say (double with 3) + (double with 4)
";
    let (stdout, _) = run("fn_expr", src);
    assert_eq!(stdout, "14\n");
}

#[test]
fn recursion_works() {
    let src = "\
to factorial with n as a number:
    if n is at most 1:
        give back 1
    give back n * factorial with n - 1
say factorial with 5
";
    let (stdout, _) = run("fn_fact", src);
    assert_eq!(stdout, "120\n");
}

#[test]
fn text_and_zero_argument_calls() {
    let src = "\
to greet with who as text:
    say \"hello,\"
    say who
to roll:
    say \"rolling\"
greet with \"world\"
roll
";
    let (stdout, _) = run("fn_text", src);
    assert_eq!(stdout, "hello,\nworld\nrolling\n");
}

#[test]
fn a_function_can_be_called_before_it_is_defined() {
    let src = "\
say later with 5
to later with n as a number:
    give back n + 1
";
    let (stdout, _) = run("fn_forward", src);
    assert_eq!(stdout, "6\n");
}

#[test]
fn arity_mismatches_are_explained() {
    let src = "\
to double with n as a number:
    give back n * 2
say double with 1 and 2
";
    let err = bake_src(src).unwrap_err();
    assert!(err.contains("takes 1 thing"), "{err}");
}

#[test]
fn give_back_outside_a_function_is_an_error() {
    let err = bake_src("give back 1\n").unwrap_err();
    assert!(err.contains("inside a function"), "{err}");
}

// ---- text -------------------------------------------------------------

#[test]
fn text_joins_with_plus() {
    let src = "\
let who be \"world\"
let greeting be \"Hello, \" + who + \"!\"
say greeting
";
    let (stdout, _) = run("text_join", src);
    assert_eq!(stdout, "Hello, world!\n");
}

#[test]
fn text_compares_like_a_dictionary() {
    let src = "\
say \"apple\" is less than \"banana\"
say \"apple\" is equal to \"apple\"
say \"b\" is more than \"abc\"
say \"abc\" is not \"abd\"
say \"\" is \"\"
";
    let (stdout, _) = run("text_cmp", src);
    assert_eq!(stdout, "true\ntrue\ntrue\ntrue\ntrue\n");
}

#[test]
fn a_function_can_build_text() {
    let src = "\
to shout with s as text:
    give back s + \"!\"

to fill with n as a number and word as text:
    let out be \"\"
    for each i from 1 to n:
        set out to out + word
    give back out

say shout with \"hey\"
say fill with 3 and \"ha\"
";
    let (stdout, _) = run("text_fn", src);
    assert_eq!(stdout, "hey!\nhahaha\n");
}

// ---- loops and branches ----------------------------------------------

#[test]
fn while_repeats_until_the_condition_fails() {
    let src = "\
let n be 0
while n is less than 3:
    say n
    set n to n + 1
";
    let (stdout, _) = run("while", src);
    assert_eq!(stdout, "0\n1\n2\n");
}

#[test]
fn for_each_counts_up_inclusively() {
    let src = "\
for each i from 1 to 3:
    say i
";
    let (stdout, _) = run("for_each", src);
    assert_eq!(stdout, "1\n2\n3\n");
}

#[test]
fn for_each_keeps_its_name_inside_the_loop() {
    let src = "\
let i be 10
for each i from 1 to 2:
    say i
say i
for each j from 3 to 1:
    say \"never\"
";
    let (stdout, _) = run("for_each_scope", src);
    assert_eq!(stdout, "1\n2\n10\n");
}

#[test]
fn break_leaves_a_repeat_loop_early() {
    let src = "\
repeat 5 times:
    say \"turn\"
    break
say \"done\"
";
    let (stdout, _) = run("break_repeat", src);
    assert_eq!(stdout, "turn\ndone\n");
}

#[test]
fn continue_skips_the_rest_of_a_loop_body() {
    let src = "\
for each i from 1 to 5:
    if i is 3:
        continue
    say i
";
    let (stdout, _) = run("continue_each", src);
    assert_eq!(stdout, "1\n2\n4\n5\n");
}

#[test]
fn break_works_in_a_while_loop() {
    let src = "\
let n be 0
while true:
    if n is 2:
        break
    say n
    set n to n + 1
say \"stopped\"
";
    let (stdout, _) = run("break_while", src);
    assert_eq!(stdout, "0\n1\nstopped\n");
}

#[test]
fn break_leaves_a_for_each_in_loop_early() {
    let src = "\
let xs be [\"a\", \"b\", \"c\"]
for each word in xs:
    if word is \"b\":
        break
    say word
";
    let (stdout, _) = run("break_each_in", src);
    assert_eq!(stdout, "a\n");
}

#[test]
fn break_only_leaves_the_innermost_loop() {
    let src = "\
for each i from 1 to 2:
    for each j from 1 to 3:
        if j is 2:
            break
        say j
    say i
";
    let (stdout, _) = run("break_nested", src);
    assert_eq!(stdout, "1\n1\n1\n2\n");
}

#[test]
fn break_outside_a_loop_is_rejected() {
    let err = bake_src("break\n").unwrap_err();
    assert!(err.contains("only works inside a loop"), "{err}");
}

#[test]
fn continue_outside_a_loop_is_rejected() {
    let err = bake_src("continue\n").unwrap_err();
    assert!(err.contains("only works inside a loop"), "{err}");
}

#[test]
fn otherwise_if_chains() {
    let src = "\
to grade with score as a number:
    if score is at least 90:
        give back \"A\"
    otherwise if score is at least 70:
        give back \"B\"
    otherwise:
        give back \"C\"

say grade with 95
say grade with 75
say grade with 10
";
    let (stdout, _) = run("else_if", src);
    assert_eq!(stdout, "A\nB\nC\n");
}

#[test]
fn bare_is_means_equality() {
    let (stdout, _) = run("bare_is", "let x be 5\nsay x is 5\n");
    assert_eq!(stdout, "true\n");
}

// ---- text length, indexing, and slicing ------------------------------

#[test]
fn text_can_be_measured_indexed_and_sliced() {
    let src = "\
let s be \"hello\"
say length of s
say letter 1 of s
say letter 5 of s
say part 2 to 4 of s
say part 2 to 1 of s
say part 6 to 5 of s
say \"Hello, \" + letter 1 of \"world\" + part 2 to 5 of \"world\" + \"!\"

to middle with t as text:
    give back part 2 to (length of t - 1) of t

say middle with \"Rusk\"
";
    let (stdout, code) = run("text_ops", src);
    assert_eq!(stdout, "5\nh\no\nell\n\n\nHello, world!\nus\n");
    assert_eq!(code, 0);
}

#[test]
fn text_index_errors_stop_the_program() {
    let src = "say \"start\"\nsay letter 9 of \"abc\"\n";
    let (stdout, stderr, code) = run_full("letter_bounds", src);
    assert_eq!(stdout, "start\n");
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 2: a letter outside the text"),
        "{stderr}"
    );
}

#[test]
fn text_part_errors_stop_the_program() {
    let (_, stderr, code) = run_full("part_bounds", "say part 1 to 9 of \"abc\"\n");
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 1: a part outside the text"),
        "{stderr}"
    );
}

// ---- the interactive session -----------------------------------------

#[test]
fn the_repl_remembers_state_and_echoes_values() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(env!("CARGO_BIN_EXE_rusk"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the repl should start");

    let input = "\
let x be 40
x + 2
to double with n as a number:
    give back n * 2

double with 21
:quit
";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout, "42\n42\n");
    assert!(out.status.success());
}

#[test]
fn the_repl_can_use_tcp_sockets() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(env!("CARGO_BIN_EXE_rusk"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the repl should start");

    let input = "\
let server be listen at 39481
let client be connect to \"127.0.0.1\" at 39481
let peer be accept from server
send \"bread\\n\" to client
read line from peer
close peer
close client
close server
:quit
";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout, "bread\n");
    assert!(out.status.success());
}

// ---- lists and constants ---------------------------------------------

#[test]
fn lists_hold_items_and_copy_of_is_independent() {
    let src = "\
let xs be [10, 20, 30]
say length of xs
say item 2 of xs
set item 2 of xs to 99
say xs
let ys be copy of xs
set item 1 of ys to 7
say xs
say ys
say an empty list of numbers
let flags be [true, false]
say flags
let words be [\"a\", \"b\"]
say words
";
    let (stdout, code) = run("lists", src);
    assert_eq!(
        stdout,
        "3\n20\n[10, 99, 30]\n[10, 99, 30]\n[7, 99, 30]\n[]\n[true, false]\n[a, b]\n"
    );
    assert_eq!(code, 0);
}

#[test]
fn a_list_can_be_a_parameter_and_be_walked_with_for_each() {
    let src = "\
to sum with xs as a list of numbers:
    let total be 0
    for each x in xs:
        set total to total + x
    give back total

say sum with [1, 2, 3, 4]
say sum with an empty list of numbers
";
    let (stdout, code) = run("list_sum", src);
    assert_eq!(stdout, "10\n0\n");
    assert_eq!(code, 0);
}

#[test]
fn a_list_index_outside_the_list_stops_the_program() {
    let src = "say \"start\"\nsay item 5 of [1, 2]\n";
    let (stdout, stderr, code) = run_full("list_bounds", src);
    assert_eq!(stdout, "start\n");
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 2: an item outside the list"),
        "{stderr}"
    );
}

#[test]
fn set_item_checks_its_bounds_too() {
    let src = "let xs be [1]\nset item 2 of xs to 9\n";
    let (_, stderr, code) = run_full("set_bounds", src);
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 2: an item outside the list"),
        "{stderr}"
    );
}

#[test]
fn add_grows_a_list() {
    let src = "\
let xs be [1, 2]
add 3 to xs
say xs
say length of xs
let ys be an empty list of numbers
add 7 to ys
say ys
let words be [\"rye\"]
add \"wheat\" to words
say words
let flags be [true]
add false to flags
say flags
";
    let (stdout, code) = run("grow_list", src);
    assert_eq!(stdout, "[1, 2, 3]\n3\n[7]\n[rye, wheat]\n[true, false]\n");
    assert_eq!(code, 0);
}

#[test]
fn add_can_grow_a_list_inside_a_function() {
    let src = "\
to doubled with xs as a list of numbers:
    let ys be an empty list of numbers
    for each x in xs:
        add x * 2 to ys
    give back ys

say doubled with [1, 2, 3]
";
    let (stdout, code) = run("grow_local", src);
    assert_eq!(stdout, "[2, 4, 6]\n");
    assert_eq!(code, 0);
}

#[test]
fn adding_text_moves_it_into_the_list() {
    let err = bake_src("let a be \"hi\"\nlet xs be [\"x\"]\nadd a to xs\nsay a\n").unwrap_err();
    assert!(err.contains("moved already"), "{err}");
}

#[test]
fn add_checks_the_item_kind() {
    let err = bake_src("let xs be [1]\nadd \"two\" to xs\n").unwrap_err();
    assert!(err.contains("this list holds a number"), "{err}");
}

#[test]
fn lists_grow_past_their_starting_capacity() {
    let src = "\
let xs be an empty list of numbers
let i be 1
while i is at most 20:
    add i to xs
    set i to i + 1
say xs
say length of xs
remove item 10 from xs
say xs
say length of xs
let words be an empty list of text
add \"a\" to words
add \"bb\" to words
add \"ccc\" to words
add \"dddd\" to words
add \"eeeee\" to words
say words
remove last from words
say words
";
    let (stdout, code) = run("grow_capacity", src);
    assert_eq!(
        stdout,
        "[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]\n\
         20\n\
         [1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]\n\
         19\n\
         [a, bb, ccc, dddd, eeeee]\n\
         [a, bb, ccc, dddd]\n"
    );
    assert_eq!(code, 0);
}

#[test]
fn remove_last_and_remove_item_shift_later_items() {
    let src = "\
let xs be [1, 2, 3, 4]
remove last from xs
say xs
remove item 1 from xs
say xs
remove item 2 from xs
say xs
add 9 to xs
say xs
let flags be [true, false, true]
remove item 2 from flags
say flags
";
    let (stdout, code) = run("remove_items", src);
    assert_eq!(stdout, "[1, 2, 3]\n[2, 3]\n[2]\n[2, 9]\n[true, true]\n");
    assert_eq!(code, 0);
}

#[test]
fn removal_keeps_a_copy_of_the_list_independent() {
    let src = "\
let xs be [1, 2, 3]
let ys be copy of xs
remove item 2 from ys
say xs
say ys
remove last from xs
say xs
say ys
";
    let (stdout, code) = run("remove_copy", src);
    assert_eq!(stdout, "[1, 2, 3]\n[1, 3]\n[1, 2]\n[1, 3]\n");
    assert_eq!(code, 0);
}

#[test]
fn removing_from_an_empty_list_stops_the_program() {
    let src = "say \"start\"\nlet xs be an empty list of numbers\nremove last from xs\n";
    let (stdout, stderr, code) = run_full("remove_empty", src);
    assert_eq!(stdout, "start\n");
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 3: there's nothing to remove"),
        "{stderr}"
    );
}

#[test]
fn removing_an_item_outside_the_list_stops_the_program() {
    let src = "say \"start\"\nlet xs be [1, 2]\nremove item 3 from xs\n";
    let (stdout, stderr, code) = run_full("remove_bounds", src);
    assert_eq!(stdout, "start\n");
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 3: an item outside the list"),
        "{stderr}"
    );
}

#[test]
fn remove_checks_the_target_and_index_kinds() {
    let err = bake_src("let n be 1\nremove last from n\n").unwrap_err();
    assert!(err.contains("'remove' needs a list"), "{err}");

    let err = bake_src("let xs be [1]\nremove item \"one\" from xs\n").unwrap_err();
    assert!(err.contains("item number must be a number"), "{err}");

    let err = bake_src("constant xs be [1]\nremove last from xs\n").unwrap_err();
    assert!(err.contains("constant"), "{err}");
}

#[test]
fn a_constant_list_cannot_grow() {
    let err = bake_src("constant xs be [1]\nadd 2 to xs\n").unwrap_err();
    assert!(err.contains("constant"), "{err}");
}

#[test]
fn a_constant_cannot_be_set() {
    let err = bake_src("constant pi be 3\nset pi to 4\n").unwrap_err();
    assert!(err.contains("constant"), "{err}");
}

#[test]
fn lists_are_homogeneous_and_empty_lists_need_a_kind() {
    let err = bake_src("let xs be [1, \"two\"]\n").unwrap_err();
    assert!(err.contains("mixes"), "{err}");

    let err = bake_src("let xs be []\n").unwrap_err();
    assert!(err.contains("empty list needs a kind"), "{err}");
}

// ---- imports ---------------------------------------------------------

#[test]
fn the_database_helpers_run_without_sqlite3() {
    let src = concat!(
        "import \"rusklib/database\"\n",
        "say db_complete_statement with \"select 1;\"\n",
        "say db_parse_csv_line with \"a,\\\"b,c\\\"\"\n",
        "say db_cli_format_row with [\"Ada\", \"1972\"]\n",
        "say db_filter_completions with [\".quit \", \".help \"] and \".q\"\n",
    );
    let (stdout, stderr, code) = run_full("database_helpers", src);
    assert_eq!(
        stdout,
        concat!("true\n", "[a, b,c]\n", "('Ada', '1972')\n", "[.quit ]\n",)
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn database_sql_runs_with_sqlite3_when_available() {
    if find_in_path("sqlite3").is_none() {
        return;
    }
    let src = concat!(
        "import \"rusklib/database\"\n",
        "let con be db_connect_memory with (\"e2e-\" + argument 1)\n",
        "let cur be db_cursor with con\n",
        "say db_run with con and \"CREATE TABLE lang(name TEXT, year INTEGER)\"\n",
        "say db_execute_params with cur and \"INSERT INTO lang VALUES (?, ?)\" and [\"C\", \"1972\"]\n",
        "say db_execute with cur and \"SELECT name, year FROM lang\"\n",
        "say db_fetchall with cur\n",
        "say db_dump with con\n",
        "say db_close with con\n",
    );
    let path = bake_to_disk("database_sqlite3", src);
    let mut command = program_command(&path);
    command.arg(std::process::id().to_string());
    let out = output_with_retry(&mut command);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    assert!(
        out.status.success(),
        "sqlite3 test failed: {stdout}{stderr}"
    );
    assert!(stdout.contains("[[C, 1972]]"), "{stdout}");
    assert!(stdout.contains("CREATE TABLE lang"), "{stdout}");
    assert!(
        stdout.contains("INSERT INTO \"lang\" VALUES('C',1972);"),
        "{stdout}"
    );
    assert_eq!(stderr, "");
}

#[test]
fn a_program_can_import_several_modules() {
    let dir = std::env::temp_dir().join(format!("rusk-e2e-imports-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(
        dir.join("lib/base.rk"),
        "to base_add with a as a number and b as a number:\n    give back a + b\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib/extra.rk"),
        "import \"base\"\nto extra_twice with n as a number:\n    give back base_add with n and n\n",
    )
    .unwrap();
    let main = dir.join("main.rk");
    std::fs::write(
        &main,
        "import \"lib/base\"\nimport \"lib/extra\"\nsay base_add with 2 and 3\nsay extra_twice with 4\n",
    )
    .unwrap();

    let (bytes, _) = rusk::bake_path_with_target(&main, e2e_target()).unwrap();
    let out = dir.join("main");
    rusk::elf::write(&out, &bytes).unwrap();
    let result = output_with_retry(&mut program_command(&out));
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(String::from_utf8_lossy(&result.stdout), "5\n8\n");
    assert_eq!(result.status.code(), Some(0));
}

#[test]
fn modules_can_be_named_and_selectively_imported() {
    let dir = std::env::temp_dir().join(format!("rusk-e2e-modules-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("math.rk"),
        "let answer be 42\nto double with n as a number:\n    give back n * 2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("text.rk"),
        "to bang with s as text:\n    give back s + \"!\"\n",
    )
    .unwrap();
    let main = dir.join("main.rk");
    std::fs::write(
        &main,
        "import \"math\" as math\nfrom \"text\" import bang\nfrom \"math\" import double as twice\nsay math.double with 21\nsay math.answer\nsay twice with 5\nsay bang with \"hi\"\n",
    )
    .unwrap();

    let (bytes, _) = rusk::bake_path_with_target(&main, e2e_target()).unwrap();
    let out = dir.join("main");
    rusk::elf::write(&out, &bytes).unwrap();
    let result = output_with_retry(&mut program_command(&out));
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(String::from_utf8_lossy(&result.stdout), "42\n42\n10\nhi!\n");
    assert_eq!(result.status.code(), Some(0));
}

#[test]
fn a_namespaced_modules_own_imports_stay_private() {
    let dir = std::env::temp_dir().join(format!("rusk-e2e-private-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("helper.rk"), "to hidden:\n    give back 7\n").unwrap();
    std::fs::write(
        dir.join("thing.rk"),
        "import \"helper\"\nto use_hidden:\n    give back hidden\n",
    )
    .unwrap();
    let main = dir.join("main.rk");
    std::fs::write(&main, "import \"thing\" as thing\nsay thing.use_hidden\n").unwrap();

    let (bytes, _) = rusk::bake_path_with_target(&main, e2e_target()).unwrap();
    let out = dir.join("main");
    rusk::elf::write(&out, &bytes).unwrap();
    let result = output_with_retry(&mut program_command(&out));
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(String::from_utf8_lossy(&result.stdout), "7\n");
    assert_eq!(result.status.code(), Some(0));
}

#[test]
fn export_includes_a_file_and_end_stops_it() {
    let dir = std::env::temp_dir().join(format!("rusk-e2e-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("math.rk"),
        "to double with n as a number:\n    give back n * 2\nend\nsay \"ignored\"\n",
    )
    .unwrap();
    let main = dir.join("main.rk");
    std::fs::write(
        &main,
        "export \"math.rk\"\nsay double with 21\nexport double\n",
    )
    .unwrap();

    let (bytes, _) = rusk::bake_path_with_target(&main, e2e_target()).unwrap();
    let out = dir.join("main");
    rusk::elf::write(&out, &bytes).unwrap();
    let result = output_with_retry(&mut program_command(&out));
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(String::from_utf8_lossy(&result.stdout), "42\n");
    assert_eq!(result.status.code(), Some(0));
}

#[test]
fn export_can_take_selected_functions() {
    let dir = std::env::temp_dir().join(format!("rusk-e2e-export-select-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("math.rk"),
        "to double with n as a number:\n    give back n * 2\nto triple with n as a number:\n    give back n * 3\n",
    )
    .unwrap();
    let main = dir.join("main.rk");
    std::fs::write(&main, "export double from \"math.rk\"\nsay double with 5\n").unwrap();

    let (bytes, _) = rusk::bake_path_with_target(&main, e2e_target()).unwrap();
    let out = dir.join("main");
    rusk::elf::write(&out, &bytes).unwrap();
    let result = output_with_retry(&mut program_command(&out));
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(String::from_utf8_lossy(&result.stdout), "10\n");
    assert_eq!(result.status.code(), Some(0));
}

#[test]
fn nested_lists_nest_and_deep_copy() {
    let src = "\
let rows be [[1, 2], [3, 4], an empty list of numbers]
say rows
say item 2 of item 1 of rows
set item 3 of rows to [5]
add [6, 7] to rows
say rows
let echo be copy of rows
remove last from rows
say rows
say echo
let deep be [[[1, 2], [3]], [[4]]]
say deep
let deep_echo be copy of deep
remove item 1 from deep
say deep
say deep_echo
let empties be an empty list of lists of text
add [\"a\"] to empties
say empties
for each row in echo:
    say row
";
    let (stdout, code) = run("nested_lists", src);
    assert_eq!(
        stdout,
        "\
[[1, 2], [3, 4], []]
2
[[1, 2], [3, 4], [5], [6, 7]]
[[1, 2], [3, 4], [5]]
[[1, 2], [3, 4], [5], [6, 7]]
[[[1, 2], [3]], [[4]]]
[[[4]]]
[[[1, 2], [3]], [[4]]]
[[a]]
[1, 2]
[3, 4]
[5]
[6, 7]
"
    );
    assert_eq!(code, 0);
}

#[test]
fn nested_list_kinds_are_still_homogeneous() {
    let err = bake_src("let xs be [[1], [\"two\"]]\n").unwrap_err();
    assert!(err.contains("mixes"), "{err}");

    let err = bake_src("let xs be an empty list of lists of numbers\nadd 1 to xs\n").unwrap_err();
    assert!(err.contains("this list holds"), "{err}");
    assert!(err.contains("list of numbers"), "{err}");
}

#[test]
fn a_function_can_give_back_a_list() {
    let src = "\
to pair with n as a number:
    give back [n, n + 1]

say pair with 5
say item 2 of pair with 5
let xs be pair with 7
say length of xs
";
    let (stdout, code) = run("list_return", src);
    assert_eq!(stdout, "[5, 6]\n6\n2\n");
    assert_eq!(code, 0);
}

// ---- ownership and runtime safety ------------------------------------

#[test]
fn using_a_name_after_it_moves_is_a_compile_error() {
    let src = "\
let xs be [1, 2]
let ys be xs
say xs
";
    let err = bake_src(src).unwrap_err();
    assert!(err.contains("moved already"), "{err}");
    assert!(err.contains("line 3"), "{err}");
}

#[test]
fn copy_of_keeps_text_and_lists_usable() {
    let src = "\
let greeting be \"hello\"
let echo be copy of greeting
say greeting
say echo
let xs be [\"a\", \"b\"]
let ys be copy of xs
set item 1 of ys to \"z\"
say xs
say ys
";
    let (stdout, code) = run("ownership_copy", src);
    assert_eq!(stdout, "hello\nhello\n[a, b]\n[z, b]\n");
    assert_eq!(code, 0);
}

#[test]
fn a_function_argument_moves_and_copy_of_brings_it_back() {
    let src = "\
to shout with s as text:
    say s + \"!\"

let greeting be \"hi\"
shout with copy of greeting
say greeting
";
    let (stdout, code) = run("ownership_call", src);
    assert_eq!(stdout, "hi!\nhi\n");
    assert_eq!(code, 0);
}

#[test]
fn a_constant_cannot_be_moved() {
    let err = bake_src("constant greeting be \"hi\"\nlet a be greeting\n").unwrap_err();
    assert!(err.contains("constant"), "{err}");
    assert!(err.contains("copy of"), "{err}");
}

#[test]
fn dividing_by_zero_stops_with_a_sentence() {
    let src = "say \"before\"\nsay 1 / 0\nsay \"after\"\n";
    let (stdout, stderr, code) = run_full("div_zero", src);
    assert_eq!(stdout, "before\n");
    assert_eq!(code, 1);
    assert!(
        stderr.contains("line 2: I can't divide by zero"),
        "{stderr}"
    );
}

#[test]
fn the_smallest_number_prints_and_divides() {
    let src = "\
let smallest be 0 - 9223372036854775807 - 1
say smallest
say smallest / -1
say smallest + 1
";
    let (stdout, code) = run("min_int", src);
    assert_eq!(
        stdout,
        "-9223372036854775808\n-9223372036854775808\n-9223372036854775807\n"
    );
    assert_eq!(code, 0);
}

#[test]
fn runaway_recursion_stops_with_a_sentence() {
    let src = "\
to down with n as a number and acc as a number:
    if n is 0:
        give back acc
    give back down with n + 1 and acc

say down with 1 and 0
";
    let (stdout, stderr, code) = run_full("deep_recursion", src);
    assert_eq!(stdout, "");
    assert_eq!(code, 1);
    assert!(stderr.contains("recursed too deeply"), "{stderr}");
}

#[test]
fn text_can_grow_past_the_first_heap_chunk() {
    let src = "\
let s be \"0123456789abcdef\"
repeat 18 times:
    set s to s + s
say length of s
";
    let (stdout, code) = run("big_text", src);
    assert_eq!(stdout, "4194304\n");
    assert_eq!(code, 0);
}

#[test]
fn running_out_of_heap_stops_with_a_sentence() {
    let src = "\
let s be \"0123456789abcdef\"
repeat 30 times:
    set s to s + s
say \"unreachable\"
";
    let (stdout, stderr, code) = run_full("heap_exhaustion", src);
    assert_eq!(stdout, "");
    assert_eq!(code, 1);
    assert!(stderr.contains("ran out of memory"), "{stderr}");
}

fn run_with(
    name: &str,
    src: &str,
    args: &[&str],
    input: Option<&str>,
    envs: &[(&str, &str)],
) -> (String, String, i32) {
    use std::io::Write;
    use std::process::Stdio;

    let path = bake_to_disk(name, src);
    let mut command = program_command(&path);
    command.args(args);
    for (key, value) in envs {
        command.env(key, value);
    }

    let out = match input {
        Some(input) => {
            command.stdin(Stdio::piped());
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = spawn_with_retry(&mut command);
            child
                .stdin
                .take()
                .expect("piped stdin should exist")
                .write_all(input.as_bytes())
                .expect("input should be written");
            child.wait_with_output().expect("program should finish")
        }
        None => output_with_retry(&mut command),
    };

    let _ = std::fs::remove_file(&path);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn command_line_arguments_are_readable() {
    let src = "\
say number of arguments
say argument 1
say argument 2
say \"[\" + argument 3 + \"]\"
";
    let (stdout, stderr, code) = run_with("args", src, &["alpha", "beta"], None, &[]);
    assert_eq!(stdout, "2\nalpha\nbeta\n[]\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn environment_variables_are_readable_and_missing_ones_are_empty() {
    let src = "\
say environment \"RUSK_TEST_VALUE\"
say \"[\" + environment \"RUSK_SURELY_MISSING\" + \"]\"
";
    let (stdout, _, code) = run_with(
        "environment",
        src,
        &[],
        None,
        &[("RUSK_TEST_VALUE", "hello")],
    );
    assert_eq!(stdout, "hello\n[]\n");
    assert_eq!(code, 0);
}

#[test]
fn standard_input_can_be_read_a_line_at_a_time_or_all_at_once() {
    let src = "\
let first be read line
say \"first: \" + first
let rest be read all input
say \"rest: \" + rest
";
    let (stdout, _, code) = run_with("stdin", src, &[], Some("one\ntwo\nthree\n"), &[]);
    assert_eq!(stdout, "first: one\nrest: two\nthree\n\n");
    assert_eq!(code, 0);
}

#[test]
fn files_can_be_written_and_read_back() {
    let path = std::env::temp_dir().join(format!("rusk-io-{}.txt", std::process::id()));
    let path_text = format!("\"{}\"", path.display());
    let src = format!(
        "write \"saved text\" to file {path_text}\nsay read file {path_text}\nwarn read file {path_text}\n"
    );
    let (stdout, stderr, code) = run_with("files", &src, &[], None, &[]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(stdout, "saved text\n");
    assert_eq!(stderr, "saved text\n");
    assert_eq!(code, 0);
}

#[test]
fn directories_can_be_made_listed_renamed_and_removed() {
    let dir = std::env::temp_dir().join(format!("rusk-dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir_text = format!("\"{}\"", dir.display());
    let src = format!(
        "\
make directory {dir_text}
say file exists {dir_text}
write \"hello\" to file {dir_text} + \"/one.txt\"
let names be list directory {dir_text}
say length of names
say item 1 of names
rename ({dir_text} + \"/one.txt\") to ({dir_text} + \"/two.txt\")
say file exists ({dir_text} + \"/two.txt\")
remove file ({dir_text} + \"/two.txt\")
say file exists ({dir_text} + \"/two.txt\")
remove directory {dir_text}
say file exists {dir_text}
"
    );
    let (stdout, stderr, code) = run_with("directories", &src, &[], None, &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        stdout, "true\n1\none.txt\ntrue\nfalse\nfalse\n",
        "exit {code}, stderr: {stderr}"
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn making_an_existing_directory_and_removing_a_missing_file_are_fine() {
    let dir = std::env::temp_dir().join(format!("rusk-dir-again-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir_text = format!("\"{}\"", dir.display());
    let src = format!(
        "\
make directory {dir_text}
make directory {dir_text}
remove file {dir_text} + \"/missing.txt\"
remove directory {dir_text}
"
    );
    let (stdout, stderr, code) = run_with("directories_again", &src, &[], None, &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(stdout, "");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn all_arguments_is_a_list_of_the_command_line() {
    let src = "\
let args be all arguments
say length of args
for each a in args:
    say a
";
    let (stdout, stderr, code) =
        run_with("all_arguments", src, &["alpha", "beta gamma"], None, &[]);
    assert_eq!(stdout, "2\nalpha\nbeta gamma\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn run_command_returns_the_shell_exit_status_and_shares_output() {
    let src = "\
say run command \"echo from child\"
say run command \"exit 7\"
";
    let (stdout, stderr, code) = run_with("run_command", src, &[], None, &[]);
    assert_eq!(stdout, "from child\n0\n7\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn a_bad_directory_path_stops_with_a_sentence() {
    let src = "say list directory \"/definitely/not/here\"\n";
    let (stdout, stderr, code) = run_full("missing_directory", src);
    assert_eq!(stdout, "");
    assert_eq!(code, 1);
    assert!(stderr.contains("I can't list that directory"), "{stderr}");
}

#[test]
fn warn_goes_to_standard_error() {
    let src = "say \"normal\"\nwarn \"careful\"\nwarn 42\nwarn true\n";
    let (stdout, stderr, code) = run_full("warn", src);
    assert_eq!(stdout, "normal\n");
    assert_eq!(stderr, "careful\n42\ntrue\n");
    assert_eq!(code, 0);
}

#[test]
fn stop_with_sets_the_exit_code_and_stops_the_program() {
    let src = "say \"before\"\nstop with 7\nsay \"after\"\n";
    let (stdout, stderr, code) = run_full("stop_with", src);
    assert_eq!(stdout, "before\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 7);
}

#[test]
fn an_unreadable_file_stops_with_a_sentence() {
    let src = "say read file \"/definitely/not/here\"\n";
    let (stdout, stderr, code) = run_full("missing_file", src);
    assert_eq!(stdout, "");
    assert_eq!(code, 1);
    assert!(stderr.contains("I can't open that file"), "{stderr}");
}

#[test]
fn function_values_and_closures_run() {
    let src = "\
to double with n as a number:
    give back n * 2

let f be the function double
say call f with 21
say f with 4

let base be 10
let add_base be a function with n as a number:
    give back n + base

say call add_base with 5

to make_adder with n as a number:
    let add be a function with x as a number:
        give back x + n
    give back call add with 5

say make_adder with 100
";
    let (stdout, code) = run("closures", src);
    assert_eq!(stdout, "42\n8\n15\n105\n");
    assert_eq!(code, 0);
}

#[test]
fn borrowed_views_share_a_list_without_moving_it() {
    let src = "\
to total with xs as a view of a list of numbers:
    let sum be 0
    for each x in xs:
        set sum to sum + x
    give back sum

let loaves be [3, 6, 9]
say total with loaves
say length of loaves

let shared be a view of loaves
say item 2 of shared
";
    let (stdout, code) = run("views", src);
    assert_eq!(stdout, "18\n3\n6\n");
    assert_eq!(code, 0);
}

#[test]
fn a_view_cannot_be_changed() {
    let src = "\
let xs be [1, 2]
let shared be a view of xs
add 3 to shared
";
    let err = bake_src(src).unwrap_err();
    assert!(err.contains("view"), "{err}");
}

#[test]
fn closures_capture_lists_and_nest() {
    let src = "\
to make with xs as a view of a list of numbers:
    let outer be a function with a as a number:
        let inner be a function with b as a number:
            give back a + b + item 1 of xs
        give back call inner with 2
    give back call outer with 1

let xs be [3]
say make with xs
";
    let (stdout, code) = run("nested_closures", src);
    assert_eq!(stdout, "6\n");
    assert_eq!(code, 0);
}

#[test]
fn function_parameters_are_called() {
    let src = "\
to double with n as a number:
    give back n * 2

to apply with f as a function taking a number giving back a number and n as a number:
    give back call f with n

say apply with the function double and 21
";
    let (stdout, code) = run("fn_param", src);
    assert_eq!(stdout, "42\n");
    assert_eq!(code, 0);
}

#[test]
fn lists_of_functions_run_each_one() {
    let src = "\
to double with n as a number:
    give back n * 2

to triple with n as a number:
    give back n * 3

let fs be [the function double, the function triple]
let n be 1
for each f in fs:
    say call f with n
    set n to n + 1
";
    let (stdout, code) = run("fn_list", src);
    assert_eq!(stdout, "2\n6\n");
    assert_eq!(code, 0);
}

#[test]
fn a_function_can_give_back_a_function() {
    let src = "\
to adder with by as a number:
    give back a function with n as a number:
        give back n + by

let add5 be adder with 5
say call add5 with 10
";
    let (stdout, code) = run("fn_return", src);
    assert_eq!(stdout, "15\n");
    assert_eq!(code, 0);
}

#[test]
fn function_values_print_as_a_word() {
    let src = "\
to double with n as a number:
    give back n * 2

let f be the function double
say f
say [f]
";
    let (stdout, code) = run("fn_print", src);
    assert_eq!(stdout, "<function>\n[<function>]\n");
    assert_eq!(code, 0);
}

#[test]
fn functions_can_read_and_change_globals() {
    let src = "\
let total be 0
let greeting be \"hello\"

to bump with n as a number:
    set total to total + n

to greet:
    warn greeting

bump with 4
bump with 6
say total
greet
";
    let (stdout, stderr, code) = run_full("globals", src);
    assert_eq!(stdout, "10\n");
    assert_eq!(stderr, "hello\n");
    assert_eq!(code, 0);
}

#[test]
fn a_local_can_shadow_a_global() {
    let src = "\
let count be 100

to twice with count as a number:
    let copy be count
    set count to copy * 2
    give back count

say twice with 7
say count
";
    let (stdout, code) = run("shadow", src);
    assert_eq!(stdout, "14\n100\n");
    assert_eq!(code, 0);
}

#[test]
fn a_function_cannot_move_a_global() {
    let src = "\
let greeting be \"hello\"

to steal:
    let mine be greeting
    say mine
";
    let err = bake_src(src).unwrap_err();
    assert!(err.contains("top-level name"), "{err}");
}

#[test]
fn the_interpreter_written_in_rusk_runs_a_rusk_program() {
    let interpreter = include_str!("../selfhost/interpreter.rk");
    let demo = include_str!("../selfhost/demo.rk");
    let path = std::env::temp_dir().join(format!("rusk-selfhost-demo-{}.rk", std::process::id()));
    std::fs::write(&path, demo).expect("demo should be written");
    let path_text = path.to_str().expect("temp path should be text");
    let (stdout, stderr, code) = run_with("selfhost", interpreter, &[path_text], None, &[]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(stdout, "42\n15\n51\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

// ---- v1.1.4 sockets and raw input ------------------------------------

#[test]
fn tcp_sockets_carry_text_in_both_directions() {
    let src = "\
let server be listen at 39471
if server is less than 0:
    say \"listen failed\"
    stop with 1
let client be connect to \"127.0.0.1\" at 39471
if client is less than 0:
    say \"connect failed\"
    stop with 1
let peer be accept from server
send \"hello\\n\" to client
say \"server got: \" + (read line from peer)
close peer
close client
close server

let second be listen at 39472
let reader be connect to \"localhost\" at 39472
let writer be accept from second
send \"a\\nb\\nc\" to reader
close reader
say \"all:[\" + (read all from writer) + \"]\"
close writer
close second
";
    let (stdout, stderr, code) = run_full("sockets", src);
    assert_eq!(stdout, "server got: hello\nall:[a\nb\nc]\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn a_failed_connection_gives_back_minus_one() {
    let src = "\
let dead be connect to \"127.0.0.1\" at 39473
say dead
";
    let (stdout, code) = run("socket_dead", src);
    assert_eq!(stdout, "-1\n");
    assert_eq!(code, 0);
}

#[test]
fn read_key_takes_one_byte_and_raw_mode_is_safe_without_a_terminal() {
    let src = "\
turn on raw terminal
say \"ready\"
let key be read key
say \"key:[\" + key + \"]\"
turn off raw terminal
";
    let (stdout, stderr, code) = run_with("read_key", src, &[], Some("z"), &[]);
    assert_eq!(stdout, "ready\nkey:[z]\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn raw_terminal_is_restored_when_the_program_stops_early() {
    let src = "\
turn on raw terminal
say \"before\"
stop with 7
";
    let (stdout, code) = run("raw_stop", src);
    assert_eq!(stdout, "before\n");
    assert_eq!(code, 7);
}

#[test]
fn a_line_drops_a_carriage_return_before_the_newline() {
    let src = "say read line\n";
    let (stdout, stderr, code) = run_with("crlf_line", src, &[], Some("left\r\n"), &[]);
    assert_eq!(stdout, "left\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_new_module_libraries_run_together() {
    let src = concat!(
        "import \"semver\"\n",
        "import \"json/json\"\n",
        "import \"text\"\n",
        "import \"manifest\"\n",
        "import \"lock\"\n",
        "import \"npmwork\"\n",
        "\n",
        "say semver_valid with \"1.2.3\"\n",
        "say semver_satisfies with \"1.2.3\" and \"^1.0.0\"\n",
        "say semver_requirement_name with \"math ^1.2.0\"\n",
        "say text_from_number with 42\n",
        "say json_string with \"hi\"\n",
        "\n",
        "let body be \"{\\\"name\\\":\\\"demo\\\",\\\"version\\\":\\\"1.2.3\\\",\\\"dependencies\\\":{\\\"left-pad\\\":\\\"^1.3.0\\\"}}\"\n",
        "say npmwork_manifest_name with body\n",
        "say npmwork_manifest_version with body\n",
        "for each requirement_text in (npmwork_manifest_requires with body):\n",
        "    say requirement_text\n",
        "\n",
        "let requirements be [\"left-pad ^1.3.0\"]\n",
        "let available be [\"left-pad 1.2.0\", \"left-pad 1.3.0\"]\n",
        "let plan be npmwork_resolver_resolve with requirements and available\n",
        "say npmwork_resolver_succeeded with plan\n",
        "say npmwork_resolver_plan_text with plan\n",
        "\n",
        "let entries be an empty list of text\n",
        "let updated be npmwork_lock_set with entries and \"left-pad\" and \"1.3.0\" and \"\"\n",
        "say npmwork_lock_get with updated and \"left-pad\"\n",
    );
    let (stdout, stderr, code) = run_full("new_modules", src);
    assert_eq!(
        stdout,
        concat!(
            "true\n",
            "true\n",
            "math\n",
            "42\n",
            "\"hi\"\n",
            "demo\n",
            "1.2.3\n",
            "left-pad ^1.3.0\n",
            "true\n",
            "left-pad 1.3.0\n",
            "\n",
            "1.3.0\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn english_aliases_run_like_the_originals() {
    let src = concat!(
        "var count be 0!\n",
        "const limit be 3!\n",
        "fn bump with n as a number:\n",
        "    return n + 1\n",
        "function label with n as a number:\n",
        "    unless n is 0:\n",
        "        return \"nonzero\"\n",
        "    else:\n",
        "        return \"zero\"\n",
        "var add_one be func with x as a number:\n",
        "    return x + 1\n",
        "say call add_one with 4\n",
        "until count is limit:\n",
        "    set count to bump with count\n",
        "    say count\n",
        "say label with count\n",
        "if count is 3:\n",
        "    say \"three\"\n",
        "else if count is 2:\n",
        "    say \"two\"\n",
        "else:\n",
        "    say \"other\"\n",
    );
    let (stdout, stderr, code) = run_full("english_aliases", src);
    assert_eq!(stdout, "5\n1\n2\n3\nnonzero\nthree\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_text_and_markup_modules_run_together() {
    let src = concat!(
        "import \"ini\"\n",
        "import \"glob\"\n",
        "import \"html\"\n",
        "\n",
        "let source be \"; comment\\nname = Rusk\\n[server]\\nhost = localhost\\nport = 8080\\n\"\n",
        "say ini_get with source and \"\" and \"name\"\n",
        "say ini_has with source and \"server\" and \"port\"\n",
        "say ini_sections with source\n",
        "say ini_keys with source and \"server\"\n",
        "say ini_render with (ini_entries with source)\n",
        "\n",
        "let updated be ini_set with source and \"server\" and \"port\" and \"9090\"\n",
        "say ini_get with updated and \"server\" and \"port\"\n",
        "let removed be ini_remove with updated and \"server\" and \"host\"\n",
        "say ini_get with removed and \"server\" and \"host\"\n",
        "\n",
        "say glob_match with \"src/*.rk\" and \"src/main.rk\"\n",
        "say glob_match with \"src/*.rk\" and \"src/deep/main.rk\"\n",
        "say glob_match with \"a?c\" and \"abc\"\n",
        "say glob_match with \"a?c\" and \"ac\"\n",
        "say glob_has_wildcard with \"plain\"\n",
        "say glob_match_any with [\"*.rk\", \"*.md\"] and \"guide.md\"\n",
        "say glob_filter with [\"*.rk\"] and [\"a.rk\", \"b.md\", \"c.rk\"]\n",
        "\n",
        "say html_escape with \"<a & \\\"b\\\">\"\n",
        "say html_unescape with \"&lt;p&gt; &amp; &#39;x&#39;\"\n",
        "say html_tag with \"p\" and \"<hi>\"\n",
        "say html_attribute with \"class\" and \"a b\"\n",
        "say html_link with \"/?a=1&b=2\" and \"a & b\"\n",
        "say html_list with [\"one\", \"<two>\"]\n",
        "say html_entity with 169\n",
        "say html_page with \"Rusk\" and \"<p>hi</p>\"\n",
    );
    let (stdout, stderr, code) = run_full("text_and_markup_modules", src);
    assert_eq!(
        stdout,
        concat!(
            "Rusk\n",
            "true\n",
            "[, server]\n",
            "[host, port]\n",
            "name = Rusk\n",
            "\n",
            "[server]\n",
            "host = localhost\n",
            "port = 8080\n",
            "9090\n",
            "\n",
            "true\n",
            "true\n",
            "true\n",
            "false\n",
            "false\n",
            "true\n",
            "[a.rk, c.rk]\n",
            "&lt;a &amp; &quot;b&quot;&gt;\n",
            "<p> & 'x'\n",
            "<p>&lt;hi&gt;</p>\n",
            "class=\"a b\"\n",
            "<a href=\"/?a=1&amp;b=2\">a &amp; b</a>\n",
            "<ul><li>one</li><li>&lt;two&gt;</li></ul>\n",
            "&#169;\n",
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>Rusk</title></head><body><p>hi</p></body></html>\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_encoding_and_diff_modules_run_together() {
    let src = concat!(
        "import \"base64\"\n",
        "import \"url\"\n",
        "import \"template\"\n",
        "import \"diff\"\n",
        "\n",
        "say base64_encode with \"Rusk\"\n",
        "say base64_encode with \"Rusk!\"\n",
        "say base64_decode with \"UnVzayE=\"\n",
        "say base64_is_valid with \"UnVzayE=\"\n",
        "say base64_is_valid with \"bad!\"\n",
        "say base64_encode_url with \"?\"\n",
        "say base64_decode_url with \"Pw==\"\n",
        "\n",
        "say url_encode with \"a b/c?d=e&f\"\n",
        "say url_encode_path with \"a b/c?d=e&f\"\n",
        "say url_decode with \"a%20b%2Fc\"\n",
        "say url_decode_query with \"Rusk+Lang%21\"\n",
        "say url_parse_query with \"?name=Rusk+Lang&empty=&flag\"\n",
        "say url_query_get with \"?name=Rusk+Lang&empty=&flag\" and \"name\"\n",
        "say url_query_has with \"?name=Rusk+Lang\" and \"name\"\n",
        "say url_build_query with [[\"name\", \"Rusk Lang\"], [\"sym\", \"a&b\"]]\n",
        "say url_join with \"https://example.com/api/\" and \"/v1\"\n",
        "say url_is_absolute with \"https://example.com\"\n",
        "say url_fragment with \"https://example.com/#top\"\n",
        "say url_without_fragment with \"https://example.com/#top\"\n",
        "say url_query with \"https://example.com/?a=1#top\"\n",
        "\n",
        "let values be [[\"name\", \"Rusk\"]]\n",
        "say template_render with \"Hello {name}!\" and values\n",
        "say template_render with \"Hello {name}, {missing}!\" and values\n",
        "say template_render with \"{{{name}}}\" and values\n",
        "say template_placeholders with \"Hi {name} {x} {name}\"\n",
        "say template_has with \"Hi {name}\" and \"name\"\n",
        "say template_render_one with \"Hello, {name}!\" and \"name\" and \"Rusk\"\n",
        "\n",
        "let before be \"a\\nb\\nc\"\n",
        "let after be \"a\\nx\\nc\\n\"\n",
        "say diff_render with before and after\n",
        "say diff_added with before and after\n",
        "say diff_removed with before and after\n",
        "say diff_same with before and before\n",
        "say diff_same with before and after\n",
    );
    let (stdout, stderr, code) = run_full("encoding_and_diff_modules", src);
    assert_eq!(
        stdout,
        concat!(
            "UnVzaw==\n",
            "UnVzayE=\n",
            "Rusk!\n",
            "true\n",
            "false\n",
            "Pw==\n",
            "?\n",
            "a%20b%2Fc%3Fd%3De%26f\n",
            "a%20b/c%3Fd%3De%26f\n",
            "a b/c\n",
            "Rusk Lang!\n",
            "[[name, Rusk Lang], [empty, ], [flag, ]]\n",
            "Rusk Lang\n",
            "true\n",
            "name=Rusk%20Lang&sym=a%26b\n",
            "https://example.com/api/v1\n",
            "true\n",
            "top\n",
            "https://example.com/\n",
            "a=1\n",
            "Hello Rusk!\n",
            "Hello Rusk, {missing}!\n",
            "{Rusk}\n",
            "[name, x]\n",
            "true\n",
            "Hello, Rusk!\n",
            " a\n",
            "-b\n",
            "+x\n",
            " c\n",
            "1\n",
            "1\n",
            "true\n",
            "false\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn native_calls_run_written_code() {
    if cfg!(windows) {
        // Reserving executable memory is Linux-only for now.
        return;
    }
    // The bytes must match the backend the Rusk program is baked for, which
    // may differ from the architecture running this test binary under qemu.
    let (stub0, stub1, first_byte) = match e2e_target() {
        rusk::Target::AArch64 => (
            "[64, 5, 128, 82, 192, 3, 95, 214]",
            "[0, 4, 0, 17, 192, 3, 95, 214]",
            64,
        ),
        _ => ("[184, 42, 0, 0, 0, 195]", "[141, 71, 1, 195]", 184),
    };
    let src = format!(
        "import \"rskffi\"\n\
         let code be rskffi_reserve with 16\n\
         say code is more than 0\n\
         rskffi_write with code and {stub0}\n\
         rskffi_ready with code and 16\n\
         say rskffi_byte with code\n\
         say rskffi_call with code and (an empty list of numbers)\n\
         let one be rskffi_reserve with 16\n\
         rskffi_write with one and {stub1}\n\
         rskffi_ready with one and 16\n\
         say rskffi_call with one and [41]\n"
    );
    let (stdout, stderr, code) = run_full("native_calls", &src);
    assert_eq!(stdout, format!("true\n{first_byte}\n42\n42\n"));
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

/// Build a tiny dependency-free ELF64 shared object for the host backend.
/// It exports `answer`, which returns 42, and has one RELATIVE relocation
/// writing 0x1234 into a data word at virtual address 0x1600.
fn build_test_shared_object(aarch64: bool) -> Vec<u8> {
    fn put16(buf: &mut [u8], at: usize, value: u16) {
        buf[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn put32(buf: &mut [u8], at: usize, value: u32) {
        buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn put64(buf: &mut [u8], at: usize, value: u64) {
        buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    let code: &[u8] = if aarch64 {
        // mov w0, #42; ret
        &[0x40, 0x05, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6]
    } else {
        // mov eax, 42; ret
        &[0xB8, 0x2A, 0x00, 0x00, 0x00, 0xC3]
    };
    let machine: u16 = if aarch64 { 183 } else { 62 };
    let dynamic_vaddr = 0x1200u64;

    let mut buf = vec![0u8; 0x608];
    buf[0..4].copy_from_slice(b"\x7fELF");
    buf[4] = 2; // ELF64
    buf[5] = 1; // little endian
    buf[6] = 1; // version
    put16(&mut buf, 16, 3); // ET_DYN
    put16(&mut buf, 18, machine);
    put32(&mut buf, 20, 1);
    put64(&mut buf, 24, 0x1100); // entry
    put64(&mut buf, 32, 64); // program headers
    put16(&mut buf, 52, 64); // header size
    put16(&mut buf, 54, 56); // program header size
    put16(&mut buf, 56, 2); // program header count

    // PT_LOAD covering the whole file at virtual address 0x1000.
    put32(&mut buf, 64, 1);
    put32(&mut buf, 68, 7);
    put64(&mut buf, 72, 0);
    put64(&mut buf, 80, 0x1000);
    put64(&mut buf, 88, 0x1000);
    let file_len = buf.len() as u64;
    put64(&mut buf, 96, file_len);
    put64(&mut buf, 104, file_len);
    put64(&mut buf, 112, 0x1000);

    // PT_DYNAMIC at file offset 0x200.
    put32(&mut buf, 120, 2);
    put32(&mut buf, 124, 6);
    put64(&mut buf, 128, 0x200);
    put64(&mut buf, 136, dynamic_vaddr);
    put64(&mut buf, 144, dynamic_vaddr);
    put64(&mut buf, 152, 0xB0);
    put64(&mut buf, 160, 0xB0);
    put64(&mut buf, 168, 8);

    buf[0x100..0x100 + code.len()].copy_from_slice(code);

    let entries: [(u64, u64); 9] = [
        (4, 0x1300), // DT_HASH
        (5, 0x1400), // DT_STRTAB
        (6, 0x1380), // DT_SYMTAB
        (10, 8),     // DT_STRSZ
        (11, 24),    // DT_SYMENT
        (7, 0x1500), // DT_RELA
        (8, 24),     // DT_RELASZ
        (9, 24),     // DT_RELAENT
        (0, 0),      // DT_NULL
    ];
    for (i, (tag, value)) in entries.iter().enumerate() {
        put64(&mut buf, 0x200 + i * 16, *tag);
        put64(&mut buf, 0x200 + i * 16 + 8, *value);
    }

    // DT_HASH: one bucket, two symbols.
    put32(&mut buf, 0x300, 1);
    put32(&mut buf, 0x304, 2);
    put32(&mut buf, 0x308, 1);

    // Symbol table: a null entry, then `answer` at the code address.
    let symbol = 0x380 + 24;
    put32(&mut buf, symbol, 1);
    buf[symbol + 4] = 0x12; // global function
    put16(&mut buf, symbol + 6, 1);
    put64(&mut buf, symbol + 8, 0x1100);
    put64(&mut buf, symbol + 16, code.len() as u64);

    buf[0x400..0x408].copy_from_slice(b"\x00answer\x00");

    // One RELATIVE relocation for the data word at virtual address 0x1600.
    put64(&mut buf, 0x500, 0x1600);
    put64(&mut buf, 0x508, if aarch64 { 1027 } else { 8 });
    put64(&mut buf, 0x510, 0x1234);
    buf
}

#[test]
fn the_rkcurses_demo_frame_renders() {
    let src = concat!(
        "import \"rkcurses/demo\"\n",
        "say rkcurses_text with (rkcurses_demo_frame)\n",
    );
    let (stdout, stderr, code) = run_full("rkcurses", src);
    assert!(stdout.contains("rkcurses demo"), "{stdout}");
    assert!(stdout.contains("> two"), "{stdout}");
    assert!(stdout.contains("╭"), "{stdout}");
    assert!(stdout.contains(" q quits "), "{stdout}");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn kinds_take_type_parameters() {
    let src = concat!(
        "kind Pair of A and B:\n",
        "    first as A\n",
        "    second as B\n",
        "\n",
        "let p be Pair with 3 and \"x\"\n",
        "say field first of p\n",
        "say field second of p\n",
        "say p\n",
        "set field first of p to 9\n",
        "say p\n",
        "say copy of p\n",
        "\n",
        "to swap with p as a record Pair of text, number:\n",
        "    give back Pair with (field second of p) and (field first of p)\n",
        "say swap with (Pair with \"y\" and 7)\n",
        "\n",
        "kind Box of T:\n",
        "    value as T\n",
        "say field value of (Box with 42)\n",
        "say field value of (Box with \"hi\")\n",
        "say Box with true\n",
    );
    let (stdout, stderr, code) = run_full("generic_kinds", src);
    assert_eq!(
        stdout,
        concat!(
            "3\n",
            "x\n",
            "Pair(first: 3, second: x)\n",
            "Pair(first: 9, second: x)\n",
            "Pair(first: 9, second: x)\n",
            "Pair(first: 7, second: y)\n",
            "42\n",
            "hi\n",
            "Box(value: true)\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn rpms_builds_installs_indexes_and_removes_a_package() {
    let root = std::env::temp_dir().join(format!("rusk-rpms-{}", std::process::id()));
    let project = root.join("project");
    let cache = root.join("cache");
    let prefix = root.join("prefix");
    let index = root.join("index");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::create_dir_all(index.join("packages").join("hello")).unwrap();
    std::fs::write(
        project.join("Ruskfile"),
        "let package_name be \"hello\"\nlet package_version be \"1.0.0\"\nlet package_entry be \"hello.rk\"\n",
    )
    .unwrap();
    std::fs::write(project.join("hello.rk"), "say \"hello from the package\"\n").unwrap();
    std::fs::write(index.join("packages").join("hello").join("1.2.0.tea"), "").unwrap();

    let src = format!(
        concat!(
            "import \"rpms\"\n",
            "let tool be \"{}\"\n",
            "let project be \"{}\"\n",
            "let cache be \"{}\"\n",
            "let prefix be \"{}\"\n",
            "let index be \"{}\"\n",
            "let built be rpms_build with project and (cache + \"/hello-1.0.0.tea\") and tool\n",
            "say built is not \"\"\n",
            "say rpms_install with built and prefix and tool\n",
            "say rpms_list with prefix\n",
            "say rpi_status_in with index and prefix and \"hello\"\n",
            "say rpi_outdated_in with index and prefix\n",
            "say rpms_verify_installed with \"hello\" and prefix\n",
            "say rpms_uninstall with \"hello\" and prefix\n",
            "say rpms_list with prefix\n",
        ),
        env!("CARGO_BIN_EXE_rusk"),
        project.display(),
        cache.display(),
        prefix.display(),
        index.display(),
    );
    let (stdout, stderr, code) = run_full("rpms", &src);
    let _ = std::fs::remove_dir_all(&root);

    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("true\n"), "{stdout}");
    assert!(stdout.contains("[hello 1.0.0]\n"), "{stdout}");
    assert!(stdout.contains("update available 1.2.0\n"), "{stdout}");
    assert!(stdout.contains("[hello 1.0.0 -> 1.2.0]\n"), "{stdout}");
    assert!(stdout.ends_with("true\n[]\n"), "{stdout}");
}

#[test]
fn waiting_on_several_descriptors_and_the_event_loop() {
    let src = concat!(
        "import \"event\"\n",
        "\n",
        "say wait for one of (an empty list of numbers) for 1 milliseconds\n",
        "let server be listen at 45917\n",
        "let client be connect to \"127.0.0.1\" at 45917\n",
        "let conn be accept from server\n",
        "send \"ok\" to client\n",
        "say wait for one of [conn] for 100 milliseconds\n",
        "say read up to 2 bytes from conn\n",
        "say wait for one of [conn] for 10 milliseconds\n",
        "close conn\n",
        "close client\n",
        "close server\n",
        "\n",
        "let yes be a function:\n",
        "    give back true\n",
        "say event_run_once with (event_watch with event_new and yes) and 0\n",
    );
    let (stdout, stderr, code) = run_full("select_and_event", src);
    assert_eq!(stdout, "0\n1\nok\n0\n1\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn decimal_numbers_compute_and_print() {
    let src = concat!(
        "say 1.5\n",
        "say 1.5 + 2.25\n",
        "say 10.0 / 4.0\n",
        "say 1.5 is less than 2.0\n",
        "say 1.5 is 1.5\n",
        "say decimal of 3\n",
        "say whole of 3.9\n",
        "say rounded of 3.5\n",
        "say -2.5\n",
        "\n",
        "to average with a as a decimal number and b as a decimal number:\n",
        "    give back (a + b) / 2.0\n",
        "say average with 1.5 and 2.5\n",
        "say 0.1 + 0.2\n",
        "say 1.0 / 3.0\n",
    );
    let (stdout, stderr, code) = run_full("decimals", src);
    assert_eq!(
        stdout,
        concat!(
            "1.5\n",
            "3.75\n",
            "2.5\n",
            "true\n",
            "true\n",
            "3.0\n",
            "3\n",
            "4\n",
            "-2.5\n",
            "2.0\n",
            "0.3\n",
            "0.333333\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_ffi_loader_maps_and_calls_a_shared_object() {
    if cfg!(windows) {
        // Reserving executable memory is Linux-only for now.
        return;
    }
    let aarch64 = matches!(e2e_target(), rusk::Target::AArch64);
    let path = std::env::temp_dir().join(format!("rusk-cffi-{}.so", std::process::id()));
    std::fs::write(&path, build_test_shared_object(aarch64)).unwrap();
    let src = format!(
        concat!(
            "import \"cffi\"\n",
            "let lib be cffi_load with \"{}\"\n",
            "if (field base of lib) is 0:\n",
            "    say field error of lib\n",
            "say field base of lib is more than 0\n",
            "say (cffi_find with lib and \"answer\") is more than 0\n",
            "say cffi_call0 with (cffi_find with lib and \"answer\")\n",
            "say (number at ((field base of lib) + 5632)) - (field base of lib)\n",
            "say cffi_find with lib and \"missing\"\n",
            "say cffi_needed with lib\n",
        ),
        path.display()
    );
    let (stdout, stderr, code) = run_full("ffi_loader", &src);
    let _ = std::fs::remove_file(&path);
    assert_eq!(stdout, "true\ntrue\n42\n4660\n0\n[]\n");
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn records_hold_and_change_named_fields() {
    let src = concat!(
        "kind Point:\n",
        "    x as a number\n",
        "    y as a number\n",
        "\n",
        "kind Person:\n",
        "    name as text\n",
        "    admin as a truth value\n",
        "\n",
        "let p be Point with 3 and 4\n",
        "say p\n",
        "say field x of p\n",
        "set field x of p to 7\n",
        "say p\n",
        "let q be copy of p\n",
        "say q\n",
        "let person be Person with \"Ada\" and true\n",
        "say person\n",
        "set field name of person to \"Grace\"\n",
        "say field name of person\n",
        "\n",
        "to add with a as a record Point and b as a record Point:\n",
        "    give back Point with ((field x of a) + (field x of b)) and ((field y of a) + (field y of b))\n",
        "say add with p and q\n",
    );
    let (stdout, stderr, code) = run_full("records", src);
    assert_eq!(
        stdout,
        concat!(
            "Point(x: 3, y: 4)\n",
            "3\n",
            "Point(x: 7, y: 4)\n",
            "Point(x: 7, y: 4)\n",
            "Person(name: Ada, admin: true)\n",
            "Grace\n",
            "Point(x: 14, y: 8)\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_wheat_layout_widgets_run_together() {
    let src = concat!(
        "import \"wheat/list\"\n",
        "import \"wheat/tabs\"\n",
        "import \"wheat/scrollbar\"\n",
        "import \"wheat/chart\"\n",
        "import \"wheat/screen\"\n",
        "import \"wheat/layout\"\n",
        "\n",
        "say wheat_layout_resolve with 80 and [[\"length\", \"20\"], [\"fill\", \"1\"]]\n",
        "say wheat_layout_resolve with 10 and [[\"length\", \"5\"], [\"length\", \"7\"]]\n",
        "say wheat_list with [\"alpha\", \"beta\", \"gamma\", \"delta\"] and 3 and 2\n",
        "say wheat_tabs with [\"one\", \"two\", \"three\"] and 2\n",
        "say wheat_tabs_bar with [\"one\", \"two\", \"three\"] and 2\n",
        "say wheat_scrollbar with 3 and 100 and 51\n",
        "say wheat_chart_horizontal with [\"a\", \"b\"] and [3, 7] and 10\n",
        "let old be wheat_screen_new with 6 and 2\n",
        "let fresh be wheat_screen_put with (copy of old) and 1 and 1 and \"hi\"\n",
        "say wheat_screen_text with fresh\n",
        "say wheat_screen_width with fresh\n",
        "say wheat_screen_height with fresh\n",
    );
    let (stdout, stderr, code) = run_full("wheat_widgets", src);
    assert_eq!(
        stdout,
        concat!(
            "[20, 60]\n",
            "[4, 6]\n",
            "  beta\n",
            "> gamma\n",
            "one [two] three\n",
            "one │ [two] │ three\n",
            "│\n",
            "█\n",
            "│\n",
            "a ████ 3\n",
            "b ██████████ 7\n",
            "hi    \n",
            "      \n",
            "6\n",
            "2\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_buffer_and_trace_modules_run_together() {
    let src = concat!(
        "import \"buffer\"\n",
        "import \"rsktrace\"\n",
        "\n",
        "let b be buffer_new\n",
        "set b to buffer_add with b and \"hello \"\n",
        "set b to buffer_add with b and \"world\"\n",
        "say buffer_length with b\n",
        "say buffer_peek with b and 5\n",
        "let r be buffer_take with b and 6\n",
        "say item 1 of r\n",
        "set b to buffer_from with (item 2 of r)\n",
        "say buffer_text with b\n",
        "\n",
        "let t be an empty list of text\n",
        "add \"alpha\" to t\n",
        "add \"beta\" to t\n",
        "say rsktrace_count with t\n",
        "say rsktrace_contains with t and \"beta\"\n",
        "say rsktrace_contains with t and \"gamma\"\n",
        "say rsktrace_render with t\n",
    );
    let (stdout, stderr, code) = run_full("buffer_and_trace_modules", src);
    assert_eq!(
        stdout,
        concat!(
            "11\n", "hello\n", "hello \n", "world\n", "2\n", "true\n", "false\n", "alpha\n",
            "beta\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}

#[test]
fn the_convenience_modules_run_together() {
    let src = concat!(
        "import \"args\"\n",
        "import \"fmt\"\n",
        "import \"csv\"\n",
        "import \"rusklib/env\"\n",
        "\n",
        "say args_count\n",
        "say args_at with 1\n",
        "say args_first\n",
        "say args_last\n",
        "say args_is_flag with \"--verbose\"\n",
        "say args_has_flag with \"--verbose\"\n",
        "say args_value_after with \"--name\"\n",
        "say args_number_at with 2\n",
        "say args_flag_count\n",
        "\n",
        "say fmt_left with \"hi\" and 4\n",
        "say fmt_right with \"hi\" and 4\n",
        "say fmt_center with \"hi\" and 6\n",
        "say fmt_number with 7 and 3\n",
        "say fmt_zeroes with 7 and 3\n",
        "say fmt_pair with \"Name\" and \"Rusk\"\n",
        "say fmt_words with [\"one\", \"two\", \"three\"]\n",
        "say fmt_rule with 5\n",
        "say fmt_banner with \"Rusk\" and 10\n",
        "\n",
        "let fields be [\"a\", \"b,c\", \"say \\\"hi\\\"\"]\n",
        "let line be csv_encode_row with fields\n",
        "say line\n",
        "for each field in (csv_decode_row with line):\n",
        "    say field\n",
        "let table be [[\"name\", \"age\"], [\"Ada\", \"36\"]]\n",
        "say csv_encode with table\n",
        "\n",
        "say env_get with \"RUSK_TEST_NAME\"\n",
        "say env_or with \"RUSK_SURELY_MISSING\" and \"fallback\"\n",
        "say env_number_or with \"RUSK_TEST_NUMBER\" and 9\n",
        "say env_is_true with \"RUSK_TEST_FLAG\"\n",
        "say env_home\n",
    );
    let (stdout, stderr, code) = run_with(
        "convenience_modules",
        src,
        &["alpha", "beta", "--verbose", "--name", "Rusk"],
        None,
        &[
            ("RUSK_TEST_NAME", "demo"),
            ("RUSK_TEST_NUMBER", "42"),
            ("RUSK_TEST_FLAG", "yes"),
            ("HOME", "/home/tester"),
        ],
    );
    assert_eq!(
        stdout,
        concat!(
            "5\n",
            "alpha\n",
            "alpha\n",
            "Rusk\n",
            "true\n",
            "true\n",
            "Rusk\n",
            "-1\n",
            "2\n",
            "hi  \n",
            "  hi\n",
            "  hi  \n",
            "  7\n",
            "007\n",
            "Name: Rusk\n",
            "one two three\n",
            "=====\n",
            "== Rusk ==\n",
            "a,\"b,c\",\"say \"\"hi\"\"\"\n",
            "a\n",
            "b,c\n",
            "say \"hi\"\n",
            "name,age\nAda,36\n",
            "demo\n",
            "fallback\n",
            "42\n",
            "true\n",
            "/home/tester\n",
        )
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
}
