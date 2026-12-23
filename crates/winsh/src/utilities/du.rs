use super::{mounts, units::Units};
use crate::{
    Shell, ShellIo,
    platform::{self, file_info, volumes},
};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{self, File, ReadDir},
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES,
};

pub(crate) const HELP: &str = "\
Usage: du [OPTION]... [FILE]...
  -s, --summarize           show a total for each operand
  -a, --all                 show individual files as well as directories
  -d, --max-depth=N         show entries at depth N or less
  -x, --one-file-system     stay on the volume of each operand
  -h, --human-readable      use human-readable sizes
  -B, --block-size=SIZE     scale sizes in units of SIZE
      --apparent-size       count logical file lengths
  -b, --bytes               equivalent to --apparent-size -B1
";

struct Options {
    all: bool,
    local: bool,
    apparent: bool,
    depth: usize,
    units: Units,
    paths: Vec<OsString>,
}

impl Options {
    fn parse(shell: &Shell, args: &[OsString]) -> io::Result<Self> {
        let default_unit = ["DU_BLOCK_SIZE", "BLOCK_SIZE", "BLOCKSIZE"]
            .iter()
            .find_map(|k| shell.var(k))
            .and_then(|v| v.to_str())
            .and_then(Units::parse)
            .unwrap_or_else(|| {
                Units::blocks(if shell.var("POSIXLY_CORRECT").is_some() {
                    512
                } else {
                    1024
                })
            });
        let mut o = Self {
            all: false,
            local: false,
            apparent: false,
            depth: usize::MAX,
            units: default_unit,
            paths: vec![],
        };
        let mut summary = false;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let Some(s) = arg.to_str().filter(|s| s.starts_with('-') && *s != "-") else {
                o.paths.push(arg.clone());
                continue;
            };
            if s == "--" {
                o.paths.extend(args.cloned());
                break;
            }
            let (flags, inline) = match s {
                "--all" => ("a", None),
                "--summarize" => ("s", None),
                "--one-file-system" => ("x", None),
                "--human-readable" => ("h", None),
                "--bytes" => ("b", None),
                "--apparent-size" => {
                    o.apparent = true;
                    continue;
                }
                "--block-size" => ("B", None),
                "--max-depth" => ("d", None),
                _ if s.starts_with("--block-size=") => ("B", s.strip_prefix("--block-size=")),
                _ if s.starts_with("--max-depth=") => ("d", s.strip_prefix("--max-depth=")),
                _ if s.starts_with("--") => {
                    return Err(io::Error::other(format!("unsupported option {s}")));
                }
                _ => (&s[1..], None),
            };
            let mut chars = flags.chars();
            while let Some(c) = chars.next() {
                match c {
                    'a' => o.all = true,
                    's' => summary = true,
                    'x' => o.local = true,
                    'h' => o.units = Units::Human(1024),
                    'k' => o.units = Units::blocks(1024),
                    'b' => {
                        o.apparent = true;
                        o.units = Units::blocks(1);
                    }
                    'B' | 'd' => {
                        let value = inline
                            .or_else(|| (!chars.as_str().is_empty()).then_some(chars.as_str()))
                            .or_else(|| args.next().and_then(|v| v.to_str()))
                            .ok_or_else(|| io::Error::other(format!("-{c} requires a value")))?;
                        if c == 'B' {
                            o.units = Units::parse(value)
                                .ok_or_else(|| io::Error::other("invalid block size"))?;
                        } else {
                            o.depth = value
                                .parse()
                                .map_err(|_| io::Error::other("invalid maximum depth"))?;
                        }
                        break;
                    }
                    _ => return Err(io::Error::other(format!("unsupported option -{c}"))),
                }
            }
        }
        if summary {
            if o.all || !matches!(o.depth, 0 | usize::MAX) {
                return Err(io::Error::other(
                    "-s conflicts with -a or a nonzero maximum depth",
                ));
            }
            o.depth = 0;
        }
        if o.paths.is_empty() {
            o.paths.push(".".into());
        }
        Ok(o)
    }
}

struct Entry {
    id: (u64, u128),
    links: u64,
    directory: bool,
    size: u128,
}
struct Scan<'a> {
    opts: &'a Options,
    seen: HashSet<(u64, u128)>,
    volumes: Option<Vec<volumes::Volume>>,
    failed: bool,
}

impl Scan<'_> {
    fn entry(&mut self, path: &Path) -> io::Result<Entry> {
        let meta = fs::symlink_metadata(path)?;
        let reparse = meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        let mut follow = false;
        if reparse
            && meta.file_attributes()
                & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY
                != 0
        {
            if self.volumes.is_none() {
                self.volumes = Some(volumes::local_volumes()?);
            }
            follow = mounts::exact(
                self.volumes.as_deref().unwrap(),
                &std::path::absolute(path)?,
            )?
            .is_some();
        }
        let flags = if follow {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
        };
        let file = File::options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(flags)
            .open(path)?;
        let meta = file.metadata()?;
        let info = winapi_util::file::information(&file)?;
        let directory = meta.is_dir() && (!reparse || follow);
        let size = if self.opts.apparent {
            if directory { 0 } else { meta.len() }
        } else {
            file_info::allocation(&file, meta.file_attributes())?
        };
        Ok(Entry {
            id: file_info::file_id(&file, &info)?,
            links: info.number_of_links(),
            directory,
            size: size.into(),
        })
    }

    fn error(&mut self, path: &Path, err: io::Error, io: &mut ShellIo) -> io::Result<()> {
        self.failed = true;
        io.err(format_args!("du: {}: {err}\n", path.display()))
    }

    fn walk(&mut self, root: &Path, operand: &Path, io: &mut ShellIo) -> io::Result<()> {
        struct Frame {
            path: PathBuf,
            entries: ReadDir,
            total: u128,
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut root_volume = None;
        let mut visit = Some(root.to_owned());
        loop {
            let depth = stack.len();
            let (path, total, print) = if let Some(path) = visit.take() {
                match self.entry(&path) {
                    Err(err) => {
                        self.error(&path, err, io)?;
                        (path, 0, false)
                    }
                    Ok(e) if self.opts.local && root_volume.is_some_and(|v| v != e.id.0) => {
                        (path, 0, false)
                    }
                    Ok(e) if (e.directory || e.links > 1) && !self.seen.insert(e.id) => {
                        (path, 0, false)
                    }
                    Ok(e) => {
                        root_volume.get_or_insert(e.id.0);
                        if e.directory {
                            match fs::read_dir(&path) {
                                Ok(entries) => {
                                    stack.push(Frame {
                                        path,
                                        entries,
                                        total: e.size,
                                    });
                                    continue;
                                }
                                Err(err) => self.error(&path, err, io)?,
                            }
                        }
                        (
                            path,
                            e.size,
                            depth <= self.opts.depth
                                && (depth == 0 || e.directory || self.opts.all),
                        )
                    }
                }
            } else if let Some(frame) = stack.last_mut() {
                match frame.entries.next() {
                    Some(Ok(child)) => {
                        visit = Some(child.path());
                        continue;
                    }
                    Some(Err(err)) => {
                        self.error(&frame.path, err, io)?;
                        continue;
                    }
                    None => {
                        let frame = stack.pop().unwrap();
                        (frame.path, frame.total, stack.len() <= self.opts.depth)
                    }
                }
            } else {
                break;
            };
            if let Some(parent) = stack.last_mut() {
                parent.total += total;
            }
            if print {
                let relative = path.strip_prefix(root).expect("enumerated descendant");
                let display = if relative.as_os_str().is_empty() {
                    operand.to_owned()
                } else {
                    operand.join(relative)
                };
                io.out(format_args!(
                    "{}\t{}\n",
                    self.opts.units.format(total),
                    super::display_storage_path(display.as_os_str())
                ))?;
            }
        }
        Ok(())
    }
}

pub(super) fn run(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if matches!(args,[arg] if arg=="--help") {
        io.out(format_args!("{HELP}"))?;
        return Ok(0);
    }
    let opts = Options::parse(shell, args)?;
    let mut scan = Scan {
        opts: &opts,
        seen: HashSet::new(),
        volumes: None,
        failed: false,
    };
    for operand in &opts.paths {
        let path = Path::new(operand);
        if operand.is_empty() {
            scan.error(path, io::Error::other("empty path"), io)?;
            continue;
        }
        match platform::absolute(shell.cwd(), path) {
            Ok(root) => scan.walk(&root, path, io)?,
            Err(err) => scan.error(path, err, io)?,
        }
    }
    Ok(i32::from(scan.failed))
}
