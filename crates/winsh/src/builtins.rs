use std::{ffi::OsString, fs, io, path::Path};

use crate::{Outcome, Shell, ShellIo, platform};

pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    [
        "cd",
        "clear",
        "cls",
        "history",
        #[cfg(windows)]
        "open",
        "pwd",
        "exit",
        "help",
        "man",
        "alias",
        "unalias",
        #[cfg(windows)]
        "update",
        #[cfg(windows)]
        "startup",
        "version",
        "winsh_prompt_info",
    ]
    .into_iter()
    .chain(crate::jobs::BUILTINS.iter().copied())
    .chain(crate::language_builtins::NAMES.iter().copied())
}

pub(crate) fn recognizes(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| names().any(|builtin| builtin == name))
}

pub(crate) fn dispatch(
    shell: &mut Shell,
    arguments: &[OsString],
    io: &mut ShellIo,
) -> io::Result<Option<Outcome>> {
    let args = &arguments[1..];
    let outcome = match arguments[0].to_str() {
        Some("pwd") => pwd(shell, args, io)?,
        Some("cd") => cd(shell, args, io)?,
        #[cfg(windows)]
        Some("open") => open(shell, args, io, platform::explore)?,
        Some(name @ ("clear" | "cls")) => {
            if !args.is_empty() {
                return fail(io, name, "expected no arguments", 2).map(Some);
            }
            #[cfg(windows)]
            if io.is_terminal(1)
                && let Some(file) = io.output_file()?
                && !platform::enable_virtual_terminal_output(&file)
            {
                return fail(io, name, "cannot enable terminal output", 1).map(Some);
            }
            io.out(format_args!("\x1b[2J\x1b[H"))?;
            io.output().flush()?;
            Outcome::Continue(0)
        }
        Some("history") => Outcome::Continue(shell.history_builtin(args, io)?),
        Some("exit") => exit(shell, args, io)?,
        Some(name @ ("help" | "man")) => Outcome::Continue(crate::manual::run(name, args, io)?),
        #[cfg(windows)]
        Some("update") => Outcome::Continue(crate::update::run(shell, args, io)?),
        #[cfg(windows)]
        Some("startup") => Outcome::Continue(crate::startup::run(shell, args, io)?),
        Some("version") => {
            if !args.is_empty() {
                return fail(io, "version", "expected no arguments", 2).map(Some);
            }
            io.out(format_args!("winsh {}\n", env!("CARGO_PKG_VERSION")))?;
            Outcome::Continue(0)
        }
        Some("winsh_prompt_info") => {
            if !args.is_empty() {
                return fail(io, "winsh_prompt_info", "expected no arguments", 2).map(Some);
            }
            crate::prompt::set_prompt_info(shell);
            Outcome::Continue(0)
        }
        Some("alias") => Outcome::Continue(crate::aliases::define(shell, args, io)?),
        Some("unalias") => Outcome::Continue(crate::aliases::remove(shell, args, io)?),
        Some("kill") if shell.kill_self(args) => Outcome::Continue(0),
        Some(name) if crate::jobs::BUILTINS.contains(&name) => {
            Outcome::Continue(shell.jobs.builtin(name, args, io)?)
        }
        Some(name) if crate::language_builtins::NAMES.contains(&name) => {
            crate::language_builtins::dispatch(shell, name, args, io)?
        }
        _ => return Ok(None),
    };
    Ok(Some(outcome))
}

fn fail(
    io: &mut ShellIo,
    command: &str,
    message: impl std::fmt::Display,
    status: i32,
) -> io::Result<Outcome> {
    io.err(format_args!("winsh: {command}: {message}\n"))?;
    Ok(Outcome::Continue(status))
}

// Shared -L/-P/-- parsing for cd and pwd.
fn directory_options(args: &[OsString]) -> Result<(bool, &[OsString]), &OsString> {
    let mut physical = false;
    for (index, arg) in args.iter().enumerate() {
        if arg == "--" {
            return Ok((physical, &args[index + 1..]));
        }
        let Some(option) = arg
            .to_str()
            .filter(|arg| arg.starts_with('-') && *arg != "-")
        else {
            return Ok((physical, &args[index..]));
        };
        for flag in option[1..].chars() {
            match flag {
                'L' => physical = false,
                'P' => physical = true,
                _ => return Err(arg),
            }
        }
    }
    Ok((physical, &[]))
}

fn pwd(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<Outcome> {
    let (physical, _) = match directory_options(args) {
        Ok(options) => options,
        Err(arg) => {
            return fail(
                io,
                "pwd",
                format_args!("invalid option: {}", arg.to_string_lossy()),
                2,
            );
        }
    };
    let path = if physical {
        match fs::canonicalize(&shell.cwd) {
            Ok(path) => path,
            Err(error) => return fail(io, "pwd", error, 1),
        }
    } else {
        shell.cwd.clone()
    };
    io.out(format_args!("{}\n", path.display()))?;
    Ok(Outcome::Continue(0))
}

fn cd(shell: &mut Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<Outcome> {
    let (physical, args) = match directory_options(args) {
        Ok(options) => options,
        Err(arg) => {
            return fail(
                io,
                "cd",
                format_args!("invalid option: {}", arg.to_string_lossy()),
                2,
            );
        }
    };
    if args.len() > 1 {
        return fail(io, "cd", "too many arguments", 1);
    }
    let print = args.first().is_some_and(|arg| arg == "-");
    let target = match args.first() {
        Some(_) if print => {
            let Some(previous) = shell.var("OLDPWD") else {
                return fail(io, "cd", "OLDPWD is not set", 1);
            };
            previous.to_owned()
        }
        Some(arg) => arg.clone(),
        None => {
            let Some(home) = shell.home() else {
                return fail(io, "cd", "HOME is not set", 1);
            };
            home.to_owned()
        }
    };
    let changed = (|| {
        let path = platform::absolute(&shell.cwd, Path::new(&target))?;
        platform::directory(&path, physical)
    })();
    let destination = match changed {
        Ok(path) => path,
        Err(error) => {
            return fail(
                io,
                "cd",
                format_args!("{}: {error}", target.to_string_lossy()),
                1,
            );
        }
    };
    shell.set_env("OLDPWD", shell.cwd.clone().into_os_string());
    shell.cwd = destination;
    shell.set_env("PWD", shell.cwd.clone().into_os_string());
    if print {
        io.out(format_args!("{}\n", shell.cwd.display()))?;
    }
    Ok(Outcome::Continue(0))
}

#[cfg(windows)]
fn open(
    shell: &Shell,
    args: &[OsString],
    io: &mut ShellIo,
    explore: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<Outcome> {
    let args = args.strip_prefix(&[OsString::from("--")]).unwrap_or(args);
    let target = match args {
        [] => Path::new("."),
        [dir] if dir.is_empty() => return fail(io, "open", "empty directory name", 1),
        [dir] => Path::new(dir),
        _ => return fail(io, "open", "too many arguments", 2),
    };
    let result = platform::absolute(&shell.cwd, target)
        .and_then(|path| platform::directory(&path, false))
        .and_then(|path| explore(&path));
    match result {
        Ok(()) => Ok(Outcome::Continue(0)),
        Err(error) => fail(io, "open", format_args!("{}: {error}", target.display()), 1),
    }
}

fn exit(shell: &mut Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<Outcome> {
    let args = args.strip_prefix(&[OsString::from("--")]).unwrap_or(args);
    let status = if let Some((value, rest)) = args.split_first() {
        let Some(status) = value.to_str().and_then(|s| s.trim().parse::<i64>().ok()) else {
            io.err(format_args!(
                "winsh: exit: {}: numeric argument required\n",
                value.to_string_lossy()
            ))?;
            return Ok(Outcome::Exit(2));
        };
        if !rest.is_empty() {
            return fail(io, "exit", "too many arguments", 1);
        }
        status.rem_euclid(256) as i32
    } else {
        shell.last_status()
    };
    // Explicit exit runs cleanup while function locals, arguments and redirects are in scope.
    Ok(Outcome::Exit(shell.finish(status, io)?))
}

#[cfg(windows)]
#[test]
fn open_passes_the_resolved_session_directory_to_explorer() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let work = root.path().join("work");
    let other = root.path().join("other café");
    fs::create_dir(&work)?;
    fs::create_dir(&other)?;
    let shell = Shell::with_environment(work.clone(), [])?;
    let mut io = ShellIo::inherited();
    for (args, expected) in [
        (vec![], &work),
        (vec![".".into()], &work),
        (vec!["--".into(), "../other café".into()], &other),
        (vec![other.clone().into_os_string()], &other),
    ] {
        let mut opened = None;
        let outcome = open(&shell, &args, &mut io, |path| {
            opened = Some(path.to_owned());
            Ok(())
        })?;
        assert_eq!(outcome, Outcome::Continue(0));
        assert_eq!(opened.as_ref(), Some(expected));
    }
    Ok(())
}
