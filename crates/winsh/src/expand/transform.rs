//! Parameter transformations run before field splitting and pathname expansion.
use super::*;
use crate::{arithmetic, glob, syntax};

enum Transform {
    Trim {
        prefix: bool,
        longest: bool,
        pattern: String,
    },
    Replace {
        mode: Mode,
        pattern: String,
        replacement: Vec<String>,
    },
    Case {
        upper: bool,
        all: bool,
        pattern: String,
    },
    Slice {
        offset: i64,
        length: Option<i64>,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    First,
    All,
    Prefix,
    Suffix,
}

pub(super) fn expand(
    name: &str,
    suffix: &str,
    part: &WordPart,
    quoted: bool,
    shell: &mut Shell,
    io: &mut ShellIo,
    builder: &mut Builder,
) -> Result<(), ExpansionError> {
    let positional = matches!(name, "@" | "*");
    if !positional && !shell.parameter_is_set(name) {
        builder.expanded(OsStr::new(""), quoted, shell);
        return Ok(());
    }
    let transform = Transform::parse(suffix, part, shell, io)?;
    if !positional {
        let value = shell.parameter(name);
        let result = transform.apply(&value.to_string_lossy(), part)?;
        builder.expanded(result.as_ref(), quoted, shell);
        return Ok(());
    }

    // A slice selects whole arguments (offset zero includes $0). Other
    // operators transform each argument separately, even when it is empty.
    let values = if let Transform::Slice { offset, length } = transform {
        if length.is_some_and(|n| n < 0) {
            return Err(ExpansionError::at(part, "negative positional length"));
        }
        let args = std::iter::once(&shell.arg0).chain(&shell.positional);
        let range = bounds(shell.positional.len() + 1, offset, length, part)?;
        args.skip(range.start)
            .take(range.len())
            .cloned()
            .collect::<Vec<_>>()
    } else {
        shell
            .positional
            .iter()
            .map(|arg| {
                transform
                    .apply(&arg.to_string_lossy(), part)
                    .map(OsString::from)
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    if builder.split && (name == "@" || (!quoted && shell.var("IFS") == Some(OsStr::new("")))) {
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                builder.fields.push(Field::default());
            }
            builder.expanded(value, quoted, shell);
        }
    } else {
        let separator = shell
            .var("IFS")
            .filter(|_| name == "*")
            .map(|v| v.to_string_lossy().chars().take(1).collect::<String>())
            .unwrap_or_else(|| " ".into());
        builder.parameter_value(name, &values.join(OsStr::new(&separator)), quoted, shell);
    }
    Ok(())
}

impl Transform {
    fn parse(
        suffix: &str,
        part: &WordPart,
        shell: &mut Shell,
        io: &mut ShellIo,
    ) -> Result<Self, ExpansionError> {
        let syntax_error = |e: syntax::ParseError| ExpansionError::at(part, e.to_string());
        let op = suffix.as_bytes()[0] as char;
        let rest = &suffix[1..];
        if op == ':' {
            let (start, length) = syntax::split_operand(rest, ':').map_err(syntax_error)?;
            let mut number = |word: &Word| {
                let text = scalar(word, shell, io)?;
                arithmetic::evaluate(&text.to_string_lossy(), shell)
                    .map_err(|e| ExpansionError::at(part, e))
            };
            let offset = number(&start)?;
            let length = length
                .map(|s| number(&syntax::parse_fragment(s).map_err(syntax_error)?))
                .transpose()?;
            return Ok(Self::Slice { offset, length });
        }
        if op == '/' {
            let (mode, rest) = match rest.as_bytes().first() {
                Some(b'/') => (Mode::All, &rest[1..]),
                Some(b'#') => (Mode::Prefix, &rest[1..]),
                Some(b'%') => (Mode::Suffix, &rest[1..]),
                _ => (Mode::First, rest),
            };
            let (word, replacement) = syntax::split_operand(rest, '/').map_err(syntax_error)?;
            let pattern = case_pattern(&word, shell, io)?;
            let word = syntax::parse_fragment(replacement.unwrap_or("")).map_err(syntax_error)?;
            let mut output = Builder::new(false);
            output.replacement = Some(vec![String::new()]);
            append_word(&word, false, shell, io, &mut output)?;
            return Ok(Self::Replace {
                mode,
                pattern,
                replacement: output.replacement.unwrap(),
            });
        }
        let doubled = rest.starts_with(op);
        let word = syntax::parse_fragment(if doubled { &rest[1..] } else { rest })
            .map_err(syntax_error)?;
        let pattern = case_pattern(&word, shell, io)?;
        Ok(match op {
            '#' | '%' => Self::Trim {
                prefix: op == '#',
                longest: doubled,
                pattern,
            },
            _ => Self::Case {
                upper: op == '^',
                all: doubled,
                pattern,
            },
        })
    }

    fn apply(&self, value: &str, part: &WordPart) -> Result<String, ExpansionError> {
        Ok(match self {
            Self::Trim {
                prefix,
                longest,
                pattern,
            } => {
                let ends = glob::match_ends(pattern, value, *prefix && !longest);
                if *prefix {
                    value[ends[0].unwrap_or(0)..].to_owned()
                } else {
                    let mut starts = ends
                        .iter()
                        .enumerate()
                        .filter(|(_, end)| **end == Some(value.len()));
                    let cut = if *longest {
                        starts.next()
                    } else {
                        starts.next_back()
                    };
                    value[..cut.map_or(value.len(), |(i, _)| i)].to_owned()
                }
            }
            Self::Replace {
                mode,
                pattern,
                replacement,
            } => replace(value, pattern, *mode, replacement),
            Self::Case {
                upper,
                all,
                pattern,
            } => {
                let mut result = String::new();
                for (i, ch) in value.char_indices() {
                    if (i != 0 && !all)
                        || (!pattern.is_empty()
                            && !glob::matches(pattern, &value[i..i + ch.len_utf8()]))
                    {
                        result.push(ch);
                    } else if *upper {
                        result.extend(ch.to_uppercase());
                    } else {
                        result.extend(ch.to_lowercase());
                    }
                }
                result
            }
            Self::Slice { offset, length } => {
                let range = bounds(value.chars().count(), *offset, *length, part)?;
                value.chars().skip(range.start).take(range.len()).collect()
            }
        })
    }
}

fn bounds(
    size: usize,
    offset: i64,
    length: Option<i64>,
    part: &WordPart,
) -> Result<Range<usize>, ExpansionError> {
    let size = size as i64;
    let start = if offset < 0 { size + offset } else { offset };
    if !(0..=size).contains(&start) {
        return Ok(0..0);
    }
    let end = match length {
        None => size,
        Some(n) if n < 0 => size + n,
        Some(n) => start.saturating_add(n).min(size),
    };
    if end < start {
        return Err(ExpansionError::at(part, "substring length out of range"));
    }
    Ok(start as usize..end as usize)
}

fn replace(value: &str, pattern: &str, mode: Mode, replacement: &[String]) -> String {
    if pattern.is_empty() && matches!(mode, Mode::First | Mode::All) {
        return value.to_owned();
    }
    let ends = glob::match_ends(pattern, value, false);
    let mut out = String::new();
    let mut cursor = 0;
    for (start, end) in ends.into_iter().enumerate() {
        let Some(end) = end else { continue };
        if start < cursor
            || (mode == Mode::Prefix && start != 0)
            || (mode == Mode::Suffix && end != value.len())
        {
            continue;
        }
        out.push_str(&value[cursor..start]);
        out.push_str(&replacement[0]);
        for piece in &replacement[1..] {
            out.push_str(&value[start..end]);
            out.push_str(piece);
        }
        cursor = end;
        if mode != Mode::All || cursor == value.len() {
            break;
        }
    }
    out.push_str(&value[cursor..]);
    out
}
