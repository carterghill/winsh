use serde_json::{Map, Value, json};
use std::{ffi::OsString, io};
use unicode_width::UnicodeWidthStr;

use crate::{ShellIo, platform};
use inventory::Device;
mod inventory;

const DEFAULT: &[&str] = &["NAME", "RM", "SIZE", "TYPE", "MOUNTPOINTS"];
const FS: &[&str] = &[
    "NAME",
    "FSTYPE",
    "LABEL",
    "UUID",
    "FSAVAIL",
    "FSUSE%",
    "MOUNTPOINTS",
];
const TOPOLOGY: &[&str] = &["NAME", "LOG-SEC", "PHY-SEC"];
const DISCARD: &[&str] = &["NAME", "TRIM"];
const COLUMNS: &[&str] = &[
    "NAME",
    "PATH",
    "PKNAME",
    "TYPE",
    "SIZE",
    "MODEL",
    "RM",
    "FSTYPE",
    "LABEL",
    "UUID",
    "FSAVAIL",
    "FSUSE%",
    "MOUNTPOINT",
    "MOUNTPOINTS",
    "LOG-SEC",
    "PHY-SEC",
    "TRIM",
];
pub(crate) const HELP: &str = "\
Usage: lsblk [OPTION]... [DEVICE]...
List Windows disks, partitions and mount points.
  -a, --all             include empty removable devices
  -f, --fs              show filesystem details
  -d, --nodeps          omit children of listed devices
  -l, --list            print a flat list
  -b, --bytes           print sizes in bytes
  -p, --paths           print full Windows device paths for names
  -o, --output LIST     choose comma-separated columns (+LIST appends)
  -J, --json            emit JSON
  -n, --noheadings      omit the table heading
  -t, --topology        show logical and physical sector sizes
  -D, --discard         show Windows TRIM status when available
  -H, --list-columns    list available column names
Operands accept printed names, device paths, volume GUID paths and mount points.
";

#[derive(Default)]
struct Options {
    fields: Vec<&'static str>,
    all: bool,
    bytes: bool,
    paths: bool,
    flat: bool,
    nodeps: bool,
    json: bool,
    noheadings: bool,
    devices: Vec<String>,
}

fn parse(args: &[OsString], io: &mut ShellIo) -> io::Result<Option<Options>> {
    let mut opts = Options::default();
    let mut preset = DEFAULT;
    let mut output = None;
    let mut it = args.iter();
    let invalid = |msg: String| io::Error::new(io::ErrorKind::InvalidInput, msg);
    while let Some(arg) = it.next() {
        let s = arg
            .to_str()
            .ok_or_else(|| invalid("invalid Unicode argument".into()))?;
        if s == "--" {
            opts.devices
                .extend(it.map(|s| s.to_string_lossy().into_owned()));
            break;
        }
        if !s.starts_with('-') || s == "-" {
            opts.devices.push(s.to_owned());
            continue;
        }
        let flags = match s {
            "--help" | "-h" => {
                io.out(format_args!("{HELP}"))?;
                return Ok(None);
            }
            "--list-columns" | "-H" => {
                io.out(format_args!("{}\n", COLUMNS.join("\n")))?;
                return Ok(None);
            }
            "--bytes" => "b",
            "--all" => "a",
            "--paths" => "p",
            "--nodeps" => "d",
            "--list" => "l",
            "--noheadings" => "n",
            "--json" => "J",
            "--fs" => "f",
            "--topology" => "t",
            "--discard" => "D",
            "--output" => "o",
            _ if s.starts_with("--output=") => {
                output = s.strip_prefix("--output=");
                continue;
            }
            _ if s.starts_with("--") => return Err(invalid(format!("unknown option '{s}'"))),
            _ => &s[1..],
        };
        let mut chars = flags.chars();
        while let Some(c) = chars.next() {
            match c {
                'f' => preset = FS,
                't' => preset = TOPOLOGY,
                'D' => preset = DISCARD,
                'b' => opts.bytes = true,
                'a' => opts.all = true,
                'p' => opts.paths = true,
                'd' => opts.nodeps = true,
                'l' => opts.flat = true,
                'n' => opts.noheadings = true,
                'J' => opts.json = true,
                'o' => {
                    output = Some(if chars.as_str().is_empty() {
                        it.next()
                            .and_then(|v| v.to_str())
                            .ok_or_else(|| invalid("-o needs a column list".into()))?
                    } else {
                        chars.as_str()
                    });
                    break;
                }
                _ => return Err(invalid(format!("unknown option '-{c}'"))),
            }
        }
    }
    opts.fields = preset.to_vec();
    if let Some(list) = output {
        let list = match list.strip_prefix('+') {
            Some(append) => append,
            None => {
                opts.fields.clear();
                list
            }
        };
        for name in list.split(',') {
            let field = COLUMNS
                .iter()
                .copied()
                .find(|f| f.eq_ignore_ascii_case(name))
                .ok_or_else(|| invalid(format!("unknown column '{name}'")))?;
            if !opts.fields.contains(&field) {
                opts.fields.push(field);
            }
        }
    }
    Ok(Some(opts))
}

fn size(value: Option<u64>, bytes: bool) -> Value {
    let Some(n) = value else { return Value::Null };
    if bytes {
        return n.into();
    }
    let mut scaled = n as f64;
    for suffix in ["B", "K", "M", "G", "T", "P", "E"] {
        if scaled < 1024.0 {
            let s = format!("{scaled:.1}");
            return format!("{}{suffix}", s.trim_end_matches(".0")).into();
        }
        scaled /= 1024.0;
    }
    unreachable!("u64 fits in EiB")
}

impl Device {
    fn name_or_path(&self, paths: bool) -> &str {
        if paths { &self.path } else { &self.name }
    }

    fn matches(&self, arg: &str) -> bool {
        if self.name.eq_ignore_ascii_case(arg) || self.path.eq_ignore_ascii_case(arg) {
            return true;
        }
        let Some(v) = &self.volume else { return false };
        let normalize = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
        let key = normalize(arg);
        v.mounts
            .iter()
            .chain([&v.root])
            .any(|p| normalize(p) == key)
    }

    fn value(&self, parent: Option<&Device>, field: &str, opts: &Options) -> Value {
        let disk = parent.unwrap_or(self);
        let fs = self.volume.as_ref();
        match field {
            "NAME" => self.name_or_path(opts.paths).into(),
            "PATH" => self.path.as_str().into(),
            "PKNAME" => json!(parent.map(|p| p.name_or_path(opts.paths))),
            "TYPE" => self.kind.into(),
            "SIZE" => size(self.size, opts.bytes),
            "MODEL" => json!(self.model),
            "RM" => json!(disk.removable),
            "LOG-SEC" => json!(disk.logical),
            "PHY-SEC" => json!(disk.physical),
            "TRIM" => json!(disk.trim),
            "LABEL" => json!(fs.and_then(|v| v.label.as_ref())),
            "UUID" => json!(fs.map(|v| &v.uuid)),
            "FSTYPE" => json!(fs.and_then(|v| v.kind.as_ref())),
            "MOUNTPOINT" => json!(fs.and_then(|v| v.mounts.first())),
            "MOUNTPOINTS" => json!(fs.map(|v| v.mounts.as_slice()).unwrap_or_default()),
            "FSAVAIL" => size(fs.and_then(|v| v.space).map(|(_, avail)| avail), opts.bytes),
            "FSUSE%" => json!(fs.and_then(|v| v.space).filter(|(s, _)| *s != 0).map(
                |(s, a)| format!(
                    "{}%",
                    (u128::from(s.saturating_sub(a)) * 100).div_ceil(s.into())
                )
            )),
            _ => unreachable!("validated column"),
        }
    }
}

/// Resolve a printed block-device identifier to its local volume GUID path.
pub(super) fn volume_for_device(name: &str) -> io::Result<Option<OsString>> {
    for disk in inventory::discover(false, false)? {
        for device in std::iter::once(&disk).chain(&disk.children) {
            if device.name.eq_ignore_ascii_case(name) || device.path.eq_ignore_ascii_case(name) {
                return Ok(device.volume.as_ref().map(|v| OsString::from(&v.root)));
            }
        }
    }
    Ok(None)
}

struct Row<'a> {
    node: &'a Device,
    parent: Option<&'a Device>,
    branch: &'static str,
}

fn select<'a>(
    devices: &'a [Device],
    opts: &Options,
    io: &mut ShellIo,
) -> io::Result<(Vec<Row<'a>>, i32)> {
    let tree = !opts.flat && opts.fields.contains(&"NAME");
    let mut found = vec![false; opts.devices.len()];
    let mut selected = |d: &Device| {
        let mut yes = false;
        for (i, arg) in opts.devices.iter().enumerate() {
            if d.matches(arg) {
                found[i] = true;
                yes = true;
            }
        }
        yes
    };
    let mut rows = Vec::new();
    for disk in devices {
        if opts.devices.is_empty()
            && !opts.all
            && disk.volume.is_none()
            && disk.children.is_empty()
            && (disk.kind == "rom" || disk.removable == Some(true))
            && disk.size.unwrap_or(0) == 0
        {
            continue;
        }
        let show = opts.devices.is_empty() || selected(disk);
        if show {
            rows.push(Row {
                node: disk,
                parent: None,
                branch: "",
            });
        }
        for (i, child) in disk.children.iter().enumerate() {
            if selected(child) || show && !opts.nodeps {
                let branch = if tree && show {
                    if i + 1 == disk.children.len() {
                        "└─"
                    } else {
                        "├─"
                    }
                } else {
                    ""
                };
                rows.push(Row {
                    node: child,
                    parent: Some(disk),
                    branch,
                });
            }
        }
    }
    for (arg, _) in opts.devices.iter().zip(&found).filter(|(_, ok)| !**ok) {
        io.err(format_args!("lsblk: {arg}: unknown device\n"))?;
    }
    let missing = found.iter().filter(|v| !**v).count();
    let status = if missing == 0 {
        0
    } else if missing == found.len() {
        32
    } else {
        64
    };
    Ok((rows, status))
}

fn print_json(rows: &[Row], opts: &Options, io: &mut ShellIo) -> io::Result<()> {
    let mut devices: Vec<Value> = Vec::new();
    for row in rows {
        let record: Map<_, _> = opts
            .fields
            .iter()
            .map(|field| {
                (
                    field.to_ascii_lowercase(),
                    row.node.value(row.parent, field, opts),
                )
            })
            .collect();
        if row.branch.is_empty() {
            devices.push(record.into());
        } else {
            let parent = devices.last_mut().expect("parent before children");
            let children = parent
                .as_object_mut()
                .unwrap()
                .entry("children")
                .or_insert_with(|| json!([]));
            children.as_array_mut().unwrap().push(record.into());
        }
    }
    serde_json::to_writer_pretty(io.output(), &json!({"blockdevices":devices}))?;
    io.out(format_args!("\n"))
}

fn cell(v: Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => u8::from(b).to_string(),
        Value::String(s) => s,
        Value::Array(a) => a.into_iter().map(cell).collect::<Vec<_>>().join("\n"),
        other => other.to_string(),
    }
}

fn print_table(rows: &[Row], opts: &Options, io: &mut ShellIo) -> io::Result<()> {
    let mut table: Vec<Vec<String>> = Vec::new();
    if !opts.noheadings {
        table.push(opts.fields.iter().map(|s| s.to_string()).collect());
    }
    for r in rows {
        let cells: Vec<_> = opts
            .fields
            .iter()
            .map(|field| {
                let text = cell(r.node.value(r.parent, field, opts));
                if *field == "NAME" {
                    format!("{}{text}", r.branch)
                } else {
                    text
                }
            })
            .collect();
        let lines: Vec<_> = cells
            .iter()
            .map(|s| s.split('\n').collect::<Vec<_>>())
            .collect();
        for i in 0..lines.iter().map(Vec::len).max().unwrap_or(0) {
            table.push(
                lines
                    .iter()
                    .map(|v| v.get(i).copied().unwrap_or("").to_owned())
                    .collect(),
            );
        }
    }
    let widths: Vec<_> = (0..opts.fields.len())
        .map(|i| table.iter().map(|r| r[i].width()).max().unwrap_or(0))
        .collect();
    for row in table {
        let mut line = String::new();
        for (i, text) in row.iter().enumerate() {
            if i > 0 {
                line.push(' ');
            }
            line.push_str(text);
            if i + 1 < row.len() {
                line.extend(std::iter::repeat_n(' ', widths[i] - text.width()));
            }
        }
        io.out(format_args!("{}\n", line.trim_end()))?;
    }
    Ok(())
}

pub(super) fn run(args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    let Some(opts) = parse(args, io)? else {
        return Ok(0);
    };
    let details = opts
        .fields
        .iter()
        .any(|f| FS.contains(f) && !matches!(*f, "NAME" | "MOUNTPOINTS" | "UUID"));
    let hardware = opts
        .fields
        .iter()
        .any(|f| matches!(*f, "LOG-SEC" | "PHY-SEC" | "TRIM"));
    let devices = platform::without_error_dialogs(|| inventory::discover(details, hardware))?;
    let (rows, status) = select(&devices, &opts, io)?;
    if opts.json {
        print_json(&rows, &opts, io)?;
    } else if !rows.is_empty() || status == 0 {
        print_table(&rows, &opts, io)?;
    }
    Ok(status)
}
