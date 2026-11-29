use std::ffi::OsString;

use crate::Shell;

pub(super) const FIELDS: &[&str] = &[
    "source", "fstype", "itotal", "iused", "iavail", "ipcent", "size", "used", "avail", "pcent",
    "file", "target",
];
pub(super) const HELP: &str = "\
Usage: df [OPTION]... [FILE]...
Report space on mounted volumes, or the volume containing each FILE.
  -a, --all                include aliases, unmounted and unavailable volumes
  -h, --human-readable     scale sizes in powers of 1024
  -H, --si                 scale sizes in powers of 1000
  -B, --block-size=SIZE    report sizes in units of SIZE (e.g. 1, 1K, MB)
  -k, -m                   use 1024-byte or 1048576-byte blocks
  -l, --local              show only local filesystems
  -T, --print-type         include filesystem type
  -t, --type=TYPE          select filesystem type (repeatable)
  -x, --exclude-type=TYPE  omit filesystem type (repeatable)
  -P, --portability        use POSIX headings and one row per filesystem
      --total              add a total row
      --output[=FIELDS]    choose comma-separated fields in the given order
Fields: source,fstype,size,used,avail,pcent,file,target. Inode fields show -.
";

use super::Units;

pub(super) struct Options {
    pub all: bool,
    pub local: bool,
    pub total: bool,
    pub portable: bool,
    pub units: Units,
    pub fields: Vec<&'static str>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub files: Vec<OsString>,
    pub help: bool,
    pub custom_output: bool,
}

impl Options {
    pub fn parse(shell: &Shell, args: &[OsString]) -> Result<Self, String> {
        let mut opt = Self {
            all: false,
            local: false,
            total: false,
            portable: false,
            units: Units::blocks(1024),
            fields: vec![],
            include: vec![],
            exclude: vec![],
            files: vec![],
            help: false,
            custom_output: false,
        };
        let mut args = args.iter();
        let mut print_type = false;
        let mut units = None;
        while let Some(arg) = args.next() {
            let Some(s) = arg.to_str().filter(|s| s.starts_with('-') && *s != "-") else {
                opt.files.push(arg.clone());
                continue;
            };
            if s == "--" {
                opt.files.extend(args.cloned());
                break;
            }
            let (flags, mut value) = if s.starts_with("--") {
                let (name, value) = s.split_once('=').map_or((s, None), |(k, v)| (k, Some(v)));
                if value.is_some()
                    && !matches!(
                        name,
                        "--type" | "--exclude-type" | "--block-size" | "--output"
                    )
                {
                    return Err(format!("{name} does not take a value"));
                }
                let flags = match name {
                    "--help" => {
                        opt.help = true;
                        return Ok(opt);
                    }
                    "--total" => {
                        opt.total = true;
                        continue;
                    }
                    "--output" => {
                        opt.custom_output = true;
                        let fields = value
                            .map(|s| s.split(',').collect::<Vec<_>>())
                            .unwrap_or_else(|| FIELDS.to_vec());
                        for field in fields {
                            let field = FIELDS
                                .iter()
                                .copied()
                                .find(|&f| f == field)
                                .ok_or_else(|| format!("unknown output field '{field}'"))?;
                            if opt.fields.contains(&field) {
                                return Err(format!("duplicate output field '{field}'"));
                            }
                            opt.fields.push(field);
                        }
                        continue;
                    }
                    "--all" => "a",
                    "--local" => "l",
                    "--print-type" => "T",
                    "--portability" => "P",
                    "--human-readable" => "h",
                    "--si" => "H",
                    "--type" => "t",
                    "--exclude-type" => "x",
                    "--block-size" => "B",
                    _ => return Err(format!("unsupported option '{s}'")),
                };
                (flags, value)
            } else {
                (&s[1..], None)
            };
            let mut chars = flags.chars();
            while let Some(c) = chars.next() {
                match c {
                    'a' => opt.all = true,
                    'l' => opt.local = true,
                    'T' => print_type = true,
                    'P' => opt.portable = true,
                    'k' => units = Some(Units::blocks(1024)),
                    'm' => units = Some(Units::blocks(1024 * 1024)),
                    'h' => units = Some(Units::Human(1024)),
                    'H' => units = Some(Units::Human(1000)),
                    'B' | 't' | 'x' => {
                        let rest = chars.as_str();
                        let v = value
                            .take()
                            .or_else(|| (!rest.is_empty()).then_some(rest))
                            .or_else(|| args.next().and_then(|a| a.to_str()))
                            .ok_or_else(|| format!("option -{c} requires an argument"))?;
                        match c {
                            't' => opt.include.push(v.to_ascii_lowercase()),
                            'x' => opt.exclude.push(v.to_ascii_lowercase()),
                            _ => {
                                units = Some(
                                    Units::parse(v)
                                        .ok_or_else(|| format!("invalid block size '{v}'"))?,
                                )
                            }
                        }
                        break;
                    }
                    _ => return Err(format!("unsupported option '-{c}'")),
                }
            }
        }
        if opt.custom_output && (opt.portable || print_type) {
            return Err("--output conflicts with -P and -T".into());
        }
        if opt.include.iter().any(|t| opt.exclude.contains(t)) {
            return Err("a type was both included and excluded".into());
        }
        if !opt.custom_output {
            opt.fields.push("source");
            if print_type {
                opt.fields.push("fstype");
            }
            opt.fields
                .extend(["size", "used", "avail", "pcent", "target"]);
        }
        opt.units = units
            .or_else(|| {
                if opt.portable {
                    return None;
                }
                ["DF_BLOCK_SIZE", "BLOCK_SIZE", "BLOCKSIZE"]
                    .iter()
                    .find_map(|key| shell.var(key))
                    .and_then(|s| s.to_str())
                    .and_then(Units::parse)
            })
            .unwrap_or_else(|| {
                Units::blocks(if shell.var("POSIXLY_CORRECT").is_some() {
                    512
                } else {
                    1024
                })
            });
        Ok(opt)
    }
}
