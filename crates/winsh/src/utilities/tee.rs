use crate::{Shell, ShellIo, platform};
use same_file::Handle;
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
};

fn destination(
    shell: &Shell,
    name: &OsStr,
    append: bool,
    input: Option<&Handle>,
) -> io::Result<File> {
    let path = platform::stream_path(shell.cwd(), Path::new(name))?;
    // Check the opened handle before truncating, including hard links to stdin.
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(false)
        .open(path)?;
    if file.metadata().is_ok_and(|m| m.is_file()) {
        if let Some(input) = input
            && Handle::from_file(file.try_clone()?)? == *input
        {
            return Err(io::Error::other("input file is also an output file"));
        }
        if !append {
            file.set_len(0)?;
        }
    }
    Ok(file)
}

pub(super) fn run(shell: &Shell, mut args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    let mut append = false;
    while let Some((arg, rest)) = args.split_first() {
        match arg.to_str() {
            Some("--") => {
                args = rest;
                break;
            }
            Some("-a" | "--append") => append = true,
            Some(s) if s.starts_with('-') && s != "-" => {
                return Err(io::Error::other(format!("unknown option {s}")));
            }
            _ => break,
        }
        args = rest;
    }
    let mut input = super::open_input(shell, io, OsStr::new("-"), super::output_id(io)?.as_ref())?;
    let input_id = if !args.is_empty() && !io.is_terminal(0) {
        let file = io.input_file()?;
        if file.metadata().is_ok_and(|m| m.is_file()) {
            Some(Handle::from_file(file)?)
        } else {
            None
        }
    } else {
        None
    };
    let mut files = Vec::new();
    let mut failed = false;
    for name in args {
        match destination(shell, name, append, input_id.as_ref()) {
            Ok(file) => files.push((name, file)),
            Err(err) => {
                io.err(format_args!("tee: {}: {err}\n", name.to_string_lossy()))?;
                failed = true;
            }
        }
    }
    let mut buf = [0; 32 * 1024];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        io.output().write_all(&buf[..n])?;
        io.output().flush()?;
        files.retain_mut(|(name, file)| {
            if let Err(err) = file.write_all(&buf[..n]) {
                let _ = io.err(format_args!("tee: {}: {err}\n", name.to_string_lossy()));
                failed = true;
                false
            } else {
                true
            }
        });
    }
    Ok(i32::from(failed))
}
