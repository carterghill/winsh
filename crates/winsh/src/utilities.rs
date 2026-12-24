//! Utilities bundled with the shell. Paths and streams belong to the session.
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read},
    path::Path,
};

use same_file::Handle;

use crate::{Shell, ShellIo, platform};

#[cfg(windows)]
mod blkid;
#[cfg(windows)]
mod df;
#[cfg(windows)]
mod diskimage;
#[cfg(windows)]
mod du;
mod ends;
mod env;
mod files;
mod grep;
#[cfg(windows)]
mod ip;
mod ls;
#[cfg(windows)]
mod lsblk;
#[cfg(windows)]
mod mounts;
#[cfg(windows)]
mod pkg;
mod sleep;
mod tee;
#[cfg(windows)]
mod units;
mod wc;

#[cfg(windows)]
pub(crate) use {
    blkid::HELP as BLKID_HELP, df::HELP as DF_HELP, diskimage::HELP as DISKIMAGE_HELP,
    du::HELP as DU_HELP, lsblk::HELP as LSBLK_HELP,
};

/// Utilities bundled in winsh. Embedders can run them with explicit session I/O.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Utility {
    #[cfg(windows)]
    Blkid,
    Cat,
    Cp,
    #[cfg(windows)]
    Df,
    #[cfg(windows)]
    Diskimage,
    #[cfg(windows)]
    Du,
    Env,
    #[cfg(windows)]
    Findmnt,
    Grep,
    Head,
    #[cfg(windows)]
    Ip,
    Ls,
    #[cfg(windows)]
    Lsblk,
    Mkdir,
    #[cfg(windows)]
    Mount,
    #[cfg(windows)]
    Mountpoint,
    Mv,
    #[cfg(windows)]
    Pkg,
    Rm,
    Sleep,
    Tail,
    Tee,
    Touch,
    #[cfg(windows)]
    Umount,
    Wc,
}

impl Utility {
    pub(crate) const COMMANDS: &'static [(&'static str, Self)] = &[
        ("cat", Self::Cat),
        #[cfg(windows)]
        ("blkid", Self::Blkid),
        ("cp", Self::Cp),
        #[cfg(windows)]
        ("df", Self::Df),
        #[cfg(windows)]
        ("diskimage", Self::Diskimage),
        #[cfg(windows)]
        ("du", Self::Du),
        ("env", Self::Env),
        #[cfg(windows)]
        ("findmnt", Self::Findmnt),
        ("grep", Self::Grep),
        ("head", Self::Head),
        #[cfg(windows)]
        ("ip", Self::Ip),
        ("ls", Self::Ls),
        #[cfg(windows)]
        ("lsblk", Self::Lsblk),
        ("mkdir", Self::Mkdir),
        #[cfg(windows)]
        ("mount", Self::Mount),
        #[cfg(windows)]
        ("mountpoint", Self::Mountpoint),
        ("mv", Self::Mv),
        #[cfg(windows)]
        ("pkg", Self::Pkg),
        ("rm", Self::Rm),
        ("sleep", Self::Sleep),
        ("tail", Self::Tail),
        ("tee", Self::Tee),
        ("touch", Self::Touch),
        #[cfg(windows)]
        ("umount", Self::Umount),
        ("wc", Self::Wc),
    ];

    pub fn from_name(name: &OsStr) -> Option<Self> {
        let name = name.to_str()?;
        Self::COMMANDS
            .iter()
            .copied()
            .find(|(command, _)| *command == name)
            .map(|(_, utility)| utility)
    }

    pub(crate) fn reads_stdin(self, args: &[OsString]) -> bool {
        let files = match self {
            Self::Cat => cat_options(args).ok().map(|(_, _, files)| files),
            Self::Env => return env::reads_stdin(args),
            Self::Grep => return grep::reads_stdin(args),
            Self::Head | Self::Tail => ends::operands(self, args).ok(),
            Self::Tee => return true,
            Self::Wc => wc::options(args).ok().map(|(_, files)| files),
            _ => None,
        };
        files.is_some_and(|files| operands(files).any(|f| f == "-"))
    }

    pub fn run(self, shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
        if matches!(
            self,
            Self::Env | Self::Head | Self::Sleep | Self::Tail | Self::Tee | Self::Wc
        ) && args.len() == 1
            && args[0] == "--help"
        {
            let name = Self::COMMANDS.iter().find(|(_, u)| *u == self).unwrap().0;
            return crate::manual::run("help", &[name.into()], io);
        }
        let (name, failure, result) = match self {
            Self::Cat => ("cat", 1, cat(shell, args, io)),
            Self::Env => ("env", 125, env::run(shell, args, io)),
            Self::Head => ("head", 1, ends::run(self, shell, args, io)),
            Self::Sleep => ("sleep", 1, sleep::run(shell, args)),
            Self::Tail => ("tail", 1, ends::run(self, shell, args, io)),
            Self::Tee => ("tee", 1, tee::run(shell, args, io)),
            Self::Wc => ("wc", 1, wc::run(shell, args, io)),
            #[cfg(windows)]
            Self::Df => ("df", 1, df::run(shell, args, io)),
            #[cfg(windows)]
            Self::Du => (
                "du",
                1,
                platform::without_error_dialogs(|| du::run(shell, args, io)),
            ),
            #[cfg(windows)]
            Self::Blkid => (
                "blkid",
                4,
                platform::without_error_dialogs(|| blkid::run(shell, args, io)),
            ),
            #[cfg(windows)]
            Self::Diskimage => (
                "diskimage",
                1,
                platform::without_error_dialogs(|| diskimage::run(shell, args, io)),
            ),
            #[cfg(windows)]
            Self::Findmnt => (
                "findmnt",
                1,
                platform::without_error_dialogs(|| mounts::findmnt(shell, args, io)),
            ),
            #[cfg(windows)]
            Self::Mount => (
                "mount",
                1,
                platform::without_error_dialogs(|| mounts::mount(shell, args, io)),
            ),
            #[cfg(windows)]
            Self::Mountpoint => (
                "mountpoint",
                1,
                platform::without_error_dialogs(|| mounts::mountpoint(shell, args, io)),
            ),
            #[cfg(windows)]
            Self::Umount => (
                "umount",
                1,
                platform::without_error_dialogs(|| mounts::umount(shell, args, io)),
            ),
            Self::Grep => ("grep", 2, grep::run(shell, args, io)),
            #[cfg(windows)]
            Self::Ip => ("ip", 1, ip::run(shell, args, io)),
            Self::Ls => ("ls", 2, ls::run(shell, args, io)),
            #[cfg(windows)]
            Self::Lsblk => ("lsblk", 1, lsblk::run(args, io)),
            #[cfg(windows)]
            Self::Pkg => ("pkg", 1, pkg::run(shell, args, io)),
            Self::Mkdir => return files::run(self, "mkdir", "p", shell, args, io),
            Self::Touch => return files::run(self, "touch", "acm", shell, args, io),
            Self::Cp => return files::run(self, "cp", "rR", shell, args, io),
            Self::Mv => return files::run(self, "mv", "", shell, args, io),
            Self::Rm => return files::run(self, "rm", "frR", shell, args, io),
        };
        match result {
            Ok(status) => Ok(status),
            // Short readers such as head close the pipe deliberately. Preserve
            // the producer's failure for pipefail without printing an OS error.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(failure),
            Err(error) => {
                io.err(format_args!("{name}: {error}\n"))?;
                Ok(failure)
            }
        }
    }
}

fn interrupted(shell: &Shell) -> bool {
    shell.traps.signal_pending()
        || shell
            .cancellation
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
}

fn operands(files: &[OsString]) -> impl Iterator<Item = &OsStr> {
    files
        .iter()
        .map(OsString::as_os_str)
        .chain(files.is_empty().then_some(OsStr::new("-")))
}

#[cfg(windows)]
fn display_storage_path(path: &OsStr) -> String {
    let path = path.to_string_lossy();
    if path.starts_with(r"\\?\") {
        path.into_owned()
    } else {
        path.replace('\\', "/")
    }
}

fn output_id(io: &ShellIo) -> io::Result<Option<Handle>> {
    match io.output_file()? {
        Some(file) if file.metadata().is_ok_and(|m| m.is_file()) => {
            Handle::from_file(file).map(Some)
        }
        _ => Ok(None),
    }
}

fn open_input(
    shell: &Shell,
    io: &ShellIo,
    name: &OsStr,
    output: Option<&Handle>,
) -> io::Result<Box<dyn Read>> {
    if name == "-" && io.inherits_console_input() {
        return Ok(Box::new(io::stdin()));
    }
    Ok(Box::new(input_file(shell, io, name, output)?))
}

fn input_file(
    shell: &Shell,
    io: &ShellIo,
    name: &OsStr,
    output: Option<&Handle>,
) -> io::Result<File> {
    let file = if name == "-" {
        io.input_file()?
    } else {
        File::open(platform::stream_path(shell.cwd(), Path::new(name))?)?
    };
    if let Some(output) = output
        && file.metadata().is_ok_and(|m| m.is_file())
        && Handle::from_file(file.try_clone()?)? == *output
    {
        return Err(io::Error::other("input file is also the output file"));
    }
    Ok(file)
}

fn cat_options(mut args: &[OsString]) -> Result<(bool, bool, &[OsString]), char> {
    let mut number = false;
    let mut nonblank = false;
    while let Some((arg, rest)) = args.split_first() {
        if arg == "--" {
            args = rest;
            break;
        }
        let Some(flags) = arg
            .to_str()
            .and_then(|s| s.strip_prefix('-'))
            .filter(|s| !s.is_empty())
        else {
            break;
        };
        for flag in flags.chars() {
            match flag {
                'n' => number = true,
                'b' => nonblank = true,
                'u' => {}
                _ => return Err(flag),
            }
        }
        args = rest;
    }
    Ok((number, nonblank, args))
}

fn cat(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    let (number, nonblank, args) = match cat_options(args) {
        Ok(parsed) => parsed,
        Err(flag) => {
            io.err(format_args!("cat: unknown option -{flag}\n"))?;
            return Ok(1);
        }
    };
    let output = output_id(io)?;
    let mut status = 0;
    let mut at_line_start = true;
    let mut next_number = 1u64;
    let mut buffer = [0; 32 * 1024];
    for name in operands(args) {
        let mut input = match open_input(shell, io, name, output.as_ref()) {
            Ok(file) => file,
            Err(error) => {
                io.err(format_args!("cat: {}: {error}\n", name.to_string_lossy()))?;
                status = 1;
                continue;
            }
        };
        loop {
            let used = match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(error) => {
                    io.err(format_args!("cat: {}: {error}\n", name.to_string_lossy()))?;
                    status = 1;
                    break;
                }
            };
            if number || nonblank {
                for part in buffer[..used].split_inclusive(|&b| b == b'\n') {
                    if at_line_start && !(nonblank && part == b"\n") {
                        write!(io.output(), "{next_number:6}\t")?;
                        next_number += 1;
                    }
                    io.output().write_all(part)?;
                    at_line_start = part.ends_with(b"\n");
                }
            } else {
                io.output().write_all(&buffer[..used])?;
            }
            io.output().flush()?;
        }
    }
    Ok(status)
}
