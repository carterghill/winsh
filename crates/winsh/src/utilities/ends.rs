//! head and tail share record boundaries, count syntax and file headers.
use super::Utility;
use crate::{Shell, ShellIo};
use std::{
    collections::VecDeque,
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    thread,
    time::Duration,
};

struct Options {
    count: usize,
    bytes: bool,
    // Prefix operations can finish before EOF. A suffix needs a rolling buffer.
    suffix: bool,
    headers: bool,
    follow: bool,
}

pub(super) fn operands(utility: Utility, args: &[OsString]) -> Result<&[OsString], String> {
    parse(utility, args).map(|(_, files)| files)
}

fn parse(utility: Utility, mut args: &[OsString]) -> Result<(Options, &[OsString]), String> {
    let tail = utility == Utility::Tail;
    let mut opts = Options {
        count: 10,
        bytes: false,
        suffix: tail,
        headers: false,
        follow: false,
    };
    let mut headers = None;
    while let Some((arg, rest)) = args.split_first() {
        let Some(s) = arg.to_str().filter(|s| s.starts_with('-') && *s != "-") else {
            break;
        };
        args = rest;
        let flags = match s {
            "--" => break,
            "--quiet" | "--silent" => "q",
            "--verbose" => "v",
            "--follow" => "f",
            "--lines" => "n",
            "--bytes" => "c",
            _ => &s[1..],
        };
        let mut count = None;
        if let Some(n) = s.strip_prefix("--lines=") {
            count = Some((false, n));
        } else if let Some(n) = s.strip_prefix("--bytes=") {
            count = Some((true, n));
        } else if flags.bytes().all(|b| b.is_ascii_digit()) {
            count = Some((false, flags));
        } else {
            let mut flags = flags.chars();
            while let Some(flag) = flags.next() {
                match flag {
                    'q' => headers = Some(false),
                    'v' => headers = Some(true),
                    'f' if tail => opts.follow = true,
                    'c' | 'n' => {
                        let n = if flags.as_str().is_empty() {
                            let (arg, rest) = args.split_first().ok_or("missing count")?;
                            args = rest;
                            arg.to_str().ok_or("invalid count")?
                        } else {
                            flags.as_str()
                        };
                        count = Some((flag == 'c', n));
                        break;
                    }
                    _ => return Err(format!("unknown option {s}")),
                }
            }
        }
        if let Some((bytes, text)) = count {
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            opts.count = digits
                .parse()
                .ok()
                .filter(|_| !digits.starts_with('+'))
                .ok_or_else(|| format!("invalid count: {text}"))?;
            opts.bytes = bytes;
            opts.suffix = if tail {
                !text.starts_with('+')
            } else {
                text.starts_with('-')
            };
            if tail && !opts.suffix {
                opts.count = opts.count.saturating_sub(1);
            }
        }
    }
    opts.headers = headers.unwrap_or(args.len() > 1);
    Ok((opts, args))
}

fn prefix(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    mut count: usize,
    bytes: bool,
) -> io::Result<()> {
    while count > 0 {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let mut n = buf.len();
        if bytes {
            n = n.min(count);
            count -= n;
        } else {
            for (i, &byte) in buf.iter().enumerate() {
                if byte == b'\n' {
                    count -= 1;
                    if count == 0 {
                        n = i + 1;
                        break;
                    }
                }
            }
        }
        output.write_all(&buf[..n])?;
        input.consume(n);
    }
    Ok(())
}

fn suffix_lines(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    count: usize,
    tail: bool,
) -> io::Result<()> {
    let mut lines = VecDeque::new();
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? != 0 {
        lines.push_back(line);
        line = if lines.len() > count {
            let mut oldest = lines.pop_front().unwrap();
            if !tail {
                output.write_all(&oldest)?;
            }
            oldest.clear();
            oldest
        } else {
            Vec::new()
        };
    }
    if tail {
        for line in lines {
            output.write_all(&line)?;
        }
    }
    Ok(())
}

fn suffix_bytes(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    count: usize,
    tail: bool,
) -> io::Result<()> {
    let mut window = VecDeque::new();
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let n = buf.len();
        window.extend(buf);
        input.consume(n);
        let discard = window.len().saturating_sub(count);
        if !tail {
            let (left, right) = window.as_slices();
            output.write_all(&left[..discard.min(left.len())])?;
            output.write_all(&right[..discard.saturating_sub(left.len())])?;
        }
        window.drain(..discard);
    }
    if tail {
        io::copy(&mut window, output)?;
    }
    Ok(())
}

fn select(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    opts: &Options,
    tail: bool,
) -> io::Result<()> {
    if opts.suffix {
        if opts.count == 0 {
            if !tail {
                io::copy(input, output)?;
            }
        } else if opts.bytes {
            suffix_bytes(input, output, opts.count, tail)?;
        } else {
            suffix_lines(input, output, opts.count, tail)?;
        }
    } else if tail {
        prefix(input, &mut io::sink(), opts.count, opts.bytes)?;
        io::copy(input, output)?;
    } else {
        prefix(input, output, opts.count, opts.bytes)?;
    }
    output.flush()
}

fn header(io: &mut ShellIo, label: &str, first: bool) -> io::Result<()> {
    let separator = if first { "" } else { "\n" };
    io.out(format_args!("{separator}==> {label} <==\n"))
}

// Scan regular files backward so tail can start following a large log
// without first reading it in full. Pipes use the rolling windows above.
fn tail_start(file: &mut File, opts: &Options, size: u64) -> io::Result<u64> {
    if opts.count == 0 {
        return Ok(size);
    }
    if opts.bytes {
        return Ok(size.saturating_sub(opts.count as u64));
    }
    let mut block = [0; 16 * 1024];
    let mut remaining = opts.count;
    let mut end = size;
    while end > 0 {
        let start = end.saturating_sub(block.len() as u64);
        let bytes = &mut block[..(end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(bytes)?;
        for (i, &byte) in bytes.iter().enumerate().rev() {
            let next = start + i as u64 + 1;
            // A final LF ends the last line, without adding an empty one.
            if byte == b'\n' && next != size {
                remaining -= 1;
                if remaining == 0 {
                    return Ok(next);
                }
            }
        }
        end = start;
    }
    Ok(0)
}

pub(super) fn run(
    utility: Utility,
    shell: &Shell,
    args: &[OsString],
    io: &mut ShellIo,
) -> io::Result<i32> {
    let (opts, files) = parse(utility, args).map_err(io::Error::other)?;
    let tail = utility == Utility::Tail;
    let command = if tail { "tail" } else { "head" };
    let output = super::output_id(io)?;
    let mut status = 0;
    let mut stdin = None;
    let mut following = Vec::new();
    let mut last = None;
    for (index, name) in super::operands(files).enumerate() {
        let label = if name == "-" {
            "standard input".into()
        } else {
            name.to_string_lossy()
        };
        let result = (|| -> io::Result<()> {
            if name == "-" {
                // Multiple '-' operands share the buffered remainder.
                if stdin.is_none() {
                    stdin = Some(BufReader::new(super::open_input(
                        shell,
                        io,
                        name,
                        output.as_ref(),
                    )?));
                }
                if opts.headers {
                    header(io, &label, last.is_none())?;
                }
                last = Some(index);
                return select(stdin.as_mut().unwrap(), io.output(), &opts, tail);
            }
            let mut file = super::input_file(shell, io, name, output.as_ref())?;
            if opts.headers {
                header(io, &label, last.is_none())?;
            }
            last = Some(index);
            let regular = file.metadata().ok().filter(|m| m.is_file());
            if tail
                && opts.suffix
                && let Some(metadata) = &regular
            {
                let size = metadata.len();
                let start = tail_start(&mut file, &opts, size)?;
                file.seek(SeekFrom::Start(start))?;
                io::copy(&mut (&mut file).take(size - start), io.output())?;
                io.output().flush()?;
            } else {
                select(&mut BufReader::new(&mut file), io.output(), &opts, tail)?;
            }
            if opts.follow && regular.is_some() {
                following.push((index, label.clone(), file));
            }
            Ok(())
        })();
        if let Err(error) = result {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Err(error);
            }
            io.err(format_args!("{command}: {label}: {error}\n"))?;
            status = 1;
        }
    }
    while !following.is_empty() {
        if super::interrupted(shell) {
            return Ok(130);
        }
        thread::sleep(Duration::from_millis(200));
        for (index, label, file) in &mut following {
            if more_data(file)? {
                if opts.headers && last != Some(*index) {
                    header(io, label, false)?;
                }
                last = Some(*index);
                io::copy(file, io.output())?;
                io.output().flush()?;
            }
        }
    }
    Ok(status)
}

fn more_data(file: &mut File) -> io::Result<bool> {
    let size = file.metadata()?.len();
    let position = file.stream_position()?;
    if size < position {
        file.rewind()?;
        return Ok(size > 0);
    }
    Ok(size > position)
}
