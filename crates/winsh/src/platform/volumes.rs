//! Windows volume discovery. Drive letters alone miss directory mounts and
//! unmounted volumes; the volume iterator alone misses mapped network drives.
#![allow(unsafe_code)]

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs, io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_FILES,
        ERROR_NOT_READY, HANDLE, INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::*,
};

pub(crate) struct Mount {
    pub source: OsString,
    pub target: OsString,
}

fn wide(path: &OsStr) -> Vec<u16> {
    path.encode_wide().chain([0]).collect()
}

fn string(buf: &[u16]) -> OsString {
    OsString::from_wide(buf.split(|&c| c == 0).next().unwrap_or_default())
}

fn paths_in(buf: &[u16]) -> impl Iterator<Item = OsString> + '_ {
    buf.split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(OsString::from_wide)
}

pub(crate) fn volume_name(target: &OsStr) -> io::Result<OsString> {
    let mut buf = [0; 64];
    // SAFETY: input is terminated; the output length is in UTF-16 units.
    if unsafe {
        GetVolumeNameForVolumeMountPointW(wide(target).as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
    } != 0
    {
        Ok(string(&buf))
    } else {
        Err(io::Error::last_os_error())
    }
}

fn source(target: &OsStr) -> OsString {
    let Ok(volume) = volume_name(target) else {
        return target.to_owned();
    };
    mount_paths(&volume).map_or_else(
        |_| volume.clone(),
        |paths| preferred_source(&volume, &paths),
    )
}

pub(crate) fn attach(target: &OsStr, volume: &OsStr) -> io::Result<()> {
    // SAFETY: both names are terminated. The API checks mount-point eligibility
    // and emptiness when creating the association.
    if unsafe { SetVolumeMountPointW(wide(target).as_ptr(), wide(volume).as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn detach(target: &OsStr) -> io::Result<()> {
    // SAFETY: target is a terminated, exact drive root or mounted-folder path.
    if unsafe { DeleteVolumeMountPointW(wide(target).as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn containing(path: &Path) -> io::Result<Mount> {
    // GetVolumePathName accepts nonexistent files. df requires an existing operand.
    fs::metadata(path)?;
    let normalized = std::path::absolute(path)?;
    let mut buf = vec![0; 32768];
    // SAFETY: both buffers live through the call, with room for the terminator.
    if unsafe {
        GetVolumePathNameW(
            wide(normalized.as_os_str()).as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let target = string(&buf);
    Ok(Mount {
        source: source(&target),
        target,
    })
}

fn mount_paths(volume: &OsStr) -> io::Result<Vec<OsString>> {
    let volume = wide(volume);
    let mut buf = vec![0; 256];
    loop {
        let mut needed = 0;
        // SAFETY: the buffer length matches the allocation and needed is writable.
        if unsafe {
            GetVolumePathNamesForVolumeNameW(
                volume.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut needed,
            )
        } != 0
        {
            return Ok(paths_in(&buf).collect());
        }
        let err = io::Error::last_os_error();
        if matches!(
            err.raw_os_error().map(|n| n as u32),
            Some(ERROR_FILE_NOT_FOUND | ERROR_NOT_READY | ERROR_ACCESS_DENIED)
        ) {
            // No usable mount paths (ejected or inaccessible volume). -a
            // can still show the enumerated volume by its GUID.
            return Ok(Vec::new());
        }
        if err.raw_os_error() != Some(ERROR_MORE_DATA as i32) || needed as usize <= buf.len() {
            return Err(err);
        }
        buf.resize(needed as usize, 0);
    }
}

fn preferred_source(volume: &OsStr, paths: &[OsString]) -> OsString {
    // A drive root survives ordinary shell field extraction and is also a
    // usable path. Keep the same source across mount aliases of this volume.
    paths
        .iter()
        .filter(|path| path.len() == 3 && path.to_string_lossy().ends_with(":\\"))
        .min()
        .cloned()
        .unwrap_or_else(|| volume.to_owned())
}

struct VolumeSearch(HANDLE);
impl Drop for VolumeSearch {
    fn drop(&mut self) {
        // SAFETY: this owns a successful FindFirstVolumeW search.
        unsafe { FindVolumeClose(self.0) };
    }
}

pub(crate) struct Volume {
    pub name: OsString,
    pub paths: Vec<OsString>,
}

pub(crate) fn uuid(root: &str) -> Option<&str> {
    root.strip_prefix(r"\\?\Volume{")?.strip_suffix(r"}\")
}

pub(crate) fn local_volumes() -> io::Result<Vec<Volume>> {
    let mut volumes = Vec::new();
    let mut name = [0; 64];
    // SAFETY: name holds a volume GUID path including its terminator.
    let handle = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let search = VolumeSearch(handle);
    loop {
        let name_value = string(&name);
        volumes.push(Volume {
            paths: mount_paths(&name_value)?,
            name: name_value,
        });
        // SAFETY: search is live and the writable buffer size is correct.
        if unsafe { FindNextVolumeW(search.0, name.as_mut_ptr(), name.len() as u32) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                break;
            }
            return Err(err);
        }
    }
    Ok(volumes)
}

pub(crate) fn mounts(all: bool) -> io::Result<Vec<Mount>> {
    let mut mounts = Vec::new();
    let mut listed = HashSet::new();
    for Volume { name, mut paths } in local_volumes()? {
        let source = preferred_source(&name, &paths);
        paths.sort_by_key(|path| path.len());
        listed.extend(paths.iter().map(|p| p.to_ascii_lowercase()));
        if all && paths.is_empty() {
            paths.push(name);
        } else if !all {
            paths.truncate(1);
        }
        mounts.extend(paths.into_iter().map(|target| Mount {
            source: source.clone(),
            target,
        }));
    }
    let drives = logical_drives()?;
    for letter in b'A'..=b'Z' {
        if drives & (1 << (letter - b'A')) != 0 {
            let target = OsString::from(format!("{}:\\", char::from(letter)));
            if !listed.contains(&target.to_ascii_lowercase()) {
                mounts.push(Mount {
                    source: target.clone(),
                    target,
                });
            }
        }
    }
    mounts.sort_by(|a, b| a.target.cmp(&b.target));
    Ok(mounts)
}

fn logical_drives() -> io::Result<u32> {
    // SAFETY: GetLogicalDrives takes no arguments.
    let drives = unsafe { GetLogicalDrives() };
    if drives == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(drives)
    }
}

pub(crate) fn drive_in_use(path: &Path) -> io::Result<bool> {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Ok(false);
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return Ok(false);
    };
    Ok(logical_drives()? & (1 << (letter.to_ascii_uppercase() - b'A')) != 0)
}

impl Mount {
    pub fn remote(&self) -> bool {
        // SAFETY: target is a terminated volume root. DRIVE_REMOTE is 4.
        unsafe { GetDriveTypeW(wide(&self.target).as_ptr()) == 4 }
    }

    pub fn fs_type(&self) -> Option<String> {
        filesystem(&self.target).map(|(kind, _)| kind)
    }

    pub fn capacity(&self) -> io::Result<(u64, u64)> {
        capacity(&self.target)
    }
}

pub(crate) fn filesystem(root: &OsStr) -> Option<(String, String)> {
    let mut buf = [0; 256];
    let mut label = [0; 261];
    // SAFETY: unused outputs are null; buf is writable for the stated length.
    let ok = unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
        )
    };
    (ok != 0).then(|| {
        (
            string(&buf).to_string_lossy().to_ascii_lowercase(),
            string(&label).to_string_lossy().into_owned(),
        )
    })
}

pub(crate) fn capacity(root: &OsStr) -> io::Result<(u64, u64)> {
    let (mut available, mut size) = (0, 0);
    // SAFETY: root is terminated; the two writable counters refer to the
    // calling user so that quota-limited size and available are consistent.
    if unsafe {
        GetDiskFreeSpaceExW(
            wide(root).as_ptr(),
            &mut available,
            &mut size,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok((size, available))
}
