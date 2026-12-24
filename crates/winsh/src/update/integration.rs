//! The incoming shell knows which installer revision it needs, even when
//! launched by an older binary-only updater. Never run Setup for portable copies.
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

#[cfg(winsh_setup)]
#[allow(unsafe_code)]
fn setup_value(name: &str) -> io::Result<Option<OsString>> {
    use std::{os::windows::ffi::OsStringExt, ptr};
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
            System::Registry::{
                HKEY_CURRENT_USER, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RegGetValueW,
            },
        },
        w,
    };

    let name: Vec<_> = name.encode_utf16().chain([0]).collect();
    let mut buf = vec![0u16; 32768];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: both input strings are terminated. Size bounds the writable
    // buffer in bytes. Inno Setup uses the 32-bit registry view on both CPUs.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\winsh.terminal_is1"),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match result {
        ERROR_FILE_NOT_FOUND => Ok(None),
        ERROR_SUCCESS => Ok(Some(OsString::from_wide(
            &buf[..(size as usize / 2).saturating_sub(1)],
        ))),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn pending(
    exe: &Path,
    revision: &str,
    read: impl Fn(&str) -> io::Result<Option<OsString>>,
) -> io::Result<Option<PathBuf>> {
    if exe.file_name() != Some("winsh.exe".as_ref())
        || read("WinshSetupRevision")?.as_deref() == Some(revision.as_ref())
    {
        return Ok(None);
    }
    let Some(dir) = read("InstallLocation")?.map(PathBuf::from) else {
        return Ok(None);
    };
    // Compare directory identities because ConPTY can supply a verbatim path.
    if !dir.is_absolute()
        || !dir.join("winsh-terminal.exe").is_file()
        || !same_file::is_same_file(&dir, exe.parent().unwrap())?
    {
        return Ok(None);
    }
    Ok(Some(dir))
}

#[cfg(winsh_setup)]
impl crate::Shell {
    /// Complete an in-place upgrade on handoff, or on the next interactive
    /// launch if a busy tab was closed before it could switch shells.
    #[doc(hidden)]
    pub fn refresh_installation(&mut self) -> io::Result<()> {
        use super::{CURRENT, installed_version, lock_installation};
        use crate::platform::windows_path;
        use std::{
            env, fs,
            process::{Command, Stdio},
        };

        let revision = env!("WINSH_SETUP_REVISION");
        let setup = include_bytes!(env!("WINSH_SETUP_REFRESH"));

        let exe = env::current_exe()?;
        let Some(dir) = pending(&exe, revision, setup_value)? else {
            return Ok(());
        };
        let _lock = match lock_installation(&dir) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
            other => other?,
        };
        // A newer shell may have taken over while we waited for the lock.
        if pending(&exe, revision, setup_value)?.is_none()
            || installed_version(&exe)?.to_string() != CURRENT
        {
            return Ok(());
        }
        let before = windows_path::registered();
        let stage = tempfile::Builder::new()
            .prefix(".winsh-")
            .tempdir_in(&dir)?;
        let path = stage.path().join("refresh.exe");
        fs::write(&path, setup)?;
        let status = Command::new(path)
            .current_dir(stage.path())
            .args([
                "/SP-",
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/NOCLOSEAPPLICATIONS",
                "/NORESTARTAPPLICATIONS",
            ])
            .arg(format!("/DIR={}", dir.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("Setup returned {status}")));
        }
        if setup_value("WinshSetupRevision")?.as_deref() != Some(revision.as_ref()) {
            return Err(io::Error::other("Setup did not finish registration"));
        }
        windows_path::refresh(self, before.as_deref());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn refresh_requires_a_matching_install_and_changed_setup() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("winsh.exe");
        let terminal = dir.path().join("winsh-terminal.exe");
        let registered = |name: &str| Ok((name == "InstallLocation").then(|| dir.path().into()));
        assert!(pending(&exe, "new", registered).unwrap().is_none());
        fs::write(terminal, b"").unwrap();
        assert!(pending(&exe, "new", |_| Ok(None)).unwrap().is_none());
        let portable = tempfile::tempdir().unwrap();
        assert!(
            pending(&portable.path().join("winsh.exe"), "new", registered)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            pending(&exe, "new", registered).unwrap().as_deref(),
            Some(dir.path())
        );
        for revision in ["old", "new"] {
            let result = pending(&exe, "new", |name| match name {
                "WinshSetupRevision" => Ok(Some(revision.into())),
                _ => registered(name),
            })
            .unwrap();
            assert_eq!(result.is_some(), revision == "old");
        }
    }
}
