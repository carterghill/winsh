use std::{
    env,
    ffi::OsString,
    io::{self, IsTerminal, Write},
};

use winsh::{Outcome, Shell, ShellIo, Utility, syntax::parse_script};

mod config;
mod console;
mod interactive;

const HELP: &str = "A native Windows shell with Bash-compatible syntax.

Usage: winsh [--no-rc]
       winsh --help | --version
       winsh --context-menu enable|disable
       winsh --edit-winshrc | --edit-settings | --edit-keymap
       winsh [--reset-settings | --reset-keymap | --reset-all]
       winsh -c <command> [name [arguments...]]
       winsh [--] <script> [arguments...]
       winsh --utility <name> [arguments...]

With no arguments, read commands from the terminal or standard input.
At the prompt, use help for a tour, man [COMMAND] for details, or man -k [KEYWORD] to search.
Bundled utilities include cat, cp, env, grep, head, ls, mkdir, mv, rm,
sleep, tail, tee, touch, and wc.
On Windows, use pkg install python3 or pkg install <WinGet-package-ID>.
Use update on Windows to check for a newer winsh release.
Use startup on Windows to manage opt-in sign-in scripts.
Use df -h on Windows to show volume usage, or df -h . for the current directory.
Use lsblk on Windows to list disks and their partitions, or lsblk -f for filesystems.
Use findmnt and mountpoint to check local mounts, or mount and umount to manage them.
Use du to measure directory usage, blkid to look up volumes, and diskimage to attach images read-only.
Use ip to show local and public IP addresses, or ip --local for local addresses only.

Options:
  -c            Execute a command string and exit
  -h, --help    Show this help
  -V, --version Show the version
  --no-rc       Start an interactive shell without reading or creating winshrc
  --context-menu  Add or remove Open in winsh in File Explorer (installed Windows copies)
  --edit-winshrc    Edit the interactive startup script
  --edit-settings   Edit settings.json
  --edit-keymap     Edit keymap.json
Edits try EDITOR, then VISUAL, then Notepad on Windows or vi on Unix.
  --reset-settings  Restore settings.json
  --reset-keymap    Restore keymap.json
  --reset-all       Restore both files
Resets save a separate .bak copy of each existing file in the same directory.

Supports variables, expansions, lists, if/for/while/until, functions,
redirections, pipelines, and native executables. Use & before a command to call it
or append & to start a background job. Manage jobs with jobs, fg, bg, stop, kill,
or wait. See docs/shell.md for details.";

enum Mode {
    Input {
        no_rc: bool,
    },
    JobWorker,
    ContextMenu(bool),
    #[cfg(windows)]
    Resume,
    #[cfg(windows)]
    Startup(Option<OsString>, bool),
    Command(String, Vec<OsString>),
    Utility(Utility, Vec<OsString>),
    Script(OsString, Vec<OsString>),
    Edit(config::Config),
    Reset(&'static [config::Config]),
    Help,
    Version,
}

fn options(args: impl Iterator<Item = OsString>) -> Result<Mode, &'static str> {
    let mut args = args.peekable();
    let no_rc = args.next_if(|arg| arg == "--no-rc").is_some();
    let Some(first) = args.next() else {
        return Ok(Mode::Input { no_rc });
    };
    let mode = match first.to_str() {
        Some("--job-worker") => Mode::JobWorker,
        #[cfg(windows)]
        Some("--resume-update") => Mode::Resume,
        #[cfg(windows)]
        Some("--startup-login") => Mode::Startup(None, false),
        #[cfg(windows)]
        Some(flag @ ("--startup-worker" | "--startup-test")) => Mode::Startup(
            Some(args.next().ok_or("missing script name")?),
            flag == "--startup-test",
        ),
        Some("-h" | "--help") => Mode::Help,
        Some("-V" | "--version") => Mode::Version,
        Some("--context-menu") => {
            Mode::ContextMenu(match args.next().as_deref().and_then(|s| s.to_str()) {
                Some("enable") => true,
                Some("disable") => false,
                _ => return Err("--context-menu expects enable or disable"),
            })
        }
        Some("--edit-winshrc") => Mode::Edit(config::PROFILE),
        Some("--edit-settings") => Mode::Edit(config::SETTINGS),
        Some("--edit-keymap") => Mode::Edit(config::KEYMAP),
        Some("--reset-settings") => Mode::Reset(&[config::SETTINGS]),
        Some("--reset-keymap") => Mode::Reset(&[config::KEYMAP]),
        Some("--reset-all") => Mode::Reset(&[config::SETTINGS, config::KEYMAP]),
        Some("--utility") => {
            let utility = args
                .next()
                .as_deref()
                .and_then(Utility::from_name)
                .ok_or("--utility expects a bundled utility name (see --help)")?;
            return Ok(Mode::Utility(utility, args.collect()));
        }
        Some("-c") => {
            let command = args.next().ok_or("-c requires a command string")?;
            return Ok(Mode::Command(
                command
                    .into_string()
                    .map_err(|_| "command text must be valid UTF-8")?,
                args.collect(),
            ));
        }
        Some("--") => {
            return Ok(match args.next() {
                Some(file) => Mode::Script(file, args.collect()),
                None => Mode::Input { no_rc },
            });
        }
        Some(arg) if arg.starts_with('-') => return Err("unsupported option; see --help"),
        _ => return Ok(Mode::Script(first, args.collect())),
    };
    if args.next().is_some() {
        return Err("unexpected extra argument; see --help");
    }
    Ok(mode)
}

fn main() {
    // Only this process boundary exits. The engine and built-ins return outcomes.
    let status = match run() {
        Ok(status) => status,
        Err(error) => {
            let _ = writeln!(io::stderr(), "winsh: {error}");
            1
        }
    };
    std::process::exit(status);
}

fn run() -> io::Result<i32> {
    let mode = match options(env::args_os().skip(1)) {
        Ok(mode) => mode,
        Err(message) => {
            writeln!(io::stderr(), "winsh: {message}")?;
            return Ok(2);
        }
    };
    match mode {
        Mode::ContextMenu(enabled) => {
            #[cfg(winsh_setup)]
            {
                Shell::new()?.set_context_menu(enabled)?;
                let state = if enabled { "enabled" } else { "disabled" };
                writeln!(io::stdout(), "Open in winsh {state} in File Explorer.")?;
                return Ok(0);
            }
            #[cfg(not(winsh_setup))]
            {
                let _ = enabled;
                return Err(io::Error::other(
                    "--context-menu requires the Windows installer build",
                ));
            }
        }
        Mode::Help => {
            writeln!(io::stdout(), "winsh {}\n{HELP}", env!("CARGO_PKG_VERSION"))?;
            return Ok(0);
        }
        Mode::Version => {
            writeln!(io::stdout(), "winsh {}", env!("CARGO_PKG_VERSION"))?;
            return Ok(0);
        }
        _ => {}
    }
    let mut shell = Shell::new()?;
    let config_dir = || {
        shell
            .config_dir()
            .ok_or_else(|| io::Error::other("could not locate the winsh configuration directory"))
    };
    match mode {
        Mode::Edit(file) => return config::edit(&shell, &config_dir()?, file),
        Mode::Reset(files) => {
            config::restore(&config_dir()?, files)?;
            return Ok(0);
        }
        _ => {}
    }
    #[cfg(windows)]
    let (mode, reply) = if matches!(mode, Mode::Resume) {
        shell.resume_after_update(console::redirected_stdin()?)?;
        (
            Mode::Input { no_rc: true },
            Some(console::resume_terminal()?),
        )
    } else {
        (mode, None)
    };
    #[cfg(not(windows))]
    let reply: Option<std::fs::File> = None;
    shell.set_job_executable(env::current_exe()?);
    #[cfg(windows)]
    if let Mode::Startup(name, manual) = mode {
        return shell.run_startup(name, manual);
    }
    let mut streams = ShellIo::inherited();
    if matches!(mode, Mode::JobWorker) {
        return shell.run_job_worker(streams);
    }
    if let Mode::Utility(utility, args) = mode {
        return utility.run(&shell, &args, &mut streams);
    }
    let interactive = io::stdin().is_terminal();
    if interactive {
        shell.set_utility_executable(env::current_exe()?);
    }
    shell.observe_signals();
    let _handler = console::Handler::install()?;
    let status = match mode {
        Mode::Command(source, mut arguments) => {
            let arg0 = if arguments.is_empty() {
                "winsh".into()
            } else {
                arguments.remove(0)
            };
            shell.set_arguments(arg0, arguments);
            Ok(shell.run_command_string(&source, &mut streams)?.status())
        }
        Mode::Script(file, arguments) => {
            let source = match std::fs::read_to_string(&file) {
                Ok(source) => source,
                Err(error) => {
                    writeln!(io::stderr(), "winsh: {}: {error}", file.to_string_lossy())?;
                    return Ok(127);
                }
            };
            shell.set_arguments(file, arguments);
            let source = source.trim_start_matches('\u{feff}').replace("\r\n", "\n");
            Ok(shell.run(&source, &mut streams)?.status())
        }
        Mode::Input { no_rc } => {
            let input = interactive::Input::new(interactive, &mut shell)?;
            if interactive {
                shell.enable_interactive_jobs();
                #[cfg(winsh_setup)]
                if let Err(error) = shell.refresh_installation() {
                    eprintln!(
                        "winsh: Windows integration update failed: {error}. Will retry on next launch."
                    );
                }
                if reply.is_none() {
                    if no_rc {
                        shell.load_interactive_defaults(&mut streams)?;
                    } else if let Outcome::Exit(status) =
                        shell.load_interactive_profile(&mut streams)?
                    {
                        return shell.finish(status, &mut streams);
                    }
                }
            }
            if interactive && let Ok(label) = env::var("WINSH_DEV_BUILD") {
                writeln!(io::stderr(), "winsh dev build {label}")?;
            }
            if let Some(mut pipe) = reply {
                pipe.write_all(b"OK")?;
            }
            input_loop(&mut shell, &mut streams, interactive, input)
        }
        #[cfg(windows)]
        Mode::Resume | Mode::Startup(..) => unreachable!(),
        Mode::ContextMenu(_)
        | Mode::Utility(..)
        | Mode::JobWorker
        | Mode::Edit(_)
        | Mode::Reset(_)
        | Mode::Help
        | Mode::Version => {
            unreachable!()
        }
    }?;
    shell.finish(status, &mut streams)
}

fn input_loop(
    shell: &mut Shell,
    streams: &mut ShellIo,
    interactive: bool,
    mut input: interactive::Input,
) -> io::Result<i32> {
    let mut pending = String::new();
    loop {
        if interactive && pending.is_empty() {
            shell.report_finished_jobs(streams)?;
            #[cfg(windows)]
            match shell.take_update_state() {
                Ok(Some(state)) => match handoff(&state) {
                    // The new shell already ran EXIT traps. Keep the original
                    // process alive until then because ConPTY tracks its PID.
                    Ok(status) => std::process::exit(status),
                    Err(error) => eprintln!("Keeping this shell open: {error}"),
                },
                Err(error) => eprintln!("Keeping this shell open: {error}"),
                Ok(None) => {}
            }
            if let Outcome::Exit(code) = shell.run_precmd(streams)? {
                return Ok(code);
            }
            #[cfg(windows)]
            console::report_directory(shell.cwd());
        }
        let mut line = String::new();
        let read = input.read_line(shell, streams, &pending, &mut line);
        if matches!(&read, Err(error) if error.kind() == io::ErrorKind::Interrupted) {
            pending.clear();
            if let Outcome::Exit(status) = shell.interrupt_input(streams)? {
                return Ok(status);
            }
            continue;
        }
        if read? == 0 {
            return if pending.is_empty() {
                Ok(shell.last_status())
            } else {
                Ok(shell.run(&pending, streams)?.status())
            };
        }
        let newline = line.ends_with('\n');
        if newline {
            line.pop();
            if line.ends_with('\r') {
                line.pop();
            }
        }
        pending.push_str(&line);
        // An actual blank line can close a here-document with an empty delimiter.
        let blank_line = newline && line.is_empty();
        if blank_line {
            pending.push('\n');
        }
        let parsed = parse_script(&pending);
        if matches!(&parsed, Err(error) if error.is_incomplete() && newline) {
            if !blank_line {
                pending.push('\n');
            }
            continue;
        }
        // Save before execution so a terminal restart during a command keeps it.
        input.remember(shell, &pending);
        match parsed {
            Ok(script) => {
                let outcome = shell.execute_script(&script, streams)?;
                if let Outcome::Exit(status) = outcome {
                    return Ok(status);
                }
            }
            Err(_) => {
                shell.run(&pending, streams)?;
                if !interactive {
                    return Ok(shell.last_status());
                }
            }
        }
        pending.clear();
    }
}

#[cfg(windows)]
fn handoff(state: &[u8]) -> io::Result<i32> {
    use std::{
        io::Read,
        process::{Command, Stdio},
    };
    let mut child = Command::new(env::current_exe()?)
        .arg("--resume-update")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let ready = (|| -> io::Result<()> {
        let mut input = child.stdin.take().unwrap();
        input.write_all(&(state.len() as u64).to_le_bytes())?;
        input.write_all(state)?;
        drop(input);
        let mut ack = [0; 2];
        child.stdout.take().unwrap().read_exact(&mut ack)?;
        if &ack != b"OK" {
            return Err(io::Error::other("updated shell did not start"));
        }
        Ok(())
    })();
    if let Err(error) = ready {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(child.wait()?.code().unwrap_or(1))
}
