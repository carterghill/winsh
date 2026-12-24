//! Open folders with WinRust's active replacement or Windows File Explorer.
#![allow(unsafe_code)]

use std::{
    ffi::OsString,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    path::{Component, Path, PathBuf, Prefix},
    process::{Command, Stdio},
    ptr,
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS, MAX_PATH},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::CREATE_BREAKAWAY_FROM_JOB,
        },
        UI::{
            Shell::{
                CSIDL_PROGRAM_FILES, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
                SHGFP_TYPE_CURRENT, SHGetFolderPathW, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    w,
};

fn replace_explorer() -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of_val(&value) as u32;
    // SAFETY: both strings are terminated, and size bounds the DWORD output.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\rs-shell"),
            w!("ReplaceExplorer"),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (code == ERROR_SUCCESS && size == size_of::<u32>() as u32).then_some(value)
}

// Ask Windows for Program Files so PATH and environment overrides cannot select the executable.
fn program_files() -> Option<PathBuf> {
    let mut buf = [0u16; MAX_PATH as usize];
    // SAFETY: the buffer holds MAX_PATH UTF-16 units. Null selects the current user.
    let hr = unsafe {
        SHGetFolderPathW(
            ptr::null_mut(),
            CSIDL_PROGRAM_FILES as i32,
            ptr::null_mut(),
            SHGFP_TYPE_CURRENT as u32,
            buf.as_mut_ptr(),
        )
    };
    if hr != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(OsString::from_wide(&buf[..end])))
}

// Match WinRust's replacement_file_manager check on every invocation.
fn winrust_explorer(
    replace: Option<u32>,
    root: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if replace != Some(1) {
        return None;
    }
    let exe = root()?.join(r"rust-explorer\rust-explorer.exe");
    (exe.is_absolute() && exe.is_file()).then_some(exe)
}

fn launch_winrust(exe: &Path, directory: &Path) -> io::Result<()> {
    let mut command = Command::new(exe);
    command
        .arg(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Let a new window outlive the terminal tab. Other hosts may forbid breakaway.
    command.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
    match super::spawn(&mut command) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            super::spawn(command.creation_flags(0)).map(drop)
        }
        result => result.map(drop),
    }
}

fn explorer_path(path: &Path) -> Vec<u16> {
    let mut wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // cd -P can leave a verbatim path. Explorer expects ordinary drive or UNC paths.
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        match prefix.kind() {
            Prefix::VerbatimDisk(_) => {
                wide.drain(..r"\\?\".len());
            }
            Prefix::VerbatimUNC(..) => {
                wide.splice(..r"\\?\UNC\".len(), [b'\\' as u16; 2]);
            }
            _ => {}
        }
    }
    wide
}

pub(crate) fn explore(directory: &Path) -> io::Result<()> {
    let path = explorer_path(directory);
    if let Some(exe) = winrust_explorer(replace_explorer(), program_files) {
        let folder = PathBuf::from(OsString::from_wide(&path[..path.len() - 1]));
        if launch_winrust(&exe, &folder).is_ok() {
            return Ok(());
        }
    }
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Finish dispatch before a short-lived winsh -c exits. Don't wait for Explorer.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("explore"),
        lpFile: path.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    let flags = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
    // SAFETY: COM requires a null reserved argument and is balanced on this thread.
    let hr = unsafe { CoInitializeEx(ptr::null(), flags as u32) };
    if hr < 0 {
        return Err(io::Error::other(format!(
            "COM initialization failed ({hr:#x})"
        )));
    }
    // SAFETY: the struct is initialized and both terminated strings outlive the call.
    let result = if unsafe { ShellExecuteExW(&mut request) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    };
    // SAFETY: CoInitializeEx succeeded on this thread above.
    unsafe { CoUninitialize() };
    result
}

#[test]
fn explorer_accepts_drive_and_unc_paths_after_physical_cd() {
    for (verbatim, normal) in [
        (r"\\?\C:\my folder", r"C:\my folder"),
        (r"\\?\UNC\server\share\café", r"\\server\share\café"),
    ] {
        let expected: Vec<_> = normal.encode_utf16().chain([0]).collect();
        assert_eq!(explorer_path(Path::new(verbatim)), expected);
        assert_eq!(explorer_path(Path::new(normal)), expected);
    }
}

#[test]
fn winrust_requires_an_enabled_replacement_and_installed_executable() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let program_files = || Some(root.path().to_owned());
    assert_eq!(winrust_explorer(Some(1), || None), None);
    assert_eq!(winrust_explorer(Some(1), program_files), None);
    let folder = root.path().join("rust-explorer");
    std::fs::create_dir(&folder)?;
    let exe = folder.join("rust-explorer.exe");
    std::fs::write(&exe, [])?;
    for disabled in [None, Some(0), Some(2)] {
        assert_eq!(winrust_explorer(disabled, program_files), None);
    }
    assert_eq!(winrust_explorer(Some(1), program_files), Some(exe));
    Ok(())
}
