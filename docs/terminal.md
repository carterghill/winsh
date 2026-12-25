# Dedicated Windows terminal

`winsh-terminal` is a native Win32 window that hosts a console executable through
Windows ConPTY. It requires Windows 10 version 1809 or later. Shell language and
navigation still belong to `winsh`; the terminal can also host other shells.

## Run it

From the repository root:

~~~powershell
cargo build --workspace
cargo run -p winsh-terminal
~~~

`cargo run` alone continues to run winsh in your existing terminal. Build both
packages again after changing shell code; running only the terminal package
does not rebuild the separate shell executable. Close running executables
before rebuilding them if Windows reports that an executable is locked.

For release builds:

~~~powershell
cargo build --workspace --release
.\target\release\winsh-terminal.exe
~~~

Keep `winsh-terminal.exe` and `winsh.exe` together. The launcher resolves the
default shell beside its own executable, independently of the working directory.
The first tab inherits the launcher's working directory and environment, with
`TERM=xterm-256color` so programs such as Nano can look up the terminal's
colors and keyboard sequences in their terminfo database.

## Inline images

Winsh displays PNGs sent by terminal applications through the
[Kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/).
Images appear at the cursor in the rows and columns the application reserves.
For example, Codex CLI can display a generated image or a local Markdown
image directly in its conversation. Start the CLI in a newly built Winsh
window so it detects graphics support on startup.

Winsh supports direct base64 PNG uploads, chunked transfers, placement by
image ID and deletion. File paths, shared memory, raw pixel uploads and
Unicode placeholder placements are unsupported. Printing a filename, Markdown
or alt text alone doesn't send pixels. Winsh never reads a conversation,
watches image folders or opens files in response to terminal text.

The dedicated terminal embeds Microsoft's [redistributable ConPTY](../windows/conpty/README.md)
and sets `TERM_PROGRAM=winsh-kitty` to signal Kitty graphics compatibility
while preserving `TERM=xterm-256color`. If Windows prevents the bundled
host from loading, Winsh falls back to the system console host without
advertising inline graphics.

## Automatic rebuilds

Run `.\dev.cmd` from PowerShell at the repo root to start a dedicated development
window. Its first prompt shows `winsh dev build #1` and the local time. The
launching PowerShell shows compilation progress, diagnostics, and the terminal
process ID after each launch.

The watcher checks crate source and asset directories, build scripts, Cargo manifests,
`Cargo.lock`, the Rust toolchain file, and workspace Cargo configuration.
It builds both binaries under `target\watch` and runs private copies so Windows
can keep the current session open during compilation. A build error leaves that
session available. The next edit retries the build.

When a successful build changes either executable, the watcher opens a new
session at the repo root and closes its previous window and foreground programs.
Other winsh windows keep running their original binaries. Type `exit` in the
last tab, close the window, or press Ctrl+C in the watching PowerShell to stop.

## Other shells and arguments

To host another executable or pass shell arguments:

~~~powershell
cargo run -p winsh-terminal -- --shell C:/Windows/System32/cmd.exe -- /d
~~~

Use `winsh-terminal --cwd "C:\Program Files"` to start in a specific folder.
The optional **Open in winsh** Explorer menu uses this flag.
`--shell` takes an executable path. Arguments after `--` are passed individually
using Windows argument quoting. `--help` displays a controls and usage dialog.

## Controls and display

Each title-bar tab hosts a separate shell with its own screen and scrollback.
New tabs use the same executable and arguments. By default they open in the
active tab's working directory.
Each winsh tab shows the name of its current folder and updates when you change
directories. At a drive root, the tab shows the drive (for example, `C:\`).
Click a tab to switch sessions. Drag a tab left or right to reorder it while
keeping the current session active. Hold it past either end of the tab strip
to scroll through hidden tabs. When the strip fills up, the left and right
arrows switch one tab per click and wrap at the ends, just like Ctrl+Left and
Ctrl+Right. Drag the space beside the tabs to move the window.

Winsh asks for confirmation before closing a window with multiple tabs or
active jobs. Closing an individual tab prompts only if that tab has child
processes still running. Cancel is the default and keeps the session open.

| Default input | Behavior |
| --- | --- |
| +, Ctrl+T, or Ctrl+Shift+T | Open a tab. |
| Ctrl+Left / Ctrl+Right | Switch to the previous / next tab, wrapping at the ends. Ctrl+Shift+Tab / Ctrl+Tab also work. |
| Ctrl+Shift+Left / Ctrl+Shift+Right | Move the active tab one position left or right. Movement stops at either end. |
| Alt+Left / Alt+Right | Move one word left / right at the winsh prompt. |
| Shift+Left / Shift+Right | Extend or shrink the selection by one character at the winsh prompt. Typing replaces the selection. Backspace or Delete removes it. |
| Shift+Alt+Left / Shift+Alt+Right | Extend or shrink the selection using the same word boundaries as Alt+Left / Alt+Right. |
| Tab's × or Ctrl+Shift+W | Close that tab or the active tab, respectively. Closing the last tab closes the window. |
| Text, Enter, Backspace | Console input and editing supplied by the hosted program. |
| Shift+Enter | Insert a newline at the winsh prompt or in the Codex composer. Apps that request Kitty keyboard disambiguation receive a distinct Shift+Enter key and decide what it does. |
| Ctrl+letter | Send the shortcut to the hosted program unless Winsh has a binding for it. In Codex, Ctrl+J inserts a newline. In Nano, Ctrl+X exits and prompts to save a modified buffer. |
| Arrow keys, Home/End, Insert/Delete, F1–F12 | Forward the key and its modifiers to the hosted program. In VT mode, arrow keys also follow the application's cursor mode. |
| Ctrl+C | Interrupt a foreground command. Apps that request Kitty keyboard disambiguation receive Ctrl+C as a key event. |
| Ctrl+Z | Stop a foreground winsh job. At the shell prompt, send Windows end-of-input. |
| Ctrl+Shift+V or Shift+Insert | Paste Unicode clipboard text. At the winsh prompt, plain single-line text is inserted in one edit even when it wraps. Applications that request bracketed paste receive it. |
| Drop files or folders from File Explorer | Insert their full paths at the cursor in the active tab. Each path is quoted and multiple paths are separated by spaces. Press Enter when the command is ready. |
| Left click | Position the cursor in the current input line. Programs that request mouse input receive the click and choose where to place the cursor. |
| Left drag | Highlight text without moving the editing cursor. While holding the button, use the wheel or Shift+PageUp/PageDown to select from the original click to the text now under the pointer. Hold the pointer above or below the text area to scroll automatically. |
| Right-click | Copy highlighted text. With no selection, leave the clipboard unchanged. |
| Ctrl+Shift+C | Copy the highlighted text. With no selection, copy the visible screen. A small “Copied” message appears briefly in the bottom-right corner when the copy succeeds. |
| Mouse wheel | Scroll three lines per notch at the prompt, in terminal history, or while dragging a selection. Otherwise, programs that request mouse input, including full-screen Codex, receive the wheel events. |
| Shift+PageUp/PageDown | Browse up to 5,000 lines of terminal scrollback. Typing returns to the live screen. |
| Ctrl+F | Search the active tab's screen and scrollback. Enter moves to an older match, Shift+Enter to a newer one, and Esc closes search. |
| Resize window | Resize the grid and hosted console in every tab. |
| `exit` | End the current shell and close its tab. |
| Close window | End all sessions in the window. |

Find opens in the bottom-left corner. Type or paste text to highlight matches, starting
with the newest. The counter shows the current match and total, numbered
from oldest to newest. Use the up and down arrows or Enter and Shift+Enter
to cycle through results. Esc leaves the result in view. Typing at the prompt
returns to live output.

Search ignores case and treats the query as literal text. A match can span
a line that wrapped at the window edge. A line break ends the match. On the
alternate screen, Find searches the application screen. Search text stays
in the terminal window and never enters shell history.

The terminal renders a cell grid with cursor movement, erasing, scrolling,
alternate screens, cursor visibility, ANSI/256/RGB colors, bold, italic,
underline, and inverse text. UTF-8 output can arrive across arbitrary read
boundaries; Windows text input preserves UTF-16 surrogate pairs. Wide and
combining characters retain their terminal cell positions. Window title and
basic device/status/cursor queries are supported.

When copying several rows from a terminal app such as Codex, Winsh looks for
spaces used to fill the right edge of the screen. On the alternate screen or
when multiple rows have this padding, it treats two or more spaces at the
right edge as a line break. Some editors redraw each row separately, losing
the terminal's wrap information. On the alternate screen, Winsh treats a
single space between words at the screen edge as a likely wrap. An intentional
line break there can also be joined. A terminal selection only contains displayed
text. For the original Markdown, use the [Codex CLI copy command](https://developers.openai.com/codex/cli/slash-commands/)
with `/copy`.

Mouse-aware programs such as Codex receive a left-button press and release
once a click is complete. At the winsh prompt and in other keyboard-driven
editors, the terminal sends arrow keys to move along the visible cursor's line.
For Claude Code's inline editor, the terminal defaults
`CLAUDE_CODE_NATIVE_CURSOR` to `1` so the editor exposes its caret position.
An existing setting takes precedence. [Claude Code environment variables](https://code.claude.com/docs/en/env-vars)

GDI renders Cascadia Mono by default with a Windows fallback and per-monitor
DPI scaling. For private-use icon characters, the terminal loads
Symbols Nerd Font Mono 3.4.0 from its executable. Icons retain their natural
proportions. The terminal aligns the visible strokes of each icon with the
surrounding text. Icons with blank padding on both sides in a colored prompt
segment draw slightly larger. The Windows badge sits slightly below the
geometric center, and the open folder sits closer to the path. Directory and
Git labels share a baseline that centers capital letters within each segment.
`ls --icons` prints two spaces after each icon so the icon
can extend into the first and leave a full cell clear before the filename.
An icon next to text fits within its own cell. This works for `ls` and
other programs that emit Nerd Font icons. In Windows Terminal, select a Nerd
Font in the Winsh profile's Appearance settings. [Bundled font and license](../crates/winsh-terminal/assets)

The screen is double buffered. Keyboard input and
protocol replies share an input worker; the output worker parses directly into
the screen model. ConPTY control and shutdown run independently of the window.
Closing a session terminates its shell and ordinary descendants through a job
object, and drains output while releasing ConPTY to avoid pipe deadlocks.
Applications can explicitly detach background servers from the session so those
processes continue running after the terminal closes.
The [Winsh updater](shell.md#updating-winsh) keeps the same ConPTY session
and window open, preserving scrollback and tab positions.

## Keyboard shortcuts

The dedicated terminal creates `%APPDATA%\winsh\keymap.json` beside
`settings.json`. Each entry maps one key combination to an action. For
example, change `"ctrl+right": "next_tab"` to `"ctrl+j": "next_tab"` and save.
Ctrl+J will switch tabs immediately in open windows. An invalid edit keeps the
last working bindings active. [Default keymap](../crates/winsh-terminal/assets/keymap.json)

Winsh checks `keymap.json` first, then the shortcuts in `settings.json`.
Several combinations can map to the same action, including `find`,
`increase_font_size` and `decrease_font_size`. Unbound keys go to the hosted program.

Applications can opt into the [Kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/).
Winsh supports disambiguating modified keys, reporting repeats and releases,
alternate layout keys, reporting all keys as escape sequences, and including
associated text. For example, Antigravity CLI requests disambiguation, so
Shift+Enter, Enter and Ctrl+J reach it as three different inputs. Windows
shortcuts and terminal key bindings still take precedence.

Each tab keeps separate keyboard modes for the main and alternate screens.
An app can query, push, update and pop those modes. When winsh returns to
its prompt it clears any modes left on the active screen by a crashed app.

By default, when ConPTY requests native keyboard input, Winsh forwards the virtual key,
scan code, Unicode character, modifiers, press or release, and repeat count.
This lets applications distinguish Ctrl+J from Enter and Ctrl+I from Tab.
For ordinary pastes in this mode, Winsh sends non-ASCII characters as Unicode
key events so console editors such as Vim receive punctuation like `•` and `—`
intact. Applications that enable bracketed paste still receive UTF-8 text
between the paste markers.
Older ConPTY versions use terminal byte sequences, where some key combinations
share a representation. [Microsoft's ConPTY keyboard protocol](https://github.com/microsoft/terminal/blob/main/doc/specs/%234999%20-%20Improved%20keyboard%20handling%20in%20Conpty.md)

Key names are case-insensitive. Combine `ctrl` (or `control`), `alt`, and
`shift` in any order before the key. Supported keys are letters A–Z, digits
0–9, F1–F12, the four arrows, Home, End, PageUp, PageDown, Tab, Insert,
Delete, Backspace, Enter, Space, Escape, `plus`, `minus`, `add` and `subtract`
(numeric keypad), `wheelup` and `wheeldown`. Word actions send Alt+Left or
Alt+Right to the hosted program, which handles movement in its own editor.

## Terminal settings

On first launch the dedicated terminal creates `%APPDATA%\winsh\settings.json`
beside `winshrc`. Open windows apply saved changes automatically.

To restore the defaults bundled with Winsh, run one of these commands.

| Command | Files restored |
| --- | --- |
| `winsh --reset-settings` | `settings.json`, including shell preferences and font shortcuts |
| `winsh --reset-keymap` | `keymap.json` only |
| `winsh --reset-all` | Both JSON files |

Winsh prints the path of each backup and saves it alongside the original
with a unique `.bak` name. Missing files are created. Your `winshrc` and
history stay intact. To undo a reset, copy the backup over the corresponding
JSON file.

The default `settings.json` contains the following entries.

~~~json
{
  "shell": {
    "autosuggestions": true
  },
  "terminal": {
    "search_shortcut": "ctrl+f",
    "increase_font_size_shortcut": ["ctrl+plus", "ctrl+shift+plus", "ctrl+add", "ctrl+wheelup"],
    "decrease_font_size_shortcut": ["ctrl+minus", "ctrl+subtract", "ctrl+wheeldown"],
    "font_family": "Cascadia Mono",
    "font_size_px": 14,
    "new_tab_directory": { "mode": "current" }
  }
}
~~~

Ctrl+mouse wheel and Ctrl+Plus/Minus change text size by one pixel per
notch or keypress across all tabs in the current window. Ctrl+= also works.
Set `terminal.font_size_px` (1 to 256, default 14) to change the saved size.
Changing this setting also resets zoom in open windows.

Each shortcut setting accepts one combination, an array of combinations,
or `null` to disable it. An array replaces the defaults for that action.
Existing files inherit defaults for omitted entries.

Set `terminal.search_shortcut` to a key combination such as `"ctrl+shift+f"`
to move search to another shortcut, or to `null` to disable the default
binding. Omitting the setting uses Ctrl+F.

Set `shell.autosuggestions` to `false` to disable the gray command
previews. Winsh reads this setting at each new prompt. It defaults to `true`.

Choose a `new_tab_directory` value for tabs opened with the + button or a
keyboard shortcut. The first tab in each window uses the launcher's directory.

| Value | Where the new tab starts |
| --- | --- |
| `{ "mode": "current" }` | The active tab's working directory (default). |
| `{ "mode": "home" }` | The launcher's `HOME` if it is an absolute path, otherwise the Windows user profile folder. |
| `{ "mode": "custom", "path": "D:/Projects" }` | The specified folder. Use an absolute path to an existing directory. |

Winsh reports its directory at each prompt. Other shells can report theirs
using OSC 9;9. Until a shell reports a directory, `current` uses that tab's
starting folder. [Directory reporting for other shells](https://learn.microsoft.com/en-us/windows/terminal/tutorials/new-tab-same-directory)

### Font settings

Choose an installed monospaced font for `font_family`. The size is in logical
pixels at 100% Windows scaling and accepts values from 1 to 256, including
fractions. The default of 14 logical pixels is 10.5 points. A size of 16
reproduces the previous 12-point text. Omitted fields
use their defaults. If an edit is invalid, the terminal reports the error and
continues using the last valid settings.

## Current limits

The terminal has no settings UI, search, hyperlinks, font zoom,
Sixel support, or saved sessions. Terminal mouse reporting covers left
clicks and vertical wheel events. Drags select locally.
Font fallback and complex emoji shaping are limited by GDI. Width changes
truncate or extend existing rows rather than reflowing old text. Scrollback
has no scrollbar. This is a basic VT terminal, not full xterm compatibility.

The hosted program owns command-line editing. Winsh supports persistent history
and Tab completion in this window. Winsh owns the job table and the lifecycle
of background pipelines. The terminal forwards Ctrl+Z to a foreground job
through a session-specific event. Pipelines and redirections
are implemented by winsh and work inside this window; see [the shell guide](shell.md#redirections-and-pipelines).
The terminal itself adds no language rules or script-file support.

## Validation

~~~powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
~~~

Tests cover cell rendering state, escape/UTF-8 fragmentation, colors, alternate
screens, scrollback, queries, input encoding, actual ConPTY input/output,
resizing as observed by a console child, startup failure, and descendant cleanup.
The suite also drags and clicks in a live console editor and checks where the
next typed character appears. To repeat that test with another configured
editor, set `WINSH_TEST_EDITOR` to its executable path and
`WINSH_TEST_EDITOR_READY` to ASCII text displayed once its composer is ready.
Run `cargo test -p winsh-terminal --lib external_editor_click_and_drag -- --ignored`.
The test types into an empty composer and closes the session without submitting.

The opt-in shell tests cover editing wrapped input in Node.js and pasting a
multiline release description into Vim. These tests need Node.js and Vim on
PATH and run only the prompts, without starting a release.
The tests also cover suspending and resuming jobs, foreground input,
Ctrl+C isolation, Tab completion, persistent command recall across terminal restarts,
canceling multiline input, interrupting foreground programs and a native
pipeline, and preserving the shell's exit status.

~~~powershell
cargo build --workspace
cargo test -p winsh-terminal --test conpty winsh_ -- --ignored
~~~

Use the same `--target-dir` for both commands if you override Cargo's output
directory. Window rendering, clipboard shortcuts, and DPI changes also need
interactive checks.

Implementation references: [Microsoft's ConPTY session guide](https://learn.microsoft.com/en-us/windows/console/creating-a-pseudoconsole-session),
[ConPTY shutdown requirements](https://learn.microsoft.com/en-us/windows/console/closepseudoconsole),
and [VT parser documentation](https://docs.rs/vt100/0.16.2/vt100/).
