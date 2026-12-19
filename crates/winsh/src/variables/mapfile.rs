use super::*;
use crate::{Outcome, language_builtins::fail};
use std::io;

pub(crate) fn mapfile(
    shell: &mut Shell,
    name: &str,
    args: &[OsString],
    io: &mut ShellIo,
) -> io::Result<Outcome> {
    let mut args = args.iter();
    let mut trim = false;
    let mut delimiter = b'\n';
    let mut skip = 0;
    let mut count = 0;
    let mut origin = None;
    let mut target = None;
    while let Some(arg) = args.next() {
        let Some(text) = arg.to_str() else {
            return fail(io, name, "invalid argument", 2);
        };
        if text == "--" {
            target = args.next().and_then(|s| s.to_str());
            break;
        }
        let Some(mut flags) = text.strip_prefix('-') else {
            target = Some(text);
            break;
        };
        while let Some(flag) = flags.chars().next() {
            flags = &flags[flag.len_utf8()..];
            if flag == 't' {
                trim = true;
                continue;
            }
            if !"dnsOu".contains(flag) {
                return fail(io, name, "unsupported mapfile option", 2);
            }
            let value = if flags.is_empty() {
                args.next().and_then(|s| s.to_str())
            } else {
                Some(flags)
            };
            let Some(value) = value else {
                return fail(io, name, "option requires an argument", 2);
            };
            if flag == 'd' {
                delimiter = value.as_bytes().first().copied().unwrap_or(0);
            } else {
                let Ok(n) = value.parse::<i64>() else {
                    return fail(io, name, "expected a nonnegative number", 2);
                };
                if n < 0 {
                    return fail(io, name, "expected a nonnegative number", 2);
                }
                match flag {
                    's' => skip = n,
                    'n' => count = n,
                    'O' => origin = Some(n),
                    'u' if n != 0 => return fail(io, name, "only standard input is supported", 1),
                    _ => {}
                }
            }
            break;
        }
    }
    let target = target.unwrap_or("MAPFILE");
    if args.next().is_some() || !syntax::valid_name(target) {
        return fail(io, name, "expected one array name", 1);
    }
    if let Err(e) = shell
        .writable(target)
        .and_then(|_| shell.make_array(target, false, origin.is_none()))
    {
        return fail(io, name, e, 1);
    }
    let mut stored = 0;
    let mut bytes = Vec::new();
    while count == 0 || stored < count {
        bytes.clear();
        let terminated = loop {
            let Some(byte) = io.read_byte()? else {
                break false;
            };
            if byte == delimiter {
                if !trim && byte != 0 {
                    bytes.push(byte);
                }
                break true;
            }
            if byte != 0 {
                bytes.push(byte);
            }
        };
        if !terminated && bytes.is_empty() {
            break;
        }
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let Some(index) = origin.unwrap_or(0).checked_add(stored) else {
            return fail(io, name, "array index overflow", 1);
        };
        let Ok(value) = std::str::from_utf8(&bytes) else {
            return fail(io, name, "input must be UTF-8", 1);
        };
        if let Err(e) = shell.assign_value(&format!("{target}[{index}]"), value.into(), false) {
            return fail(io, name, e, 1);
        }
        stored += 1;
    }
    Ok(Outcome::Continue(0))
}
