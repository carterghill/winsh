//! Delimiter rules shared by unquoted expansions and the read builtin.
use crate::Shell;
use std::{borrow::Cow, ops::Range};

pub(crate) const DEFAULT: &str = " \t\n";

pub(crate) struct Ifs<'a> {
    chars: Cow<'a, str>,
    // read marks the starting byte of each backslash-protected character.
    escaped: &'a [bool],
}

impl<'a> Ifs<'a> {
    pub(crate) fn new(shell: &'a Shell, escaped: &'a [bool]) -> Self {
        let chars = shell
            .var("IFS")
            .map(|s| s.to_string_lossy())
            .unwrap_or(Cow::Borrowed(DEFAULT));
        Self { chars, escaped }
    }

    fn delimiter(&self, i: usize, ch: char) -> bool {
        !self.escaped.get(i).copied().unwrap_or(false) && self.chars.contains(ch)
    }

    /// One non-whitespace separator absorbs surrounding IFS whitespace.
    /// A second non-whitespace separator starts another (possibly empty) field.
    pub(crate) fn separators(&self, text: &str) -> impl Iterator<Item = (Range<usize>, bool)> {
        let mut chars = text.char_indices().peekable();
        std::iter::from_fn(move || {
            let (start, ch) = chars.find(|&(i, ch)| self.delimiter(i, ch))?;
            let mut whitespace = DEFAULT.contains(ch);
            let mut end = start + ch.len_utf8();
            while let Some(&(i, next)) = chars.peek() {
                if !self.delimiter(i, next) || (!whitespace && !DEFAULT.contains(next)) {
                    break;
                }
                whitespace &= DEFAULT.contains(next);
                end += next.len_utf8();
                chars.next();
            }
            Some((start..end, whitespace))
        })
    }

    pub(crate) fn read_fields<'s>(&self, line: &'s str, count: usize) -> Vec<&'s str> {
        let mut start = 0;
        // Leading whitespace is ignored even when followed by a hard delimiter.
        for (i, ch) in line.char_indices() {
            if !DEFAULT.contains(ch) || !self.delimiter(i, ch) {
                break;
            }
            start += ch.len_utf8();
        }
        let first = start;
        let mut separators = self.separators(line).filter(|(range, _)| range.end > first);
        let mut fields = Vec::with_capacity(count);
        for index in 0..count {
            let Some((range, _)) = separators.next() else {
                fields.push(&line[start..]);
                break;
            };
            if index + 1 == count && range.end < line.len() {
                // Bash trims the final remainder after removing escapes when
                // several fields share a variable. Keep non-whitespace separators.
                let remainder = line[start..]
                    .trim_end_matches(|ch: char| DEFAULT.contains(ch) && self.chars.contains(ch));
                // Preserve a first field made entirely of escaped spaces.
                fields.push(&line[start..(start + remainder.len()).max(range.start)]);
            } else {
                fields.push(&line[start..range.start.max(start)]);
            }
            start = range.end;
        }
        fields.resize(count, "");
        fields
    }
}
