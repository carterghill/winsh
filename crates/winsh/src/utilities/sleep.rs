use crate::Shell;
use std::{
    ffi::OsString,
    io, thread,
    time::{Duration, Instant},
};

pub(super) fn run(shell: &Shell, args: &[OsString]) -> io::Result<i32> {
    let args = args.strip_prefix(&[OsString::from("--")]).unwrap_or(args);
    if args.is_empty() {
        return Err(io::Error::other("missing duration"));
    }
    let mut total = Duration::ZERO;
    for arg in args {
        let text = arg.to_string_lossy();
        let (number, multiplier) = match text.as_bytes().last() {
            Some(b's') => (&text[..text.len() - 1], 1.0),
            Some(b'm') => (&text[..text.len() - 1], 60.0),
            Some(b'h') => (&text[..text.len() - 1], 3600.0),
            Some(b'd') => (&text[..text.len() - 1], 86400.0),
            _ => (text.as_ref(), 1.0),
        };
        let duration = number
            .parse::<f64>()
            .ok()
            .and_then(|n| Duration::try_from_secs_f64(n * multiplier).ok())
            .ok_or_else(|| io::Error::other(format!("invalid duration: {text}")))?;
        total = total
            .checked_add(duration)
            .ok_or_else(|| io::Error::other("duration too large"))?;
    }
    let start = Instant::now();
    while let Some(remaining) = total.checked_sub(start.elapsed()) {
        if super::interrupted(shell) {
            return Ok(130);
        }
        thread::sleep(remaining.min(Duration::from_millis(100)));
    }
    Ok(0)
}
