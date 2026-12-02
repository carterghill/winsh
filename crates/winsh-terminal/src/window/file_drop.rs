use std::{io, path::Path, ptr};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// The caller owns a live WM_DROPFILES handle for the duration of this call.
pub(super) unsafe fn text(drop: HDROP, program: &Path) -> io::Result<String> {
    let mut text = String::new();
    let mut buffer = Vec::new();
    // SAFETY: u32::MAX queries the count. Each subsequent query sizes the
    // UTF-16 buffer for one path, including space for its terminator.
    let count = unsafe { DragQueryFileW(drop, u32::MAX, ptr::null_mut(), 0) };
    for index in 0..count {
        let length = unsafe { DragQueryFileW(drop, index, ptr::null_mut(), 0) };
        if length == 0 || length == u32::MAX {
            return Err(io::Error::other("Could not read the dropped path."));
        }
        let capacity = length + 1;
        buffer.resize(capacity as usize, 0);
        if unsafe { DragQueryFileW(drop, index, buffer.as_mut_ptr(), capacity) } != length {
            return Err(io::Error::other("Could not read the dropped path."));
        }
        let path = String::from_utf16(&buffer[..length as usize])
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        if path.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The path contains a control character.",
            ));
        }
        if index > 0 {
            text.push(' ');
        }
        text.push_str(&quoted_path(&path, program));
    }
    Ok(text)
}

fn quoted_path(path: &str, program: &Path) -> String {
    let shell = program.file_stem().unwrap_or_default();
    if shell.eq_ignore_ascii_case("cmd") {
        return format!("\"{path}\"");
    }
    if shell.eq_ignore_ascii_case("pwsh") || shell.eq_ignore_ascii_case("powershell") {
        // PowerShell also treats typographic single quotes as delimiters.
        let mut word = String::from("'");
        for ch in path.chars() {
            if matches!(ch, '\'' | '\u{2018}'..='\u{201b}') {
                word.push(ch);
            }
            word.push(ch);
        }
        word.push('\'');
        return word;
    }
    // winsh uses Bash quoting. Escape an apostrophe outside the quoted span.
    format!("'{}'", path.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{
        System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        UI::Shell::{DROPFILES, DragFinish},
    };

    #[test]
    fn explorer_drop_preserves_each_path_as_a_winsh_argument() {
        let first = r"C:\O'Brien\$report & notes.txt";
        let second = format!(r"\\server\share\{}📂", "nested\\".repeat(50));
        let units: Vec<u16> = [first, &second]
            .into_iter()
            .flat_map(|path| path.encode_utf16().chain([0]))
            .chain([0])
            .collect();
        // SAFETY: build the shell's double-NUL-terminated, wide DROPFILES
        // payload in movable global memory and transfer it to DragFinish.
        unsafe {
            let header = size_of::<DROPFILES>();
            let drop = GlobalAlloc(GMEM_MOVEABLE, header + units.len() * 2);
            assert!(!drop.is_null());
            let data = GlobalLock(drop).cast::<u8>();
            assert!(!data.is_null());
            data.cast::<DROPFILES>().write(DROPFILES {
                pFiles: header as u32,
                fWide: 1,
                ..Default::default()
            });
            ptr::copy_nonoverlapping(units.as_ptr(), data.add(header).cast(), units.len());
            GlobalUnlock(drop);
            let result = text(drop, Path::new("winsh.exe"));
            DragFinish(drop);
            assert_eq!(
                result.unwrap(),
                format!(r"'C:\O'\''Brien\$report & notes.txt' '{second}'")
            );
        }
    }

    #[test]
    fn native_shells_use_their_own_quote_delimiters() {
        let path = r"C:\O'Brien’s files";
        assert_eq!(
            quoted_path(path, Path::new("CMD.EXE")),
            format!("\"{path}\"")
        );
        assert_eq!(
            quoted_path(path, Path::new("pwsh.exe")),
            r"'C:\O''Brien’’s files'"
        );
    }
}
