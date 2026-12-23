use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, IsTerminal, Read, Write},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use winapi_util::console::screen_buffer_info;

use crate::{
    Shell, ShellIo, exec,
    platform::console::{ConsoleMode, MenuKey, menu_key},
    streams::Stream,
};

pub(super) enum Choice {
    Query,
    Exact { id: String, source: String },
    Stop(i32),
}

pub(super) fn choose(shell: &Shell, query: &OsStr, io: &mut ShellIo) -> io::Result<Choice> {
    if !io.inherits_console_input() {
        return Ok(Choice::Query);
    }
    let Some(output) = io.output_file()?.filter(IsTerminal::is_terminal) else {
        return Ok(Choice::Query);
    };
    let Ok(_output_mode) = ConsoleMode::output(&output) else {
        return Ok(Choice::Query);
    };

    // Search also finds commands and related packages that "show" hides
    // when one display name matches exactly.
    io.out(format_args!("Looking up packages…"))?;
    io.output().flush()?;
    let result = lookup(shell, query, io);
    io.out(format_args!("\r\x1b[2K"))?;
    io.output().flush()?;
    let (status, bytes) = result?;
    if status == 130 {
        return Ok(Choice::Stop(status));
    }
    if status != 0 {
        return Ok(Choice::Query);
    }

    let text = String::from_utf8_lossy(&bytes);
    let mut rows = candidates(&text);
    if rows.is_empty() {
        io.out(format_args!("{text}"))?;
        io.err(format_args!(
            "pkg: could not read search results. Use winget install --id <ID> -e.\n"
        ))?;
        return Ok(Choice::Stop(1));
    }
    let query = query.to_string_lossy().to_lowercase();
    // Keep name and ID matches ahead of incidental tag matches, preserving
    // WinGet's order within each group.
    rows.sort_by_cached_key(|row| {
        let id = row.id.to_lowercase();
        if id == query {
            0
        } else if id.contains(&query) || row.name.to_lowercase().contains(&query) {
            1
        } else {
            2
        }
    });
    let first = &rows[0];
    if (first.id.to_lowercase() == query
        && rows.get(1).is_none_or(|r| r.id.to_lowercase() != query))
        || (rows.len() == 1 && first.name.to_lowercase() == query)
    {
        return Ok(Choice::Exact {
            id: first.id.into(),
            source: first.source.into(),
        });
    }
    let input = io.input_file()?;
    let _input_mode = ConsoleMode::input(&input)?;
    match select(&rows, &input, &output, io.output())? {
        Some(index) => {
            let row = &rows[index];
            io.out(format_args!("Installing {} ({})\n", row.id, row.source))?;
            Ok(Choice::Exact {
                id: row.id.into(),
                source: row.source.into(),
            })
        }
        None => {
            io.out(format_args!("Install cancelled.\n"))?;
            Ok(Choice::Stop(130))
        }
    }
}

fn lookup(shell: &Shell, query: &OsStr, io: &ShellIo) -> io::Result<(i32, Vec<u8>)> {
    let args = [
        "winget.exe".into(),
        "search".into(),
        "--query".into(),
        OsString::from(query),
        "--disable-interactivity".into(),
    ];
    let (reader, writer) = io::pipe()?;
    let process = {
        let mut streams = io.try_clone()?;
        streams.set(1, Stream::Writer(writer))?;
        streams.duplicate(2, 1)?;
        exec::spawn(shell, &args, &mut streams)?
    };
    let mut bytes = Vec::new();
    reader.take(1024 * 1024).read_to_end(&mut bytes)?;
    Ok((exec::wait(shell, process)?, bytes))
}

#[derive(Debug, PartialEq)]
struct Candidate<'a> {
    name: &'a str,
    id: &'a str,
    source: &'a str,
}

// WinGet pads columns to display widths. Read the offsets from the header
// so translated headings and spaces in names or sources work too.
fn candidates(text: &str) -> Vec<Candidate<'_>> {
    let mut lines = text.lines();
    let mut header = "";
    for line in lines.by_ref() {
        if line.starts_with("---") && line.bytes().all(|b| b == b'-') {
            break;
        }
        header = line.rsplit('\r').next().unwrap_or_default().trim_end();
    }
    // Name, Id, Version, optional Match, Source. Match may be blank.
    let columns: Vec<_> = header
        .match_indices(|c: char| !c.is_whitespace())
        .filter(|(i, _)| *i == 0 || header[..*i].ends_with(' '))
        .map(|(i, _)| header[..i].width())
        .collect();
    let [0, id_start, version_start, middle @ .., source_start] = columns.as_slice() else {
        return vec![];
    };
    if middle.len() > 1 {
        return vec![];
    }
    let mut rows = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((name, rest)) = split_column(line, *id_start) else {
            return vec![];
        };
        let Some((id, rest)) = split_column(rest, version_start - id_start) else {
            return vec![];
        };
        let Some((_, source)) = split_column(rest, source_start - version_start) else {
            return vec![];
        };
        let source = source.trim_end();
        if name.is_empty()
            || line.chars().any(char::is_control)
            || id.contains(char::is_whitespace)
            || [id, source].iter().any(|s| {
                s.is_empty() || s.starts_with('-') || s.contains(['…', '�']) || s.ends_with("...")
            })
        {
            return vec![];
        }
        rows.push(Candidate { name, id, source });
    }
    rows
}

fn split_column(line: &str, width: usize) -> Option<(&str, &str)> {
    let mut cells = 0;
    for (i, ch) in line.char_indices() {
        if cells == width {
            let (column, rest) = line.split_at(i);
            return (column.ends_with(' ') && ch != ' ').then(|| (column.trim_end(), rest));
        }
        cells += ch.width()?;
    }
    None
}

fn select(
    rows: &[Candidate<'_>],
    input: &File,
    output: &File,
    out: &mut dyn Write,
) -> io::Result<Option<usize>> {
    let window = screen_buffer_info(output)?.window_rect();
    let width = (window.right - window.left).max(1) as usize;
    let height = (window.bottom - window.top - 1).clamp(1, 10) as usize;
    let count = rows.len().min(height);
    let id_width = rows.iter().map(|r| r.id.width()).max().unwrap();
    let mut selected = 0usize;
    let mut first = 0;
    loop {
        first = first
            .min(selected)
            .max((selected + 1).saturating_sub(count));
        let position = format!("{}/{}", selected + 1, rows.len());
        let title = if width >= 64 {
            format!("Select a package  {position}    ↑/↓ move   Enter install   Esc cancel")
        } else {
            format!("{position}  ↑/↓  Enter install  Esc cancel")
        };
        writeln!(out, "\x1b[1m{}\x1b[0m", clip(&title, width))?;
        for (offset, row) in rows[first..first + count].iter().enumerate() {
            let label = row.label(id_width, width.saturating_sub(2));
            let marker = if first + offset == selected {
                "\x1b[7m> "
            } else {
                "  "
            };
            writeln!(out, "{marker}{label}\x1b[0m")?;
        }
        out.flush()?;
        let key = menu_key(input);
        write!(out, "\x1b[{}A\r\x1b[J", count + 1)?;
        match key? {
            MenuKey::Up => selected = (selected + rows.len() - 1) % rows.len(),
            MenuKey::Down => selected = (selected + 1) % rows.len(),
            MenuKey::Enter => return Ok(Some(selected)),
            MenuKey::Cancel => return Ok(None),
        }
    }
}

impl Candidate<'_> {
    fn label(&self, id_width: usize, width: usize) -> String {
        // Keep the source and the version suffix visible in narrow windows.
        let available = width.saturating_sub(self.source.width() + 2);
        let label = if self.id.width() > available && available > 0 {
            let mut remaining = available - 1;
            let mut suffix = self.id.len();
            for (index, ch) in self.id.char_indices().rev() {
                let Some(left) = remaining.checked_sub(ch.width().unwrap_or(0)) else {
                    break;
                };
                remaining = left;
                suffix = index;
            }
            format!("…{}  {}", &self.id[suffix..], self.source)
        } else {
            let pad = id_width.min(available);
            format!("{:<pad$}  {}  {}", self.id, self.source, self.name)
        };
        clip(&label, width).into()
    }
}

fn clip(text: &str, width: usize) -> &str {
    let mut cells = 0;
    for (i, ch) in text.char_indices() {
        cells += ch.width().unwrap_or(0);
        if cells > width {
            return &text[..i];
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_display_columns_with_localized_headers_and_multiword_sources() {
        let text = "  -\rSeveral results\r\nNom        Id       Version Origine\r\n\
                    -----------------------------\r\n\
                    Text Tools A.Tools  1       my feed\r\n\
                    工具 Foo   Team.Foo 2       winget\r\n";
        assert_eq!(
            candidates(text),
            [
                Candidate {
                    name: "Text Tools",
                    id: "A.Tools",
                    source: "my feed"
                },
                Candidate {
                    name: "工具 Foo",
                    id: "Team.Foo",
                    source: "winget"
                },
            ]
        );
    }

    #[test]
    fn never_offers_an_incomplete_package_identity() {
        let table = "Name Id      Version Source\n--------------------------\n\
                     App  A.First 1       winget\nApp  B.Other 1       store\n";
        assert_eq!(candidates(table).len(), 2);
        for bad in [
            "App  C.Other",
            "App  C.Long… 1       winget",
            "App  C.Other 1       stor…",
            "App  --force 1       winget",
        ] {
            assert!(candidates(&format!("{table}{bad}")).is_empty());
        }
        assert!(candidates("packages unavailable").is_empty());
    }

    #[test]
    fn narrow_labels_keep_version_suffix_and_source() {
        let row = Candidate {
            name: "Blender",
            id: "BlenderFoundation.Blender.LTS.4.5",
            source: "winget",
        };
        let label = row.label(row.id.width(), 24);
        assert!(label.ends_with("LTS.4.5  winget"));
        assert_eq!(label.width(), 24);
        assert_eq!(clip("a工具", 4), "a工");
    }
}
