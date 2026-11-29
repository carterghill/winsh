//! Read-only disk layout and volume associations. Handles request metadata
//! access only, including on raw disks without any mounted filesystems.
#![allow(unsafe_code)]

use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr,
};

use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA},
    Storage::FileSystem::QueryDosDeviceW,
    System::{IO::DeviceIoControl, Ioctl::*},
};

use crate::{platform::volumes, utilities::display_storage_path};

#[derive(Default)]
pub(super) struct Device {
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub size: Option<u64>,
    pub model: Option<String>,
    pub removable: Option<bool>,
    pub logical: Option<u32>,
    pub physical: Option<u32>,
    pub trim: Option<bool>,
    pub volume: Option<Filesystem>,
    pub children: Vec<Device>,
}

pub(super) struct Filesystem {
    pub mounts: Vec<String>,
    pub root: String,
    pub uuid: String,
    pub kind: Option<String>,
    pub label: Option<String>,
    pub space: Option<(u64, u64)>,
}

fn open_device(path: &str) -> io::Result<File> {
    OpenOptions::new().access_mode(0).open(path)
}

fn dos_names() -> io::Result<Vec<String>> {
    let mut names = vec![0u16; 8192];
    loop {
        // SAFETY: a null name enumerates devices into the supplied WCHAR buffer.
        let len = unsafe { QueryDosDeviceW(ptr::null(), names.as_mut_ptr(), names.len() as u32) };
        if len != 0 {
            return Ok(names[..len as usize]
                .split(|&c| c == 0)
                .take_while(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(err);
        }
        names.resize(names.len() * 2, 0);
    }
}

fn query(file: &File, code: u32, property: Option<i32>) -> io::Result<Vec<u8>> {
    let request = STORAGE_PROPERTY_QUERY {
        PropertyId: property.unwrap_or_default(),
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let (input, len) = if property.is_some() {
        (
            ptr::from_ref(&request).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
        )
    } else {
        (ptr::null(), 0)
    };
    let mut out = vec![0u8; 4096];
    loop {
        let mut count = 0;
        // SAFETY: file, optional query and output buffer live through this
        // synchronous call. The byte count bounds every subsequent field read.
        if unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                code,
                input,
                len,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut count,
                ptr::null_mut(),
            )
        } != 0
        {
            out.truncate(count as usize);
            return Ok(out);
        }
        let err = io::Error::last_os_error();
        if !matches!(
            err.raw_os_error().map(|v| v as u32),
            Some(ERROR_MORE_DATA | ERROR_INSUFFICIENT_BUFFER)
        ) || out.len() >= 16 * 1024 * 1024
        {
            return Err(err);
        }
        out.resize(out.len() * 2, 0);
    }
}

fn word(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn length(data: &[u8], offset: usize) -> Option<u64> {
    let n = i64::from_le_bytes(data.get(offset..offset + 8)?.try_into().ok()?);
    n.try_into().ok()
}

fn partition(disk: u32, number: u32, size: Option<u64>) -> Device {
    Device {
        name: format!("disk{disk}p{number}"),
        path: format!(r"\\?\GLOBALROOT\Device\Harddisk{disk}\Partition{number}"),
        kind: "part",
        size,
        ..Device::default()
    }
}

fn disk(disk: u32, optical: bool) -> Device {
    let (name, path, kind) = if optical {
        (format!("cdrom{disk}"), format!(r"\\.\CdRom{disk}"), "rom")
    } else {
        (
            format!("disk{disk}"),
            format!(r"\\.\PhysicalDrive{disk}"),
            "disk",
        )
    };
    Device {
        name,
        path,
        kind,
        ..Device::default()
    }
}

fn partitions(file: &File, number: u32) -> io::Result<Vec<Device>> {
    let layout = query(file, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, None)?;
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "incomplete Windows disk layout");
    let count = word(
        &layout,
        offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionCount),
    )
    .ok_or_else(invalid)? as usize;
    let start = offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry);
    let (entries, _) = layout
        .get(start..)
        .ok_or_else(invalid)?
        .as_chunks::<{ size_of::<PARTITION_INFORMATION_EX>() }>();
    if entries.len() < count {
        return Err(invalid());
    }
    let mut children = Vec::new();
    for entry in &entries[..count] {
        let id = word(entry, offset_of!(PARTITION_INFORMATION_EX, PartitionNumber))
            .ok_or_else(invalid)?;
        if id != 0 {
            let size = length(entry, offset_of!(PARTITION_INFORMATION_EX, PartitionLength));
            children.push(partition(number, id, size));
        }
    }
    Ok(children)
}

fn inspect_disk(device: &mut Device, file: &File, hardware: bool) {
    if let Ok(data) = query(file, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None) {
        device.size = length(&data, offset_of!(DISK_GEOMETRY_EX, DiskSize));
    }
    if let Ok(data) = query(
        file,
        IOCTL_STORAGE_QUERY_PROPERTY,
        Some(StorageDeviceProperty),
    ) {
        device.removable = data
            .get(offset_of!(STORAGE_DEVICE_DESCRIPTOR, RemovableMedia))
            .map(|v| *v != 0);
        if let Some(offset) = word(
            &data,
            offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset),
        )
        .filter(|v| *v != 0)
            && let Some(raw) = data.get(offset as usize..)
            && let Some(end) = raw.iter().position(|&b| b == 0)
        {
            device.model = Some(String::from_utf8_lossy(&raw[..end]).trim().to_owned());
        }
    }
    if hardware {
        if let Ok(data) = query(
            file,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(StorageAccessAlignmentProperty),
        ) {
            device.logical = word(
                &data,
                offset_of!(STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, BytesPerLogicalSector),
            );
            device.physical = word(
                &data,
                offset_of!(STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, BytesPerPhysicalSector),
            );
        }
        if let Ok(data) = query(
            file,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(StorageDeviceTrimProperty),
        ) {
            device.trim = data
                .get(offset_of!(DEVICE_TRIM_DESCRIPTOR, TrimEnabled))
                .map(|b| *b != 0);
        }
    }
}

pub(super) fn discover(details: bool, hardware: bool) -> io::Result<Vec<Device>> {
    let mut disks = BTreeMap::new();
    for name in dos_names()? {
        let name = name.to_ascii_lowercase();
        let (suffix, optical) = if let Some(n) = name.strip_prefix("physicaldrive") {
            (n, false)
        } else if let Some(n) = name.strip_prefix("cdrom") {
            (n, true)
        } else {
            continue;
        };
        let Ok(number) = suffix.parse() else { continue };
        let mut device = disk(number, optical);
        if let Ok(file) = open_device(&device.path) {
            inspect_disk(&mut device, &file, hardware);
            if !optical {
                // Some device drivers deny layout queries. Volume associations
                // below can still identify their accessible partitions.
                device.children = partitions(&file, number).unwrap_or_default();
            }
        }
        disks.insert((optical, number), device);
    }
    for volume in volumes::local_volumes()? {
        let root = volume.name.to_string_lossy();
        let Ok(file) = open_device(root.trim_end_matches('\\')) else {
            continue;
        };
        let Ok(id) = query(&file, IOCTL_STORAGE_GET_DEVICE_NUMBER, None) else {
            continue;
        };
        let optical = match word(&id, offset_of!(STORAGE_DEVICE_NUMBER, DeviceType)) {
            Some(2) => true,  // FILE_DEVICE_CD_ROM
            Some(7) => false, // FILE_DEVICE_DISK
            _ => continue,
        };
        let Some(number) = word(&id, offset_of!(STORAGE_DEVICE_NUMBER, DeviceNumber)) else {
            continue;
        };
        let Some(part) = word(&id, offset_of!(STORAGE_DEVICE_NUMBER, PartitionNumber)) else {
            continue;
        };
        let parent = disks
            .entry((optical, number))
            .or_insert_with(|| disk(number, optical));
        let node = if optical || part == 0 || part == u32::MAX {
            parent
        } else {
            let name = format!("disk{number}p{part}");
            if let Some(index) = parent.children.iter().position(|p| p.name == name) {
                &mut parent.children[index]
            } else {
                let size = query(&file, IOCTL_DISK_GET_PARTITION_INFO_EX, None)
                    .ok()
                    .and_then(|data| {
                        length(&data, offset_of!(PARTITION_INFORMATION_EX, PartitionLength))
                    });
                parent.children.push(partition(number, part, size));
                parent.children.last_mut().expect("just inserted partition")
            }
        };
        let info = details.then(|| volumes::filesystem(&volume.name)).flatten();
        let space = (details || optical)
            .then(|| volumes::capacity(&volume.name).ok())
            .flatten();
        if optical && node.size.is_none() {
            node.size = space.map(|(size, _)| size);
        }
        let uuid = root
            .strip_prefix(r"\\?\Volume{")
            .and_then(|s| s.strip_suffix(r"}\"))
            .unwrap_or("");
        let mut mounts: Vec<_> = volume
            .paths
            .iter()
            .map(|p| display_storage_path(p))
            .collect();
        mounts.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        node.volume = Some(Filesystem {
            mounts,
            uuid: uuid.to_owned(),
            root: root.into_owned(),
            kind: info.as_ref().map(|(k, _)| k.clone()),
            label: info.map(|(_, l)| l).filter(|s| !s.is_empty()),
            space,
        });
    }
    Ok(disks.into_values().collect())
}
