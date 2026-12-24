use crate::{Shell, ShellIo};
use std::{
    ffi::OsString,
    io::{self, Read},
};
use unicode_width::UnicodeWidthChar;

#[derive(Default)]
pub(super) struct Options {
    lines: bool,
    words: bool,
    chars: bool,
    bytes: bool,
    longest: bool,
}

pub(super) fn options(mut args: &[OsString]) -> Result<(Options, &[OsString]), String> {
    let mut opts = Options::default();
    while let Some((arg, rest)) = args.split_first() {
        let Some(s) = arg.to_str().filter(|s| s.starts_with('-') && *s != "-") else {
            break;
        };
        args = rest;
        let flags = match s {
            "--" => break,
            "--lines" => "l",
            "--words" => "w",
            "--chars" => "m",
            "--bytes" => "c",
            "--max-line-length" => "L",
            _ => &s[1..],
        };
        for flag in flags.chars() {
            match flag {
                'l' => opts.lines = true,
                'w' => opts.words = true,
                'm' => opts.chars = true,
                'c' => opts.bytes = true,
                'L' => opts.longest = true,
                _ => return Err(format!("unknown option {s}")),
            }
        }
    }
    if !opts.lines && !opts.words && !opts.chars && !opts.bytes && !opts.longest {
        opts.lines = true;
        opts.words = true;
        opts.bytes = true;
    }
    Ok((opts, args))
}

#[derive(Default)]
struct Counts {
    lines: u64,
    words: u64,
    chars: u64,
    bytes: u64,
    longest: u64,
}

impl Counts {
    fn print(&self, opts: &Options, label: Option<&str>, io: &mut ShellIo) -> io::Result<()> {
        let mut fields = Vec::new();
        for (enabled, value) in [
            (opts.lines, self.lines),
            (opts.words, self.words),
            (opts.chars, self.chars),
            (opts.bytes, self.bytes),
            (opts.longest, self.longest),
        ] {
            if enabled {
                fields.push(value.to_string());
            }
        }
        if let Some(label) = label {
            fields.push(label.into());
        }
        io.out(format_args!("{}\n", fields.join(" ")))
    }
}

fn count(mut input: impl Read, opts: &Options) -> io::Result<Counts> {
    let mut counts = Counts::default();
    let mut word = false;
    let mut column = 0;
    let mut buf = [0; 32 * 1024];
    let mut carry = 0;
    loop {
        let used = input.read(&mut buf[carry..])?;
        if used == 0 {
            break;
        }
        counts.bytes += used as u64;
        let end = carry + used;
        if opts.lines {
            counts.lines += buf[carry..end].iter().filter(|&&b| b == b'\n').count() as u64;
        }
        if !opts.words && !opts.chars && !opts.longest {
            continue;
        }

        // Keep at most three bytes of a split UTF-8 character for the next read.
        // Invalid bytes count toward -c but do not invent replacement characters.
        let mut part = &buf[..end];
        while !part.is_empty() {
            let (text, rest) = match std::str::from_utf8(part) {
                Ok(text) => (text, None),
                Err(err) => {
                    let (valid, invalid) = part.split_at(err.valid_up_to());
                    let text = std::str::from_utf8(valid).unwrap();
                    (text, err.error_len().map(|n| &invalid[n..]))
                }
            };
            for ch in text.chars() {
                counts.chars += 1;
                if opts.words {
                    let next = !ch.is_whitespace();
                    if next && !word {
                        counts.words += 1;
                    }
                    word = next;
                }
                if opts.longest {
                    match ch {
                        '\n' | '\r' | '\x0c' => column = 0,
                        '\t' => column += 8 - column % 8,
                        _ => column += ch.width().unwrap_or(0) as u64,
                    }
                    counts.longest = counts.longest.max(column);
                }
            }
            if let Some(rest) = rest {
                part = rest;
            } else {
                part = &part[text.len()..];
                break;
            }
        }
        carry = part.len();
        buf.copy_within(end - carry..end, 0);
    }
    Ok(counts)
}

pub(super) fn run(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    let (opts, files) = options(args).map_err(io::Error::other)?;
    let output = super::output_id(io)?;
    let mut total = Counts::default();
    let mut status = 0;
    for name in super::operands(files) {
        let result = super::open_input(shell, io, name, output.as_ref())
            .and_then(|input| count(input, &opts));
        let label = name.to_string_lossy();
        match result {
            Ok(counts) => {
                counts.print(&opts, (!files.is_empty()).then_some(&label), io)?;
                total.lines += counts.lines;
                total.words += counts.words;
                total.chars += counts.chars;
                total.bytes += counts.bytes;
                total.longest = total.longest.max(counts.longest);
            }
            Err(err) => {
                io.err(format_args!("wc: {label}: {err}\n"))?;
                status = 1;
            }
        }
    }
    if files.len() > 1 {
        total.print(&opts, Some("total"), io)?;
    }
    Ok(status)
}
