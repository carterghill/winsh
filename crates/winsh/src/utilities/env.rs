use super::Utility;
use crate::{Shell, ShellIo, exec};
use std::{ffi::OsString, io};

#[derive(Default)]
struct Options<'a> {
    clear: bool,
    null: bool,
    unset: Vec<&'a str>,
    set: Vec<(&'a str, &'a str)>,
    command: &'a [OsString],
}

fn parse(mut args: &[OsString]) -> Result<Options<'_>, String> {
    let mut opts = Options::default();
    while let Some((arg, rest)) = args.split_first() {
        let Some(s) = arg.to_str().filter(|s| s.starts_with('-')) else {
            break;
        };
        args = rest;
        match s {
            "--" => break,
            "-" => {
                opts.clear = true;
                break;
            }
            "--ignore-environment" => opts.clear = true,
            "--null" => opts.null = true,
            _ if s.starts_with("--unset=") => opts.unset.push(&s[8..]),
            _ => {
                let mut flags = s[1..].chars();
                while let Some(flag) = flags.next() {
                    match flag {
                        'i' => opts.clear = true,
                        '0' => opts.null = true,
                        'u' => {
                            let name = if flags.as_str().is_empty() {
                                let (name, rest) =
                                    args.split_first().ok_or("-u requires a name")?;
                                args = rest;
                                name.to_str().ok_or("invalid environment name")?
                            } else {
                                flags.as_str()
                            };
                            opts.unset.push(name);
                            break;
                        }
                        _ => return Err(format!("invalid option {s}")),
                    }
                }
            }
        }
    }
    if opts.unset.iter().any(|s| s.is_empty() || s.contains('=')) {
        return Err("invalid name for -u".into());
    }
    while let Some((arg, rest)) = args.split_first() {
        let Some((name, value)) = arg.to_str().and_then(|s| s.split_once('=')) else {
            break;
        };
        if name.is_empty() {
            return Err("empty environment variable name".into());
        }
        opts.set.push((name, value));
        args = rest;
    }
    if opts.null && !args.is_empty() {
        return Err("-0 cannot be used with a command".into());
    }
    opts.command = args;
    Ok(opts)
}

pub(super) fn reads_stdin(mut args: &[OsString]) -> bool {
    while let Ok(opts) = parse(args) {
        let Some((name, rest)) = opts.command.split_first() else {
            break;
        };
        match Utility::from_name(name) {
            Some(Utility::Env) => args = rest,
            Some(utility) => return utility.reads_stdin(rest),
            None => break,
        }
    }
    false
}

pub(super) fn run(shell: &Shell, mut args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    // Only exported values belong to env. A fresh session also isolates PATH
    // lookup from unexported variables, functions and aliases.
    let mut child = Shell::with_environment(shell.cwd.clone(), [])?;
    child.environment.clone_from(&shell.environment);
    child.cancellation.clone_from(&shell.cancellation);
    child.traps = shell.traps.script_child();
    child.source_depth = shell.source_depth;
    loop {
        let opts = parse(args).map_err(io::Error::other)?;
        if opts.clear {
            child.environment.clear();
        }
        for name in opts.unset {
            child.unset(name);
        }
        for (name, value) in opts.set {
            child.set_env(name, value.into());
        }
        let Some((name, rest)) = opts.command.split_first() else {
            let end = if opts.null { '\0' } else { '\n' };
            for (key, value) in child.environment() {
                io.out(format_args!(
                    "{}={}{end}",
                    key.to_string_lossy(),
                    value.to_string_lossy()
                ))?;
            }
            return Ok(0);
        };
        match Utility::from_name(name) {
            Some(Utility::Env) if rest != ["--help"] => args = rest,
            Some(utility) => return utility.run(&child, rest, io),
            None => return exec::run(&child, opts.command, io),
        }
    }
}
