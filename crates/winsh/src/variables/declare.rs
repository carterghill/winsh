use super::*;
use crate::{Outcome, language_builtins::fail};
use std::{collections::BTreeSet, io};

pub(crate) fn is_declaration(name: &str) -> bool {
    matches!(
        name,
        "declare" | "typeset" | "local" | "readonly" | "export"
    )
}

fn quote(value: &OsStr) -> String {
    let mut out = String::from("\"");
    for c in value.to_string_lossy().chars() {
        if matches!(c, '$' | '\\' | '"' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn print(shell: &Shell, key: &str, io: &mut ShellIo) -> io::Result<()> {
    let default = Attributes::default();
    let attrs = shell.attributes.get(key).unwrap_or(&default);
    let mut flags = String::new();
    if let Some(array) = &attrs.array {
        flags.push(if array.associative() { 'A' } else { 'a' });
    }
    if attrs.integer {
        flags.push('i');
    }
    if attrs.lower {
        flags.push('l');
    }
    if attrs.readonly {
        flags.push('r');
    }
    if attrs.upper {
        flags.push('u');
    }
    if attrs.exported || shell.env(key).is_some() || shell.export_on_assignment(key) {
        flags.push('x');
    }
    if flags.is_empty() {
        flags.push('-');
    }
    io.out(format_args!("declare -{flags} {key}"))?;
    if let Some(array) = &attrs.array {
        if attrs.initialized {
            io.out(format_args!("=("))?;
            for (i, (index, value)) in array.entries().into_iter().enumerate() {
                if i > 0 {
                    io.out(format_args!(" "))?;
                }
                let index = if index
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
                {
                    index
                } else {
                    quote(index.as_ref())
                };
                io.out(format_args!("[{index}]={}", quote(value)))?;
            }
            if matches!(array,Array::Associative(items) if !items.is_empty()) {
                io.out(format_args!(" "))?;
            }
            io.out(format_args!(")"))?;
        }
    } else if let Some(value) = shell.var(key) {
        io.out(format_args!("={}", quote(value)))?;
    }
    io.out(format_args!("\n"))
}

pub(crate) fn declare(
    shell: &mut Shell,
    name: &str,
    args: &[OsString],
    compound: &BTreeMap<usize, Assignment>,
    io: &mut ShellIo,
) -> io::Result<Outcome> {
    if name == "local" && shell.scopes.is_empty() {
        return fail(io, name, "only valid inside a function", 1);
    }
    let mut flags = String::new();
    let mut clear = String::new();
    let mut start = 0;
    for arg in args {
        if let Some(options) = arg.to_str().and_then(|s| s.strip_prefix('+')) {
            if options.is_empty()
                || !matches!(name, "declare" | "typeset" | "local")
                || options.chars().any(|c| !"ilux".contains(c))
            {
                return fail(io, name, "unsupported declaration option", 2);
            }
            clear.push_str(options);
            start += 1;
            continue;
        }
        let Some(options) = arg.to_str().and_then(|a| a.strip_prefix('-')) else {
            break;
        };
        start += 1;
        if options == "-" {
            break;
        }
        let allowed = match name {
            "export" => "np",
            "readonly" => "aAp",
            "local" => "aAilruxp",
            _ => "aAilruxpg",
        };
        if options.is_empty() || options.chars().any(|c| !allowed.contains(c)) {
            return fail(io, name, "unsupported declaration option", 2);
        }
        if name == "export" && options.contains('n') {
            clear.push('x');
        }
        flags.push_str(options);
    }
    let local = !shell.scopes.is_empty()
        && (name == "local" || (matches!(name, "declare" | "typeset") && !flags.contains('g')));
    let readonly = name == "readonly" || flags.contains('r');
    let export = (name == "export" || flags.contains('x')) && !clear.contains('x');
    let assoc = flags.contains('A');
    if flags.contains('a') && assoc {
        return fail(io, name, "conflicting array types", 1);
    }
    if start == args.len() {
        let mut keys: BTreeSet<&str> = shell
            .variables
            .keys()
            .chain(shell.attributes.keys())
            .map(String::as_str)
            .collect();
        keys.extend(shell.environment().iter().filter_map(|(k, _)| k.to_str()));
        keys.extend(shell.unassigned_exports.iter().filter_map(|k| k.to_str()));
        for key in keys {
            let attrs = shell.attributes.get(key);
            if (name == "local" && !shell.scopes.last().unwrap().contains_key(key))
                || (readonly && !attrs.is_some_and(|a| a.readonly))
                || (export
                    && shell.env(key).is_none()
                    && !shell.export_on_assignment(key)
                    && !attrs.is_some_and(|a| a.exported))
                || (flags.contains(['a', 'A'])
                    && shell.array(key).is_none_or(|a| a.associative() != assoc))
                || (flags.contains('i') && !attrs.is_some_and(|a| a.integer))
                || (flags.contains('u') && !attrs.is_some_and(|a| a.upper))
                || (flags.contains('l') && !attrs.is_some_and(|a| a.lower))
            {
                continue;
            }
            print(shell, key, io)?;
        }
        return Ok(Outcome::Continue(0));
    }
    for (i, arg) in args.iter().enumerate().skip(start) {
        let binding = compound.get(&i);
        let Some(text) = arg.to_str() else {
            return fail(io, name, "identifier must be UTF-8", 1);
        };
        let (key, value) = text
            .split_once('=')
            .map_or((text, None), |(k, v)| (k, Some(v)));
        let append = key.ends_with('+') && value.is_some();
        let key = binding.map_or_else(
            || if append { &key[..key.len() - 1] } else { key },
            |a| a.name.as_str(),
        );
        if !syntax::valid_name(key) {
            return fail(io, name, "invalid identifier", 1);
        }
        let key = shell.parameter_name(key);
        if flags.contains('p') {
            if shell.var(key).is_none()
                && !shell.attributes.contains_key(key)
                && !shell.export_on_assignment(key)
            {
                return fail(io, name, format!("{key}: not found"), 1);
            }
            print(shell, key, io)?;
            continue;
        }
        let global = flags.contains('g');
        let shadow = local && !shell.scopes.last().unwrap().contains_key(key);
        let expanded = if let Some(binding) = binding {
            let associative =
                assoc || (!shadow && shell.array(key).is_some_and(Array::associative));
            match shell.expand_assignment(binding, associative, io) {
                Ok(value) => Some((binding, value)),
                Err(e) => return shell.expansion_failure(e, io),
            }
        } else {
            None
        };
        let write = |shell: &mut Shell| {
            if (local
                || value.is_some()
                || binding.is_some()
                || flags.contains(['a', 'A', 'i', 'u', 'l'])
                || clear.contains(['i', 'u', 'l']))
                && let Err(e) = shell.writable(key)
            {
                return fail(io, name, e, 1);
            }
            if shadow {
                let saved = shell.save_local(key);
                shell.scopes.last_mut().unwrap().insert(key.into(), saved);
                let exported = shell.env(key).is_some() || shell.export_on_assignment(key);
                shell.unset(key);
                if exported {
                    shell.export_var(key);
                }
            }
            if flags.contains(['a', 'A'])
                && let Err(e) = shell.make_array(key, assoc, false)
            {
                return fail(io, name, e, 1);
            }
            let attrs = shell.attributes.entry(key.into()).or_default();
            attrs.integer = (attrs.integer || flags.contains('i')) && !clear.contains('i');
            if clear.contains('u') {
                attrs.upper = false;
            }
            if clear.contains('l') {
                attrs.lower = false;
            }
            for flag in flags.chars().filter(|c| matches!(c, 'u' | 'l')) {
                attrs.upper = flag == 'u';
                attrs.lower = flag == 'l';
            }
            if let Some((binding, expanded)) = expanded {
                if let Err(e) = shell.store_assignment(binding, expanded) {
                    return shell.expansion_failure(e, io);
                }
            } else if let Some(value) = value
                && let Err(e) = shell.assign_value(key, value.into(), append)
            {
                return fail(io, name, e, 1);
            }
            if readonly {
                shell.attributes.entry(key.into()).or_default().readonly = true;
            }
            if export {
                shell.export_var(key);
            }
            if clear.contains('x') {
                shell.unexport(key);
            }
            Ok(Outcome::Continue(0))
        };
        let outcome = if global {
            shell.with_global(key, write)
        } else {
            write(shell)
        }?;
        if outcome != Outcome::Continue(0) {
            return Ok(outcome);
        }
    }
    Ok(Outcome::Continue(0))
}
