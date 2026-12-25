//! Bash double-bracket tests. A skipped operand is never expanded.
use crate::{
    Shell, ShellIo, expand, glob, platform,
    syntax::{Condition, Word},
};
use regex_automata::{
    Anchored, Input, MatchKind,
    nfa::thompson::{self, pikevm::PikeVM},
};
use regex_syntax::hir::{Hir, HirKind};
use std::{
    ffi::{OsStr, OsString},
    fs,
};

pub(crate) fn evaluate(
    condition: &Condition,
    shell: &mut Shell,
    io: &mut ShellIo,
) -> Result<i32, expand::ExpansionError> {
    let success = match condition {
        Condition::Not(child) => evaluate(child, shell, io)? != 0,
        Condition::And(terms) | Condition::Or(terms) => {
            let and = matches!(condition, Condition::And(_));
            let mut status = i32::from(!and);
            for term in terms {
                status = evaluate(term, shell, io)?;
                if (status == 0) != and {
                    break;
                }
            }
            return Ok(status);
        }
        Condition::Unary { op, word } => {
            let value = expand::scalar(word, shell, io)?;
            match op.as_str() {
                "-n" => !value.is_empty(),
                "-z" => value.is_empty(),
                "-o" => match value.to_str() {
                    Some("errexit") => shell.options.errexit,
                    Some("nounset") => shell.options.nounset,
                    Some("pipefail") => shell.options.pipefail,
                    Some("powershell") => shell.options.powershell,
                    _ => false,
                },
                "-v" => value.to_str().is_some_and(|name| {
                    let Some((base, index)) = crate::variables::reference(name) else {
                        return shell.parameter_is_set(name);
                    };
                    if matches!(index, "@" | "*")
                        && !shell
                            .array(base)
                            .is_some_and(crate::variables::Array::associative)
                    {
                        return shell
                            .array(base)
                            .map_or_else(|| shell.var(base).is_some(), |a| a.last() >= 0);
                    }
                    shell
                        .builtin_key(base, index)
                        .is_ok_and(|key| shell.parameter_is_set(&format!("{base}[{key}]")))
                }),
                "-t" => value
                    .to_string_lossy()
                    .trim()
                    .parse()
                    .is_ok_and(|fd| io.is_terminal(fd)),
                "-a" => platform::file_test(shell.cwd(), "-e", &value),
                _ => platform::file_test(shell.cwd(), op, &value),
            }
        }
        Condition::Binary { left, op, right } => {
            // A bad arithmetic operand makes this test false, so || can recover.
            return match binary(left, op, right, shell, io) {
                Err(error) if matches!(error.cause, expand::ExpansionFailure::Arithmetic(_)) => {
                    io.err(format_args!("winsh: [[ ]]: {error}\n"))
                        .map_err(|e| expand::error(left, e.to_string()))?;
                    Ok(1)
                }
                result => result,
            };
        }
    };
    Ok(i32::from(!success))
}

fn binary(
    left: &Word,
    op: &str,
    right: &Word,
    shell: &mut Shell,
    io: &mut ShellIo,
) -> Result<i32, expand::ExpansionError> {
    if matches!(op, "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge") {
        let a = expand::arithmetic(left, shell, io)?;
        let b = expand::arithmetic(right, shell, io)?;
        let success = match op {
            "-eq" => a == b,
            "-ne" => a != b,
            "-lt" => a < b,
            "-le" => a <= b,
            "-gt" => a > b,
            _ => a >= b,
        };
        return Ok(i32::from(!success));
    }
    let a = expand::scalar(left, shell, io)?;
    let success = match op {
        "=" | "==" | "!=" => {
            let pattern = expand::case_pattern(right, shell, io)?;
            glob::matches(&pattern, &a.to_string_lossy()) != (op == "!=")
        }
        "=~" => {
            let pattern = expand::regex_pattern(right, shell, io)?;
            let Ok(captures) = regex_captures(&pattern, &a.to_string_lossy()) else {
                // Invalid patterns preserve the last valid match.
                io.err(format_args!(
                    "winsh: [[: invalid regular expression: {pattern}\n"
                ))
                .map_err(|e| expand::error(right, e.to_string()))?;
                return Ok(2);
            };
            let matched = !captures.is_empty();
            shell.set_captures(captures);
            matched
        }
        "<" => a < expand::scalar(right, shell, io)?,
        ">" => a > expand::scalar(right, shell, io)?,
        "-nt" | "-ot" | "-ef" => {
            let b = expand::scalar(right, shell, io)?;
            compare_files(shell, op, &a, &b)
        }
        _ => return Ok(2),
    };
    Ok(i32::from(!success))
}

fn compare_files(shell: &Shell, op: &str, left: &OsStr, right: &OsStr) -> bool {
    let a = shell.cwd().join(left);
    let b = shell.cwd().join(right);
    if op == "-ef" {
        return !left.is_empty()
            && !right.is_empty()
            && same_file::is_same_file(a, b).unwrap_or(false);
    }
    let modified = |path| fs::metadata(path).and_then(|m| m.modified()).ok();
    let a = if left.is_empty() { None } else { modified(a) };
    let b = if right.is_empty() { None } else { modified(b) };
    if op == "-nt" { a > b } else { a < b }
}

// With equal overall match lengths, prefer the longer literal alternative
// inside a group, e.g. (a|ab)(b?) captures "ab" then "" on input "ab".
fn prefer_longer_literals(expr: Hir) -> Hir {
    match expr.into_kind() {
        HirKind::Alternation(branches) => {
            let mut branches: Vec<_> = branches.into_iter().map(prefer_longer_literals).collect();
            if branches
                .iter()
                .all(|branch| matches!(branch.kind(), HirKind::Empty | HirKind::Literal(_)))
            {
                branches.sort_by_key(|branch| std::cmp::Reverse(branch.properties().minimum_len()));
            }
            Hir::alternation(branches)
        }
        HirKind::Concat(parts) => {
            Hir::concat(parts.into_iter().map(prefer_longer_literals).collect())
        }
        HirKind::Capture(mut group) => {
            group.sub = Box::new(prefer_longer_literals(*group.sub));
            Hir::capture(group)
        }
        HirKind::Repetition(mut repeated) => {
            repeated.sub = Box::new(prefer_longer_literals(*repeated.sub));
            Hir::repetition(repeated)
        }
        HirKind::Empty => Hir::empty(),
        HirKind::Literal(lit) => Hir::literal(lit.0),
        HirKind::Class(class) => Hir::class(class),
        HirKind::Look(look) => Hir::look(look),
    }
}

fn regex_captures(pattern: &str, text: &str) -> Result<Vec<OsString>, ()> {
    if pattern.is_empty() {
        return Err(());
    }
    // POSIX chooses the longest match at the earliest start. Find that start
    // first, then keep all alternatives alive in a search anchored there.
    let expr = regex_syntax::ParserBuilder::new()
        .nest_limit(64)
        .dot_matches_new_line(true)
        .build()
        .parse(pattern)
        .map_err(|_| ())?;
    let expr = if pattern.contains('|') {
        prefer_longer_literals(expr)
    } else {
        expr
    };
    let nfa = thompson::NFA::compiler()
        .configure(thompson::Config::new().nfa_size_limit(Some(10 * 1024 * 1024)))
        .build_from_hir(&expr)
        .map_err(|_| ())?;
    // The VM holds offsets for every capture at each active state.
    if nfa
        .states()
        .len()
        .saturating_mul(nfa.group_info().slot_len())
        > 2_000_000
    {
        return Err(());
    }
    let first = PikeVM::new_from_nfa(nfa.clone()).map_err(|_| ())?;
    let Some(found) = first.find(&mut first.create_cache(), text) else {
        return Ok(Vec::new());
    };
    let longest = PikeVM::builder()
        .configure(PikeVM::config().match_kind(MatchKind::All))
        .build_from_nfa(nfa)
        .map_err(|_| ())?;
    let input = Input::new(text)
        .span(found.start()..text.len())
        .anchored(Anchored::Yes);
    let mut captures = longest.create_captures();
    longest.captures(&mut longest.create_cache(), input, &mut captures);
    Ok(captures
        .iter()
        .map(|span| {
            span.map(|s| OsString::from(&text[s.start..s.end]))
                .unwrap_or_default()
        })
        .collect())
}
