# The working shell

The shell implements scripts, navigation, redirections, streaming pipelines,
background jobs, and foreground job control. It is a supported subset of Bash, with Windows
paths and programs.

## Using the manual

Type `help` at the prompt for a short tour. The [default winshrc](../crates/winsh/winshrc)
prints a reminder when loaded with terminal output. Edit or remove the welcome
block in your own `winshrc` to change or hide it. Existing profiles are preserved.
The manual ships inside the shell and works offline. Use `man [COMMAND]`
with a command or topic name. For example, `man ls` explains how
to list files and directories.

~~~sh
help --all             # List names and summaries
man -k file            # Search names and summaries, ignoring case
man -k alias           # Find commands for inspecting and managing shortcuts
man grep               # Read supported options and examples
help prompt            # Understand the Git indicators
man winshrc            # Customize the welcome message, prompt and aliases
man settings.json      # Change fonts, suggestions and new tab behavior on Windows
man pipelines          # Connect commands and redirect output
man terminal           # Explore winsh-terminal on Windows
~~~

`help` and `man` accept the same arguments. Try typing `man pro` and pressing
Tab to complete `prompt`. Pages cover the built-ins and utilities in this
build. Aliases, functions and external programs have no separate pages.
To inspect a shortcut, run `alias NAME`. For other ways to check what
will run, see [Looking up a command](#looking-up-a-command).

Output can be piped or redirected like any other built-in. A successful
lookup returns 0. An unknown topic or empty search result returns 1, and
invalid usage returns 2. Diagnostics go to stderr.

## Looking up a command

| Question | Command | Result |
| --- | --- | --- |
| What is this alias set to? | `alias ll` | A definition you can paste into `winshrc`. |
| What aliases have I defined? | `alias` | All aliases in the current session. |
| What will run when I type this name? | `type ls` | An explanation of the first match. |
| What else has the same name? | `type -a ls` | All matches in lookup order, including the bundled utility. |
| Where is the external program? | `which git` | The first matching file. Use `which -a git` for all matching files. |
| Can a script use this name? | `command -v git` | The resolved name, alias definition or path, with status 0 on success. |

For example, define a shortcut and inspect it without running it.

~~~sh
alias ll='ls -A'
alias ll      # Prints alias ll='ls -A'
type ll       # Prints ll is aliased to 'ls -A'
type -t ll    # Prints alias
~~~

`which ll` searches for an external file named `ll`. It skips the alias
and does not follow it to `ls`. If the alias is the only match, `which ll`
prints nothing and returns 1. If a file shares the name, `which ll` prints
its path. See [Windows program lookup](#native-programs-and-io) for the
extension search order and [Core scripting controls](#core-scripting-controls)
for flags and exit statuses.

### PowerShell fallback on Windows

At an interactive prompt, winsh checks Windows PowerShell last. Your aliases,
functions, builtins, bundled utilities and programs on PATH keep priority.
For example, `cat` stays a winsh utility and `curl.exe` wins over PowerShell's
`curl` alias. PowerShell names are case-insensitive.

~~~sh
type irm                                  # irm is PowerShell Invoke-RestMethod
type -t iex                               # powershell
Get-Date | Select-Object -ExpandProperty Year
set +o powershell                         # Disable fallback
set -o powershell                         # Enable it again
~~~

Put `set +o powershell` in `winshrc` to disable it at startup. Scripts,
`-c` and piped input start with fallback off. Sourced files skip fallback.
`command -v` sees available PowerShell commands. `which` only reports files.

On first fallback, winsh checks cmdlets and aliases in the core PowerShell
session and the Utility, Management, Security and Host modules. Only when a
name is missing does winsh scan installed modules for additional cmdlets,
such as DISM's `Enable-WindowsOptionalFeature`. PowerShell loads the module
when you run the cmdlet.
Winsh caches names per process, so restart winsh after installing a module.
Job workers have separate caches. Each invocation starts a fresh session
without profiles and keeps winsh's current privileges.

Foreground PowerShell commands and PowerShell-only pipelines can ask for
input in an interactive winsh session. For example, try `Read-Host -Prompt Name`.
Winsh disables prompts when standard input or output is off the terminal,
in background jobs, during command discovery, and in noninteractive sessions.

Winsh parses quotes, expands arguments and handles redirection. A simple
`|` pipeline with literal PowerShell command names and optional final output
redirection runs in one PowerShell session, preserving objects. Mixed
pipelines pass text. Use `powershell.exe -Command '...'` for PowerShell
syntax such as script blocks. Review downloaded scripts before using
`iex`, which executes its input as code.

## Running commands

Run `cargo run` to start an interactive session, or `cargo run -- -c 'pwd'`
from PowerShell to execute a command string. Run a script with
`cargo run -- examples/greet.sh Carter`. A release build produces
`target/release/winsh.exe`.

The dedicated window is available with `cargo build --workspace` followed by
`cargo run -p winsh-terminal`; see [the terminal guide](terminal.md).

~~~sh
pwd
cd crates/winsh/src
cd ..
cd 'C:\Program Files'
cd -
cd ~
rustc --version
exit
~~~

Commands support spaces in quoted arguments, empty quoted arguments, escapes,
comments, and Unicode. Native programs receive arguments individually after
quote removal. For example, `program.exe 'hello world' ''` receives two
arguments, the second empty. Programs with custom Windows command-line parsing
may interpret their argument text differently from programs using the usual
Windows C runtime rules.

Winsh accepts a PowerShell-style call operator (`&`) before a command name.
This example launches Open WebUI from your Windows user profile.

~~~sh
& "$env:USERPROFILE\open-webui\Scripts\open-webui.exe" serve
~~~

The leading `&` keeps the expanded command name together even if it contains
spaces. Supply arguments separately using the usual winsh quoting rules.
The command runs in the foreground unless you append a trailing `&`.

`$env:NAME` and `${env:NAME}` read the session's exported environment.
Use double quotes for paths that contain backslashes and expand variables.
Single quotes keep the dollar sign literal. To expand a shell variable named
`env` followed by a literal colon and text, write `${env}:text`.

On Windows, winsh sets and exports `HOME` from `USERPROFILE` at startup
if `HOME` is unset. An inherited `HOME` takes precedence.

PowerShell-style scalar assignments also work, with optional spaces around
`=` or `+=`. They set the same shell variables as Bash-style `name=value`.

~~~sh
$codexCli = "$env:LOCALAPPDATA\Microsoft\WinGet\Links\codex.exe"
& "$codexCli"
$greeting = 'Hello'
$greeting += ' world'
~~~

Targets accept `$name` or `${name}`, using letters, digits and underscores,
with a letter or underscore first. Supply one value using winsh quoting and
expansion rules; empty values need `''` or `""`. A newline after the assignment
operator continues the value on the next line. Use `$(commands)` to capture
command output. These are shell scalar assignments; use `export name` to pass
them to child processes. PowerShell expressions and `$env:NAME` assignment
targets are not supported.

Unclosed quotes, trailing operators, and unfinished compound commands request another
input line using the `> ` prompt. On Windows, Ctrl+C cancels pending input or
interrupts the foreground job. At the prompt, `exit` leaves the shell and
Ctrl+Z provides console end-of-input.

Redirected standard input reads commands without prompts. Native children inherit
stdin and can consume the bytes after their command line; the input reader
deliberately avoids reading those bytes ahead.

The input loop accepts UTF-8 redirected source and normalizes CRLF to LF.
Interactive Windows input is decoded from the console's UTF-16. Command strings
passed through `-c` are preserved as supplied.

## Updating Winsh

Run `update` in a Windows winsh prompt. It checks the 100 most recent
[GitHub releases](https://github.com/carterghill/winsh/releases) using
Windows' `curl.exe` and installs the newest stable version without asking
for confirmation. Winsh downloads the shell and terminal
for its build architecture (AMD64 or ARM64), checks both sizes and SHA-256
digests against GitHub's release metadata, then replaces the executables
beside each other in the current installation. The directory must be writable.

The current tab switches to the new shell at the next prompt, keeping your
directory, variables, functions, aliases and saved history. Run `version`
to see which shell is running. If the tab has jobs, it keeps its current
shell until the job list is empty. Use `wait` to collect finished jobs.
Other tabs keep running undisturbed. New tabs use the new shell immediately.
The terminal interface updates when you next open a window.

For copies installed with Setup, the new shell checks whether the installer
has changed. If needed, it silently refreshes the uninstaller, PATH, shortcut
and license files using Setup embedded in the verified shell. This works
when updating from 0.1.5 and requires no separate download. It leaves open
tabs running and never enables sign-in scripts. Open a new PowerShell window
from Start to pick up a newly added PATH entry.

If the tab closes before switching shells, the next interactive launch
performs the check. If Setup fails, Winsh reports the problem, keeps the
updated shell usable and retries on the next interactive launch. Portable
copies and development builds skip this step.

Redirecting input or output makes `update` check only. The command returns
0 on a successful check or installation. A failed check, download,
verification or installation returns 1. Invalid arguments return 2.

## Installing Windows packages

Use `pkg install python3` in a Windows winsh prompt or script. Winsh uses
WinGet to install the official Python install manager from the Microsoft Store
if `pymanager.exe` is missing from PATH. It then runs `pymanager.exe install 3`
to install the interpreter. Check the result with `python3 --version`.
[Python on Windows](https://docs.python.org/3/using/windows.html#installing-runtimes)

For other packages, pass the name, moniker, or package ID. Quote names
containing spaces.

~~~sh
pkg install lazygit
pkg install blender
pkg install agy
pkg install Google.AntigravityCLI
pkg install Git.Git
~~~

At the console, `pkg install` uses `winget search` to find packages by name,
ID, command, or tag. A unique exact ID or a sole result with an exact name
installs directly. Otherwise, use ↑ and ↓ to highlight a result and Enter to
install its exact ID from the displayed source. Esc or Ctrl+C cancels with
status 130.

For example, search for `agy` or `antigravity` and choose
`Google.AntigravityCLI` for the command-line tool. `Google.Antigravity`
is the desktop app.

With redirected input or output, winsh passes the query straight to WinGet.
If WinGet reports several matches in a script, use a more specific package ID.
WinGet handles license prompts and any required elevation.
An interactive winsh session picks up directories from the Windows user and
system PATH at startup. After a foreground `pkg install`, winsh appends newly
registered directories to the session PATH so you can run the tool immediately.
If winsh cannot find `winget.exe`, install or update Microsoft's App Installer
and check `winget --version`. [Microsoft's WinGet guide](https://learn.microsoft.com/en-us/windows/package-manager/winget/)

## IP address lookup

On Windows, `ip --local` prints the IPv4 and IPv6 addresses of active adapters
on one line, separated by spaces. It reads them directly from Windows and
works offline. Like `hostname -I`, it skips loopback and IPv6 link-local
addresses. VPN and virtual adapters can contribute additional addresses.

Run `ip` to print each address on its own line. Bold labels identify local
IPv4 and IPv6 addresses, followed by the public IPv4 or IPv6 address seen
by ipify. Redirected output uses the same labels in plain text.
Winsh uses `curl.exe` to make an HTTPS request to `api64.ipify.org` with a
five-second timeout. The public address can belong to your router, VPN, or
proxy. If either lookup fails, winsh prints the available result, reports the
failure on stderr, and returns status 1. [ipify API](https://www.ipify.org/)

## Windows sign-in scripts

Use `startup` to run scripts when you sign in to Windows. Opening a terminal
or tab only loads your interactive `winshrc`. Installation leaves sign-in off.
Enabling it requires `winsh.exe` and `winsh-terminal.exe` in the same directory.
Use a stable installation path since Windows stores the full launcher path.

~~~sh
startup edit
startup run
startup enable
startup
~~~

`startup edit` creates a commented starter at
`%APPDATA%\winsh\startup\startup.sh` if needed. It uses the same editor
as `winsh --edit-winshrc`. Save and close the editor
before enabling. If your editor returns immediately, use `startup review`
after saving changes to an enabled script.

Try this in the default script. It prints the working directory to the log.

~~~sh
printf 'Starting in %s\n' "$PWD"
~~~

| Command | Behavior |
| --- | --- |
| `startup` or `startup list` | Show the Windows launcher registration, paths, approval states and last results. |
| `startup add` | Name a new script, write it in your editor and review it for sign-in. |
| `startup add ~/scripts/backup.sh` | Review the file and approve it in place as `backup`. |
| `startup edit [NAME]` | Open the file. If an enabled script changes, offer to review it on editor exit. |
| `startup enable [NAME]` | Review and approve a script for sign-in. |
| `startup review [NAME]` | Show the previous and current text and ask whether to enable the current version. |
| `startup run [NAME]` | Run now and wait for completion. Works on disabled scripts and the unregistered default. Changed registered files require review first. |
| `startup log [NAME]` | Show the last run's status and up to 64 KiB of recent output and errors. |
| `startup disable [NAME]` | Skip future launches while keeping the entry. |
| `startup disable --all` | Disable every entry and remove the sign-in launcher. |
| `startup remove [NAME]` | Forget the entry and keep the script on disk. |

With `startup add`, enter a filename such as `backup` or `backup.sh`.
Winsh opens `%APPDATA%\winsh\startup\backup.sh` in your editor.
Save and quit (`:wq` in Vim) to review the script. If startup is off, the prompt
asks to enable it and run this script at sign-in. Pressing Enter declines
and leaves the saved file unregistered. Use
`startup add "$APPDATA/winsh/startup/backup.sh"` to review it later.
Quit without saving (`:q!` in Vim) to cancel creation.

Omit `NAME` for the default script. Added scripts use the lowercase file
name without `.sh`. Quote names containing spaces. Names must be unique,
and `default` is reserved. Use UTF-8 scripts up to 1 MiB.

Winsh asks for confirmation in a terminal before enabling a script. It
never scans a folder for scripts to execute. It stores the approved source,
SHA-256 digest and absolute path in `%APPDATA%\winsh\startup.json`. Each worker
checks the current file and executes the checked contents. Missing, unreadable
and changed files are skipped. Review commands, sourced files and dependencies
yourself. They can change independently. Anyone able to rewrite the approval
file as your user can also change what runs. Avoid secrets in scripts and
output. The latest log for each script is under `%APPDATA%\winsh\startup\logs`
and can grow for the lifetime of the process.

One per-user Windows Run entry named `WinshStartup` launches the workers
without opening a terminal or asking for administrator rights. Each starts
independently in `%USERPROFILE%` with no interactive input or `winshrc`.
Programs can open their own windows. Use `cd` or absolute paths. There is no
ordering guarantee between scripts. The worker waits for background jobs
started with `&` and records the script's exit status. A running instance
prevents overlapping runs of the same name. Disabling or removing an entry
leaves running programs alone. Removing or disabling the last enabled entry
removes the launcher. Uninstalling also removes this installation's launcher.

## Aliases and startup configuration

Interactive Winsh sessions start with this alias for the bundled `ls` utility.

~~~sh
alias ls='ls --color --icons --directories-first'
~~~

Winsh then reads `%APPDATA%\winsh\winshrc` on Windows. On Unix it reads
`$XDG_CONFIG_HOME/winsh/winshrc`, defaulting to `~/.config/winsh/winshrc`.
On first interactive launch, Winsh creates the directory and a UTF-8
startup file with two prompt examples. It preserves existing startup files.
You can also add aliases, functions, and exports here.
Scripts, `winsh -c`, and piped input start with an empty alias table.

If a broken `winshrc` keeps you from reaching the prompt, run `winsh --no-rc`
from PowerShell or another terminal. Winsh skips reading or creating the file
for that session. Run `winsh --edit-winshrc`
at the recovery prompt, save your changes, then start Winsh normally.

Use `winsh --edit-winshrc`, `winsh --edit-settings` or `winsh --edit-keymap`
to open `winshrc`, `settings.json` or `keymap.json`. Winsh creates missing
files from the bundled defaults and leaves existing contents intact.
If `winsh` is missing from `PATH`, the shell uses its own executable.

New profiles default to Vim and preserve an inherited `EDITOR`. To choose
Nano manually and offer Notepad as a fallback on Windows, add these lines
to `winshrc`.

~~~sh
export EDITOR=nano
export VISUAL=notepad.exe
~~~

Each value is an executable name or path without arguments. If `EDITOR` is
empty, missing or fails to launch, the terminal offers Vim and Nano.
On Windows, choosing a missing editor runs `pkg install vim` or
`pkg install nano`. Winsh checks PATH again before saving. Press Enter
to cancel or choose an available `VISUAL` for one edit without saving a choice.
Without an interactive terminal, Winsh tries `VISUAL` and skips setup.

Choosing Vim or Nano appends its `export EDITOR=...` line to `winshrc` and
runs `source` on the file before opening the editor. This runs all startup
commands again. From a Winsh prompt the choice takes effect in that session.
From another shell, only the Winsh process and future Winsh sessions see it.
Ordinary edits do not automatically reload the file.

~~~sh
alias ll='ls -A'          # Define or replace a shortcut in this session
alias ll                  # Print its definition
alias                     # List definitions in reusable shell syntax
ll 'my folder'            # Pass an additional argument, preserving its spaces
\ls -1                    # Bypass the ls alias for one invocation
unalias ls                # Put this in winshrc to disable the shipped alias
~~~

An alias expands the unquoted command name to a command and optional arguments.
Each name expands once in a chain, so `ls` can refer to itself. Quoting in the
replacement controls variable expansion and argument boundaries at invocation.
Aliases work in pipelines, with redirection, and in subshells. Use a shell
function for a shortcut whose body contains multiple commands. `unalias -a`
clears the session's alias table.

Use `alias ll ls` to inspect several names at once. Each missing name
produces a diagnostic and sets the final status to 1. To remove a shortcut,
run `unalias ll`, then use `type ll` to check what still resolves.
To keep the change across sessions, update `winshrc`.

## Restoring default settings

Choose the command for the file you want to restore in `%APPDATA%\winsh`.

| Command | What it resets |
| --- | --- |
| `winsh --reset-settings` | `settings.json`, including autosuggestions, font size, zoom and search shortcuts, and the new tab folder |
| `winsh --reset-keymap` | Explicit shortcut bindings in `keymap.json` |
| `winsh --reset-all` | Both JSON files, leaving `winshrc` and command history intact |

Bindings in `keymap.json` take priority over shortcuts in `settings.json`.
If you customized shortcuts in both files, use `winsh --reset-all` to restore
all defaults.

Winsh creates missing files and saves each existing file under a unique
`.bak` name in the same folder. To undo a reset, copy the backup from the
path Winsh printed over the corresponding JSON file. Open terminal windows
reload saved changes automatically. See [Terminal settings](terminal.md#terminal-settings)
for the default values.

## Custom prompts

The default Powerline-style prompt connects a light OS badge, a teal directory,
and a Git segment with chevrons. The path starts with `~` under your
home directory and highlights the current folder in bold. Inside a repository
the Git segment shows the current branch or the short commit ID for a detached HEAD.
With Git on your PATH, the prompt checks the working tree. The segment is
green when clean and turns amber for local changes. For example, `main +1 !2 ?1`
means one staged change, two unstaged changes, and one untracked entry. An
untracked directory counts as one entry. Conflicted paths appear separately as
`~N`. If the branch tracks an upstream, `↑N` and `↓N` show commits ahead and
behind the locally known upstream.

If Git takes longer than 250 ms, the prompt shows the branch with `…` in
place of the counts. You can start typing immediately. When Git finishes,
the line editor updates the active prompt once, keeping the cursor at the
same point in your command even if the input wraps onto another line.
Submitting or cancelling the command discards any late result. Each tab
runs one scan at a time and keeps only the newest waiting request.

In a basic console without line editing, the prompt keeps the placeholder
and waits at least 10 seconds before retrying in that repository.

The [starter winshrc](../crates/winsh/winshrc) defines the colors and icons in
`winsh_powerline` and includes the original full-path `$` prompt as a commented option.
To switch, comment out the active line and uncomment the other. An existing
profile without a prompt definition continues to use the full-path prompt.

The `winsh_prompt_info` builtin fills the function’s local `prompt_os`,
`prompt_parent`, `prompt_folder`, and `prompt_branch` variables. Their values
are escaped for use in a zsh prompt. `prompt_branch` is empty outside a repository.
The builtin also sets `prompt_git_changes` and `prompt_git_tracking`. Each is
empty when there are no indicators and otherwise starts with a space so it can
be appended directly to the branch name.

Set `PROMPT` or `PS1` to change the primary prompt.
`PROMPT2` and `PS2` control the continuation prompt.
Assignments made interactively take effect at the next prompt. To load edits
to the file in an open Windows session, run `source "$APPDATA/winsh/winshrc"`.

| Zsh escape | Displays |
| --- | --- |
| `%n`, `%m`, `%M` | User, short hostname, or full hostname. |
| `%d`, `%/`, `%~` | Working directory. `%~` abbreviates the home directory to `~`. `%1~` shows the current folder. |
| `%#`, `%%` | Prompt symbol (`%`, or `#` when elevated) or a literal percent sign. |
| `%?`, `%(?.yes.no)` | Previous command's exit status, or text selected by whether it succeeded. |
| `%T`, `%*`, `%D{%Y-%m-%d}` | Local time, time with seconds, or a formatted date. |
| `%F{cyan}…%f`, `%K{blue}…%k` | Foreground and background colors. Named, 0–255 indexed, and `#rrggbb` colors are supported. |
| `%B…%b`, `%U…%u`, `%S…%s` | Bold, underline, and reverse video. |

The starter enables `setopt PROMPT_SUBST`. Use single quotes around a
template to defer variables, arithmetic, and `$(command)` until the next
prompt. This example includes the previous command's exit status after a failure.

~~~sh
setopt PROMPT_SUBST
status_marker() { printf '[exit %s]' "$?"; }
PROMPT='%1~ %(?..$(status_marker) )%# '
~~~

Winsh expands substitutions before percent escapes. A shell function named
`precmd` runs before each new primary prompt and can update `PROMPT`
in the current shell. Both mechanisms preserve the previous command's status.
Prompt functions use Winsh shell syntax. Zsh plugin frameworks, right-hand
prompts, and prompt truncation are outside the supported subset.

## Interactive history

As you type, Winsh shows the rest of the most recent command that starts with
your input in faint gray. Press → at the end of the line to accept the whole
suggestion. Press Enter to run the text you’ve accepted or typed.
To turn off previews, set `shell.autosuggestions` to `false` in
`settings.json`. [Terminal settings](terminal.md#terminal-settings)

At the prompt, press ↑ to recall a command, edit it, and press Enter to run it.
Press ↓ to move forward through history and return to the line you were typing.
Multiline commands are stored as single entries. Winsh skips blank commands
and input canceled with Ctrl+C.

| Command | Behavior |
| --- | --- |
| `history` | List this session's commands with line numbers, oldest first. |
| `history 10` | Show the ten most recent entries with their original numbers. |
| `history -c` | Clear this session's list, recall and suggestions, and empty the saved history file. Other open tabs retain their in-memory lists. |
| `clear` or `cls` | Clear the visible screen and move the cursor to the top left. History and terminal scrollback are separate and remain available. |

**To keep a command out of history, type a space before it.** With the
default `HISTCONTROL=ignoreboth`, the second command below runs without
entering the history file, Up-arrow recall, or autosuggestions.

~~~sh
echo saved
 echo skipped
~~~

The space must be the first character of the first line. It covers the
whole command, including continuation lines. This controls winsh history
only. The command can still appear on screen, in scrollback, in process
arguments, or in logs kept by other programs.

Winsh supports these Bash `HISTCONTROL` settings. Set one in `winshrc` to
change the default, or at the prompt to affect subsequent commands.

| Value | What winsh skips |
| --- | --- |
| `ignorespace` | Commands starting with a space. |
| `ignoredups` | Commands identical to the last saved entry. |
| `ignoreboth` or `ignorespace:ignoredups` | Both of the above. |
| Empty or unset | Neither filter applies. |

Winsh saves each accepted command before running it, so closing the terminal
or restarting it with `dev.cmd` keeps the last command. New sessions load up to
1,000 entries from `%LOCALAPPDATA%\winsh\history` on Windows. Set
`WINSH_HISTORY_FILE` in the launching environment to use a different file.
An empty value keeps history in memory for that session. Scripts, `winsh -c`,
and piped input do not load or save interactive history. Winsh uses basic
console input when output is redirected or the terminal advertises limited
editing support (such as `TERM=dumb`). Basic console input keeps an in-memory
list. History navigation requires the interactive editor.

## Tab completion

Press Tab to complete a command or path at the cursor. If several names match,
the first Tab inserts their shared prefix. Press Tab again to list the choices.
For example, from the repository root, type `cd crat` and press Tab to get
`cd crates/`. Keep typing to complete a path inside that directory.

At the start of a command or pipeline stage, Tab finds built-ins, bundled
utilities, aliases, shell functions, and executables on the session's PATH. On Windows
it offers `.exe`, `.com`, and `.sh` files. Use `./` to complete a program in
the current directory. Arguments and file redirections complete paths relative
to the shell's current directory. After `cd` or Windows `open`, Tab offers only
directories.

Completion handles literal paths, including `~/`, quoted names, and spaces.
It leaves variable and command substitutions for execution when you press Enter.

## Built-ins and paths

| Command | Current behavior |
| --- | --- |
| `pwd` | Print the session's logical directory. |
| `pwd -P` | Print its physical, canonical path. |
| `cd directory` | Change the session directory; `-L` is the default. |
| `cd -P directory` | Resolve directory links before processing parent-directory steps. |
| `cd` | Go to HOME, falling back to USERPROFILE on Windows. |
| `cd -` | Switch to OLDPWD and print the new directory. |
| `cd -- -name` | Treat a leading dash as part of the directory name. |
| `open [--] [directory]` | Show the given directory or the current one in Windows File Explorer. The shell stays in its current directory. |
| `exit` | Leave with the last command's status. |
| `exit number` | Leave with a signed integer reduced modulo 256. |

Winsh launches Rust Explorer directly when WinRust's
`HKCU\Software\rs-shell\ReplaceExplorer` DWORD is `1` and the Program Files
folder contains `rust-explorer\rust-explorer.exe`. Winsh checks both each
time you run `open`. If either check fails or the program can't start,
`open` falls back to Windows File Explorer.

`cd` and `pwd` accept `-L`, `-P`, and `--`. The last L/P option wins.
Successful cd updates PWD and OLDPWD in the session environment. Failed cd
preserves them. An empty quoted cd operand leaves the directory unchanged;
extra pwd operands are ignored. Directory-link ordering follows the
[Bash cd reference](https://www.gnu.org/s/bash/manual/html_node/Bourne-Shell-Builtins.html).
Physical Windows paths may include the native `\\?\` prefix.

Bare `~` and leading `~/` expand to the home directory. Quoted or escaped tildes
are literal. Named-user forms such as `~carter` are not supported.

Use forward slashes or single-quote backslashes in Windows paths. Unquoted
`C:\temp` follows Bash escaping and becomes `C:temp`. Drive-relative paths such
as `C:folder` are unsupported; use `C:/folder`. There is no Unix mount-path
translation such as mapping `/c` to `C:/`.

## Native programs and I/O

Bare program names are searched in the session's PATH. Relative PATH entries
are relative to the session's current directory. The current directory is
searched only when PATH includes it; otherwise use `./program.exe`. An omitted
`.exe` suffix is supported on Windows, including `./my.tool` for `my.tool.exe`.

Programs inherit the session environment, directory, and standard I/O handles.
Their stdout and stderr stay separate unless explicitly merged, and output is streamed without buffering
the whole result in winsh. Native Windows exit codes retain all 32 bits.

On Windows an extensionless name tries `.exe`, `.cmd`, then `.bat` in each
PATH directory before the exact name. This selects Windows launchers such as
`npm.cmd` when a Unix shim named `npm` is installed beside them. Explicit
`.cmd` and `.bat` paths also run. Custom PATHEXT and file associations are
not used.
`dir` and similar commands supplied by cmd are not native executables.
The script built-ins are described below.

| Status | Meaning |
| --- | --- |
| 0 | Successful built-in, or successful child. |
| 1 | Built-in operation, output write, or redirection failure. |
| 2 | Invalid syntax, unsupported expansion, or command usage. |
| 126 | A program was found but could not be executed. |
| 127 | Command lookup failure, or an unbound parameter at the top level of `-c` under `set -u`. |
| 130 | Cancelled input or Windows STATUS_CONTROL_C_EXIT from a child. |

Other native statuses pass through unchanged. A nonzero command status does not
end the input loop. Blank lines and comments preserve the previous status.
Invalid numeric exit arguments terminate with 2; extra arguments after a valid
number report 1 and keep the input loop running. This last behavior currently
also applies to redirected input, unlike Bash's noninteractive exit handling.

## Background jobs and job control

End a command, pipeline, or `&&`/`||` list with `&` to start it in the background.
The prompt prints the job number and worker PID. For example, try this in winsh
and press Ctrl+Z after `fg` to stop the job and get the prompt back.

~~~sh
powershell.exe -NoProfile -Command 'Start-Sleep 60' &
jobs
fg %1
~~~

| Command or key | Effect |
| --- | --- |
| `jobs` | List job numbers, PIDs, commands, and running, stopped, or completed status. |
| Ctrl+Z in the dedicated terminal | Stop the foreground job, including native pipeline stages and descendants. At the shell prompt this key still signals EOF. |
| `stop %1` | Pause a particular job. |
| `bg %1` | Resume it in the background. |
| `fg %1` | Give it the foreground and wait for it. A stopped job resumes. |
| Ctrl+C during `fg` | Interrupt the foreground job tree and return status 130. |
| `kill %1` | Terminate the job tree. The default Windows exit status is 143. |
| `wait %1` or `wait "$!"` | Collect a job's exit status. With no arguments, wait for the running jobs. |

`fg`, `bg`, and `stop` default to the current job. Use `%+` or `%%` for the
current job, `%-` for the previous one, and `%N` for a numbered job. A bare
number selects a worker PID owned by this shell. `$!` holds the most recent
background PID. `kill` also accepts `-STOP`, `-CONT`, `-INT`, `-TERM`, and
`-KILL`. Windows applies these operations to the whole job object. In other
Windows console hosts, append `&` to the command and use `stop %1` to pause it.

An asynchronous list starts with status 0 and runs with a copy of the launching
shell's directory, variables, functions, and positional arguments. Its changes
stay in that job. `wait` and `fg` return the pipeline or list's final status.
A stop returns 148. The shell reports completion before the next prompt and
retains recent exit statuses until collected. Exiting winsh cleans up its jobs.

On Windows, applications can explicitly detach their own background processes,
such as a Codex background server. These processes can outlive the launching job
and terminal; they are not shell background jobs listed or controlled by `jobs`.

On Windows, a background job launched at the prompt gets a private input pipe.
The bundled `cat`, `grep`, `head`, `tail`, `wc` and `tee` commands also use this pipe when launched directly
to read keyboard input. The shell forwards lines to the pipe while the job is
in the foreground. Ctrl+D on an empty line closes it. In scripts, background
input defaults to EOF. Explicit file and pipe redirections take precedence.
Native Windows programs launched in the foreground can read the console
directly. Resume those keyboard readers with `fg` because they share the
console input buffer with the prompt.

## Disk space

On Windows, `df [OPTION ...] [FILE ...]` reports the size, used space,
available space, percentage used, and mount path for each filesystem. With
file or directory operands, it reports the containing volume for each operand
in order. With no operands, it lists accessible mounted volumes, including
mapped drives. Run `df --help` for long option names.

| Option | Behavior |
| --- | --- |
| `-a` | Include additional mount paths, volumes without mount paths, and unavailable drives. Unknown values appear as `-`. |
| `-h`, `-H` | Scale values in powers of 1024 or 1000 respectively. |
| `-B SIZE`, `-k`, `-m` | Select a fixed unit. Use `-B1` for integer bytes. The default is 1024-byte blocks. |
| `-P` | Use POSIX headings and one data line per volume. |
| `-T`, `-t TYPE`, `-x TYPE` | Show filesystem types, include a type, or exclude a type. Type matching is case-insensitive. |
| `-l`, `--total` | Restrict the report to local volumes, or append a total. Automatic listings count each volume once across its mount aliases. Explicit file operands each contribute to the total. |
| `--output[=FIELDS]` | Select columns in the supplied order. Fields include `source,fstype,size,used,avail,pcent,file,target`. Inode fields contain `-`. |

The `target` field is a Windows path. A drive root prints as `C:/`. A volume
with no mount path prints its native volume GUID path. The `source` field
identifies a volume by a drive root when available or by a volume GUID path.
For network shares, the share path or mapped drive can serve as the source.
To pass paths between commands, select one column, consume the heading, and
read a whole line at a time so spaces and backslashes survive.

~~~sh
df -a --output=target | {
    read -r heading
    while IFS= read -r path; do
        if [ -d "$path" ]; then df -h -- "$path"; fi
    done
}
~~~

`df` returns status 1 for invalid options, failed file operands, or an empty
selection. Successful operands still produce rows when another operand fails.
Windows inode counts and the `-i` option are unsupported.

## Disks and partitions

On Windows, `lsblk` shows disks and optical drives, their partition sizes,
and any drive letters or mounted directories. A partition with an empty mount
column has no reported mount point. Names use the Windows disk and partition
numbers. For example, `disk0p3` means partition 3 of disk 0. You can select a
disk or partition by its printed name, its device path, or a volume mount point.

~~~sh
lsblk -f
lsblk -no PKNAME C:/
lsblk -Jb -o NAME,TYPE,SIZE,MOUNTPOINTS
~~~

| Option | Behavior |
| --- | --- |
| `-f` | Show filesystem type, label, Windows volume GUID (`UUID`), available space, usage percentage and mount points. |
| `-a`, `-d`, `-l` | Include empty removable devices, omit children, or flatten the tree, respectively. |
| `-b`, `-p`, `-n` | Print sizes in bytes, use native device paths for names, or omit headings. |
| `-o LIST` | Choose columns in order. Use `-o +MODEL` to append the hardware model or `--list-columns` to see available fields. |
| `-J` | Emit JSON with a `blockdevices` array. Including `NAME` enables nested `children` unless `-l` is set. Mount points are arrays, and byte sizes are numbers with `-b`. |
| `-t`, `-D` | Show logical and physical sector sizes, or Windows TRIM status. Unavailable properties are blank in text and null in JSON. |

For scripts, `lsblk -dn -o NAME` prints one top-level name per line that can
be passed back to `lsblk`. Use `MOUNTPOINT` for a path to pass to `df`, and
`MOUNTPOINTS` for every mount path. `PATH` identifies the device itself.
The tree follows disk layouts and local volume associations exposed by Windows.
A driver that withholds its layout can limit which partitions are visible.
The tree does not describe the physical members of Storage Spaces or spanned volumes.
An unknown operand produces a diagnostic and status 32 if none matched, or
64 if some matched. Invalid options and discovery errors return status 1.

## Local volume mounts

On Windows, these commands work with drive letters and directory mount
points for local volumes. Relative paths resolve against the winsh session's
working directory.

| Command | Behavior |
| --- | --- |
| `findmnt` | List each registered local mount path. The default columns are TARGET, SOURCE and FSTYPE. |
| `findmnt -T PATH` | Show the mount containing an existing file or directory. |
| `findmnt -M TARGET` | Match an exact drive root or mounted folder. An ordinary subdirectory gives status 1 and no rows. |
| `findmnt -n -o SOURCE,TARGET,FSTYPE` | Omit the heading and choose columns in order. Fields are tab-separated. A single path column prints one unpadded path per line. |
| `mount` | List local volumes and their mount paths. |
| `mount SOURCE TARGET` | Give a local volume an unused drive letter or mount it in an existing empty NTFS folder. SOURCE accepts a volume GUID path from `findmnt`, an existing mount path, a device name or path from `lsblk`, or `UUID=` followed by the GUID from `lsblk -f`. For a partitioned disk, choose the partition containing the filesystem. |
| `umount TARGET` | Remove that specific drive letter or folder mount. Windows preserves the underlying folder and the volume's other mount paths. |
| `mountpoint -q PATH` | Quietly return 0 for an exact local mount point, 32 for an existing ordinary path, or 1 for a missing path or lookup error. Omit `-q` to print the result. |

Given a local volume already mounted at `E:/` and an empty folder named
`C:/mnt/archive`, this winsh script adds a second access path, reports its
source, then removes the new path.

~~~sh
source=$(findmnt -n -o SOURCE -M E:/) || exit 1
target='C:/mnt/archive'
mount -- "$source" "$target" || exit 1
findmnt -n -o SOURCE,TARGET -M "$target"
umount -- "$target"
~~~

Windows enforces mount permissions and may require an elevated terminal.
Linux-specific requests such as `mount -a`, `--bind`, and `-o ro` return errors.

## Disk usage, volume IDs and images

| Windows utility | Examples |
| --- | --- |
| `du` | `du -sh .` reports a directory total. `du -h --max-depth=1 .` reports immediate subdirectory totals and the overall total. `-a` includes individual files. The depth limit affects what is printed, while deeper files still count toward totals. |
| `blkid` | `blkid -L 'Backup Disk'` and `blkid -U "$uuid"` print a volume GUID path accepted by `mount`, `findmnt -T`, and `lsblk`. `blkid -s UUID -o value DEVICE` prints the same UUID as `lsblk -f`. |
| `diskimage` | `diskimage attach IMAGE` attaches an ISO, VHD, or VHDX read-only without requesting a drive letter. `diskimage path IMAGE` retrieves its Windows device path in a later command or shell session. `diskimage detach IMAGE` disconnects the image. |

`du` prints a size and a path separated by a tab. It measures allocated bytes
in 1024-byte blocks by default. `-B1` shows allocated bytes and
`--apparent-size -B1` (or `-b`) shows logical file lengths. Multiple hard
links count once per invocation. Registered volume mounts are traversed by
default. Use `-x` to stay on the operand's filesystem. Directory junctions
and symbolic links are counted as entries without walking their targets.
Errors produce diagnostics and a nonzero exit status while readable operands
still receive totals.

`blkid` without operands lists local volume GUIDs and available UUID, LABEL
and TYPE tags. Use `-s TAG` to select a tag or `-o device` to print just
the volume paths. A missing match or ambiguous label returns status 2.
Quote captured paths and labels when passing them to another command.

The device path printed by `attach` identifies the image as a whole. Pass it
to `lsblk` to choose a filesystem on a multi-partition disk. For example:

~~~sh
image='backup set.vhdx'
disk=$(diskimage attach "$image") || exit 1
lsblk -f "$disk"
~~~

For a volume labelled `Archive` in that listing and an existing empty folder,
the remaining steps are:

~~~sh
volume=$(blkid -L 'Archive') || exit 1
target='C:/mnt/archive'
mount "$volume" "$target" || exit 1
findmnt -M "$target"
umount "$target" || exit 1
diskimage detach "$image"
~~~

Attachment persists after winsh exits. If an image is already attached, use
`diskimage path` to recover its device path. Windows controls the permissions
needed for attachment and volume mount changes.

## File utilities

Winsh bundles the utilities below. A shell function of the same name takes
precedence. Use an explicit path to run another version. File operands resolve
against the shell's working directory. With no files or a `-` operand, `cat`,
`grep`, `head`, `tail` and `wc` read stdin. With no file operands, `grep -r`
searches the working directory. Put options before operands and use `--` to end
option parsing.

~~~sh
cat -- 'part one.txt' - 'part three.txt' <middle.txt >combined.txt
grep -inE '^(warn|error)' combined.txt
grep -rin error logs
head -n 1 data.csv
tail -n +2 data.csv | tee rows.csv | wc -l
tail -f build.log
if grep -Fq 'build failed' combined.txt; then echo 'check the build log'; fi
~~~

| Command | Supported behavior |
| --- | --- |
| `ls [OPTIONS] [PATH ...]` | List the current directory by default. Sort names down columns to fit the terminal. `-1` or redirected output uses one entry per line. `-A` includes dotfiles and `-a` also includes `.` and `..`. With `-d`, print directory operands themselves. |
| `ls --color` or `ls --colors` | Style names by file type using eza's default colors and the active terminal palette. |
| `ls --icons` | Add Nerd Font glyphs for named folders, empty and populated folders, and file names and extensions. |
| `ls --directories-first` or `ls --group-directories-first` | Group directories before files. Names are sorted within each group. |
| `cat [-bnu] [FILE ...]` | Copy bytes in order, including NULs, CRLF and a partial final line. `-n` numbers all lines, `-b` numbers nonempty lines and overrides `-n`. Numbering continues across files. `-u` requests immediate output, which is already the default. |
| `head [-qv] [-n N] [-c N] [FILE ...]` | Print the first 10 lines by default. Choose `-n N` lines or `-c N` bytes. Negative counts omit the last N lines or bytes. |
| `tail [-fqv] [-n N] [-c N] [FILE ...]` | Print the last 10 lines by default. Use `-n +N` or `-c +N` to start at line or byte N, counting from 1. Use `-f` to follow named regular files. |
| `wc [-lwcmL] [FILE ...]` | Count lines, words and bytes by default. Choose LF bytes (`-l`), whitespace-separated words (`-w`), UTF-8 characters (`-m`), bytes (`-c`) or maximum display width (`-L`). Multiple files get a total. |
| `tee [-a] [FILE ...]` | Copy stdin to stdout and each file. Create or overwrite files by default. Use `-a` or `--append` to append. Other files still receive data if one destination fails. |
| `sleep NUMBER[UNIT] ...` | Pause for the sum of the durations. Units are seconds (`s`, default), minutes (`m`), hours (`h`) and days (`d`). Fractions work, as in `sleep 0.25`. |
| `env [-i] [-u NAME]... [-0] [NAME=VALUE ...] [COMMAND ...]` | Print exported values, or run a bundled utility or external program with temporary changes. `-i` starts empty, `-u` removes a variable and `-0` uses NUL separators when listing. |
| `grep [OPTIONS] PATTERN [FILE ...]` | Select matching lines. The default supports common basic regular expressions, including anchors, dot, bracket classes, star and escaped groups or repetitions. `-E` enables extended operators such as `(a|b)+`. `-F` treats the pattern as literal text. |
| `grep -e PATTERN` | Supply a pattern beginning with a dash or repeat `-e` for alternatives. Newline-separated patterns also select any match. |
| `grep -i -v -n` | Ignore case, invert selection, or prefix each selected line with its 1-based line number. Short flags can be combined. |
| `grep -c -q -H -h` | `-c` prints a selected-line count per file. `-q` stops at the first selected line and suppresses normal output. Multiple files get filename prefixes by default. `-H` forces prefixes and `-h` suppresses them. |
| `grep -r PATTERN [PATH ...]` | Search files under each directory, including hidden files. Directory matches show filenames by default. A link or junction named on the command line is followed. Links encountered inside a directory are skipped. |
| `mkdir [-p] DIR ...` | Create directories. `-p` also creates missing parents and accepts existing directories. |
| `touch [-acm] PATH ...` | Create empty files or update timestamps on existing files and directories. `-a` selects access time, `-m` selects modification time, and the default updates both. `-c` skips missing files. Existing contents are preserved. |
| `cp [-rR] SOURCE ... DEST` | Copy file contents and overwrite existing files. `-r` or `-R` copies directory trees, including empty directories. |
| `mv SOURCE ... DEST` | Rename or move files and directories, including between drives. Existing destination files can be replaced. |
| `rm [-frR] PATH ...` | Remove files. Use `-r` or `-R` for a directory tree. `-f` accepts missing operands and missing files. Removing a directory link or Windows junction removes the link itself. |

`--color` and `--icons` each accept `=auto` (the default when the flag is used),
`=always`, or `=never`. Later flags override earlier ones, including alias
defaults. For example, `ls --icons=never` keeps the directory colors, and
`ls >files.txt` writes plain names. Set `COLUMNS` to override the terminal width.

For `cp` and `mv`, an existing destination directory receives each source under
its own name. Multiple sources require a destination directory. To merge a
directory's contents directly into another directory, use `cp -r source/. dest`.
A recursive copy recreates symbolic links, which requires permission to create
links on Windows. An existing link with a conflicting target produces an error.
The five file operations are quiet on success and return status 0. An error
produces a diagnostic on stderr and status 1. They continue with later operands
after an individual operand fails.

For a cross-drive move, winsh builds a temporary copy on the destination
filesystem and renames it into place after the copy succeeds. A copy failure
leaves the source and existing destination intact. If removing the original
fails afterward, the command returns 1 and identifies the remaining source
entry. A forced process exit during copying can leave a temporary directory
named `.winsh-mv-*` beside the intended destination.

`head`, `tail` and `tee` preserve the original bytes. A partial final line counts
as a line for selection. `wc -l` counts only LF bytes, so CRLF counts once
and a final line without LF adds nothing. Invalid UTF-8 bytes count toward
`wc -c` and are skipped by `wc -m`.

Both `head` and `tail` accept `-5` for `-n 5`, `--lines` for `-n` and `--bytes`
for `-c`. They label multiple files by default. Use `-q` to suppress headers or
`-v` to force them. To watch only new log entries, use `tail -n 0 -f build.log`.
It follows the open file across renames and restarts at the beginning if it
detects truncation. Press Ctrl+C to stop.

Use `env MODE=test winsh -c 'echo "$MODE"'` to pass a value to a child process.
The calling shell keeps its original environment. `env` returns the child's
status, 125 for its own errors, 126 for a launch failure or 127 for a missing
program. `head`, `tail`, `wc`, `tee` and `sleep` return 0 on success and 1 for
invalid arguments or I/O errors. All six support `--help` and `man NAME`.

`ls` exits with 0 on success, 1 for an error reading a directory entry, and 2 for an invalid option, inaccessible operand, or output error.
`cat` exits with 0 on success and 1 on error. `grep` exits with 0 if it selects
any line, 1 for no selected lines, and 2 for invalid patterns, options or I/O
errors. Both report unreadable files on stderr and continue with later files.
With `grep -q`, finding a match returns 0 even after an earlier file error.
Streaming a regular file back into itself, including through a hard link,
produces an error. Shell redirections take effect before the utility starts.

`grep` processes one line at a time, treats LF and CRLF as line endings for
matching, preserves selected bytes, and appends LF to a selected unterminated
last line. Patterns are UTF-8 and `-i` uses Unicode case folding. Binary data
uses the same line rules. Backreferences, locale-specific collation, and GNU
long options are outside this subset.

The interactive Windows shell runs a utility as a foreground child so Ctrl+C
returns to the prompt. PowerShell can invoke the same implementation directly
with `winsh --utility cat FILE` or `winsh --utility grep PATTERN FILE`.

## Redirections and pipelines

Redirections apply to built-ins, native programs, and commands inside pipelines.
They are local to that command; the next command gets the session's original
streams. File operands use the same quoting and home-directory expansion as
arguments. Relative paths resolve against the shell's cwd. Quote filenames
containing spaces, and quote or escape literal operator characters.

| Syntax | Behavior |
| --- | --- |
| `<file`, `0<file` | Read stdin from an existing file. |
| `<<word`, `<<-word` | Read a here-document. The dash strips leading tab characters from each body line and the closing delimiter. |
| `>file`, `1>file` | Create or truncate stdout's file. |
| `>>file`, `1>>file` | Create or append to stdout's file. |
| `2>file`, `2>>file` | Redirect or append stderr. |
| `&>file`, `&>>file` | Redirect or append both output streams. |
| `>&file` | Bash's combined-output shorthand when the operand is not a descriptor. |
| `>\|file` | Overwrite a file; currently equivalent to `>` since noclobber is not implemented. |
| `<>file` | Open stdin for reading and writing, creating the file without truncation. |
| `n>&m`, `n<&m` | Duplicate the current stream `m` onto `n`. |
| `n>&-`, `n<&-` | Close stream `n` for this command. |
| `n>&m-`, `n<&m-` | Duplicate stream `m` onto `n`, then close `m`. |
| `command1 \| command2` | Stream stdout into the next command's stdin. |
| `command1 \|& command2` | Also merge stderr into that output stream. |

Only standard descriptors 0, 1, and 2 are supported. An adjacent unquoted number
selects a descriptor: `2>errors` redirects stderr, while `2 >output` passes `2`
as an argument and redirects stdout. Redirect-only commands such as `>file`
create/truncate files and return 0 on success.

On Windows the exact path `/dev/null` opens the `NUL` device for redirections,
including those on native commands. Reads return EOF and writes discard data.
For example, `command -v git >/dev/null 2>&1` checks for Git quietly.
The bundled `cat`, `grep`, `head`, `tail`, `wc` and the `source` and `.` built-ins
also accept `/dev/null` as input. Native programs receive their argument strings unchanged.

A here-document starts on the next line and ends at a line containing only
the delimiter. Quote or escape any part of the delimiter to keep the body
literal. With an unquoted delimiter, winsh expands parameters, `$(...)`, and
`$((...))` when the command runs. Spaces, quotes, and filename patterns in the
body are preserved. A backslash can quote a dollar sign, backtick, backslash, or
newline. Multiple documents on one command line are read from left to right.

~~~sh
name=winsh
cat <<END
hello from $name
END
~~~

Redirections run from left to right. `program >all 2>&1` puts both outputs in
`all`; `program 2>&1 >out` preserves stderr on the original stdout and sends only
stdout to `out`. A failed open or duplication returns 1 and prevents that command
from running. Earlier file opens can already have created or truncated files.
Earlier stderr redirections also govern subsequent redirection diagnostics.
If a command closes stderr or redirects it to a read-only file, a failed
diagnostic write preserves the command's status and the session can continue.
For native programs, closed streams are represented by inaccessible handles;
reads or writes fail rather than silently reading from or writing to NUL.

Pipeline connections are installed before explicit redirections. Consequently,
`producer >file | consumer` leaves the consumer at EOF, and `producer | consumer
<file` makes the consumer read its file. `|&` duplicates stderr onto the stage's
resulting stdout after all its explicit redirections, following Bash's ordering.

All pipeline stages run concurrently with OS pipes, and winsh waits for every
stage. Bytes stream directly between processes, including binary data. Every
built-in in a multi-stage pipeline uses an independent copy of the shell session:
`cd subdir | pwd` prints the parent's cwd, and `exit 7 | pwd` leaves the parent
session running. A standalone redirected `cd` or `exit` still affects the parent
session normally.

By default a pipeline returns the last stage's status. With `set -o pipefail`,
it returns the rightmost nonzero stage status, or zero when every stage succeeds.
`! pipeline` negates the resulting status. End a pipeline with `&` to run it as
a [background job](#background-jobs-and-job-control). The worker inherits these
options and `wait` collects its status. Earlier stages may fail
with a broken pipe if a downstream command exits early; the shell still waits
for every stage. If an engine I/O failure aborts startup or waiting, guards kill
and reap the native stages already started.

A newline after a pipe may be followed by comments and then another command.
A missing redirection operand is a syntax error, not a request for another input
line. A complete script is parsed before execution. Expansions occur when each
command is reached, so skipped branches and short-circuited lists have no
expansion side effects. An ambiguous redirect fails its command with status 1,
so `||` can recover. An unset parameter under `set -u` ends a script file,
stdin script, or subshell with status 1. At the top level of `-c` it exits
with 127. Other expansion errors stop the current evaluation with status 2.
Earlier commands or pipeline stages may already have run.

These rules follow the Bash references for [redirections](https://www.gnu.org/software/bash/manual/html_node/Redirections.html)
and [pipelines](https://www.gnu.org/software/bash/manual/html_node/Pipelines.html).

## Scripts and language

From PowerShell:

~~~powershell
cargo run -- examples/greet.sh Carter 'another name'
cargo run -- -c 'printf "%s\n" "$0" "$@"' command-name first second
~~~

`winsh [--] script [arguments...]` reads a UTF-8 file, accepts an initial BOM,
and normalizes CRLF to LF. A shebang line is a comment; it does not select another
interpreter. `$0` is the supplied filename and `$1` onward are its arguments.
The file is read independently of stdin, so `read` and native children can read
the caller's input. File input and `-c` are parsed completely before execution;
stdin input is parsed one complete command list or compound command at a time.
For `-c source [name [arguments...]]`, name supplies `$0`, defaulting to `winsh`.

Inside winsh, `./script.sh arguments...` and named `.sh` files on PATH run in
an isolated shell initialized from exported environment variables. Their exit,
directory changes, variables, and functions do not modify the caller. Source
files explicitly with `. ./library.sh [arguments...]` or `source ./library.sh`
to share session state. A bare source filename is searched in the session's
PATH, then in its current directory. A filename containing a path separator
is opened directly. Source files need read access and may have any extension.
Supplied source arguments temporarily replace positional arguments;
without arguments it shares the caller's arguments. `return` ends a sourced file.

~~~sh
greet() {
    local name=${1:-world}
    printf 'Hello, %s!\n' "$name"
}
for name in "$@"; do
    greet "$name"
done
~~~

| Feature | Supported forms |
| --- | --- |
| Scalar assignments | `name=value`, `name+=value`, assignment-only commands, and temporary `name=value command` prefixes. An assignment-only command sets the variables before opening its redirects. Values avoid splitting/globbing. |
| Arrays | `args=(one "two words" "")`, `args+=(more)`, `args[i]=value` and `declare -A labels=([key]=value)`. See [arrays and variable declarations](#arrays-and-variable-declarations). |
| Exported environment | `export name[=value]` exports a scalar. Exporting an unset name marks its next assignment for export. `export -n name` clears the export attribute. `unset name` removes the value and export attribute. |
| Parameters | `$name`, `${name}`, `$0`…`$9`, `${10}` onward, `$?`, `$#`, `$$`, `$@`, and `$*`. |
| Parameter operators | `${name-word}`, `${name:-word}`, `+`, `:+`, `=`, `:=`, `?`, `:?`, and `${#name}`. Default words expand lazily. Quote the entire expansion when preserving spaces. |
| Command substitution | `$(commands)` runs in an isolated session, captures UTF-8 stdout, and removes all trailing LF and CRLF line endings. `$(<file)` reads a file with the same rules. Stderr stays on the current stderr. An assignment-only command returns the last substitution's status. |
| Integer arithmetic | `$((expression))` expands to a number. `((expression))` tests its value as a command. Both support [assignments and other arithmetic operators](#arithmetic-and-c-style-loops). |
| Field splitting | Unquoted parameter/substitution results split using IFS (default space/tab/LF); quoted results preserve empty arguments and spaces. `"$@"` preserves separate positional arguments. |
| Pathname patterns | Unquoted `*`, `?`, and bracket/range/negated classes. Matches are sorted, exclude leading-dot names unless explicitly requested, and leave unmatched patterns literal. Use slash path separators. |
| Lists | Newlines, `;`, `&&`, `||`, and pipeline negation `!`. AND/OR lists evaluate left to right and skip expansions in commands they skip. |
| Branches | `if commands; then commands; elif commands; then commands; else commands; fi`. |
| Extended conditionals | `[[ ... ]]` supports [logical tests, pattern matching and regex captures](#extended-conditionals). |
| Pattern matching | `case word in pattern) commands ;; esac`. Alternatives use `|`. Patterns support `*`, `?`, and bracket classes/ranges, and can match slashes and leading dots. Quoting makes pattern characters literal. |
| Loops | `for name in words; do commands; done`, `for name; do commands; done` over positional arguments, `for ((init; condition; update)); do commands; done`, and `while` / `until commands; do commands; done`. |
| Loop control | `break [positive-count]`, `continue [positive-count]`; counts can unwind nested loops. |
| Groups | `{ commands; }` shares state; `(commands)` isolates state. Groups and compound commands can have redirections or be pipeline stages. |
| Functions | `name() { commands; }`, arguments, recursion, `local name[=value]`, and `return [status]`. Functions share session state, with temporary arguments and dynamically scoped local variables. |

Pipeline functions and compound commands use isolated session copies, like
pipeline built-ins. Function definitions take effect when evaluated; their
redirects apply when called. Parsing/recursion limits reject excessive nesting
instead of allowing unbounded recursive evaluation.

`case` expands its subject once, then tries patterns in source order. The
`;;` terminator ends the match, `;&` runs the next arm unconditionally, and
`;;&` resumes pattern testing. With no match, `case` returns 0. A matched arm
returns its last command's status. An empty arm returns 0.
Named bracket classes such as `[[:digit:]]` and `[[:alpha:]]` use ASCII
membership. Extended glob patterns such as `@(one|two)` are outside this subset.

| Additional built-in | Supported behavior |
| --- | --- |
| `version` | Print the current winsh version, matching `winsh --version`. |
| `:` / `true` / `false` | Return success, success, or failure. |
| `echo [-n] [words...]` | Join words with spaces; `-n` suppresses the newline. Use printf for escapes. |
| `printf format [values...]` | Repeats the format over the supplied values. Supports `%s`, `%b`, `%d`, `%i`, `%u`, `%x`, `%X`, `%o`, `%%`, and basic backslash escapes including `\n`, `\t`, and `\\`. Numeric operands accept an optional sign and decimal, leading-zero octal, or `0x` hexadecimal notation. Width/precision and other formats are unsupported. |
| `test` / `[` | Empty/nonempty strings, `-n`, `-z`, `-e`, `-f`, `-d`, `-s`, `-r`, `-w`, `-x`, `-L`, `-h`, `-t`, string comparisons `=`, `==`, `!=`, `<`, `>`, integer comparisons `-eq`, `-ne`, `-lt`, `-le`, `-gt`, `-ge`, and leading `!`. `[` requires `]`. Combine tests with shell `&&` / `||`. Quote `<` and `>`. |
| `read [-r] [names...]` | Read one UTF-8 line without reading ahead, removing its LF or CRLF ending. With no names, set REPLY; otherwise split using IFS, with the final name receiving remaining fields. `-r` preserves backslashes. EOF returns 1, including a final partial line. |
| `read [-r] -a name` | Split one line into an indexed array using IFS. |
| `mapfile` / `readarray` | Read records into an indexed array. Use `-t` to remove the delimiter. |
| `declare` / `typeset` / `local` / `readonly` | Declare variables, set attributes and inspect bindings with `-p`. |
| `set -- [arguments...]` | Replace positional arguments. |
| `set -e`, `set -u`, `set -o pipefail` | Enable errexit, nounset, and pipefail. Options can be combined as `set -euo pipefail`. Use `+` to disable an option. |
| `shift [count]` | Drop positional arguments; default one. |
| `unset [-v|-f] names...` | Remove variables or functions. |

With `set -e`, a failing command or pipeline ends the script. Commands tested by
`if`, `while`, `until`, `!`, and the nonfinal positions of `&&` or `||` lists
can return failure normally. Functions called in a tested position inherit this
exception. Command substitutions start with errexit cleared. With `set -u`,
expanding a missing scalar or positional argument reports an unbound variable.
Default expressions such as `${name:-value}` and an empty `"$@"` still work.

Command substitutions collect their text result while concurrently draining the
pipe, so output larger than a pipe buffer does not deadlock. Unlike binary
pipelines, substitution output must be valid UTF-8 without NUL bytes; invalid
text is an expansion error. Bash may instead retain arbitrary bytes or discard
NUL bytes. Script source and read input are also UTF-8.

Winsh treats LF and CRLF as line endings when capturing text from native
Windows tools, shell commands, and files. For example, this comparison succeeds
even though `cmd.exe` writes CRLF.

~~~sh
value=$(cmd.exe /d /c echo hello)
[ "$value" = hello ]
~~~

Command substitution preserves embedded line endings. A standalone carriage
return remains data. This differs from shells that strip only LF and leave a
carriage return at the end of the value. String comparisons stay exact.
Pipes, redirections, and plain `cat` preserve bytes. `echo` ends lines with LF
by default. Use `printf '%s\r\n' "$value"` to write CRLF explicitly.

The comparison fixtures use the [Bash reference manual](https://www.gnu.org/software/bash/manual/bash.html)
and a locally installed Bash as the behavioral reference, with no Bash runtime
dependency. Windows exported names are case-insensitive, while unexported scalar
names are case-sensitive. Native exit codes retain 32 bits. Filename matches use
case-sensitive pattern comparisons and Rust string ordering, rather than Bash
locale collation. These differences can affect cross-platform scripts.

### Extended conditionals

~~~sh
file='release builds/winsh-1.2.3.zip'
version='-([0-9]+)\.([0-9]+)\.([0-9]+)\.zip$'
if [[ $file == *.zip && $file =~ $version ]]; then
    echo "Major version ${BASH_REMATCH[1]}"   # Major version 1
fi
~~~

Inside `[[ ... ]]`, expanded words stay together even when they contain
spaces or wildcards. Use parentheses to group tests. Negation (`!`) binds
more tightly than `&&`, which binds more tightly than `||`. The shell skips
expansion of unused branches.

- A single word tests for a nonempty string. Use `-z` for an empty string,
  `-n` for a nonempty one, and `-v name` to check whether a variable is set.
  `-o` checks `errexit`, `nounset`, `pipefail` or `powershell`.
- The [file tests](#file-tests-and-field-splitting) work here too. Use
  `-nt` and `-ot` to compare modification times, or `-ef` for file identity.
  The numeric comparisons `-eq`, `-ne`, `-lt`, `-le`, `-gt` and `-ge`
  evaluate arithmetic operands. Unquoted `<` and `>` compare strings.
- `=`, `==` and `!=` match the entire left string against a shell pattern.
  For example, `[[ $file == *.zip ]]` checks a suffix while
  `[[ $file == "*.zip" ]]` checks for the literal string `*.zip`.
- `=~` searches for a regex match anywhere in the string. Use `^` and `$`
  to anchor it. Quote individual pieces for literal matching. In the example,
  `$version` is unquoted so the regex operators remain active.

A match returns 0 and sets `$BASH_REMATCH` and `${BASH_REMATCH[0]}` to
the matched text. Numbered groups start at 1. Unmatched optional groups
contain empty strings. Use `"${BASH_REMATCH[@]}"` to pass all the entries
and `${#BASH_REMATCH[@]}` to count them. A failed match returns 1 and
clears the captures. Invalid patterns return 2 and preserve prior captures.

Winsh uses Rust's regex engine with leftmost-longest matching. Common extended
regular expressions work, including POSIX classes such as `[[:digit:]]`.
Backreferences and lookaround are unsupported. Escape extensions, locale
rules and capture choices for ambiguous nested groups can differ from Bash.
Regex compilation and capture storage are bounded. `BASH_REMATCH` follows
the same indexing and expansion rules as other indexed arrays.

### Arrays and variable declarations

~~~sh
args=(one "two words" "")
args+=(last)
printf '<%s>\n' "${args[@]}"    # four arguments, including the empty one

declare -A labels=([first]="Ada Lovelace")
key="second name"
labels["$key"]=Grace
echo "${labels[$key]}"          # Grace
~~~

Indexed arrays use zero-based arithmetic subscripts. Gaps are allowed.
`a=([3]=three four)` fills indexes 3 and 4. `a+=(five)` appends at 5.
`${a[-1]}` reads the highest occupied index. `unset 'a[3]'` removes one
element without renumbering the others. `$a` reads element zero.
Associative arrays use nonempty string keys and also accept alternating
keys and values in a compound assignment. Winsh enumerates associative
keys in sorted order. Bash's enumeration order can differ.

- `"${a[@]}"` passes one argument per element. An empty array passes none.
  `"${a[*]}"` joins the values with the first character of IFS.
- `${#a[@]}` counts elements. `${#a[3]}` counts characters in one value.
  `"${!a[@]}"` lists the occupied indexes or keys.
- `"${a[@]:3:2}"` selects up to two elements starting at index 3 in an
  indexed array. String transformations such as `"${a[@]^^}"` apply to
  each value separately.

`declare` and `typeset` create function-local bindings inside functions.
Use `-g` to target the global binding. `local` requires a function.
`declare -p name` prints the attributes and value. Supported attributes
include indexed arrays (`-a`), associative arrays (`-A`), integer arithmetic
on assignment (`-i`), lowercase (`-l`), uppercase (`-u`), export (`-x`)
and read-only bindings (`-r` or `readonly`). Use `+i`, `+l`, `+u` or
`+x` to clear the corresponding attribute. External commands receive
exported scalars. Arrays stay in the shell and its script workers.

`mapfile -t lines` and `readarray -t lines` read standard input into
`lines`, preserving blank lines and a final unterminated record. The
default array is `MAPFILE`. In newline mode, `-t` removes LF or CRLF.
Without `-t`, records retain their original line endings.
Use `-d char` to change the delimiter, `-d ''` for NUL, `-s n` to skip
records, `-n n` to limit the count (zero reads all), or `-O index` to
write from an index while preserving other entries. By default the array
is cleared first. Only standard input (`-u 0`) is supported. Callback
options and declaration features such as namerefs are outside this subset.

Use `printf` with `\0` to produce NUL-delimited records. Group the reader
and consumer in the same pipeline stage so they share the array.

~~~sh
printf '%s\0' 'two words' '' last | {
    mapfile -d '' -t records
    printf '<%s>\n' "${records[@]}"
}
~~~

### Arithmetic and C-style loops

~~~sh
total=0
for ((i=1; i<=5; i++)); do
    ((i == 3)) && continue
    ((total += i ** 2))
done
echo "$total"                 # 46
echo "$((total > 40 ? 1 : 0))"  # 1
~~~

The initializer runs once. The condition runs before each iteration and an
omitted condition is true. The update runs after the body, including after
`continue`. A `break` skips the update. All three clauses are optional, so
`for ((;;)); do ...; done` runs until something stops it. A loop returns the
last body status, or zero if the body never ran.

An arithmetic command returns status 0 for a nonzero value and 1 for zero.
With `set -e`, a standalone `((i++))` exits the script when `i` starts at zero
because postfix increment returns the old value. The update in a loop header
can evaluate to zero without triggering `set -e`.

Arithmetic uses wrapping signed 64-bit integers. Literals support decimal,
leading-zero octal, hexadecimal and `base#digits` for bases 2 through 64.
Use `10#08` to read a zero-padded decimal. Expressions support parentheses,
unary `+ - ! ~`, powers (`**`), `+ - * / %`, shifts, comparisons, bitwise
operators, short-circuit `&&` and `||`, conditional `?:` and comma sequences.
Assignments include `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `<<=`, `>>=`, `&=`,
`^=` and `|=`. Prefix and postfix `++` and `--` update scalars and array elements.

Bare variable names can hold arithmetic expressions. For example, with
`n=3` and `size='n+1'`, `echo "$((size*2))"` prints 8. Recursive evaluation
uses arithmetic syntax only. Nesting is limited to 64 levels and each
evaluation allows up to 65,536 recursive variable reads. Missing names
evaluate to zero unless `set -u` is active. Plain assignment can initialize
an unset variable under `set -u`.

Division by zero, negative powers and invalid assignments fail an arithmetic
command with status 1. In `$((...))` these are expansion errors and stop the
current evaluation with status 2.

### File tests and field splitting

`-r` and `-w` test read and write access without modifying the file. On Windows
these checks open an existing handle, so sharing restrictions can affect results.
`-x` tests directory traversal, read access for `.sh` scripts, or execute access
for `.exe`, `.com`, `.cmd` and `.bat` files. `-L` and `-h` recognize symbolic
links and Windows junctions. `[ -t 1 ]` tests whether the command's stdout is a
terminal after redirections. Descriptors 0, 1 and 2 are supported.

A new shell initializes `IFS` to space, tab and newline. `unset IFS` restores
default splitting and `IFS=` disables splitting. In a mixed IFS, surrounding
IFS whitespace belongs to the adjacent non-whitespace separator. Consecutive
non-whitespace separators can produce empty fields.

~~~sh
IFS=' ,'
values='a , b,,c'
set -- $values
printf '<%s>' "$@"    # <a><b><><c>
~~~

Unless `-r` is used, `read` treats a backslash-escaped separator as data.
With `IFS=: read a b`, input `x:y:` assigns `y` to `b`. Input `x:y:z:`
assigns `y:z:` because multiple remaining fields share the final variable.

### Parameter transformations

~~~sh
file='src/my dir/lib.tar.gz'
echo "${file##*/}"       # lib.tar.gz
echo "${file%/*}"        # src/my dir
echo "${file%%.*}"       # src/my dir/lib
echo "${file//\//-}"     # src-my dir-lib.tar.gz
echo "${file: -3}"       # .gz
key=file
echo "${!key}"           # src/my dir/lib.tar.gz
~~~

- `#` and `##` remove the shortest and longest matching prefix. `%` and
  `%%` do the same for a suffix. Patterns follow the rules for `case`.
  Outer double quotes protect the result from splitting. Quote the pattern
  itself to match literal wildcards, as in `"${file#"$prefix"}"`.
- `${v/pattern/text}` replaces the first match. Use `//` for all matches,
  `/#` for a prefix or `/%` for a suffix. Omit the replacement to delete
  matches. An unquoted `&` inserts the match and `\&` inserts a literal ampersand.
- `${v:offset:length}` counts Unicode characters from zero. Both operands use
  shell arithmetic. Omit the length for the rest of the string. Negative values
  count from the end. Leave a space before a negative offset to distinguish
  it from `:-`. With `"${@:2:3}"`, take up to three arguments starting at
  `$2`. Offset zero includes `$0` and a positional length must be nonnegative.
- `${v^}` and `${v,}` change the first character to upper or lower case.
  Double the operator for all characters. An optional pattern restricts
  conversion to matching characters, as in `${v^^[a-f]}`.
- `${!key}` reads the parameter named by `key`. This supports a single level
  of indirection. Array subscripts and variable-name enumeration are unsupported.

### Core scripting controls

| Form | Behavior |
| --- | --- |
| `alias [--] [name[=value] ...]` | List all aliases, inspect named aliases or define shortcuts. See [Aliases and startup configuration](#aliases-and-startup-configuration). |
| `unalias [--] name ...` | Remove named aliases. Use `unalias -a` to clear all aliases in this session. |
| `type [-afptP] [--] name ...` | Explain each resolution. Use `-a` for all matches, `-f` to skip functions, or `-t` for the kind (alias, keyword, function, builtin or file). Bundled utilities count as builtin. `-p` prints a path only when the name resolves to a file. `-P` forces a file search. |
| `which [-a] [--] name ...` | Search the session PATH for external programs, including Windows launchers. Print the first match for each name, or all matches in search order with `-a`. Explicit paths bypass PATH. Both `which` and `type` return 1 if any name is missing. |
| `command -v [--] name ...` | Print the resolution of each known name. Handles aliases, supported keywords, functions, builtins, bundled utilities, and programs. Returns success when any name resolves. |
| `command [--] name args...` | Invoke a builtin, utility, or program directly, bypassing aliases and shell functions. |
| `getopts optstring name [args...]` | Scan the positional parameters or an explicit argument list. Handles grouped short options, attached or separate option arguments, and `--`. Writes the option to `name`, its argument to `OPTARG`, and the next index to `OPTIND`. Returns 1 at the end. |
| `exec [--] program args...` | End the current shell session with the program's exit status. A successful launch skips the outgoing shell's EXIT action. Native Windows programs run as a child with their own PID. |
| `exec >log 2>&1` | Keep the redirected streams for subsequent commands. An enclosing subshell isolates the change. Functions and groups restore descriptors temporarily redirected on the invocation. |
| `trap 'commands' event ...` | Run commands for `EXIT`, `ERR`, `HUP`, `INT`, or `TERM`. Use `trap -p` to inspect handlers, an empty action to ignore an event, and `trap - event` to restore its default. |

In a `getopts` option string, a colon after a letter requires an argument.
A leading colon enables silent errors. An unknown option sets the result to
`?`, and a missing argument sets it to `:`. In both cases `OPTARG` holds the
option letter. Set `OPTIND=1` to restart, or use `local OPTIND=1` inside a
function to preserve the caller's place in a group of option letters. If
`getopts` has read `a` from the first argument `-ab`, then `OPTIND=1 true`
makes the next call read `a` again. A prefix on `getopts` itself, such as
`OPTIND=1 getopts ab opt`, writes the resulting index back to the caller.

`EXIT` runs at normal end of input, explicit exit, and errexit. The handler
sees the exiting status in `$?` and can replace it with an explicit `exit N`.
When a function calls `exit`, the handler can use that function's local variables,
positional arguments, and active redirections.
`ERR` follows the same conditional and pipeline exceptions as
errexit and works independently of `set -e`. A subshell can install its own
cleanup. When embedding winsh, call `Shell::finish(status, &mut io)` at the
end of the session, using the same streams as the last command.

Windows console Ctrl+C delivers `INT`. The main shell can also send a signal
to itself, for example `kill -TERM "$$"`. Handlers run between commands.
Windows job termination and forced process shutdown can end a process before
it runs cleanup. The supported descriptor numbers are 0, 1 and 2. Additional
Bash `exec` flags and the `DEBUG` and `RETURN` trap events are outside this subset.

## Current limits

Winsh implements a Bash subset. `select`, brace expansion, ANSI-C quoting, and backticks
remain pending. The `function name` spelling is unsupported; use `name() { ...; }`.
Advanced quoting within parameter default words is not fully Bash-compatible.
`return` accepts a nonnegative status. Additional shell options, `shopt`,
and POSIX special-built-in error rules
are not implemented. Unsupported built-in flags/forms report errors.

Here-strings (`<<<`), process substitution, named
descriptors (`{fd}>file`), and descriptors above 2 remain unsupported.
Windows does not translate `/dev/fd` paths.

Arbitrary shebang dispatch, CDPATH lookup, and `disown`
remain outside the supported subset.

## Following a command through the code

For `cd 'C:\Program Files'`:

1. `main.rs` reads source and asks `syntax` to parse it. The parser returns words
   that still distinguish unquoted, quoted, and escaped pieces.
2. `Shell::execute_script` evaluates lists and calls `expand`. Quote-aware construction produces two
   `OsString` values: the command name and one complete path argument.
3. `builtins` recognizes cd. It validates and resolves the path through
   `platform`, then updates the session's directory and environment.
4. The built-in returns `Outcome::Continue(0)`. The shell records that status and
   the CLI displays the next prompt.

For `rustc --version`, step 3 instead goes through `exec`: resolve the executable,
configure a `std::process::Command` with the session state and I/O, then spawn and
wait. Neither path sends the source text through PowerShell or cmd.

The public engine interface consists of:

- `Shell` owns one session's cwd, variables, exported environment, arguments,
  functions, and last status.
- `ShellIo` owns stdin/stdout/stderr as inherited streams, files, pipe ends, or
  closed streams. `with_stdin`/`with_stdout`/`with_stderr` still accept File handles
  for embedding. The same stream model serves built-ins and children.
- `Outcome` distinguishes `Continue(status)` from `Exit(status)`. Only the CLI
  calls `std::process::exit`, so executing exit cannot terminate a library host.
- `Utility` runs bundled file utilities with explicit session paths and I/O.

`Shell::run` parses a script, `execute_script` evaluates an already parsed script,
`execute_pipeline` accepts the earlier simple-pipeline AST, and `execute` remains
available for one `SimpleCommand`. `set_arguments` supplies `$0` and positional
arguments to embedded sessions. `Shell::clone`
copies session state for isolated evaluation; it does not change host process
state or share mutable session variables.

An engine caller can run:

~~~rust
use winsh::{Outcome, Shell, ShellIo};

fn main() -> std::io::Result<()> {
    let mut shell = Shell::new()?;
    let mut streams = ShellIo::inherited();
    let outcome = shell.run("pwd", &mut streams)?;
    if let Outcome::Exit(status) = outcome {
        println!("The session requested exit with status {status}");
    }
    Ok(())
}
~~~

In Rust terms, `&mut Shell` grants temporary exclusive access to session state.
`Result<Outcome, io::Error>` distinguishes a completed shell command from a host
I/O failure. A missing command is a normal shell outcome with status 127 and a
diagnostic; it is not an engine error that must terminate the host.

`Shell::with_environment` accepts an explicit absolute directory and environment
for embedding and isolated tests. The engine never changes process-wide cwd or
environment. Console handlers belong solely to the CLI; the dedicated terminal
hosts the executable through ConPTY. The shell's source lives in
`crates/winsh/src` and its tests in `crates/winsh/tests`.
