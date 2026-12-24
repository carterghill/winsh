# winsh architecture plan

winsh means **win + sh**, also **Windows shell**. Build a native Windows shell
in Rust with Bash-compatible navigation and, incrementally, scripting. Keep the
codebase small, with clear responsibilities and dependencies added for concrete
needs.

## Scope

winsh is a shell: it parses commands, manages session state, and executes programs.
It runs inside an existing Windows console or terminal, or in the dedicated
`winsh-terminal` window. That terminal hosts winsh through a Windows
pseudoconsole (ConPTY) without owning the shell's language or execution rules.

Bash syntax and behavior are the compatibility target. Windows filesystem,
process, and console semantics also affect script compatibility, so each
implemented feature needs a stated supported subset and tests. Native execution
does not by itself make every Linux script portable.

The eventual scripting goal is to run compatible shell scripts directly in
winsh, with utilities such as cat and grep implemented as needed. Bash is the
behavioral reference; it is not required to execute commands.

## Structure

The Cargo workspace has sibling `winsh` and `winsh-terminal` packages. `winsh`
contains an executable and an engine library. Its public interface is `syntax`,
`Shell`, `ShellIo`, `Outcome`, and `Utility`. Implementation modules are private. The shell
executable owns arguments, the input loop, console interaction, and the final
process exit; the library owns shell behavior. The terminal has no dependency
on the engine and launches the shell executable as a separate process.

| Module | Responsibility |
| --- | --- |
| `syntax` | Script grammar, words, redirections, pipelines, and source locations. No I/O. |
| `expand` | Quote-aware parameters, substitutions, field splitting, and argument construction. |
| `arithmetic` / `glob` | Integer expressions and pathname patterns. |
| `shell` | Directory, variables, environment, arguments, functions, status, and evaluation. |
| `aliases` | Session shortcuts, reusable definitions and alias expansion before word expansion. |
| `lookup` | Command descriptions for `type`, `which` and `command -v`, using the same file search as `exec`. |
| `exec` | Executable lookup and foreground child lifecycle. |
| `jobs` | Worker startup, process groups, terminal ownership, job selection, and exit statuses. |
| `pipeline` | Starting concurrent stages, isolated built-ins, and waiting for every stage. |
| `redirect` | Opening files and applying descriptor changes in source order. |
| `builtins` / `language_builtins` | Navigation, script state/control, tests, and basic text I/O. |
| `utilities` | Directory listings, file operations, concatenation, and line filtering with session paths and standard I/O. |
| `platform` | Native paths, exit statuses, and process launch details. |
| `streams` | Explicit standard I/O handles shared by built-ins and children. |
| `console` | Executable-only console input and Windows Ctrl+C handling. |

The CLI uses its own executable to host jobs. Embedders can set the path with
`Shell::set_job_executable`. Otherwise the engine looks up `winsh` in the
session's `PATH` when a job needs a worker.

The command flow is:

~~~text
CLI input (interactive, -c, or a script file)
    -> syntax: parse a script with lists, compound commands, and pipelines
    -> shell: evaluate lists, branches, loops, and functions
    -> aliases: expand unquoted command names
    -> expand: construct arguments and redirection targets using session state
    -> streams: connect pipes and apply each stage's redirections
    -> builtins: operate on the session
       OR utilities: list, read, filter, create, copy, move, or remove files
       OR exec: launch a native program
    -> Outcome: continue or exit, with a status
~~~

Interactive input, `-c`, and script files share this flow.
See [the shell walkthrough](shell.md#following-a-command-through-the-code).

`Shell` owns cwd, variables, exported environment, positional arguments,
functions, and last status. `ShellIo` supplies explicit I/O
handles to built-ins and children. `Outcome` distinguishes a command's exit
status from a request to leave the session. Only the executable exits the host
process; the library returns results.

## Dedicated terminal

The dedicated terminal launches the shell executable through ConPTY and
exchanges terminal input/output with it. That boundary also lets it host other
shells and lets native programs use a real console. Terminal rendering and
window dependencies belong only to `winsh-terminal`.

The layout is:

~~~text
Cargo.toml                 Workspace manifest
crates/
  winsh/                   Shell executable and engine library
  winsh-terminal/          Dedicated terminal executable
docs/                      Shared architecture and compatibility notes
~~~

The terminal package owns the window, rendering, terminal screen state, input
events, resizing, and ConPTY session lifecycle. The shell owns parsing,
expansion, navigation, command execution, line editing, and history.

~~~text
Keyboard input -> terminal -> ConPTY -> winsh.exe -> native child
Display        <- terminal <- ConPTY <- shell and child output
~~~

The terminal interprets output into a cell grid, including cursor movement,
colors, and alternate screens. `windows-sys` supplies the native Win32 window,
GDI text renderer, and ConPTY APIs; `vt100` supplies parsing and screen state.
Each title-bar tab owns a ConPTY session, screen, and scrollback. The window
routes keyboard and clipboard input to the active tab and resizes every
session when the window changes size. See [the terminal guide](terminal.md).

Input writes, output reads, and ConPTY control run on separate workers. Output
is parsed directly into bounded screen/scrollback state rather than queued as
an unbounded log. The window thread paints that state and never waits for pipe
I/O. A Windows job object owns the shell's process tree; closing the session
terminates its descendants while output continues draining during ConPTY
teardown. Explicit null startup handles prevent a launching process's redirected
streams from bypassing the pseudoconsole.

## Rules that keep the implementation small

- Preserve quoting and source locations during parsing. Expansion needs to
  distinguish literal text from syntax, even within a single word.
- Keep cwd and environment in explicit shell state. Pass them to child
  processes; never mutate the host process's cwd or environment in the engine.
- Use Rust's process APIs with individual arguments, including for Windows
  batch launchers handled by the standard library.
- Use `PathBuf` and `OsString` at OS boundaries. Keep Bash escaping in the
  parser; document Windows syntax extensions deliberately.
- Give built-ins explicit state and I/O. Pass handles to children so large or
  binary output streams directly; avoid collecting it into strings.
- Stay synchronous for foreground execution. Add dependencies for concrete
  needs; avoid an async runtime, plugin framework, or speculative backend traits.
- Deny unsafe Rust by default. Necessary Windows calls live behind safe wrappers
  in the shell's `platform`/`console` and terminal's `session`/`window` modules,
  with safety comments.

The Windows-only `windows-sys` dependency supplies those API bindings. There is
no shell framework, async runtime, or GUI toolkit dependency.

## Implementation order

**Phase 14 is implemented. Phase 15 is next.** Phases 1–14
all have working implementations. Phase 5 covers a scripting subset, with
remaining work tracked below. The [shell limits](shell.md#current-limits)
and [terminal limits](terminal.md#current-limits) describe current behavior.

1. **Implemented:** parse simple command words with Bash quoting and escaping.
   Preserve syntax for later expansion. See [the syntax notes](syntax.md).
2. **Implemented:** shell state, cd/pwd/exit, literal and home-directory
   expansion, native foreground execution, and an interactive input loop.
   See [the shell guide](shell.md) for the exact supported subset.
3. **Implemented:** minimal dedicated terminal using ConPTY, with presentation
   and terminal-emulation code in its own package. See [terminal.md](terminal.md)
   for the supported subset and remaining terminal improvements.
4. **Implemented:** ordered file/descriptor redirections and streaming foreground
   pipelines. Native stages start before waiting, pipeline built-ins use cloned
   sessions, unused pipe ends close promptly, and child guards kill/reap on host
   failures. See [the supported subset](shell.md#redirections-and-pipelines).
5. **Implemented subset:** script-file input, scalar variables and positional
   parameters, quote-aware expansion, substitutions, pathname patterns, command
   lists, if/for/while/until, groups, and functions. Built-ins support export,
   local variables, source, tests, read, echo, and printf. Fixed fixtures compare
   each language category against Bash. See [the language guide](shell.md#scripts-and-language)
   for exact forms, Windows differences, and advanced Bash features still pending.
6. **Implemented.** The bundled utilities cover directory listings, concatenation,
   recursive text search, and everyday file operations. `mv` handles files and
   directory trees across drives. See [file utilities](shell.md#file-utilities)
   for the supported options and exit statuses.
7. **Implemented:** interactive editing, persistent history, Tab completion,
   background jobs, and foreground control. Each job runs in a separate winsh
   worker. Windows assigns the worker to a kill-on-close job object before
   releasing its command, so pipelines and their descendants can be stopped,
   resumed, or terminated together. See [interactive history](shell.md#interactive-history),
   [Tab completion](shell.md#tab-completion), and [job control](shell.md#background-jobs-and-job-control).
8. **Implemented:** extend the scripting subset with `case` pattern matching
   and `<<` / `<<-` here-documents. Bash comparison fixtures cover pattern
   quoting, fallthrough, delimiter quoting, expansion, and redirection order.
9. **Core scripting controls implemented.** Scripts can use `set -euo pipefail`,
   [look up commands](shell.md#looking-up-a-command) with `type`, `which` and
   `command -v`, parse options with `getopts`, source
   libraries through PATH, retain redirections or end with `exec`, and register
   cleanup and error handlers with `trap`. See the
   [supported forms and Windows signal behavior](shell.md#core-scripting-controls).
10. **Parameter expansion implemented.** Scripts can trim prefixes and suffixes,
    replace patterns, slice strings and positional arguments, change case and
    expand variables indirectly. Nested substitutions keep their own quoting.
    See [parameter transformations](shell.md#parameter-transformations).
11. **Null device, file tests and field splitting implemented.** Shell redirections
    accept `/dev/null` on Windows. File tests cover access, links and terminals.
    Expansions and `read` share IFS separator rules, including mixed delimiters.
    See [file tests and field splitting](shell.md#file-tests-and-field-splitting).
12. **Advanced arithmetic and C-style loops implemented.** Integer expressions
    support assignment, increments, decrements, powers, conditionals, commas
    and recursive scalar evaluation. Arithmetic commands and loop headers use
    the same evaluator. See [arithmetic and C-style loops](shell.md#arithmetic-and-c-style-loops).
13. **Extended conditionals implemented.** Scripts can combine tests inside
    `[[ ... ]]`, match shell patterns or regular expressions, and read captured
    text from `BASH_REMATCH`. See [extended conditionals](shell.md#extended-conditionals).
14. **Arrays and variable declarations implemented.** Scripts can forward
    arguments with spaces and empty entries, use indexed and associative
    arrays, set variable attributes and read records into an array.
    See [arrays and variable declarations](shell.md#arrays-and-variable-declarations).

### Bash and sh compatibility roadmap

The five phases below are planned. Start each phase with regression tests for
the affected scripts. Compare output, error behavior, exit status and filesystem
effects against Bash, and use dash as a second reference for portable scripts.

| Phase | Deliverable | First scripts to check |
| --- | --- | --- |
| 15 | Brace expansion, ANSI-C quoting, backtick substitution, here-strings and the `function` spelling. | Check expansion order, escaped characters and the final newline added by a here-string. |
| 16 | Invocation flags, shell options, built-ins and special variables listed below. | Run scripts with `-ec`, syntax-check with `-n`, trace with `-x` and disable globbing with `set -f`. |
| 17 | Bundle essential Unix path and text utilities, starting with `basename`, `dirname`, `head`, `tail`, `wc`, `cut`, `tr`, `sort`, `uniq` and `mktemp`. | Run a text-processing pipeline on Windows without Unix tools on PATH. |
| 18 | Descriptors above 2, named descriptors, process substitution, standard stream paths and `/dev/fd/N`. | Read from descriptor 3 while preserving stdin and check that consumers receive EOF. |
| 19 | POSIX mode, special built-in error rules and broader conformance testing. | Compare installer, build, configuration and argument-parsing fixtures across Bash, Bash in POSIX mode and dash. |

#### Additional scope for phases 16–18

- **16 — Shell controls.** Support combined startup flags, `set -a`, `set -C`,
  `shopt`, extended globs, `select`, `eval`, `builtin`, `hash`, `time`,
  `disown`, directory stacks, `CDPATH` and `printf` width and precision.
  Track `LINENO`, `BASH_SOURCE`, `FUNCNAME`, `PIPESTATUS`, `BASHPID`, `SHLVL`,
  `RANDOM` and `SECONDS`. Review version reporting so scripts can identify Winsh.
- **17 — Further utilities.** Prioritize `find`, `xargs`, `tee`, `sleep`, `env`,
  `date`, `uname`, `whoami`, `realpath`, `readlink`, `sed` and `awk`.
  Document command precedence where Windows supplies a different utility
  under the same name, particularly `sort` and `find`.
- **18 — Windows integration.** Evaluate `/tmp`, optional drive aliases such
  as `/c/`, shebang dispatch, script lookup and native CRLF handling.
  Document permission, `umask` and signal differences. Preserve literal
  arguments passed to native programs.

### Verification

Test behavior at the lowest useful level: pure parser tests, engine tests with
explicit state and I/O, and Windows integration tests for processes and
filesystem behavior. Bash is a development reference, not a runtime dependency.
