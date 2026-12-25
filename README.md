# <img src="docs/winsh.png" width="48" height="48" align="absmiddle" alt=""> winsh

**win + sh**, also **Windows shell**: a native Windows shell written in Rust.

The goal is Bash-compatible syntax for navigation and scripting, native Windows
program execution, and compatible utilities such as cat and grep. The dedicated
Windows terminal hosts the shell through ConPTY and stays separate from the
shell engine.

The working shell supports interactive input, `.sh` scripts, variables and
expansions, command lists, branches, loops, and functions, along with directory
navigation, file redirections, streaming pipelines, background jobs, and job
control. See [background jobs and job control](docs/shell.md#background-jobs-and-job-control)
for a Windows example.
It implements a documented subset of Bash syntax on Windows.

## License

Winsh is available under the [MIT License](LICENSE). Third-party components
retain their own licenses and copyright notices.

## Try it

Run the Windows installer for your PC (AMD64 or ARM64). Setup adds a Start
menu shortcut and puts the installation folder on your user PATH. Open a
new PowerShell window from Start to run the shell in that window.

To open a terminal directly in a folder, select **Add "Open in winsh" to
the File Explorer context menu** during Setup. Right-click a folder, a drive,
or empty space inside a folder and choose **Open in winsh**. On Windows 11,
you may need to choose **Show more options** first.

The checkbox starts off. If you already have winsh installed, run `update`
in winsh to get a release with this option. Then use either command from
winsh or PowerShell to change the setting for your Windows account:

~~~powershell
winsh --context-menu enable
winsh --context-menu disable
~~~

These commands run the installed copy's Setup integration silently. Setup
remembers the selection for updates. You can also rerun Setup and change
the checkbox. Portable copies don't support these commands.

~~~powershell
winsh --version
winsh
~~~

If you installed 0.1.5, run `update` in Winsh. The new shell adds PATH support
and refreshes the uninstaller automatically. Uninstalling removes the PATH
entry if Setup added it. Portable copies leave your PATH alone.

## Run from source

For development on Windows, install [Rust via rustup](https://rustup.rs/) with
the MSVC toolchain. From PowerShell at the repo root, run setup once, then
start the watched terminal.

~~~powershell
.\setup.cmd
.\dev.cmd
~~~

For subsequent sessions, just run `.\dev.cmd`.

Save a Rust source file to rebuild the shell and terminal. PowerShell shows
Cargo's progress and errors. When the binaries change, the watcher opens a fresh
terminal with a timestamped build number above the prompt. Type `exit` in the
dev terminal to stop watching. [Development terminal details](docs/terminal.md#automatic-rebuilds)

Start winsh inside your current terminal:

~~~powershell
cargo run
~~~

Then enter commands in winsh:

~~~sh
help
man ls  # Show the options and examples for ls
pwd
ls
cat Cargo.toml
cd crates/winsh/src
pwd
cd -
cd ~
rustc --version
exit
~~~

Type `help` for a short tour or `help --all` for the full offline index.
Use `man [COMMAND]` to read about a command or topic.
Try `man prompt` to decode the Git indicators, `man winshrc` to save your
settings, or `man -k volume` to find Windows storage commands. Press Tab
after `man` and a space to complete a topic. [Using the manual](docs/shell.md#using-the-manual)

To see what a shortcut runs, try `alias ls`. Use `type -a ls` to see
the shortcut and the commands it hides. Use `which git` to find the
external program on PATH. [Looking up a command](docs/shell.md#looking-up-a-command)

Use forward slashes in paths, or single-quote Windows paths containing
backslashes: `cd 'C:\Program Files'`. Native programs on PATH run by name;
use `./program.exe` for a program in the current directory.

On Windows, run `open` to show the current directory in File Explorer.
Use `open ..` or `open 'C:\Program Files'` to view another folder without
changing the shell's working directory. If you've enabled WinRust's Explorer
replacement, `open` launches Rust Explorer directly.

To run a `.sh` script at Windows sign-in, use the installed Winsh pair
or build both executables with `cargo build --workspace`.

~~~sh
startup edit       # Create or open the default script
startup run        # Test it now without enabling sign-in
startup enable     # Read the script and confirm
startup list       # Check registration and last results
~~~

Run `startup add` to name a new script and write it in your editor, or
`startup add ~/scripts/backup.sh` to register an existing file.
Nothing runs automatically until you opt in. Changed files require approval again.
See [Windows sign-in scripts](docs/shell.md#windows-sign-in-scripts).

Use `winsh --edit-winshrc`, `winsh --edit-settings` or `winsh --edit-keymap`
to edit your configuration. New profiles prefer Vim. If your editor is
unavailable, Winsh offers to set up Vim or Nano and reload your profile.

Run `version` to see your Winsh version. On Windows, run `update` to check
GitHub for a newer stable release and install it in the terminal. Your windows
and tabs stay open. [Updating Winsh](docs/shell.md#updating-winsh)

On Windows, install Python 3 from the winsh prompt using WinGet, the package
manager that ships with App Installer.

~~~sh
pkg install python3
python3 --version
~~~

Install other tools by name, for example `pkg install blender`. If several
packages match, use ↑ and ↓ to highlight one, then press Enter to install
or Esc to cancel. You can also specify a package ID such as `pkg install Git.Git`.
Windows prompts for administrator access when an installer needs it.
[Installing Windows packages](docs/shell.md#installing-windows-packages)

In winsh on Windows, run `ip` to see your local and public IP addresses.
Use `ip --local` for a space-separated list of local addresses, like
`hostname -I`. [IP address lookup](docs/shell.md#ip-address-lookup)

From PowerShell, execute one command or inspect the available options:

~~~powershell
cargo run -- -c 'pwd'
cargo run -- examples/greet.sh Carter 'another name'
cargo run -- --help
cargo run -- --version
~~~

Inside winsh, redirections and pipelines work for built-ins and native programs:

~~~sh
pwd >location.txt
pwd >>location.txt
sort.exe <location.txt | findstr.exe winsh >matches.txt
cat README.md | grep -in 'windows'
program.exe >output.txt 2>errors.txt
program.exe >combined.txt 2>&1
program.exe |& findstr.exe error
~~~

See [redirections and pipelines](docs/shell.md#redirections-and-pipelines) for
descriptor handling, exit statuses, and the supported subset.

`ls`, `cat`, `grep`, `head`, `tail`, `wc`, `tee`, `sleep`, `env`, `mkdir`,
`touch`, `cp`, `mv`, and `rm` ship inside `winsh.exe`. Try
`ls -1 | head -n 5` or `man tail` at the prompt, or run
`cargo run -- --utility grep -in windows README.md` from PowerShell.
See the [utility options and exit statuses](docs/shell.md#file-utilities).
On Windows, `df -h .` reports space on the volume containing the current
directory. See [disk space](docs/shell.md#disk-space) for script examples.
Use `lsblk` to see which disks contain those volumes, or `lsblk -f` to see
filesystem types and labels. [Disks and partitions](docs/shell.md#disks-and-partitions)
Use `findmnt` and `mountpoint` to inspect local mount paths, and `mount` and
`umount` to assign or remove them. [Local volume mounts](docs/shell.md#local-volume-mounts)
On Windows, `du -sh .` measures directory usage, `blkid -L LABEL` finds a
volume by label, and `diskimage attach IMAGE` attaches an ISO, VHD, or VHDX
read-only. [Disk usage, volume IDs and images](docs/shell.md#disk-usage-volume-ids-and-images)

Interactive `ls` shows colored names and folder icons in a directories-first
grid. `ls -1` gives one entry per line, and `ls >files.txt` writes plain names.
Use `alias ls` to inspect the default, or customize it in
`%APPDATA%\winsh\winshrc`. [Aliases and startup configuration](docs/shell.md#aliases-and-startup-configuration)

The first interactive launch creates that file with a Powerline-style prompt
showing the OS icon, current directory, and Git branch. The original full-path
`$` prompt is a commented option in the same file.
You can use `PROMPT` or `PS1` to customize it. [Custom prompts](docs/shell.md#custom-prompts)

Scripts use the same engine as the prompt. For example:

~~~sh
greet() { printf 'Hello, %s!\n' "$1"; }
for name in Carter 'another name'; do
    greet "$name"
done
~~~

See [scripts and language](docs/shell.md#scripts-and-language) for variables,
arguments, control flow, functions, built-ins, and compatibility limits.

To open the dedicated terminal on Windows:

~~~powershell
cargo build --workspace
cargo run -p winsh-terminal
~~~

The terminal finds `winsh.exe` beside its own executable. It supports a resizable
window, Unicode, cursor movement, colors, alternate screens, and scrollback.
Click within the input line to position the cursor, or drag to highlight text.
Right-click to copy highlighted text.
Ctrl+Shift+C copies the selection, or the visible screen when nothing is selected.
Use Ctrl+Shift+V to paste and the mouse wheel or Shift+PageUp/PageDown to scroll.
Use Ctrl+mouse wheel or Ctrl+Plus/Minus to resize text in the current window.
Set `terminal.font_size_px` in `settings.json` to change the starting size.
Ctrl+F searches the active tab's screen and scrollback. Press Enter for
an older match, Shift+Enter for a newer one, and Esc to close search.
Change `terminal.search_shortcut` in `settings.json` to rebind Ctrl+F.
`exit` closes the window. See
[the terminal guide](docs/terminal.md) for controls, other shells, and limits.

Winsh supports [inline PNG images](docs/terminal.md#inline-images) from
programs that send Kitty graphics commands.

New tabs open in the active Winsh tab’s working directory. Choose the home
folder or a custom folder in `%APPDATA%\winsh\settings.json`. The same file
controls the font, which defaults to Cascadia Mono at 14 logical pixels.
[Terminal settings](docs/terminal.md#terminal-settings)

Edit other terminal shortcuts in `%APPDATA%\winsh\keymap.json`. By default,
Ctrl+Left/Right switches tabs, Ctrl+Shift+Left/Right moves the active tab,
and Alt+Left/Right moves one word at the winsh
prompt. Saved bindings apply to open windows. [Keyboard shortcuts](docs/terminal.md#keyboard-shortcuts)

Run `winsh --reset-settings` to restore `settings.json`, `winsh --reset-keymap`
to restore `keymap.json`, or `winsh --reset-all` to restore both. Winsh prints
the path of each backup. [Restoring defaults and undoing a reset](docs/shell.md#restoring-default-settings)

See [the shell guide](docs/shell.md) for current limits and a walkthrough of the
Rust code, and [the syntax guide](docs/syntax.md) for the parser API.
Inspect parsed syntax without executing it using the development example:

~~~powershell
cargo run --example parse -- 'echo "hello world" one\ two'
~~~

## Development

Rust's Windows MSVC toolchain uses Microsoft's linker and Windows SDK libraries.
The SDK also provides the resource compiler for the executable icons and version
information. The Visual Studio IDE is optional.

Run `.\setup.cmd` to check the native x64 or ARM64 tools. If they are missing,
the script uses WinGet to install Visual Studio Build Tools 2022 with the
[C++ tools and Windows SDK](https://learn.microsoft.com/en-us/visualstudio/install/workload-component-id-vs-build-tools?view=vs-2022).
For an existing Build Tools 2022 installation, it uses Visual Studio Installer
to add the components. Windows may ask for administrator permission. Setup
leaves a working installation alone.

The `dev.cmd` and `compile.cmd` launchers initialize the build environment
for that process and put the MSVC linker before tools from MSYS2 or Git on
`PATH`. Neither launcher installs packages.

The development toolchain follows **stable**, with `rustfmt`, Clippy, and
`rust-src` for editor analysis. Rustup selects it from `rust-toolchain.toml`; it
may download the toolchain on a new machine. Keep it current with:

~~~powershell
rustup update stable
~~~

`package.rust-version = "1.88"` records the minimum compiler supported by the
code, separately from the development toolchain. Recent rust-analyzer versions
can require newer Rust even when older compilers build the code successfully.
See [rust-analyzer's toolchain guidance](https://rust-analyzer.github.io/book/installation.html#rust-standard-library).
If the editor reports an unsupported toolchain or cannot resolve standard macros
such as `matches!` and `write!`, update stable and restart the language server or
reopen the project. In Zed, ensure the selected project toolchain is `stable`.

Build both Windows release executables with the [compile script](compile.cmd).

~~~powershell
.\compile.cmd
~~~

The release executables are `target/release/winsh.exe` and
`target/release/winsh-terminal.exe` on Windows. Keep them together.
Both executables and the installers use the Cargo workspace version for
the file and product versions shown in Windows Explorer. The release
build checks these fields before publishing.

To build Windows installers for AMD64 and ARM64, install Node.js with npm,
Inno Setup 6.3 or later, and the Visual Studio C++ build tools for both x64
and ARM64. From the repo root, install the Rust targets and run the build.

~~~powershell
winget install --exact --id JRSoftware.InnoSetup --scope user
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
npm run build
~~~

The build writes `dist/winsh-<version>-amd64-setup.exe` and
`dist/winsh-<version>-arm64-setup.exe` using the Cargo workspace version.
Each installer places the matching shell and terminal executables in
`%LOCALAPPDATA%\Programs\winsh` by default and adds a winsh Start menu shortcut.
The packaging script also embeds a smaller build of the same installer in
`winsh.exe` for [in-place updates](docs/shell.md#updating-winsh). It omits the
two executables so Setup can refresh Windows integration while both are running.
The build uses the SHA-256 hash of `windows/installer.iss` as the installer
revision. Changes to that file trigger a refresh on the next upgrade.

To publish a GitHub release, start with a clean working tree on `main`.
While the repository's default branch is `master` and `main` does not exist,
run the command from `master` instead.

~~~powershell
npm run release
~~~

Enter an `X.Y.Z` version. The script warns
if the version is equal to or lower than the current version. To retry a failed
release, enter the same version. An existing `vX.Y.Z` tag blocks the release.

Wait for Vim to open in insert mode, then type or paste the multiline Markdown
description. Vim must be on your PATH. Press Esc, type `:wq` and press Enter
to save and release. Use `:cq` to cancel, even if you already saved a draft.
An empty description also cancels the release.

Submitting the description commits the Cargo version and lockfile, or creates
an empty commit for a same-version retry. The script switches to `release`
(creating it on the first run) and pushes both branches to `origin` together,
including any unpushed commits. It then switches back to your starting branch.
It requires push access to both branches and never force-pushes.

The [Release workflow](.github/workflows/release.yml) runs the same
[Windows checks](.github/workflows/shell-compatibility.yml) as pull requests
on the release commit. If any check fails, GitHub Actions skips packaging
and publishing. Once the checks pass, it builds both installers and the
matching standalone executables for in-place updates and publishes them
under `vX.Y.Z`, using the commit body as the release description.
Before publishing, the workflow generates and validates the WinGet manifests
using the release version and SHA-256 hashes of both new installers. The
release includes `winsh-X.Y.Z-winget.zip` with the versioned `manifests/`
tree. Submission to the WinGet community repository remains a separate step.

To run the same checks locally on Windows, install Git for Windows, Node.js
and native Vim. Make sure `node.exe` and `vim.exe` are on PATH. Adjust the
Git Bash path below if needed.

~~~powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo build --locked --workspace
cargo test --locked --workspace --all-targets
$env:WINSH_TEST_BASH = 'C:\Program Files\Git\bin\bash.exe'
cargo test --locked -p winsh match -- --ignored
cargo test --locked -p winsh-terminal --test conpty winsh_ -- --ignored --test-threads=1
~~~

The shell uses `regex` for grep patterns, `regex-syntax` and `regex-automata`
for `[[ ... =~ ... ]]` captures, `walkdir` for directory traversal,
`same-file` to identify aliased paths, and `tempfile` to stage cross-drive moves.
On Windows, `windows-sys` handles console input,
Ctrl+C and suppressing OS error dialogs during process launch. The
terminal uses `windows-sys` for its native window, GDI rendering, and ConPTY,
and `vt100` for terminal parsing and screen state.

To exercise `mv` across two real filesystems, point `WINSH_TEST_OTHER_VOLUME`
at a writable directory on a different volume from Cargo's target directory.
Run `cargo test --locked -p winsh --test shell mv_between_real_filesystems -- --ignored`.
The ordinary suite also exercises the copy and cleanup paths on a single volume.

Tests cover parsing, session state, directory links, exact native arguments,
Unicode, environment, streaming I/O, and exit statuses. Windows link tests use
the system Windows PowerShell to create directory junctions without requiring
administrator privileges. An optional [Bash comparison test](docs/syntax.md#tests)
checks literal quoting fixtures against a local Bash installation. A second
comparison checks redirection ordering and pipeline behavior, and a third checks
script language fixtures. Terminal
tests cover screen behavior, input encoding, real ConPTY I/O, resizing, and
process-tree cleanup.

Keep `Cargo.lock` in source control. Once the toolchain and dependencies are
cached, build without network access using
`cargo build --workspace --locked --offline`.

### Test published installers

Run `npm run test:installer` with the GitHub CLI signed in (`gh auth login`),
or select **Actions > Installer tests > Run workflow** on GitHub.
The command queues a run. Check the [workflow logs](https://github.com/carterghill/winsh/actions/workflows/installer-tests.yml)
for the results of each architecture.

Each run uses fresh GitHub-hosted Windows machines for x64 and ARM64.
Both jobs verify GitHub's SHA-256 digests, silently install and remove the
latest stable release, then install the previous stable version and upgrade
it to the latest. They check the shell version, terminal executable, Start
menu shortcut, uninstall registration, user PATH and cleanup after removal.
The workflow tests published Setup files directly. It does not create a
branch or release, install anything locally, or submit a WinGet manifest.

### Prepare a WinGet submission

Extract the release's WinGet ZIP, or regenerate the YAML files locally from
the published installers. On Windows with WinGet installed, run
`npm run winget` for the latest stable release. To select a specific release, run
`npm run winget -- 0.2.0`. The script downloads both public Setup files,
checks their SHA-256 hashes against GitHub's release digests, and runs
`winget validate` on the three generated YAML files in
`dist/winget/manifests/c/carterghill/winsh/<version>`. It does not install
winsh or submit anything. Regenerating a version overwrites its YAML files.

Before submitting `carterghill.winsh`, check that the generated
`LicenseUrl` opens the [MIT License](LICENSE) on GitHub.

1. Copy the version directory into the same path under `manifests/` in a
   fork of [winget-pkgs](https://github.com/microsoft/winget-pkgs).
2. From that checkout, run
   `powershell .\Tools\SandboxTest.ps1 manifests\c\carterghill\winsh\0.2.0`
   with the selected version. Use clean Windows environments for x64 and
   ARM64. Check silent installation, `winsh --version` from a fresh shell,
   terminal launch, upgrade from a prior release, and silent removal.
   Verify that removal cleans up the user PATH entry and Start menu shortcut.
3. Open a pull request with only the version directory. Microsoft's
   [submission checks](https://learn.microsoft.com/en-us/windows/package-manager/package/repository)
   run on that pull request.

## Layout

~~~text
crates/winsh/
  src/main.rs        Shell CLI, input loop, and process exit
  src/console.rs     Console input and Windows Ctrl+C handling
  src/lib.rs         Public engine interface
  src/syntax/        Script grammar, words, redirections, and source ranges
  src/shell.rs       Session state and command evaluation
  src/expand.rs      Quote-aware parameter and command expansion
  src/arithmetic.rs  Integer arithmetic expressions
  src/conditional.rs Extended tests and regular expression captures
  src/glob.rs        Pathname pattern expansion
  src/builtins.rs    cd, pwd, open, and exit
  src/language_builtins.rs Script state, tests, read, echo, and printf
  src/exec.rs        Native executable lookup and foreground execution
  src/pipeline.rs    Concurrent stages and isolated pipeline built-ins
  src/redirect.rs    Ordered file and descriptor redirections
  src/platform.rs    Native paths and process behavior
  src/streams.rs     Shared I/O handles for built-ins and native programs
  tests/            Parser, engine, and CLI integration tests
  examples/parse.rs  Development tool for inspecting parsed syntax
crates/winsh-terminal/
  src/main.rs        Terminal launcher and shell selection
  src/session.rs     ConPTY, pipe workers, and process-tree lifecycle
  src/terminal.rs    VT screen state and terminal protocol replies
  src/input.rs       Keyboard and paste encoding
  src/window.rs      Native window, clipboard, DPI, and GDI rendering
  tests/            Terminal behavior and ConPTY integration tests
docs/architecture.md Boundaries and implementation order
docs/syntax.md       Parser API and supported grammar
docs/shell.md        Shell usage, compatibility limits, and code walkthrough
docs/terminal.md     Dedicated terminal usage and supported behavior
~~~

The layout follows [Cargo's standard conventions](https://doc.rust-lang.org/cargo/guide/project-layout.html).
See [the architecture notes](docs/architecture.md) before adding shell behavior.
