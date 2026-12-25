#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use std::{env, ffi::OsString, io, path::PathBuf};
    use winsh_terminal::window;

    // The GUI subsystem gives sign-in a windowless entry point. Keep this
    // outside the normal error path so a broken installation never pops a dialog.
    if env::args_os().nth(1).as_deref() == Some("--startup".as_ref()) {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let result = env::current_exe().and_then(|exe| {
            Command::new(exe.with_file_name("winsh.exe"))
                .arg("--startup-login")
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        });
        std::process::exit(if result.is_ok_and(|status| status.success()) {
            0
        } else {
            1
        });
    }

    fn run() -> io::Result<i32> {
        let mut program = env::current_exe()?.with_file_name("winsh.exe");
        let mut arguments: Vec<OsString> = Vec::new();
        let mut options = env::args_os().skip(1);
        while let Some(option) = options.next() {
            match option.to_str() {
                Some("--help" | "-h") => {
                    window::message(
                        "winsh terminal\n\nUsage: winsh-terminal [--cwd <directory>] [--shell <executable>] [-- <shell arguments>]\n\nBy default, launches winsh.exe beside this executable.\nBuild both executables with: cargo build --workspace\n\nView or edit terminal shortcuts in %APPDATA%\\winsh\\keymap.json. Saved bindings apply to open windows.\nUse the mouse wheel to scroll and Ctrl+F to search scrollback. Change terminal.search_shortcut in settings.json. Winsh accepts Ctrl+C to interrupt and Ctrl+Z to stop a foreground job.",
                        false,
                    );
                    return Ok(0);
                }
                Some("--cwd") => {
                    let directory = options.next().ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "--cwd requires a directory")
                    })?;
                    env::set_current_dir(directory)?;
                }
                Some("--shell") => {
                    program = PathBuf::from(options.next().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "--shell requires an executable path",
                        )
                    })?)
                }
                Some("--") => {
                    arguments.extend(options);
                    break;
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "unsupported argument; use --help",
                    ));
                }
            }
        }
        if !program.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "Shell executable not found: {}\n\nBuild both executables with cargo build --workspace, or use --shell <path>.",
                    program.display()
                ),
            ));
        }
        window::run(&program, &arguments)
    }

    let status = match run() {
        Ok(status) => status,
        Err(error) => {
            window::message(&error.to_string(), true);
            1
        }
    };
    std::process::exit(status);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("winsh-terminal requires Windows 10 version 1809 or later (ConPTY).");
    std::process::exit(1);
}
