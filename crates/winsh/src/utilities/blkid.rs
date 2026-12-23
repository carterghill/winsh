use super::mounts::resolve_source;
use crate::{Shell, ShellIo, platform::volumes};
use std::{ffi::OsString, io};

pub(crate) const HELP: &str = "\
Usage: blkid [-s TAG]... [-o full|value|device] [DEVICE ...]
       blkid -L LABEL | -U UUID
Tags: UUID, LABEL, TYPE. Device lookups print a Windows volume GUID path.
";

pub(super) fn run(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if matches!(args,[a] if a=="--help" || a=="-h") {
        io.out(format_args!("{HELP}"))?;
        return Ok(0);
    }
    let mut args = args.iter();
    let mut lookup = None;
    let mut format = "full";
    let mut tags = Vec::new();
    let mut operands = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--" {
            operands.extend(args);
            break;
        }
        let Some(s) = arg.to_str().filter(|s| s.starts_with('-') && *s != "-") else {
            operands.push(arg);
            continue;
        };
        let (flag, attached) = match s {
            "--label" => ("-L", ""),
            "--uuid" => ("-U", ""),
            "--output" => ("-o", ""),
            "--match-tag" => ("-s", ""),
            _ if ["-L", "-U", "-o", "-s"].iter().any(|p| s.starts_with(p)) => s.split_at(2),
            _ => return Err(io::Error::other(format!("unsupported option {s}"))),
        };
        let value = if attached.is_empty() {
            args.next()
                .and_then(|v| v.to_str())
                .ok_or_else(|| io::Error::other(format!("{flag} needs a value")))?
        } else {
            attached
        };
        match flag {
            "-s" => tags.push(value),
            "-o" if matches!(value, "full" | "value" | "device") => format = value,
            "-o" => {
                return Err(io::Error::other(format!(
                    "unsupported output format {value}"
                )));
            }
            _ if lookup.is_none() => lookup = Some((flag, value)),
            _ => return Err(io::Error::other("specify a single label or UUID lookup")),
        }
    }
    let volumes = volumes::local_volumes()?;
    if let Some((flag, value)) = lookup {
        if !operands.is_empty() || !tags.is_empty() || format != "full" {
            return Err(io::Error::other(
                "label and UUID lookups take no other selectors",
            ));
        }
        let mut found = None;
        for v in &volumes {
            let matches = if flag == "-U" {
                v.name
                    .to_str()
                    .and_then(volumes::uuid)
                    .is_some_and(|u| u.eq_ignore_ascii_case(value))
            } else {
                !value.is_empty()
                    && volumes::filesystem(&v.name).is_some_and(|(_, label)| label == value)
            };
            if matches && found.replace(&v.name).is_some() {
                io.err(format_args!("blkid: ambiguous {value}\n"))?;
                return Ok(2);
            }
        }
        let Some(root) = found else {
            return Ok(2);
        };
        io.out(format_args!("{}\n", root.to_string_lossy()))?;
        return Ok(0);
    }
    let mut missing = false;
    let roots = if operands.is_empty() {
        volumes.iter().map(|v| v.name.clone()).collect()
    } else {
        let mut roots = Vec::new();
        for operand in operands {
            match resolve_source(shell, &volumes, operand) {
                Ok(root) => roots.push(root),
                Err(err) => {
                    missing = true;
                    io.err(format_args!("blkid: {err}\n"))?;
                }
            }
        }
        roots
    };
    let mut emitted = false;
    for root in roots {
        let name = root.to_string_lossy();
        let info = volumes::filesystem(&root);
        let values = [
            ("UUID", volumes::uuid(&name)),
            (
                "LABEL",
                info.as_ref()
                    .map(|(_, l)| l.as_str())
                    .filter(|l| !l.is_empty()),
            ),
            ("TYPE", info.as_ref().map(|(k, _)| k.as_str())),
        ];
        let fields: Vec<_> = values
            .into_iter()
            .filter_map(|(k, v)| {
                v.filter(|_| tags.is_empty() || tags.contains(&k))
                    .map(|v| (k, v))
            })
            .collect();
        if fields.is_empty() {
            continue;
        }
        match format {
            "device" => io.out(format_args!("{name}\n"))?,
            "value" => {
                for (_, v) in fields {
                    io.out(format_args!("{v}\n"))?;
                }
            }
            _ => {
                io.out(format_args!("{name}:"))?;
                for (k, v) in fields {
                    io.out(format_args!(
                        " {k}=\"{}\"",
                        v.replace('\\', "\\\\").replace('"', "\\\"")
                    ))?;
                }
                io.out(format_args!("\n"))?;
            }
        }
        emitted = true;
    }
    Ok(if emitted && !missing { 0 } else { 2 })
}
