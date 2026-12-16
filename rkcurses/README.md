# rkcurses

A curses-style terminal UI library written in Rusk. It is the alternative to
Python's `curses`: a screen you draw into, windows as rectangles, keys and
lines, styles, and a refresh step that sends only what changed.

```rusk
import "rkcurses"

rkcurses_begin
let screen be rkcurses_screen_new with 40 and 10
set screen to rkcurses_box with screen and 1 and 1 and 40 and 10 and "rounded"
set screen to rkcurses_put with screen and 3 and 2 and "hello"
write (rkcurses_text with screen) to screen
let key be rkcurses_key
rkcurses_end
```

## What it has

| File | What it offers |
|---|---|
| `terminal.rk` | terminal size, `begin`/`end`, cursor moves, clear, wait, bell, a Windows check |
| `screen.rk` | the screen grid: new, put, fill, lines, box, erase, text, diff, refresh |
| `style.rk` | attributes and colour pairs such as `bold green` or `white on blue` |
| `input.rk` | key names with escape decoding, lines, prompts |
| `widgets.rk` | window records, menus, dialogs, status bars, progress, fields, buttons |

## Installing

The library is packaged as a `.tea` with rpms:

```console
$ rpms build . --output dist
$ rpms install dist/rkcurses-1.0.0.tea
```

Or import it from a checkout by path.

## Windows

The drawing layer is ANSI/VT100 text. Windows Terminal and current conhost
understand it, `turn on raw terminal` is implemented by the Windows target,
and `rkcurses_is_windows` reports the platform. Classic consoles that do not
enable virtual-terminal processing may show escape text instead of moving the
cursor; that is the same limit the rest of the terminal libraries have.

## What it is not

- Not a retained widget tree or event loop. Functions build text and return it.
- Not Unicode-complete. Widths are correct for ASCII and wheat's drawing
  glyphs; other multi-byte text is measured by byte length.
- Not tty-aware. The caller decides where the text goes; `begin`/`end` write to
  standard output.
