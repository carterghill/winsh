//! Surface read-only images through the Windows virtual disk service. The
//! service retains the attachment across winsh processes and supplies its ID.
#![allow(unsafe_code)]

use crate::{Shell, ShellIo, platform};
use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    Storage::Vhd::*,
};

pub(crate) const HELP: &str = "Usage: diskimage attach|path|detach [--] IMAGE\n\
attach connects an ISO, VHD or VHDX read-only and prints its Windows device path.\n\
path prints an attached image's device path. detach disconnects the image.\n";

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

fn open(path: &Path) -> io::Result<OwnedHandle> {
    let ext = path.extension().and_then(OsStr::to_str).unwrap_or("");
    let mut params = OPEN_VIRTUAL_DISK_PARAMETERS::default();
    let access = if ext.eq_ignore_ascii_case("iso") {
        params.Version = OPEN_VIRTUAL_DISK_VERSION_1;
        VIRTUAL_DISK_ACCESS_READ
    } else if ext.eq_ignore_ascii_case("vhd") || ext.eq_ignore_ascii_case("vhdx") {
        params.Version = OPEN_VIRTUAL_DISK_VERSION_2;
        params.Anonymous.Version2.ReadOnly = 1;
        VIRTUAL_DISK_ACCESS_NONE
    } else {
        return Err(io::Error::other("expected an ISO, VHD, or VHDX image"));
    };
    let kind = VIRTUAL_STORAGE_TYPE {
        DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_UNKNOWN,
        VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_UNKNOWN,
    };
    let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::Error::other("invalid image path"));
    }
    name.push(0);
    let mut handle = ptr::null_mut();
    // SAFETY: the path is terminated and all structures remain live for this call.
    check(unsafe {
        OpenVirtualDisk(
            &kind,
            name.as_ptr(),
            access,
            OPEN_VIRTUAL_DISK_FLAG_NONE,
            &params,
            &mut handle,
        )
    })?;
    // SAFETY: OpenVirtualDisk transferred this handle to the caller.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn physical_path(handle: &OwnedHandle) -> io::Result<OsString> {
    let mut buf = vec![0u16; 260];
    loop {
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: the size is in bytes and the handle is live.
        let code = unsafe {
            GetVirtualDiskPhysicalPath(handle.as_raw_handle(), &mut bytes, buf.as_mut_ptr())
        };
        if code == ERROR_INSUFFICIENT_BUFFER && bytes as usize > buf.len() * 2 {
            buf.resize((bytes as usize).div_ceil(2), 0);
            continue;
        }
        check(code)?;
        return Ok(OsString::from_wide(
            buf.split(|&u| u == 0).next().unwrap_or_default(),
        ));
    }
}

fn detach(handle: &OwnedHandle) -> io::Result<()> {
    // SAFETY: synchronous detach using the handle for this image file.
    check(unsafe { DetachVirtualDisk(handle.as_raw_handle(), DETACH_VIRTUAL_DISK_FLAG_NONE, 0) })
}

pub(super) fn run(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if matches!(args,[a] if a=="--help" || a=="-h") {
        io.out(format_args!("{HELP}"))?;
        return Ok(0);
    }
    let (verb, image) = match args {
        [v, p] => (v, p),
        [v, end, p] if end == "--" => (v, p),
        _ => return Err(io::Error::other(HELP.trim_end())),
    };
    let verb = verb
        .to_str()
        .filter(|v| matches!(*v, "attach" | "path" | "detach"))
        .ok_or_else(|| io::Error::other(HELP.trim_end()))?;
    let path = platform::absolute(shell.cwd(), Path::new(image))?;
    let handle = open(&path)?;
    match verb {
        "detach" => detach(&handle)?,
        "path" => io.out(format_args!(
            "{}\n",
            physical_path(&handle)?.to_string_lossy()
        ))?,
        _ => {
            if physical_path(&handle).is_ok() {
                return Err(io::Error::other(
                    "image already attached; use diskimage path",
                ));
            }
            let params = ATTACH_VIRTUAL_DISK_PARAMETERS {
                Version: ATTACH_VIRTUAL_DISK_VERSION_1,
                ..Default::default()
            };
            let flags = ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY
                | ATTACH_VIRTUAL_DISK_FLAG_NO_DRIVE_LETTER
                | ATTACH_VIRTUAL_DISK_FLAG_PERMANENT_LIFETIME;
            // SAFETY: the handle and parameters are valid for a synchronous attach.
            check(unsafe {
                AttachVirtualDisk(
                    handle.as_raw_handle(),
                    ptr::null_mut(),
                    flags,
                    0,
                    &params,
                    ptr::null_mut(),
                )
            })?;
            if let Err(error) = physical_path(&handle)
                .and_then(|p| io.out(format_args!("{}\n", p.to_string_lossy())))
            {
                detach(&handle)
                    .map_err(|e| io::Error::other(format!("{error}; cleanup failed: {e}")))?;
                return Err(error);
            }
        }
    }
    Ok(0)
}
