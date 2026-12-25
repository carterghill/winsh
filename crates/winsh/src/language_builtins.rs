use crate::{Outcome, Shell, ShellIo, shell::Flow, variables};
use std::{
    ffi::{OsStr, OsString},
    io,
};

pub(crate) const NAMES: &[&str] = &[
    ":",
    "true",
    "false",
    "echo",
    "printf",
    "test",
    "[",
    "export",
    "unset",
    "local",
    "set",
    "shift",
    "return",
    "break",
    "continue",
    ".",
    "source",
    "read",
    "command",
    "type",
    "which",
    "getopts",
    "trap",
    "exec",
    "setopt",
    "unsetopt",
    "declare",
    "typeset",
    "readonly",
    "mapfile",
    "readarray",
];
pub(crate) fn dispatch(
    shell: &mut Shell,
    name: &str,
    args: &[OsString],
    io: &mut ShellIo,
) -> io::Result<Outcome> {
    let status = match name {
        "command" => return crate::controls::command(shell, args, io),
        "type" | "which" => return crate::lookup::describe(shell, name, args, io),
        "getopts" => return crate::controls::getopts(shell, args, io),
        "trap" => return crate::traps::builtin(shell, args, io),
        "exec" => return crate::controls::exec(shell, args, io),
        ":" | "true" => 0,
        "false" => 1,
        "echo" => {
            let mut args = args;
            let newline = args.first().is_none_or(|a| a != "-n");
            if !newline {
                args = &args[1..];
            }
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    io.out(format_args!(" "))?;
                }
                io.out(format_args!("{}", arg.to_string_lossy()))?;
            }
            if newline {
                io.out(format_args!("\n"))?;
            }
            0
        }
        "printf" => match printf(args, io) {
            Ok(()) => 0,
            Err(message) => return fail(io, name, message, 2),
        },
        "test" | "[" => {
            let args = if name == "[" {
                if args.last().is_none_or(|s| s != "]") {
                    return fail(io, name, "missing ]", 2);
                }
                &args[..args.len() - 1]
            } else {
                args
            };
            match test(shell, args, io) {
                Ok(value) => i32::from(!value),
                Err(message) => return fail(io, name, message, 2),
            }
        }
        "mapfile" | "readarray" => return variables::mapfile(shell, name, args, io),
        _ if variables::is_declaration(name) => {
            if args.is_empty() && name == "export" {
                for (key, value) in shell.environment() {
                    io.out(format_args!(
                        "export {}='{}'\n",
                        key.to_string_lossy(),
                        value.to_string_lossy().replace('\'', "'\\''")
                    ))?;
                }
                for key in &shell.unassigned_exports {
                    io.out(format_args!("export {}\n", key.to_string_lossy()))?;
                }
                return Ok(Outcome::Continue(0));
            }
            return variables::declare(shell, name, args, &Default::default(), io);
        }
        "unset" => {
            let (functions, args) = if args.first().is_some_and(|s| s == "-f") {
                (true, &args[1..])
            } else if args.first().is_some_and(|s| s == "-v" || s == "--") {
                (false, &args[1..])
            } else {
                (false, args)
            };
            for arg in args {
                if !functions && let Some((base, key)) = arg.to_str().and_then(variables::reference)
                {
                    if let Err(e) = shell.writable(base) {
                        return fail(io, name, e, 1);
                    }
                    let key = match shell.builtin_key(base, key) {
                        Ok(k) => k,
                        Err(e) => return fail(io, name, e, 1),
                    };
                    shell.remove_element(base, &key);
                    continue;
                }
                let Some(key) = arg.to_str().filter(|k| crate::syntax::valid_name(k)) else {
                    return fail(io, name, "invalid identifier", 1);
                };
                if functions {
                    shell.functions.remove(key);
                } else {
                    if let Err(e) = shell.writable(key) {
                        return fail(io, name, e, 1);
                    }
                    shell.unset(key);
                }
            }
            0
        }
        "set" => match set(shell, args) {
            Ok(()) => 0,
            Err(message) => return fail(io, name, message, 2),
        },
        "setopt" | "unsetopt" => {
            let [option] = args else {
                return fail(io, name, "expected PROMPT_SUBST", 2);
            };
            let option = option.to_string_lossy().replace('_', "");
            if !option.eq_ignore_ascii_case("promptsubst") {
                return fail(io, name, "only PROMPT_SUBST is supported", 2);
            }
            shell.options.prompt_subst = name == "setopt";
            0
        }
        "shift" => {
            let n = match count(args, 1) {
                Ok(n) => n,
                Err(message) => return fail(io, name, message, 2),
            };
            if n > shell.positional.len() {
                return fail(io, name, "shift count exceeds number of arguments", 1);
            }
            shell.positional.drain(..n);
            0
        }
        "return" => {
            if shell.function_depth == 0 && shell.source_depth == 0 {
                return fail(
                    io,
                    name,
                    "only valid inside a function or sourced script",
                    1,
                );
            }
            let n = match count(args, shell.last_status() as usize) {
                Ok(n) => n,
                Err(message) => return fail(io, name, message, 2),
            };
            let status = (n % 256) as i32;
            shell.flow = Some(Flow::Return(status));
            status
        }
        "break" | "continue" => {
            let n = match count(args, 1) {
                Ok(n) if n > 0 => n,
                _ => return fail(io, name, "positive loop count required", 1),
            };
            if shell.loop_depth == 0 {
                return fail(io, name, "only valid inside a loop", 1);
            }
            let n = n.min(shell.loop_depth);
            shell.flow = Some(if name == "break" {
                Flow::Break(n)
            } else {
                Flow::Continue(n)
            });
            0
        }
        "." | "source" => {
            if shell.source_depth >= 64 {
                return fail(io, name, "source nesting limit (64)", 2);
            }
            let args = args.strip_prefix(&[OsString::from("--")]).unwrap_or(args);
            let Some(file) = args.first() else {
                return fail(io, name, "filename required", 2);
            };
            let source = match crate::exec::source_file(shell, file).and_then(io::read_to_string) {
                Ok(s) => s,
                Err(e) => return fail(io, name, e, 1),
            };
            let previous = if args.len() > 1 {
                Some(std::mem::replace(&mut shell.positional, args[1..].to_vec()))
            } else {
                None
            };
            shell.source_depth += 1;
            let result = shell.run(
                source
                    .trim_start_matches('\u{feff}')
                    .replace("\r\n", "\n")
                    .as_str(),
                io,
            );
            shell.source_depth -= 1;
            if let Some(previous) = previous {
                shell.positional = previous;
            }
            if let Some(Flow::Return(status)) = shell.flow {
                shell.flow = None;
                return Ok(Outcome::Continue(status));
            }
            return result;
        }
        "read" => return read(shell, args, io),
        _ => unreachable!(),
    };
    Ok(Outcome::Continue(status))
}
pub(crate) fn fail(
    io: &mut ShellIo,
    name: &str,
    message: impl std::fmt::Display,
    status: i32,
) -> io::Result<Outcome> {
    io.err(format_args!("winsh: {name}: {message}\n"))?;
    Ok(Outcome::Continue(status))
}

fn set(shell: &mut Shell, mut args: &[OsString]) -> Result<(), &'static str> {
    if args.is_empty() {
        return Err("expected shell options or -- [arguments...]");
    }
    while let Some((arg, rest)) = args.split_first() {
        if arg == "--" {
            shell.positional = rest.to_vec();
            return Ok(());
        }
        let Some((prefix, flags)) = arg.to_str().and_then(|s| s.split_at_checked(1)) else {
            break;
        };
        if !matches!(prefix, "-" | "+") || flags.is_empty() {
            break;
        }
        let enabled = prefix == "-";
        args = rest;
        for flag in flags.chars() {
            let option = match flag {
                'e' => "errexit",
                'u' => "nounset",
                'o' => {
                    let (option, rest) =
                        args.split_first().ok_or("expected option name after o")?;
                    args = rest;
                    option.to_str().ok_or("invalid option name")?
                }
                _ => return Err("unsupported shell option"),
            };
            match option {
                "errexit" => shell.options.errexit = enabled,
                "nounset" => shell.options.nounset = enabled,
                "pipefail" => shell.options.pipefail = enabled,
                #[cfg(windows)]
                "powershell" => shell.options.powershell = enabled,
                _ => return Err("unsupported shell option"),
            }
        }
    }
    if !args.is_empty() {
        shell.positional = args.to_vec();
    }
    Ok(())
}
fn count(args: &[OsString], default: usize) -> Result<usize, &'static str> {
    if args.len() > 1 {
        return Err("too many arguments");
    }
    args.first().map_or(Ok(default), |arg| {
        arg.to_str()
            .and_then(|s| s.parse().ok())
            .ok_or("nonnegative integer required")
    })
}
fn printf(args: &[OsString], io: &mut ShellIo) -> Result<(), String> {
    let args = args.strip_prefix(&[OsString::from("--")]).unwrap_or(args);
    let Some(format) = args.first().and_then(|a| a.to_str()) else {
        return Err("format required".into());
    };
    let mut index = 1;
    loop {
        let before = index;
        let mut chars = format.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                let next = chars.next().ok_or("trailing backslash in format")?;
                let ch = escape(next)?;
                io.out(format_args!("{ch}")).map_err(|e| e.to_string())?;
            } else if ch == '%' {
                let spec = chars.next().ok_or("missing format specifier")?;
                if spec == '%' {
                    io.out(format_args!("%")).map_err(|e| e.to_string())?;
                    continue;
                }
                let value = args
                    .get(index)
                    .map(OsString::as_os_str)
                    .unwrap_or(OsStr::new(""));
                index += 1;
                let text = value.to_string_lossy();
                let rendered = match spec {
                    's' => text.into_owned(),
                    'b' => {
                        let mut out = String::new();
                        let mut chars = text.chars();
                        while let Some(ch) = chars.next() {
                            out.push(if ch == '\\' {
                                escape(chars.next().ok_or("trailing backslash")?)?
                            } else {
                                ch
                            });
                        }
                        out
                    }
                    'd' | 'i' | 'u' | 'x' | 'X' | 'o' => {
                        let value = if text.is_empty() {
                            0
                        } else {
                            crate::arithmetic::integer_literal(text.trim_start())
                                .ok_or("numeric argument required")?
                        };
                        match spec {
                            'x' => format!("{:x}", value as u64),
                            'X' => format!("{:X}", value as u64),
                            'o' => format!("{:o}", value as u64),
                            'u' => (value as u64).to_string(),
                            _ => i64::try_from(value)
                                .map_err(|_| "numeric argument out of range")?
                                .to_string(),
                        }
                    }
                    _ => return Err(format!("unsupported format specifier %{spec}")),
                };
                io.out(format_args!("{rendered}"))
                    .map_err(|e| e.to_string())?;
            } else {
                io.out(format_args!("{ch}")).map_err(|e| e.to_string())?;
            }
        }
        if index == before || index >= args.len() {
            break;
        }
    }
    Ok(())
}
fn escape(ch: char) -> Result<char, String> {
    match ch {
        '0' => Ok('\0'),
        'n' => Ok('\n'),
        'r' => Ok('\r'),
        't' => Ok('\t'),
        'a' => Ok('\u{7}'),
        'b' => Ok('\u{8}'),
        'v' => Ok('\u{b}'),
        'f' => Ok('\u{c}'),
        '\\' => Ok('\\'),
        _ => Err(format!("unsupported escape \\{ch}")),
    }
}
fn test(shell: &Shell, args: &[OsString], io: &ShellIo) -> Result<bool, String> {
    let text = |n: usize| args[n].to_string_lossy();
    match args.len() {
        0 => Ok(false),
        1 => Ok(!args[0].is_empty()),
        2 => match text(0).as_ref() {
            "!" => Ok(!test(shell, &args[1..], io)?),
            "-n" => Ok(!args[1].is_empty()),
            "-z" => Ok(args[1].is_empty()),
            "-t" => Ok(io.is_terminal(text(1).trim().parse().map_err(|_| "integer required")?)),
            op @ ("-e" | "-f" | "-d" | "-s" | "-r" | "-w" | "-x" | "-L" | "-h") => {
                Ok(crate::platform::file_test(shell.cwd(), op, &args[1]))
            }
            _ => Err("unsupported unary test operator".into()),
        },
        3 => match text(1).as_ref() {
            "=" | "==" => Ok(args[0] == args[2]),
            "!=" => Ok(args[0] != args[2]),
            "<" => Ok(args[0] < args[2]),
            ">" => Ok(args[0] > args[2]),
            "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge" => {
                let a: i64 = text(0).parse().map_err(|_| "integer required")?;
                let b: i64 = text(2).parse().map_err(|_| "integer required")?;
                Ok(match text(1).as_ref() {
                    "-eq" => a == b,
                    "-ne" => a != b,
                    "-lt" => a < b,
                    "-le" => a <= b,
                    "-gt" => a > b,
                    _ => a >= b,
                })
            }
            _ if args[0] == "!" => Ok(!test(shell, &args[1..], io)?),
            _ => Err("unsupported binary test operator".into()),
        },
        _ if args[0] == "!" => Ok(!test(shell, &args[1..], io)?),
        _ => Err("use shell && / || to combine tests".into()),
    }
}
fn read(shell: &mut Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<Outcome> {
    let mut raw = false;
    let mut array = false;
    let mut args = args;
    while let Some(flag) = args.first().and_then(|s| s.to_str()) {
        match flag {
            "-r" => raw = true,
            "-ra" | "-a" => {
                raw |= flag == "-ra";
                array = true;
                args = &args[1..];
                break;
            }
            "--" => {
                args = &args[1..];
                break;
            }
            _ => break,
        }
        args = &args[1..];
    }
    if array && args.len() != 1 {
        return fail(io, "read", "expected an array name", 2);
    }
    let default = [OsString::from("REPLY")];
    let names = if args.is_empty() { &default[..] } else { args };
    if names
        .iter()
        .any(|n| n.to_str().is_none_or(|n| !crate::syntax::valid_name(n)))
    {
        return fail(io, "read", "invalid variable name", 2);
    }
    let mut bytes = Vec::new();
    let mut escaped = Vec::new();
    let mut physical = Vec::new();
    let eof = loop {
        let terminated = io.read_record(&mut physical, b'\n', true)?;
        if raw || (bytes.is_empty() && !physical.contains(&b'\\')) {
            bytes = physical;
            break !terminated;
        }
        // Strip the physical line ending before interpreting a trailing
        // backslash as a continuation, for both LF and CRLF.
        let mut escape = false;
        for &byte in &physical {
            if escape {
                escaped.resize(bytes.len(), false);
                escaped.push(true);
                escape = false;
            } else if byte == b'\\' {
                escape = true;
                continue;
            }
            bytes.push(byte);
        }
        if !escape || !terminated {
            break !terminated;
        }
    };
    let line = String::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "read input must be UTF-8"))?;
    if array {
        let name = names[0].to_str().unwrap();
        if let Err(e) = shell
            .writable(name)
            .and_then(|_| shell.make_array(name, false, true))
        {
            return fail(io, "read", e, 1);
        }
        let mut fields = Vec::new();
        let mut start = 0;
        for (range, whitespace) in crate::ifs::Ifs::new(shell, &escaped).separators(&line) {
            if range.start > start || !whitespace {
                fields.push(&line[start..range.start]);
            }
            start = range.end;
        }
        if start < line.len() {
            fields.push(&line[start..]);
        }
        for (i, value) in fields.into_iter().enumerate() {
            if let Err(e) = shell.assign_value(&format!("{name}[{i}]"), value.into(), false) {
                return fail(io, "read", e, 1);
            }
        }
    } else if args.is_empty() {
        if let Err(e) = shell.assign_value("REPLY", line.into(), false) {
            return fail(io, "read", e, 1);
        }
    } else {
        let fields = crate::ifs::Ifs::new(shell, &escaped).read_fields(&line, names.len());
        for (name, value) in names.iter().zip(fields) {
            if let Err(e) = shell.assign_value(name.to_str().unwrap(), value.into(), false) {
                return fail(io, "read", e, 1);
            }
        }
    }
    Ok(Outcome::Continue(i32::from(eof)))
}
