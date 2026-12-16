# The Rusk Guide

A hands-on guide to **Rusk**, an English-like language that bakes ahead of
time. It assumes no programming experience: if this is your first language,
start with [section 0](#0-start-here-if-this-is-your-first-language). You write `.rk` files, the compiler emits AArch64 or x86-64 machine code
directly, and the result is a standalone static ELF64 Linux executable with no
runtime, no libc, and no dependencies. v1.1.6 added portable `.tst` toast files
and an experimental Windows x86-64 `.exe` target; v1.1.7 extended that target
with arguments, the environment, regular files, and raw terminal mode. v1.2.0
adds the `rdb` debugger, live coloured editing, and numbered diagnostics. v1.2.1
adds the `simple` native GUI library under `fastlib/`. v1.2.2 fixes category
error codes, full-code REPL editing, and native Windows installation, and adds
compiler optimizations. v1.2.3 completes the bundled module layout, adds the
`npmwork` framework, and makes bundled imports work from outside the checkout.
v1.2.4 adds the shell-backed `rusklib/database` library and fixes library lookup
for installed compilers. v1.2.5 fixes the Windows installer script and the
`simple` GUI event loop. v1.2.6 makes toasts portable across operating systems,
adds the `rt` runtime and cross-target `rt build`, and ships the `args`, `fmt`,
`csv`, `ini`, `glob`, `html`, `clock`, and `env` modules. It also accepts
English aliases such as `fn`, `return`, `else`, `unless`, `until`, `var`, and
`const`, plus an optional trailing `!`. v1.2.7 makes `rusk` the default
`cargo run` binary again, so the quick-start commands work from a checkout.
v1.2.8 adds the `base64`, `url`, `template`, and `diff` modules for encoding,
query handling, placeholder rendering, and line comparisons. v1.2.9 adds
`wait for` and `read up to` for non-blocking I/O, plus the `buffer`, `io`,
and `rsktrace` modules. v1.3.0 adds native calls with `reserve`, `set
byte`, `byte at`, `make code ready`, and `call foreign`, plus the `cffi`
and `rskffi` libraries. v1.3.1 expands the `wheat` terminal library with a
buffered screen grid, list, tabs, scrollbar, and chart widgets, and a
layout constraint resolver. v1.4.1 adds `write ... to screen`, `RUSK_PATH`, and
the rpms `lib` layout. v1.4.0 adds type parameters to kinds and ships
the `rpms` command in Linux release archives. v1.3.3 adds `rpms`, the Rusk package manager,
with `.tea` packages, install and update commands, and the Rusk Package
Index. v1.3.2 adds kinds and records, an ELF loader
for FFI, and decimal numbers.

This guide is for v1.4.1. For the exact language rules, see
[`docs/SPEC.md`](../docs/SPEC.md). For a quick overview, see the
[`README`](../README.md).

## Contents

0. [Start here if this is your first language](#0-start-here-if-this-is-your-first-language)
1. [What makes Rusk different](#1-what-makes-rusk-different)
2. [Install and build](#2-install-and-build)
3. [Your first program](#3-your-first-program)
4. [The command-line tools](#4-the-command-line-tools)
5. [Language tour](#5-language-tour)
6. [Lists, growth, and removal](#6-lists-growth-and-removal)
7. [Ownership](#7-ownership)
8. [Talking to the system](#8-talking-to-the-system)
9. [Imports](#9-imports)
10. [The interactive session](#10-the-interactive-session)
11. [The full-screen session](#11-the-full-screen-session)
12. [Errors and troubleshooting](#12-errors-and-troubleshooting)
13. [Projects and Ruskfiles](#13-projects-and-ruskfiles)
14. [What ships with Rusk](#14-what-ships-with-rusk)
15. [Project layout and testing](#15-project-layout-and-testing)
16. [Limits and roadmap](#16-limits-and-roadmap)

---

## 0. Start here if this is your first language

You do not need to know anything about programming to read this guide. Every
big word is explained the first time it appears, and every example is short
enough to try by hand.

### A program is a recipe

A computer does exactly what it is told, one small step at a time. A
**program** is the list of steps. A **programming language** is how we write
that list so both people and computers can read it. Rusk is unusual because
the words are English and the steps look like sentences:

```rusk
say "Hello!"
```

That is a whole program. `say` means "print this on the screen". The quotes
tell Rusk that `Hello!` is **text** (also called a *string*) - a piece of
writing to keep exactly as written, spaces and punctuation included.

### Three ideas are enough to begin

| Idea | What it means | Example |
|---|---|---|
| A value | A single thing, like a number or some text | `7`, `"cat"`, `true` |
| A name | A label you stick on a value so you can use it later | `let age be 7` |
| An action | Something that happens, like adding or printing | `say age + 1` |

```rusk
let age be 7
say age
say age + 1
say "Happy birthday!"
```

Read it line by line:

1. `let age be 7` makes a name, `age`, and points it at the number 7.
2. `say age` prints what the name points at: `7`.
3. `say age + 1` prints `8`. `+` is an action, and it happens before `say`.
4. `say "Happy birthday!"` prints the text inside the quotes.

### Computers are not clever

A computer will not guess what you meant. If you write `say "Hello` and forget
the closing quote, Rusk cannot know where the text ends, so it stops and
explains the problem. That is normal! People who have programmed for years see
error messages every day. Section [12](#12-errors-and-troubleshooting) is a
field guide to them.

### Try things without breaking anything

You cannot hurt your computer by writing a wrong Rusk program. The worst that
happens is a message on the screen. Make a small change, run it again, and see
what happens. That loop - change, run, look - is the whole game.

### Words you will meet

| Word | Plain meaning |
|---|---|
| value | one thing a program can hold: a number, text, a truth value, or a list |
| variable | a name for a value that can change |
| constant | a name for a value that cannot change |
| text / string | letters, numbers, and symbols inside quotes |
| list | many values in a row, counted from 1 |
| function | a named set of steps you can use again and again |
| loop | steps that repeat |
| condition | a question with a yes (`true`) or no (`false`) answer |
| compiler | the program that turns your `.rk` file into something the machine can run |
| error | a message saying Rusk could not understand or could not finish |
| bug | a mistake in a program, even when Rusk understood it |

Now go to [section 2](#2-install-and-build) to get Rusk running, or jump to
[section 3](#3-your-first-program) if someone already installed it for you.

## 1. What makes Rusk different

Rusk is deliberately small. Its whole compiler is a lexer, a recursive-descent
parser, an import expander, a type checker, an ownership checker, two
machine-code backends (AArch64 and x86-64), and an ELF writer. It does not call
an assembler or a linker, and baked programs do not link against libc.

The vocabulary is English-shaped:

```rusk
let temperature be 180
if temperature is more than 150:
    say "Too hot."
otherwise:
    say "Just right."
```

The constraints are part of the design:

- **Ahead of time** — no interpreter ships with your program.
- **Linux on AArch64 or x86-64** — both backends encode machine instructions
  by hand; the target defaults to the compiler host.
- **Static ELF64** — one load segment, no dynamic section, no relocations.
- **No libc** — output and file I/O are raw Linux syscalls.
- **`.rk` files** — source is UTF-8 and line-based.
- **One owner** — text and lists are moved, not aliased; `copy of` duplicates.
- **No external TUI crate** — the full-screen session uses `termios` and ANSI.

A baked hello world is a little over 3 KB on AArch64 and about 12 KB on
x86-64.

## 2. Install and build

You need Rust and Cargo. The compiler itself runs on the host; the programs it
produces run on **Linux**, on either **AArch64** or **x86-64**. Bakes default to
the host architecture.

The compiler host can be Linux on AArch64 or x86-64, or Windows on x86-64.
Builds and checks are identical on Windows, but `rusk run` cannot execute the
Linux ELF it produces; build it and run it under WSL or on a Linux machine.

```console
git clone https://github.com/Rusk-programing-language/Rusk.git
cd Rusk
cargo build --release
```

The binary lands in `target/release/rusk`. Put it somewhere on your `PATH`, or
call it directly. During development you can also use `cargo run --`:

```console
cargo run -- --help
cargo run -- run examples/hello.rk
cargo run -- build examples/hello.rk --target x86_64
```

To skip the build, install a prebuilt release with `toastset`:

```console
curl --proto '=https' --tlsv1.2 -sSf \
  https://raw.githubusercontent.com/Rusk-programing-language/Rusk/main/toastset | sh
```

It picks a static musl build on Termux, Alpine, and other musl systems, and a
glibc build on ordinary Linux. Running it again upgrades in place. A progress
bar appears while the archive downloads.

On Windows, `toastset` delegates to the native [`toastset.ps1`](../toastset.ps1).
It works from Git Bash, MSYS2, Cygwin, or a plain PowerShell window:

```powershell
# From the folder that contains toastset.ps1:
powershell -ExecutionPolicy Bypass -File .\toastset.ps1
# Or, without a checkout:
irm https://raw.githubusercontent.com/Rusk-programing-language/Rusk/main/toastset.ps1 -UseBasicParsing | iex
```

It downloads the release with `curl.exe`, unpacks it with `tar.exe` into
`%LOCALAPPDATA%\Rusk`, and updates the Windows user `PATH`. It then asks:

```text
Add Rusk to the Windows Startup folder so the prompt opens at login? [y/N]
```

Answering `y` creates `Rusk.lnk` in your personal Startup folder, pointing at
the installed `rusk.exe` so future upgrades still use the new binary. `n`
skips it; `--no-startup` or `TOASTSET_NO_STARTUP=1` skips the question.
`toastset --uninstall` removes the shortcut. Use `--no-modify-path` to skip the
`PATH` edit, `--version` to pin a release, or `--bin-dir` to choose the
installation directory.

Release archives include both installer scripts and the whole `rusklib/`,
`ruskmods/`, and `fastlib/` source trees. The terminal UI library is always at
`rusklib/wheat/` in the archive and on GitHub `main`; start with
[`rusklib/wheat/README.md`](../rusklib/wheat/README.md).

Check the version:

```console
$ rusk version
rusk 1.4.1 — code, baked ahead of time
```

## 3. Your first program

Create `hello.rk`:

```rusk
# hello.rk
say "Hello, world."
```

Bake it:

```console
$ rusk build hello.rk
baked hello.rk -> hello (3.1 KB, native aarch64, 0 dependencies)
```

Run it:

```console
$ ./hello
Hello, world.
```

You can also bake and run in one step:

```console
$ rusk run hello.rk
Hello, world.
```

The executable is a real Linux program. `file` reports an ELF64 binary for the
chosen target (AArch64 here, or x86-64), and it keeps working after you delete
the `.rk` file.

### Practice

Change one thing at a time and run it again:

1. Change the greeting to your own name.
2. Add a second `say` line with a number, like `say 2 + 3`.
3. Delete a quote mark on purpose. Read the error, then put it back.

There are no wrong answers here. The program is yours to break and fix.

## 4. The command-line tools

```text
rusk                              run the nearby Ruskfile, or start the session
rusk repl                         start the interactive session
rusk tui                          start the full-screen session
rusk tui demo                     open the terminal module demo
rusk rdb [file.rk]                debug a file one statement at a time
rusk build <file.rk|file.tst> [-o <out>] [--target <arch>]
                                  bake a native executable, or wrap a toast image
rusk toast <file.rk> [-o <out.tst>] [--target <arch>]...
                                  bake a portable precompiled toast file
rusk run   [--target <arch>] <file.rk|file.tst> [args...]
                                  bake (or open a toast) and run it, passing arguments on
rusk check <file.rk|file.tst> [--target <arch>]
                                  bake without writing an executable, or verify a toast
rt <file.tst|file.rk> [args...]    run a toast on this host (also `rusktime`)
rt build <file.tst|file.rk> [-o <out>] [--target <arch>]
                                  write a native executable, optionally cross-targeted
rt check <file.tst>               verify a toast and describe its images
rusk version
rusk logo                         print the platform logo (SVG on Windows)
rusk help
```

Notes:

- `build` writes next to the source and strips the `.rk` extension unless
  `-o` names a destination. Windows output defaults to `.exe`.
- `run` passes later words through to `argument 1`, `argument 2`, and so on.
- `check` runs the lexer, parser, imports, type checker, ownership checker, and
  code generator, but writes nothing. Use it in scripts and editors. On a
  `.tst` it checks the container instead.
- `--target aarch64`, `--target x86_64`, or `--target windows` picks the
  output. Without it, the compiler chooses its own architecture; Windows is
  never automatic. `arm64`, `x86-64`, `amd64`, `win64`, and `pe` are accepted
  aliases.
- For `rusk toast`, no `--target` means all supported images. `--target all`
  also means all supported images, and `--no-source` writes an images-only
  toast.
- `rt` is the toast runtime. It runs a matching image when one exists and
  rebuilds from the embedded source on a host with no matching image.
- A failed bake writes no output file.

Example with arguments:

```rusk
# args.rk
say number of arguments
say argument 1
say argument 2
```

```console
$ rusk run args.rk rye wheat
2
rye
wheat
```

### Choosing a target

Normally you do not need to think about this: `rusk build` and `rusk run`
target the machine the compiler is running on, so the result executes directly.

To produce a binary for the other architecture, pass `--target`:

```console
$ rusk build hello.rk --target x86_64
baked hello.rk -> hello (3.1 KB, native x86_64, 0 dependencies)
$ rusk check hello.rk --target aarch64
hello.rk looks good — would bake to 3.1 KB (native aarch64, 0 dependencies)
```

Both outputs are static ELF64 files. The x86-64 file has `e_machine = 62`; the
AArch64 file has `e_machine = 183`. `rusk run --target ...` works only when the
host can execute that architecture, for example through `binfmt_misc` or a
user-mode emulator such as `qemu-x86_64`.

### Toast files

`rusk toast` bakes a program once and writes a `.tst` **toast file** instead of
an executable. A toast is a whole-program container: it holds the finished
machine code, read-only data, the size of the zeroed data area, and any Windows
import names for each target image. It can also hold every `.rk` source file
that produced those images, so another machine can rebuild it.

```console
$ rusk toast hello.rk
toasted hello.rk -> hello.tst (80.9 KB, aarch64, x86_64, windows-x86_64, 0 dependencies)
$ rusk check hello.tst
hello.tst is an intact toast (aarch64, x86_64, windows-x86_64, source hello.rk, built with rusk 1.4.1)
  aarch64: 6.7 KB code, 357 B data, 1088.2 KB zeroed
  x86_64: 33.5 KB code, 357 B data, 1088.2 KB zeroed
  windows-x86_64: 39.2 KB code, 425 B data, 1088.2 KB zeroed
  source: 1 file(s) embedded, root hello.rk
$ rt hello.tst                    # runs the host image
$ rusk run hello.tst              # the compiler can run the host image too
$ rusk build hello.tst -o hello   # wraps the host image into a native executable
```

A toast defaults to every image Rusk can bake. Choose images with repeated or
comma-separated `--target` flags (`--target aarch64,x86_64`); `--target all` has
the same meaning as the default. Add `--no-source` to write the older
images-only file. A toast holds at most one image per target and at most eight
images total.

`rt` (or its long name `rusktime`) is the toast runtime. It prefers a
precompiled image for the current OS. When there is no matching image but the
toast has embedded source, it writes that source to a private temporary
directory, bakes it for the host, and runs the result. In practice, make a
toast on Windows and run it on Linux, or make one on Linux and run it on
Windows; the same `rt` command works both ways. `rt build` writes a native
executable using the same choice, and `rt check` verifies a container without
running it. Pass `--target windows` to `rt build` to emit a Windows `.exe` from
a Linux host; a matching Windows image is wrapped directly, while a toast with
only Linux images is rebuilt from the embedded source for Windows. Native macOS
execution needs a Mach-O backend that is not built yet; `rt check` and source
inspection still work there.

`rusk run`, `rusk build`, and `rusk check` also accept a `.tst` anywhere they
accept a `.rk`. A single-image toast is built for its own target when the host
target is absent, so `rusk build hello-win.tst` can produce a `.exe` on Linux.
To move one image out of a multi-image toast, pass its `--target`.

The trailing FNV-1a checksum catches truncation and accidental corruption. It is
an integrity check, not a signature; it does not prove who built the file. The
format is documented in [`docs/SPEC.md`](../docs/SPEC.md).

### Experimental Windows output

`--target windows` produces a PE32+ `.exe` for Windows x86-64. It uses the same
Rusk code generator as Linux, wrapped in a PE image instead of an ELF image:

```console
$ rusk build hello.rk --target windows
baked hello.rk -> hello.exe (29.0 KB, native windows-x86_64, 0 dependencies)
```

The `.exe` imports from `kernel32.dll` and maps a useful slice of Rusk onto
Windows: console output and input through `GetStdHandle` and `WriteFile`/
`ReadFile`, process exit through `ExitProcess`, heap growth through
`VirtualAlloc`, the command line through `GetCommandLineA`, the environment
through `GetEnvironmentStringsA`, regular files through `CreateFileA`,
`ReadFile`, `WriteFile`, and `CloseHandle`, and raw terminal mode through
`GetConsoleMode` and `SetConsoleMode`.

`rusk run --target windows` is refused, because a Linux host cannot execute a
PE file. Build the `.exe` and run it on Windows.

The target is still experimental, not parity. On Windows:

- up to 1024 command-line words are visible; quotes group words with the
  everyday Windows rules (whitespace separates, quotes toggle, no backslash
  escapes), and any extra words are dropped
- `environment NAME` reads the real Windows environment block
- `read file`, `write ... to file`, and file handles work for regular files
- `turn on raw terminal` and `turn off raw terminal` change console input mode;
  a redirected pipe is left alone
- `file exists`, directory calls, process launch, and sockets print
  `burnt: this Windows build does not support that feature yet` and exit 1
- the image is fixed-base with no base relocations, so Windows must load it at
  its preferred address

Treat it as an experimental way to run small console programs, not as a second
supported platform yet.

## 5. Language tour

### Comments and layout

A `#` starts a comment that runs to the end of the line. Blank lines are
ignored. Blocks start with `:` and continue with indentation.

```rusk
# This is a comment.
say "hi"   # so is this
```

### Values

| Kind | Examples | Notes |
|---|---|---|
| Number | `42`, `-7` | Signed 64-bit integer |
| Decimal | `3.14`, `-0.5` | 64-bit floating point |
| Text | `"hello"` | Immutable, UTF-8 bytes |
| Truth | `true`, `false` | Result of comparisons and `not` |
| List | `[1, 2, 3]`, `["a", "b"]` | One item kind, positions from 1 |
| Record | `Point with 3 and 4` | Named fields grouped under a kind |

Whole numbers and decimal numbers are different kinds; you convert between
them on purpose. Integer overflow wraps like two's-complement machine
arithmetic.

Text escapes: `\n`, `\t`, `\r`, `\0`, `\\`, `\"`.

### Variables and constants

```rusk
let temperature be 180
set temperature to temperature + 5
say temperature             # 185

constant batch_size be 12
say batch_size * 2          # 24
# set batch_size to 13      # compile error: it's a constant
```

`variable` and `var` are synonyms for `let`; `const` is a synonym for
`constant`. A name cannot change its kind later.

A plain statement may end with an optional `!`:

```rusk
say "Bold."!
let answer be 42!
```

The mark is only a terminator. Logical negation is still `not`.

### Arithmetic and comparisons

```rusk
say 10 - 4 * 2              # 2
say (10 - 4) * 2            # 12
say 100 / 3                 # 33
say -15 + 3                 # -12

say 1 is less than 2
say 2 is at most 2
say 3 is not 4
say true and not false
say false or true
```

Comparison phrases:

```text
is                          equal to
is equal to                 equal to
is not                      not equal
is less than                <
is more than                >
is at least                 >=
is at most                  <=
```

Symbolic operators (`=`, `!=`, `<`, `<=`, `>`, `>=`) also work.

### Decimal numbers

A number with a point in it is a **decimal**: `1.5`, `-0.25`, `3.0`. They are
for measurements and anything that is not a whole count.

```rusk
say 1.5 + 2.25            # 3.75
say 10.0 / 4.0            # 2.5
say 1.5 is less than 2.0  # true
# say 1.5 is less than 2  # error: a decimal and a whole number
```

Whole numbers and decimals are different kinds. Rusk will not quietly mix
them, because that is where surprises hide. Convert on purpose:

```rusk
say decimal of 3       # 3.0
say whole of 3.9       # 3   (cuts toward zero)
say rounded of 3.5     # 4   (nearest whole number)
```

A function can ask for one:

```rusk
to average with a as a decimal number and b as a decimal number:
    give back (a + b) / 2.0
```

`say` shows up to six decimal places and drops trailing zeros, so `0.5` prints
as `0.5` and `2.0` prints as `2.0`. Lists of decimals are not supported yet.

### Conditions

```rusk
let temperature be 180

if temperature is more than 150:
    say "Too hot. The crust will burn."
otherwise if temperature is at least 100:
    say "Bake a little longer."
otherwise:
    say "Just right."
```

`else` is another spelling of `otherwise`, and `else if` chains the same way.
`unless` is `if not` in one word:

```rusk
unless name is "":
    say "Hello, " + name
```

### Loops

```rusk
repeat 3 times:
    say "one loaf"

let n be 0
while n is less than 3:
    say n
    set n to n + 1

until n is 6:
    say n
    set n to n + 1

for each slice from 1 to 3:
    say slice

let names be ["rye", "wheat"]
for each name in names:
    say "one " + name + " loaf"
```

`break` leaves the nearest loop. `continue` skips to the next turn.

### Text

```rusk
let name be "Rusk"
say "Hello, " + name + "!"      # Hello, Rusk!
say length of name              # 4
say letter 1 of name            # R
say part 2 to 3 of name         # us
say "abc" is less than "abd"
```

Text compares byte by byte, then by length, like a dictionary. Positions count
from 1. `part 2 to 1 of s` gives empty text. A position outside the text is a
runtime error.

### Functions

Parameters declare their kind. The return kind is inferred from `give back`.
`function`, `func`, `fun`, `fn`, and `define` can start a named function in
place of `to`, and `return` can end it in place of `give back`.

```rusk
to double with n as a number:
    give back n * 2

fn triple with n as a number:
    return n * 3

to greet with who as text:
    say "Hello,"
    say who

to roll:
    say "rolling..."

say double with 21          # 42
greet with "world"
roll                        # zero-argument call is just the name

to factorial with n as a number:
    if n is at most 1:
        give back 1
    give back n * factorial with n - 1

say factorial with 5        # 120
```

A function with no `give back` gives nothing back and cannot be used as a
value. A function may have up to 128 parameters.

Declared kinds are `a number`, `text`, `a truth value`, and list kinds such as
`a list of numbers`, `a list of text`, `a list of truth values`, or
`a list of lists of numbers`. Function kinds are written
`a function taking a number giving back a number`; a function with no
parameters is `a function giving back a number`, and a list of functions is
`a list of functions taking ... giving back ...`.

Top-level `let` names are visible inside functions. A function can read a
global and change it with `set` or `add`, but cannot move it. A parameter or
local may shadow a global:

```rusk
let total be 0

to bump with n as a number:
    set total to total + n

bump with 2
bump with 3
say total                   # 5
```

#### Function values

A named function can be kept as a value and called later:

```rusk
to double with n as a number:
    give back n * 2

let twice be the function double
say call twice with 21      # 42
say twice with 4            # the ordinary spelling works too
```

`call VALUE with ...` calls any function value. Function values are ordinary:
they can be stored, copied, printed (`<function>`), put in a list, passed as an
argument, and given back. They cannot be compared. A dynamic call checks both
the number of arguments and their kinds.

```rusk
to apply with f as a function taking a number giving back a number and n as a number:
    give back call f with n

say apply with the function double and 21    # 42

let fs be [the function double, the function double]
say call (item 2 of fs) with 3               # 6
```

Parenthesize a call on a list item: `call (item 1 of fs) with 3`.

#### Closures

A function written with `a function with ...:` is a closure. It remembers the
names that were visible where it was created:

```rusk
let base be 10
let add_base be a function with n as a number:
    give back n + base

say call add_base with 5    # 15
```

Numbers and truth values are copied into the closure. Text and lists are
captured read-only, so the closure can read them but cannot move or change them.
Closures can be nested and can capture other function values:

```rusk
to make_adder with n as a number:
    let add be a function with x as a number:
        give back x + n
    give back call add with 5

say make_adder with 100     # 105
```

A function can give back a function, and the result can be captured or called
straight away:

```rusk
to make_adder with n as a number:
    give back a function with x as a number:
        give back x + n

let add5 be make_adder with 5
say call add5 with 10       # 15
```

A dynamic call checks both how many arguments it gets and their kinds.

#### Borrowed views

A parameter written `as a view of ...` borrows its argument instead of moving
it:

```rusk
to total with xs as a view of a list of numbers:
    let sum be 0
    for each x in xs:
        set sum to sum + x
    give back sum

let loaves be [3, 6, 9]
say total with loaves       # 18
say length of loaves        # 3; the call did not move it
```

A view is read-only: it can be read, indexed, measured, iterated, and passed to
another view, but not changed or moved. `a view of VALUE` makes a shared alias
with the same rules:

```rusk
let loaves be [3, 6, 9]
let shared be a view of loaves
say item 2 of shared        # 6
say loaves                  # [3, 6, 9]; loaves is still the owner
```

### Records

A record groups named values under one kind. Declare the kind at the top
level, then make one like a call:

```rusk
kind Point:
    x as a number
    y as a number

let p be Point with 3 and 4
say field x of p        # 3
say p                   # Point(x: 3, y: 4)

set field x of p to 7
say p                   # Point(x: 7, y: 4)

let q be copy of p
say field y of q        # 4
```

Fields can be numbers, text, or truth values. A kind is a type too, so a
function can take one:

```rusk
to shift with p as a record Point and by as a number:
    give back Point with ((field x of p) + by) and (field y of p)

say shift with p and 10     # Point(x: 17, y: 4)
```

`kind` declarations live at the top level. A record is one value: it moves like
text or a list, and `copy of` makes an independent copy.

A kind can take type parameters when the same shape should hold different
things. Write them after `of`:

```rusk
kind Pair of A and B:
    first as A
    second as B

let p be Pair with 3 and "x"   # a Pair of number and text
say field first of p          # 3
say field second of p         # x
say p                         # Pair(first: 3, second: x)
```

The constructor works out `A` and `B` from the arguments. A function can ask
for one exact form: `to swap with p as a record Pair of text, number:`. Type
parameters only work in kind declarations for now, and a list cannot hold a
generic record yet.

## 6. Lists, growth, and removal

A list is homogeneous: all its items have the same kind. That kind can itself
be a list, so lists nest to any depth.

```rusk
let loaves be [3, 6, 9]
let names be ["rye", "wheat"]
let flags be [true, false, true]

let grid be [[1, 2], [3, 4], an empty list of numbers]
let cube be [[[1, 2]], [[3, 4]]]
```

Every sibling must have the same shape: `[[1], [2, 3]]` is fine, but
`[[1], "two"]` is not.

An empty list needs its kind written down:

```rusk
let empty_numbers be an empty list of numbers
let empty_names be an empty list of text
let empty_flags be an empty list of truth values
let empty_grid be an empty list of lists of numbers
```

`an` is optional: `empty list of text` also works. Each `lists of` adds one level
of nesting, and the innermost word is `numbers`, `text`, or `truth values`.

### Length, items, and replacement

```rusk
let xs be [10, 20, 30]
say length of xs            # 3
say item 2 of xs            # 20
set item 2 of xs to 99
say xs                      # [10, 99, 30]
```

Positions count from 1. `set item` requires the same item kind as the list.

### Adding

```rusk
let xs be [10, 20, 30]
add 40 to xs
say xs                      # [10, 20, 30, 40]
say length of xs            # 4

let words be ["rye"]
add "wheat" to words
say words                   # [rye, wheat]
```

A text value moved into a list cannot be used afterwards; use `copy of` if you
need to keep it.

Behind the scenes, a list stores both a length and a capacity. `add` writes
into spare capacity when it can. When the list is full, the runtime allocates
a new block with at least four slots or twice the old capacity, copies the
items over, and hands the old block back to the heap.

### Removing

v0.7 added two removal forms, unchanged in v1.1:

```rusk
let xs be [10, 20, 30]
remove last from xs
say xs                      # [10, 20]

remove item 1 from xs
say xs                      # [20]

add 40 to xs
add 50 to xs
remove item 2 from xs
say xs                      # [20, 40]
```

Removal keeps the remaining items in order and shifts later items left.
Capacity does not shrink, so adding again can reuse it.

Removing from an empty list or asking for an item outside the list stops the
program with a Rusk error:

```console
burnt: line 3: there's nothing to remove
burnt: line 3: an item outside the list
```

You cannot remove from a constant:

```rusk
constant xs be [1, 2]
remove last from xs         # compile error: constant
```

### Copying lists

```rusk
let xs be [1, 2, 3]
let ys be copy of xs
remove item 2 from ys
say xs                      # [1, 2, 3]
say ys                      # [1, 3]
```

The copy is independent. Plain `let ys be xs` moves the list instead; `xs`
cannot be used after that. For nested lists, `copy of` walks every level, so
the copy shares no inner list with the original.

```rusk
let grid be [[1, 2], [3]]
let spare be copy of grid
set item 2 of item 1 of spare to 9
say grid                    # [[1, 2], [3]]
say spare                   # [[1, 9], [3]]
```

## 7. Ownership

Every text value and every list has exactly one owner. These operations **move**
the value:

- `let` or `constant` binding a value
- `set NAME to VALUE`
- passing a value to a function
- putting a value in a list literal or `add`ing it
- `give back`

After a move, the old name is dead:

```rusk
let greeting be "hello"
let echoed be greeting      # moves greeting
say echoed                  # hello
# say greeting              # compile error: greeting was moved
```

`copy of` makes a fresh value instead:

```rusk
let words be ["rye", "wheat"]
let mine be copy of words   # independent copy
say words
say mine
```

Numbers and truth values are plain machine words. They are copied freely and
never move.

```rusk
let n be 3
let m be n                  # fine
say n + m                   # 6
```

Constants are read-only. Copying them is allowed; moving them is not.

The checker is flow-sensitive. A move in one branch of an `if` counts as a move
after the `if`, and `give back` ends the current path. The rule is checked
before code generation, so a rejected program never produces an executable.

There is one exception to one-owner-at-a-time: a **view** lends a value
read-only. A borrowed parameter (`as a view of ...`) or `a view of VALUE` may
read the value but cannot move, change, or store it. The owner keeps using its
value, and the view never becomes a second writer. Use `copy of` when you need
an independent value to change or keep.

```rusk
let words be ["rye", "wheat"]
let shared be a view of words   # shared reads the same list
say item 1 of shared            # rye
say length of words             # 2; words was not moved

# add "spelt" to shared         # compile error: a view is read-only
```

## 8. Talking to the system

Rusk programs use Linux syscalls directly. No library is required.

### Arguments and environment

```rusk
say number of arguments       # arguments after the program's own name
say argument 1                # empty text when there is no such argument
say environment "HOME"        # empty text when the variable is unset
```

```console
$ rusk run args.rk one two
2
one
two
```

`all arguments` gives the whole command line as a list of text, which is handy
for loops:

```rusk
for each arg in all arguments:
    say "[" + arg + "]"
```

### Standard input

```rusk
let name be read line         # one line, without its newline
let rest be read all input    # everything left on standard input
```

Example:

```rusk
say "What is your name?"
let name be read line
say "Hello, " + name + "!"
```

```console
$ printf 'Ada\n' | rusk run greet.rk
What is your name?
Hello, Ada!
```

### Files

```rusk
let notes be read file "notes.txt"
write "baked fresh" to file "loaf.txt"
```

Paths are used as written. A missing or unreadable file, or a path longer than
the 4 KiB scratch area, is a Rusk error.

### Directories and paths

```rusk
make directory "bakery"
say file exists "bakery"                 # true

write "rye" to file "bakery/list.txt"
say list directory "bakery"              # [list.txt]

rename "bakery/list.txt" to "bakery/old.txt"
remove file "bakery/old.txt"
remove directory "bakery"
```

- `make directory PATH` creates one directory. An existing directory is success.
- `file exists PATH` gives back a truth value and follows the usual filesystem
  rules for links and permissions.
- `list directory PATH` gives back a list of entry names as text, without `.`
  and `..`.
- `rename OLD to NEW` moves or renames a file or directory.
- `remove file PATH` deletes a file; `remove directory PATH` deletes an empty
  directory. Both ignore a path that is already gone.

### Running commands

```rusk
say run command "echo from the shell"    # prints from the shell, then 0
say run command "exit 3"                 # 3
```

`run command TEXT` hands the text to `/bin/sh -c`, lets the child share standard
input, output, and error, and gives back the exit status. A missing shell or a
failed fork also gives back `127`.

### IPv4 sockets

Sockets are ordinary numbers: a connection, a listener, or `-1` when a call
fails. A client and a server can live in one program:

```rusk
let server be listen at 8080
let client be connect to "127.0.0.1" at 8080
let peer be accept from server

send "fresh bread\n" to client
say read line from peer

close peer
close client
close server
```

- `connect to HOST at PORT` opens an IPv4 TCP stream. A dotted numeric host is
  parsed directly; any other host text, including `localhost`, means
  `127.0.0.1`. There is no DNS lookup.
- `listen at PORT` listens on `0.0.0.0` with `SO_REUSEADDR`, so a quick restart
  can reuse the port. Pick a port above 1023.
- `accept from LISTENER` blocks until a client arrives.
- `send TEXT to SOCKET` writes every byte. A failed write is ignored, so check
  the descriptor when that matters.
- `read line from SOCKET` drops the newline; `read all from SOCKET` reads until
  the peer closes. Both block until data or end of stream.
- `close SOCKET` works on a connection or a listener. Closing twice is
  harmless.
- `wait for DESCRIPTOR for MS milliseconds` waits until something can be
  read. It works on a socket, a pipe, or standard input, and gives back `1`
  when ready, `0` on timeout, and `-1` on error. A timeout of `0` only checks.
- `read up to N bytes from SOCKET` reads once and gives back at most N bytes.
  It gives back empty text when nothing is left, so pair it with `wait for`.
- `wait for one of DESCRIPTORS for MS milliseconds` watches a whole list of
  descriptors at once and gives back the 1-based position of the first ready
  one, or `0` on timeout.

```rusk
let ready be wait for connection for 100 milliseconds
if ready is 1:
    say read up to 4096 bytes from connection
```

The surface is TCP only. There is no IPv6, UDP, DNS, TLS, or a timeout on the
socket itself, but `wait for` gives you a timeout without blocking. The
`rusklib/io` module wraps these pieces (`io_ready`, `io_read_available`,
`io_accept_ready`, `io_drain`) and the `buffer` module collects the pieces
cheaply.

### Raw terminal input

```rusk
turn on raw terminal
say "press q to leave"
let key be read key
while key is not "q":
    say "you pressed " + key
    set key to read key
turn off raw terminal
```

`turn on raw terminal` saves the current settings of standard input, clears
echo and line buffering, and sets a one-byte read. `read key` gives back one
byte as text, or empty text at end of input. It does not decode arrow keys or
other escape sequences; those arrive as several separate bytes. To keep a
program responsive, check `wait for 0 for 50 milliseconds` before `read key`
instead of blocking on a key that may never come.

The runtime restores the saved settings on normal exit, on `stop with`, and on
a runtime error, so an explicit `turn off raw terminal` is convenient but not
required. When standard input is a pipe or a file, raw mode is skipped and
`read key` simply reads a byte, which keeps the same program usable in scripts.

### Native calls

Rusk can write machine instructions into executable memory and call them.
This is the lowest level of the language, useful for experiments and for
bridging to native code:

```rusk
import "rskffi"

let code be rskffi_reserve with 16
rskffi_write with code and [192, 3, 95, 214]   # aarch64: ret
rskffi_ready with code and 16
say rskffi_call with code and (an empty list of numbers)
```

The raw primaries are `reserve N bytes of code`, `set byte at ADDRESS to
VALUE`, `byte at ADDRESS`, `number at ADDRESS`, `set number at ADDRESS to
VALUE`, `byte value of TEXT`, `make code ready at ADDRESS for N bytes`, and
`call foreign ADDRESS with ...`. The `cffi` module wraps them directly and
`rskffi` adds list-based calls. The bytes are real machine instructions, so
they differ between AArch64 and x86-64. Calls use the C ABI and are unchecked:
a wrong address or signature crashes the program.

`cffi` also includes a small ELF loader for self-contained shared objects:
`cffi_load with PATH` maps the file and applies relative relocations,
`cffi_find with LIBRARY and NAME` finds an exported symbol, and
`cffi_needed` lists the libraries it asks for. It is not a dynamic linker, so
an object that needs libc or another library will map but its external symbols
are not resolved.

### Standard error and exit status

```rusk
warn "using the spare oven"   # standard error, with a newline
write "working... " to screen # standard output, with no newline
stop with 2                   # choose the process exit status
```

`warn` writes to descriptor 2. `write ... to screen` writes to descriptor 1
without a newline, which is what cursor moves and prompts need. `stop with N`
exits immediately. In the full-screen session, `stop with` restores the
terminal first.

## 9. Imports

`import` includes another file once. A relative path is resolved next to the
importing file, then in `ruskmods/`, `rusklib/`, and `fastlib/` beside it, then
in those same places in each parent directory, then in the current directory,
then in each folder named by `RUSK_PATH` (split on `:`), and finally beside
the compiler. Cycles are detected.

`RUSK_PATH` is how installed packages become importable. `rpms install` puts a
package's sources under `PREFIX/lib/NAME`, so:

```console
$ RUSK_PATH="$HOME/.rpms/lib" rusk run app.rk
```

finds `import "rkcurses"` from an installed rkcurses package.

```rusk
import "lib/greetings"
import "math"                 # finds ruskmods/math.rk
import "wheat/table"          # finds rusklib/wheat/table.rk
import "simple/simple"        # finds fastlib/simple/simple.rk

say greeting with "world"
say math_square with 12
```

A bare name (no slash) may also name a module directory, so `import "wheat"`
finds `rusklib/wheat/wheat.rk` and `import "simple"` finds
`fastlib/simple/simple.rk`. A path with a slash also finds a same-named file
inside a folder: `import "json/json"` finds `ruskmods/json/json.rk` and
`import "rusklib/http"` finds `rusklib/http/http.rk`. This is why a program in
`examples/` or a program started outside the checkout can still reach the
bundled modules.

The layout rule is **one folder = one module = one public prefix**. Generic
modules live at `ruskmods/<name>/<name>.rk`, system/IO modules at
`rusklib/<name>/<name>.rk`, and installer frameworks keep their own folder with
internal modules. A root `<name>.rk` file is only a compatibility shim.

A plain import is textual inclusion into one global namespace. Modules that
want separation use a name:

```rusk
import "lib/math" as math

say math.double with 21
say math.answer
```

Every top-level definition in `lib/math.rk` now lives under `math.`, and the
module refers to its own names normally. A namespaced module's own plain
imports are private: helpers it pulls in get the same prefix and do not leak
into your program.

Selective imports bring just the names you ask for, with no prefix:

```rusk
from "lib/math" import double
from "lib/text" import trim, pad as pad_left

say double with 21
say pad_left with "x"
```

`from` gives the file a namespace based on its stem (`math`, `text`) and
rewrites the chosen names. `as` makes a local alias. Two selective imports
cannot claim the same local name; give one an alias. If two files share a stem,
the second namespace becomes `math_2`, then `math_3`, and so on.

```rusk
import "lib/thing" as thing
say thing.use_hidden with 4   # hidden belongs to thing
```

`export` is the include form that also marks a file's public names:

```rusk
export "lib/greetings"                     # include everything, globally
export "lib/greetings" as greet            # include it under a namespace
export double, greet from "lib/greetings"  # include only those names
export double, greet                       # declare exported names
```

`export "file"` copies the whole file in, just like a plain `import`;
`export ... as` and `export NAME from ...` match the named and selective
import forms. The form without a file checks that each name exists at the top
level.

A file can stop early with a boundary line. A line containing only `end`,
`end.`, `<e>`, `</e>`, or `end of file` ends the file; anything after it is
ignored. This makes it safe to join two files, and it stops an exported file at
its own boundary:

```rusk
# math.rk
to double with n as a number:
    give back n * 2
end

# main.rk
export "math.rk"
say double with 21        # 42
```

The checkout also ships libraries written in Rusk. `ruskmods/` holds generic
modules (`math`, `date`, `time`, `random`, `statistics`, `json`, `toml`, `sys`,
`os`, `path`, `shutils`, `text`, `args`, `fmt`, `csv`, `ini`, `glob`, `html`,
`base64`, `url`, `template`, `diff`, `bytes`, `buffer`, `maps`, `result`,
`semver`, `manifest`, `lock`, `archive`, `fs`, `sha`, `gzip`) and the
`installwork/`, `npmwork/`, and `rpms/` package frameworks. `rusklib/` adds system/IO
modules (`http`, `cache`, `database`, `fs_fast`, `platform`, `term`, `bench`,
`clock`, `env`, `io`, `rsktrace`), file helpers, the `wheat/` terminal UI
library, and one bundle. `fastlib/` adds libraries whose bottom layer is a
language primary, starting with the `simple/` GUI:

```rusk
import "date"
import "semver"
import "npmwork"
import "rusklib/http"
import "rusklib/database"
import "rusklib/files"
import "base64"
import "url"
import "template"
import "diff"
import "wheat/wheat"
import "simple/simple"

say date_format_iso with 2026 and 11 and 12
say semver_valid with "1.2.3"
say http_cache_key with "https://example.com"
say db_available
say files_exists with "notes.txt"
say fmt_pair with "Name" and "Rusk"
say csv_encode_row with ["name", "age"]
say base64_encode with "Rusk"
say url_query_get with "?name=Rusk+Lang" and "name"
say template_render_one with "Hello, {name}!" and "name" and "Rusk"
say diff_render with "one\ntwo" and "one\nthree"
say env_or with "EDITOR" and "vi"
say wheat_box_around with "hello" and 0 and "rounded"
```

The exact imports from the module guide all work from anywhere:

```rusk
import "semver"
import "json/json"
import "manifest"
import "lock"
import "npmwork"
import "rusklib/http"
import "rusklib/cache"
import "rusklib/database"
import "rusklib/term"
import "args"
import "fmt"
import "csv"
import "base64"
import "url"
import "template"
import "diff"
import "rusklib/clock"
import "rusklib/env"
import "rusklib/rusklib"
```

For everything at once:

```rusk
import "rusklib/rusklib"

say time_format with 9 and 5 and 3
say path_join with "/tmp" and "notes.txt"
say files_size with "notes.txt"
say wheat_bar with 3 and 10 and 10
```

Each module keeps a prefix (`date_`, `path_`, `files_`, `http_`, `db_`, `npmwork_`,
`wheat_`, `simple_`, ...) because a plain import shares one global namespace. See
[`ruskmods/README.md`](../ruskmods/README.md),
[`rusklib/README.md`](../rusklib/README.md),
[`rusklib/wheat/README.md`](../rusklib/wheat/README.md), and
[`fastlib/README.md`](../fastlib/README.md) for the full lists. The
[`simple` README](../fastlib/simple/README.md) explains the GUI primaries and
every helper module.

## 10. The interactive session

`rusk` with no arguments looks for a `Ruskfile` (or `ruskfile`) in the current
directory and its parents and runs the first one it finds. If there is no
`Ruskfile`, it starts a line-oriented session. `rusk repl` always starts the
session:

```console
$ rusk
░█▀▄░█░█░█▀▀░█░█
░█▀▄░█░█░▀▀█░█▀▄
░▀░▀░▀▀▀░▀▀▀░▀░▀

Rusk 1.2.1 — an English-like language
Type :help for commands, :quit to leave.

rusk> let who be "world"
rusk> "Hello, " + who + "!"
Hello, world!
rusk> to double with n as a number:
...       give back n * 2
...
rusk> double with 21
42
```

Names and functions survive between lines. A bare expression shows its value;
`let`, `set`, `say`, and definitions stay quiet. A line ending in `:` opens a
block, and a blank line closes it. The session uses the same lexer, parser, and
type checker as the compiler.

Commands:

```text
:help            show the commands
:quit            leave the session
:reset           forget every name and function
:vars            show the names the session remembers
:functions       show the functions the session remembers
:load <file.rk>  run a file in the session
:rdb [file.rk]   start rdb on a file, or the last code you ran
:step            run one top-level statement
:continue        run to a breakpoint or the end
:break N         stop before line N
:delete N        remove a breakpoint ('delete all' clears them)
:breaks          list breakpoints
:list [N]        show source around N
:where           show the current file, line, and step
:print NAME      show a name the program has made
:repl            leave rdb
```

On a terminal the line prompt colours keywords, text, numbers, comments,
names, and operators as each character is typed. Arrows move one character;
Ctrl/Alt+Left and Ctrl/Alt+Right move one word. Home/End jump, Up/Down recall
history, Tab inserts four spaces, and Ctrl-U/K/W erase parts of the line.

### The `rdb` debugger

`:rdb` starts the debugger on the last code submitted; `:rdb file.rk` opens a
file, and `rusk rdb file.rk` starts the same prompt from a shell. The debugger
runs one **top-level statement** at a time. A whole function definition is one
step; calls inside it are not stepped into yet. At an `(rdb)` prompt the colon
is optional:

```console
(rdb) break 4
breakpoint set at line 4.
(rdb) continue
stopped at line 4: say "two"
next: step, continue, list, where, print NAME, or quit.
(rdb) print x
x = 1
(rdb) step
line 4 ran; the program has finished.
(rdb) quit
leaving rdb.
```

`list [N]`, `where`, `vars`, `functions`, and `load FILE` work as their names
suggest. An empty line repeats the last debugger command.

Piped input skips the banner and prompts, so `rusk < program.rk` also works.

## 11. The full-screen session

`rusk tui` starts the same session in a full-screen interface. It keeps the
transcript, input line, history, and `:commands` on one screen, with results,
multi-line blocks, and errors scrolling above the prompt.

Editing supports arrows, Home/End, Delete, Page Up/Down, and UTF-8. Up/Down
recall earlier lines, Ctrl-C cancels the current line or block, Ctrl-L clears
the transcript, and Ctrl-D leaves.

The UI is native: it puts the terminal into raw mode through `termios`, draws
ANSI frames, notices window resizes, and restores the terminal on the way out,
including when a program calls `stop with`. There is no `crossterm` or
`ratatui`. Over a pipe, both commands fall back to plain text instead of
writing escape sequences.

`rusk tui demo` opens the smaller terminal-module demo.

## 12. Errors and troubleshooting

### Numbered diagnostics

Every error shown by the REPL or the CLI gets a fixed category code and the
line it came from. When the offending source is known, the line itself and a
hint are printed too. The REPL then prints the whole submission before the edit
question:

```console
$ rusk repl
rusk> say "oops
E01  syntax error  line 1
  this text never gets closed — add a closing '"'
  1 | say "oops
  hint: Text starts and ends with a double quote. Close it on the same line...
1 | say "oops
Do you want to edit this code using the REPL y/n y
```

Answering `y` reopens all of that code at the prompt with the cursor ready; `n`
leaves it alone. The question is skipped when stdin is a pipe, so scripts are
unchanged. The code does not count up: `E01` is always syntax, `E02` type,
`E03` ownership, `E04` runtime, `E05` import, and `E06` usage.

Categories are `syntax error`, `type error`, `ownership error`, `runtime
error`, `import error`, and `usage error`:

| Kind | Typical cause |
|---|---|
| Syntax | A missing quote, word, colon, or consistent indent |
| Type | A value of the wrong kind, or an unknown name |
| Ownership | A moved or read-only value used as an owner |
| Runtime | A bad list index, division by zero, or a stopped program |
| Import | A missing or cyclic import |
| Usage | An unknown command or option |

### Bake-time errors

The numbered report replaces the old bare `burnt:` line, but the wrapped
pipeline message is still shown:

```console
$ rusk build bad.rk
E02  type error  line 3
  I don't know a thing called 'x'
  3 | say x
  hint: Declare the name first with 'let name be ...', or check the spelling.
```

Common causes:

| Message | Meaning |
|---|---|
| `I don't know a thing called 'x'` | A name is undeclared or out of scope |
| `'x' was moved already` | An owned value was used after being moved; use `copy of` |
| `Rusk won't change a thing's kind` | A name was assigned a value of another kind |
| `'x' is a constant` | A `set` or `remove` tried to change a constant |
| `this list holds a number` | A list item or `add` used the wrong kind |
| `empty list needs a kind` | Write `an empty list of numbers` (or text/truth values) |
| `'remove' needs a list` | The remove target is not a list |
| `the item number must be a number` | A list position was not a number |

### Runtime errors

Runtime errors stop the program. They are reported through the same numbered
diagnostics (category `runtime error`) and exit with status 1:

```console
E04  runtime error  line 4
  an item outside the list
  4 | say list item 9 of things
  hint: List positions start at 1 and stop at 'length of the list'.
```

A runtime error stops the program. In the REPL/TUI, the session stays alive
and you can continue typing.

### Common fixes

- **`command not found: rusk`** — use `cargo run -- ...` from the repository,
  or put `target/release/rusk` on your `PATH`.
- **The binary won't run** — baked programs are Linux only, for AArch64 or
  x86-64. Check the target with `file ./program` and the host with `uname -m`;
  cross-baked programs need an emulator or `binfmt_misc`. On a Windows host,
  use the build and run it under WSL or on Linux, because Windows cannot start
  an ELF file directly.
- **`rusk build` writes nothing** — baking failed; read the message. `rusk
  check` is useful for editor/CI loops.
- **A list keeps growing memory usage** — the heap grows in `mmap` chunks.
  Freed list and input buffers are reused, but text joining still allocates.
  Growth stops at 1 GiB with `burnt: the program ran out of memory`.
- **`run command` says 127** — `/bin/sh` could not be started, or the shell
  exited with 127 itself.
- **Text positions look odd** — `length of`, `letter`, and `part` count bytes,
  not Unicode characters.

## 13. Projects and Ruskfiles

A `Ruskfile` is a project manifest **and** a task runner in one ordinary Rusk
source file. There is no TOML, no YAML, and no second configuration language to
learn: the metadata is a few `let package_...` lines, and tasks are plain
functions.

### A small project

```text
demo/
  Ruskfile
  src/main.rk
```

`src/main.rk`:

```rusk
say "hello from demo"
```

`Ruskfile`:

```rusk
# Ruskfile — metadata and tasks
let package_name be "demo"
let package_version be "1.0.0"
let package_entry be "src/main.rk"
let package_description be "A tiny demo"
let package_license be "MIT"
let package_requires be ["math >=1.0.0"]

to build:
    make directory "bin"
    let status be run command "rusk build src/main.rk -o bin/demo"
    if status is not 0:
        warn "build failed"

to test:
    let status be run command "rusk run tests/main.rk"

to clean:
    let status be run command "rm -rf bin"

# The default task.
build
```

Run it with no arguments from the project directory:

```console
$ rusk
building demo
baked src/main.rk -> bin/demo (6.8 KB, native aarch64, 0 dependencies)
$ ./bin/demo
hello from demo
```

`rusk` searches the current directory and then each parent directory for
`Ruskfile` (falling back to the lowercase `ruskfile`) and runs the first one it
finds. `rusk repl` and `rusk tui` always start the session, even inside a
project, and `rusk <file>` still runs an explicit file.

### How tasks work

Because a Ruskfile is a Rusk program, a task is just a function and the last
line is the task that runs. In the example, `build` calls `to build:`. Change
that line to `test` or `clean` to run a different task. The Ruskfile decides,
which keeps the behavior plain and predictable.

Two conventions make the file a manifest as well as a program:

| Name | Meaning |
|---|---|
| `package_name` | package name |
| `package_version` | version text |
| `package_entry` | entry program, relative to the Ruskfile |
| `package_description` | one-line description |
| `package_license` | license name |
| `package_requires` | list such as `["math >=1.0.0", "text ^2.1.0"]` |

The installer reads those names. Nothing else is special: you can add helper
functions, constants, and imports like any other program.

### Creating a project with installwork

The bundled installer framework can write a starter project and show the tasks
it finds. A launcher for its command line is a two-line Rusk program:

```rusk
# installwork.rk
import "installwork/cli"
installwork_cli_main
```

```console
$ rusk build installwork.rk -o installwork
$ ./installwork init demo
created demo
$ ./installwork tasks
build
test
clean
$ ./installwork plan demo
```

`installwork init NAME [DIR]` writes `NAME/Ruskfile` and `NAME/src/main.rk`.
The registry is a local directory tree, not a server; `--registry PATH` and
`--prefix PATH` (or `RUSK_REGISTRY` / `RUSK_PREFIX`) choose where it looks and
installs. The default prefix is `~/.rusk`.

### Creating a project with npmwork

`import "npmwork"` brings in the JS/TS framework. Its launcher follows the same
two-line pattern:

```rusk
# npmwork.rk
import "npmwork/cli"
npmwork_cli_main
```

```console
$ rusk build npmwork.rk -o npmwork
$ ./npmwork init demo
$ ./npmwork check --dir demo
$ ./npmwork global
```

`npmwork` reads `package.json`, builds a dependency plan with `semver` rules,
downloads tarballs with `rusklib/http`, places them under `node_modules`, and
records the result in `npm-lock.rk`. It uses `NPM_CONFIG_REGISTRY` and
`NPM_CONFIG_PREFIX` when set. It does not run npm lifecycle scripts and its
registry reader is deliberately small: it builds URLs and downloads tarballs,
not a full npm metadata index.

## 14. What ships with Rusk

Everything in this section is present in the current source tree. The helper
libraries are ordinary Rusk source, not compiler magic, so you can read or copy
them.

| Path | What it is |
|---|---|
| `ruskmods/` | generic modules: `math`, `date`, `time`, `random`, `statistics`, `json`, `toml`, `sys`, `os`, `path`, `shutils`, `text`, `args`, `fmt`, `csv`, `ini`, `glob`, `html`, `base64`, `url`, `template`, `diff`, `bytes`, `buffer`, `maps`, `result`, `semver`, `manifest`, `lock`, `archive`, `fs`, `sha`, `gzip` |
| `ruskmods/installwork/` | Rusk package registry, version requirements, resolver, archives, install prefix, and CLI |
| `ruskmods/npmwork/` | npm/JS/TS framework: manifest, registry, resolver, installer, lock, global, project, and CLI |
| `rusklib/http/`, `cache/`, `database/`, `fs_fast/`, `platform/`, `term/`, `bench/`, `clock/`, `env/`, `io/`, `event/`, `rsktrace/`, `cffi/`, `rskffi/` | system/IO helpers that shell out, read the environment, wait on descriptors, run event loops, record traces, or call native code |
| `rusklib/files/files.rk` | canonical file and directory helpers; `rusklib/files.rk` forwards to it |
| `rusklib/rusklib.rk` | one import that pulls in the whole helper bundle |
| `rusklib/wheat/` | **wheat**, the terminal UI library: widths, colours, styles, boxes, tables, progress bars, panels, layout, and themes |
| `rkcurses/` | **rkcurses**, a curses-style terminal library: a screen grid, windows, menus, dialogs, keys, styles, and a refresh diff |
| `fastlib/simple/` | **simple**, the native GUI library: windows, buttons, labels, fields, events, dialogs, themes, and layouts |
| `selfhost/interpreter.rk` | an integer-expression interpreter written in Rusk and compiled by Rusk |
| `toastset`, `toastset.ps1` | the shell installer and its native Windows installer; both download a release and upgrade in place |
| `src/optimize.rs` | constant folding, constant branches, and dead-code removal before codegen |
| `src/repl.rs`, `src/tui.rs` | the line session and the full-screen terminal session |
| `examples/` | small runnable programs used by the guide and tests |

### database

`rusklib/database` mirrors the shape of Python's `sqlite3`: connect, take a
cursor, execute SQL, fetch rows, and close. It needs the `sqlite3` command on
`PATH` because it runs each statement as a separate process and reads CSV output
back through files. Connections are `["file", path]` or
`["memory", temporary path]`; rows are lists of text.

```rusk
import "rusklib/database"

let con be db_connect_memory with "demo"
let cur be db_cursor with con
say db_run with con and "create table note(body text)"
say db_execute_params with cur and "insert into note values (?)" and ["hello"]
say db_execute with cur and "select body from note"
say db_fetchall with cur         # [[hello]]
say db_dump with con
say db_close with con
```

`db_iterdump` gives the dump as statements, `db_cli_main` drives a small
SQLite-like REPL, and `db_cli_complete` supplies completion candidates. There is
no native SQLite binding, no type fidelity in rows, and no transaction held
between statements; see [`rusklib/README.md`](../rusklib/README.md) for details.

### wheat

`wheat` is the bundled terminal UI library. It is inspired by Python's Rich but
much smaller, and every module is a `.rk` file with no dependencies and no
compiler support. You import the bundle or a single module:

```rusk
import "wheat"

say wheat_panel_full with "Installed" and "2 items" and "math 1.2.0" and 0 and "left" and 1 and "rounded"
say wheat_table with ["name", "version"] and [["math", "1.2.0"]] and "grid"
say wheat_bar_labelled with "build" and 5 and 20 and 40
```

`WHEAT_COLOR=none` turns escape codes off, and `standard`, `256`, and
`truecolor` choose a colour depth. The same code renders in a pipe with colour
disabled, which is handy for logs and tests. The library also has a buffered
`screen` grid with line diffs, a scrollable `list`, `tabs`, `scrollbar` and
`chart` widgets, and a `layout` constraint resolver for building whole screens.

### simple

`simple` is the GUI library in `fastlib/`. Its `core.rk` uses a handful of
compiler primaries; everything above it is plain Rusk. Import the bundle or one
module, then bake for Windows x86-64:

```rusk
import "simple/simple"

let window be simple_window with "Hello" and 320 and 200
let button be simple_button with window and "Press" and 10 and 10 and 100 and 30
simple_window_open with window
let running be true
while running:
    let event be simple_event_wait
    if event is "close":
        set running to false
    if event is "click":
        if (simple_event_id) is button:
            simple_control_set_text with button and "Thanks"
simple_window_exit
```

```console
rusk build app.rk --target windows -o app.exe
```

Run the `.exe` on Windows. `--target windows` is required: the default target
still produces a Linux ELF, where these primaries are no-ops. `rusk check` and
the REPL likewise never open a window. The program must keep polling events
after `simple_window_open`; showing a window does not start a loop for you.
There are real Win32 windows, buttons, labels, and fields on Windows x86-64;
elsewhere the primaries are no-ops so the same source still checks and bakes.
`simple_event_wait` gives `""`, `click`, `change`, or `close`. See the
[`simple` README](../fastlib/simple/README.md) for the module list and a
troubleshooting checklist.

The installer, the wheat library, the Ruskfile task runner, and the
`installwork/` package framework landed in the v1.1.6 tree; `simple` was added
in v1.2.1. `cargo test` builds and exercises the language they are written in,
and the files above are the supported copies — there is no separate download.

## 15. Project layout and testing

```text
Cargo.toml            package metadata and the rusk binary
README.md             overview and quick start
docs/SPEC.md          exact language specification
guide/README.md       this guide
examples/             small runnable .rk programs
src/imports.rs        resolve imports and apply module namespaces
src/lexer.rs          tokens, indentation markers
src/parser.rs         recursive-descent parser
src/types.rs          kinds and return-kind inference
src/ownership.rs      single-owner checking
src/optimize.rs       constant folding and dead-code removal
src/codegen.rs        AST to target-independent machine operations
src/backend.rs        target selection and the common assembly interface
src/aarch64.rs        hand-written AArch64 instruction encoder and fixups
src/x86_64.rs         hand-written x86-64 encoder with LRU register allocation
src/elf.rs            static ELF64 writer for either target
src/repl.rs           tree-walking evaluator and line session
src/tui.rs            native full-screen terminal UI
src/main.rs           command-line interface
tests/e2e.rs          bake and run compiled programs
tests/cli.rs          CLI and piped-session tests
benches/compiler.rs   codegen, size, and runtime benchmark
ruskmods/             generic modules plus installwork/ and npmwork/
rusklib/              system/IO modules, files/, wheat/, and one-import bundle
selfhost/             a Rusk interpreter written in Rusk
```

Run the test suite:

```console
cargo test
cargo bench
```

`cargo bench` prints measurable code-generation, code-size, and baked-runtime
differences with the optimization pass off and on. The suite covers unit tests
in each compiler pass, CLI behavior, and
end-to-end tests that bake real executables and run them. By default the
end-to-end tests use the host backend. To run them against x86-64 on another
host, set `RUSK_E2E_TARGET` and `RUSK_E2E_RUNNER`:

```console
RUSK_E2E_TARGET=x86_64 RUSK_E2E_RUNNER=qemu-x86_64 cargo test --test e2e
```

The bootstrap interpreter is a Rusk program too, so it runs through the same
pipeline:

```console
cargo run -- run selfhost/interpreter.rk selfhost/demo.rk
```

It prints `42`, `15`, and `51`.

For a quick smoke test:

```console
cargo run -- run examples/hello.rk
cargo run -- run examples/lists.rk
cargo test --quiet
```

## 16. Limits and roadmap

Implemented and checked:

- Static ELF64 output for Linux, on AArch64 or x86-64, with no libc
- Portable `.tst` toast files holding one image per target
- Experimental PE32+ `.exe` output for Windows x86-64, with console I/O, exit,
  a `VirtualAlloc` heap, arguments, the environment, regular files, raw terminal
  mode, and a clear message for everything else
- English expressions, conditions, loops, and functions
- Constants, text operations, and imports
- Homogeneous lists, including nested lists, with `item`, `set item`, `add`,
  `remove last`, and `remove item N`
- Module namespaces (`import ... as`), selective imports (`from ... import`),
  and `export` content/name selection with `end` / `<e>` file boundaries
- Single-owner checking with `copy of`
- Shared read-only views (`a view of ..., as a view of ...`)
- Function values (`the function NAME`, `call ... with ...`) and closures
- Function-typed parameters, lists of functions, and functions that give back
  functions
- Top-level names visible inside functions, with local shadowing
- A register-allocating x86-64 backend and a relocation-aware data layout
- Arguments, environment, standard input, files, `warn`, and `stop with`
- Directory creation, listing, renaming, removal, and existence checks
- `all arguments` and shell commands with `run command`
- IPv4 TCP sockets (`connect`, `listen`, `accept`, `send`, `close`) and line
  or whole-stream reads
- Raw terminal input with `turn on/off raw terminal` and `read key`
- A growable `mmap`-backed heap with a free list
- Line REPL and native full-screen TUI
- A Rusk-in-Rusk interpreter (`selfhost/interpreter.rk`)
- Generic modules and the `installwork/`, `npmwork/`, and `rpms/` frameworks under
  `ruskmods/`; system/IO helpers, file helpers, and the `wheat/` terminal UI in
  `rusklib/`
- Native GUI primaries on Windows x86-64 and the `simple/` library in `fastlib/`
- A `Ruskfile` manifest and task runner, found automatically when `rusk` runs
  with no arguments

Not implemented yet:

- Full compiler self-hosting; the interpreter is the bootstrap stage
- A global x86-64 register allocator that keeps values across branches and
  calls
- Threads, signals, and a full GUI toolkit beyond `simple`'s controls
- A full npm metadata index or lifecycle scripts: `npmwork` builds registry URLs
  and downloads tarballs; `installwork/` uses a local directory tree
- IPv6, UDP, DNS, TLS, socket timeouts, and non-blocking sockets
- Windows beyond the current console and `simple` GUI milestone: `file exists`,
  directories, process launch, sockets, and relocatable images
- A toast linker; a toast is a whole program, not a relocatable object

Backend limits worth knowing:

- The image is placed at a fixed base and is not position-independent, but the
  data area follows the final text size, so large programs grow instead of
  colliding.
- Lists and joined text share a growable heap made of mapped chunks. Freed list
  and input buffers are reused; other allocations are not reclaimed. The
  mapped heap stops at 1 GiB and then reports `burnt`.
- List capacity never shrinks.
- A list can hold at most one kind, and lists cannot be compared.
- Function values cannot be compared. Dynamic calls check arity and argument
  kinds.
- IPv4 TCP sockets are blocking and share the descriptor table; `send` ignores
  write errors and a bad socket reads as empty text. Raw mode affects standard
  input only and does not decode escape sequences.
- At most 128 parameters per function.
- The single load segment is RWX.
- A toast holds at most eight images, one per target, and carries no signature.

For the full details, read [`docs/SPEC.md`](../docs/SPEC.md).
