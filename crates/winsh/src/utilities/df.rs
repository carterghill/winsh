use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    io,
    path::Path,
};

use crate::{Shell, ShellIo, platform};
use options::{Options, Units};
use unicode_width::UnicodeWidthStr;
use volumes::Mount;

mod options;
mod volumes;

fn display_path(path: &OsStr) -> String {
    let path = path.to_string_lossy();
    // Extended paths (especially volume GUID roots) require native separators.
    if path.starts_with(r"\\?\") {
        path.into_owned()
    } else {
        path.replace('\\', "/")
    }
}

#[derive(Clone, Copy, Default)]
struct Space {
    size: u128,
    avail: u128,
}

struct Row {
    source: String,
    target: String,
    file: String,
    kind: String,
    space: Option<Space>,
}

impl Row {
    fn query(mount: Mount, file: Option<&OsStr>, opts: &Options) -> io::Result<Option<Self>> {
        if opts.local && mount.remote() {
            return Ok(None);
        }
        let kind = mount.fs_type().unwrap_or_else(|| "-".into());
        if (!opts.include.is_empty() && !opts.include.contains(&kind))
            || opts.exclude.contains(&kind)
        {
            return Ok(None);
        }
        let space = match mount.capacity() {
            Ok((size, avail)) => Some(Space {
                size: size.into(),
                avail: avail.into(),
            }),
            Err(e) if file.is_some() => return Err(e),
            Err(_) if opts.all => None,
            Err(_) => return Ok(None),
        };
        Ok(Some(Self {
            source: display_path(&mount.source),
            target: display_path(&mount.target),
            file: file.map_or_else(|| "-".into(), |s| s.to_string_lossy().into_owned()),
            kind,
            space,
        }))
    }

    fn value(&self, field: &str, units: &Units) -> String {
        match field {
            "source" => self.source.clone(),
            "target" => self.target.clone(),
            "fstype" => self.kind.clone(),
            "file" => self.file.clone(),
            _ => {
                let Some(s) = self.space else {
                    return "-".into();
                };
                let used = s.size.saturating_sub(s.avail);
                match field {
                    "size" => units.format(s.size),
                    "used" => units.format(used),
                    "avail" => units.format(s.avail),
                    "pcent" if s.size > 0 => format!("{}%", (used * 100).div_ceil(s.size)),
                    _ => "-".into(),
                }
            }
        }
    }
}

fn header(field: &str, opts: &Options) -> String {
    let human = matches!(opts.units, Units::Human(_));
    match field {
        "source" => "Filesystem",
        "target" => "Mounted on",
        "file" => "File",
        "fstype" => "Type",
        "size" => return opts.units.header(opts.portable),
        "avail" if human || opts.custom_output => "Avail",
        "avail" => "Available",
        "used" => "Used",
        "pcent" if opts.portable && !human => "Capacity",
        "pcent" => "Use%",
        "itotal" => "Inodes",
        "iused" => "IUsed",
        "iavail" => "IFree",
        "ipcent" => "IUse%",
        _ => unreachable!("validated field"),
    }
    .into()
}

fn print_table(io: &mut ShellIo, opts: &Options, rows: &[Row]) -> io::Result<()> {
    let mut table = vec![
        opts.fields
            .iter()
            .map(|field| header(field, opts))
            .collect::<Vec<_>>(),
    ];
    table.extend(rows.iter().map(|row| {
        opts.fields
            .iter()
            .map(|field| row.value(field, &opts.units))
            .collect()
    }));
    let widths: Vec<_> = (0..opts.fields.len())
        .map(|i| table.iter().map(|r| r[i].width()).max().unwrap_or(0))
        .collect();
    for row in table {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                io.out(format_args!(" "))?;
            }
            let pad = widths[i] - cell.width();
            let text = matches!(opts.fields[i], "source" | "target" | "fstype" | "file");
            if !text {
                io.out(format_args!("{:pad$}", ""))?;
            }
            io.out(format_args!("{cell}"))?;
            if text && i + 1 < row.len() {
                io.out(format_args!("{:pad$}", ""))?;
            }
        }
        io.out(format_args!("\n"))?;
    }
    Ok(())
}

pub(super) fn run(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    let opts = match Options::parse(shell, args) {
        Ok(opts) => opts,
        Err(e) => {
            io.err(format_args!("df: {e}\n"))?;
            return Ok(1);
        }
    };
    if opts.help {
        io.out(format_args!("{}", options::HELP))?;
        return Ok(0);
    }
    platform::without_error_dialogs(|| report(shell, &opts, io))
}

fn report(shell: &Shell, opts: &Options, io: &mut ShellIo) -> io::Result<i32> {
    let mut rows = Vec::new();
    let mut status = 0;
    if opts.files.is_empty() {
        for mount in volumes::mounts(opts.all)? {
            rows.extend(Row::query(mount, None, opts)?);
        }
    } else {
        for file in &opts.files {
            if file.is_empty() {
                io.err(format_args!("df: empty file name\n"))?;
                status = 1;
                continue;
            }
            let result = platform::absolute(shell.cwd(), Path::new(file))
                .and_then(|p| volumes::containing(&p))
                .and_then(|mount| Row::query(mount, Some(file), opts));
            match result {
                Ok(row) => rows.extend(row),
                Err(e) => {
                    io.err(format_args!("df: {}: {e}\n", file.to_string_lossy()))?;
                    status = 1;
                }
            }
        }
    }
    if rows.is_empty() {
        if status == 0 {
            io.err(format_args!("df: no file systems processed\n"))?;
        }
        return Ok(1);
    }
    if opts.total {
        // An automatically listed mount alias shares its volume's capacity.
        // Explicit file operands each contribute a row, as in GNU df.
        let mut counted = HashSet::new();
        let total = rows
            .iter()
            .filter_map(|row| {
                let space = row.space?;
                (!opts.files.is_empty() || counted.insert(&row.source)).then_some(space)
            })
            .fold(Space::default(), |a, b| Space {
                size: a.size + b.size,
                avail: a.avail + b.avail,
            });
        rows.push(Row {
            source: "total".into(),
            target: if opts.fields.contains(&"source") {
                "-"
            } else {
                "total"
            }
            .into(),
            kind: "-".into(),
            file: "-".into(),
            space: Some(total),
        });
    }
    print_table(io, opts, &rows)?;
    Ok(status)
}
