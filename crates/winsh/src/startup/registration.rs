//! One per-user sign-in entry. Never put script paths or source in the command.
#![allow(unsafe_code)]

use std::{env, io, path::Path, ptr};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::*,
    },
    w,
};

const KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("WinshStartup");

#[derive(Debug, PartialEq)]
pub(super) enum Registration {
    Missing,
    Current,
    Legacy,
}

// ConPTY launches a canonicalized executable, so current_exe() may include
// a verbatim prefix. Explorer's Run key needs a normal Windows shell path.
struct Launcher {
    command: Vec<u16>,
    legacy: Vec<u16>,
}

impl Launcher {
    fn new(terminal: &Path) -> io::Result<Self> {
        if !terminal.is_absolute() {
            return Err(io::Error::other("expected an absolute launcher path"));
        }
        let path = terminal
            .to_str()
            .ok_or_else(|| io::Error::other("invalid sign-in launcher path"))?;
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        let (normal, verbatim) = if let Some(share) = path
            .strip_prefix(r"UNC\")
            .or_else(|| path.strip_prefix(r"\\"))
        {
            (format!(r"\\{share}"), format!(r"\\?\UNC\{share}"))
        } else if Path::new(path).is_absolute() {
            (path.to_owned(), format!(r"\\?\{path}"))
        } else {
            return Err(io::Error::other("unsupported sign-in launcher path"));
        };
        let encode = |path: String| -> Vec<u16> {
            format!("\"{path}\" --startup\0").encode_utf16().collect()
        };
        let command = encode(normal);
        if command.len() > 260 {
            return Err(io::Error::other(
                "installation path too long for Windows sign-in",
            ));
        }
        Ok(Self {
            command,
            legacy: encode(verbatim),
        })
    }

    fn identify(&self, value: &[u16]) -> io::Result<Registration> {
        if value == self.command {
            Ok(Registration::Current)
        } else if value == self.legacy {
            Ok(Registration::Legacy)
        } else {
            Err(io::Error::other(
                "WinshStartup belongs to a different installation",
            ))
        }
    }
}

fn registration(launcher: &Launcher) -> io::Result<Registration> {
    let mut buf = [0u16; 261];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: constant strings are terminated, size bounds the writable byte buffer.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match result {
        ERROR_FILE_NOT_FOUND => Ok(Registration::Missing),
        ERROR_SUCCESS => launcher.identify(&buf[..size as usize / 2]),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

pub(super) fn status() -> io::Result<Registration> {
    let launcher = Launcher::new(&env::current_exe()?.with_file_name("winsh-terminal.exe"))?;
    registration(&launcher)
}

/// A repair must not remove a pre-existing registration on manifest rollback.
pub(super) fn set(enable: bool) -> io::Result<bool> {
    let exe = env::current_exe()?;
    let terminal = exe.with_file_name("winsh-terminal.exe");
    let launcher = Launcher::new(&terminal)?;
    let state = registration(&launcher)?;
    if enable && (exe.file_name() != Some("winsh.exe".as_ref()) || !terminal.is_file()) {
        return Err(io::Error::other(
            "sign-in requires winsh.exe beside winsh-terminal.exe",
        ));
    }
    if matches!(
        (enable, &state),
        (true, Registration::Current) | (false, Registration::Missing)
    ) {
        return Ok(false);
    }
    let result = if enable {
        let value = launcher.command;
        // SAFETY: the byte count includes the trailing UTF-16 NUL, and the buffer
        // stays alive until the registry has copied it.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ,
                value.as_ptr().cast(),
                size_of_val(value.as_slice()) as u32,
            )
        }
    } else {
        // SAFETY: both strings are static and NUL terminated.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) }
    };
    if result == ERROR_SUCCESS {
        Ok(!enable || state == Registration::Missing)
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_uses_the_same_shell_path_from_conpty_and_direct_launches() {
        for (normal, verbatim) in [
            (
                r"C:\My Apps\winsh-terminal.exe",
                r"\\?\C:\My Apps\winsh-terminal.exe",
            ),
            (
                r"\\host\share\winsh-terminal.exe",
                r"\\?\UNC\host\share\winsh-terminal.exe",
            ),
        ] {
            let encode = |path: &str| {
                format!("\"{path}\" --startup\0")
                    .encode_utf16()
                    .collect::<Vec<_>>()
            };
            for path in [normal, verbatim] {
                let launcher = Launcher::new(Path::new(path)).unwrap();
                assert_eq!(launcher.command, encode(normal));
                assert_eq!(
                    launcher.identify(&encode(normal)).unwrap(),
                    Registration::Current
                );
                assert_eq!(
                    launcher.identify(&encode(verbatim)).unwrap(),
                    Registration::Legacy
                );
                assert!(
                    launcher
                        .identify(&encode(r"C:\other\winsh-terminal.exe"))
                        .is_err()
                );
                assert!(
                    launcher
                        .identify(&encode(&format!("{normal}\" --extra")))
                        .is_err()
                );
            }
        }
    }
}
