use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
};

use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

use super::{display_storage_path, lsblk};
use crate::{
    Shell, ShellIo, platform,
    platform::volumes::{self, Mount, Volume},
};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn path_operand(shell: &Shell, input: &OsStr) -> io::Result<PathBuf> {
    let bytes = input.as_encoded_bytes();
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(invalid("expected a nonempty path"));
    }
    // In these volume commands a bare drive letter with a colon means its root.
    let path = if matches!(bytes, [letter, b':'] if letter.is_ascii_alphabetic()) {
        PathBuf::from(format!("{}\\", input.to_string_lossy()))
    } else {
        let path = platform::absolute(shell.cwd(), Path::new(input))?;
        // Validate traversed parents before Windows folds ".." into a drive
        // root or another mount. Preserve the final filename for -T queries.
        let mut resolved = PathBuf::new();
        for component in path.components() {
            match component {
                Component::ParentDir => {
                    platform::require_directory(&resolved)?;
                    resolved.pop();
                }
                Component::CurDir => {}
                _ => resolved.push(component.as_os_str()),
            }
        }
        resolved
    };
    std::path::absolute(path)
}

fn mount_target(shell: &Shell, input: &OsStr) -> io::Result<PathBuf> {
    let mut path = path_operand(shell, input)?;
    let local = matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    if !local {
        return Err(invalid(
            "expected a local drive letter or folder mount path",
        ));
    }
    path.push(""); // Both mount APIs require a trailing backslash.
    Ok(path)
}

fn path_key(path: &OsStr) -> String {
    let path = path.to_string_lossy();
    path.strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_lowercase()
}

fn listing(volumes: &[Volume]) -> Vec<Mount> {
    let mut mounts: Vec<_> = volumes
        .iter()
        .flat_map(|v| {
            v.paths.iter().map(|p| Mount {
                source: v.name.clone(),
                target: p.clone(),
            })
        })
        .collect();
    mounts.sort_by(|a, b| a.target.cmp(&b.target));
    mounts
}

/// Match only registered access paths. A containing-volume lookup here could
/// turn an ordinary subdirectory into a request to detach its drive root.
pub(super) fn exact(volumes: &[Volume], target: &Path) -> io::Result<Option<Mount>> {
    let key = path_key(target.as_os_str());
    for volume in volumes {
        if let Some(path) = volume.paths.iter().find(|p| path_key(p) == key) {
            let mut native = target.to_path_buf();
            native.push("");
            // Validate the caller's spelling too, including case-sensitive
            // directories and changes since enumeration.
            let source = volumes::volume_name(native.as_os_str())?;
            if source.eq_ignore_ascii_case(&volume.name) {
                return Ok(Some(Mount {
                    source,
                    target: path.clone(),
                }));
            }
        }
    }
    Ok(None)
}

fn containing(volumes: &[Volume], path: &Path) -> io::Result<Option<Mount>> {
    let found = volumes::containing(path)?;
    if let Some(row) = exact(volumes, Path::new(&found.target))? {
        return Ok(Some(row));
    }
    // An operand can itself be in the volume GUID namespace. Report a real
    // registered mount when one exists; GUID access alone is not a mount.
    Ok(volumes
        .iter()
        .find(|v| v.name.eq_ignore_ascii_case(&found.target))
        .and_then(|v| {
            v.paths.first().map(|p| Mount {
                source: v.name.clone(),
                target: p.clone(),
            })
        }))
}

pub(super) fn resolve_source(
    shell: &Shell,
    volumes: &[Volume],
    arg: &OsStr,
) -> io::Result<OsString> {
    let name = arg
        .to_str()
        .ok_or_else(|| invalid("invalid Unicode volume source"))?;
    let guid = name
        .strip_prefix("UUID=")
        .map(|uuid| format!(r"\\?\Volume{{{uuid}}}\"));
    let input = guid.as_deref().unwrap_or(name).trim_end_matches('\\');
    if let Some(v) = volumes.iter().find(|v| {
        v.name
            .to_string_lossy()
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(input)
    }) {
        return Ok(v.name.clone());
    }
    if guid.is_none() {
        if let Ok(path) = mount_target(shell, arg)
            && let Some(mount) = exact(volumes, &path)?
        {
            return Ok(mount.source);
        }
        if let Some(root) = lsblk::volume_for_device(name)? {
            return Ok(root);
        }
    }
    Err(invalid(format!(
        "{name}: no local volume matches this source"
    )))
}

fn operands(args: &[OsString], allow_quiet: bool) -> io::Result<(Vec<&OsStr>, bool)> {
    let mut is_quiet = false;
    let mut flags = true;
    let mut paths = Vec::new();
    for arg in args {
        match arg.to_str() {
            Some("--") if flags => flags = false,
            Some("-q" | "--quiet") if flags && allow_quiet => is_quiet = true,
            Some(s) if flags && s.starts_with('-') && s != "-" => {
                return Err(invalid(format!("unsupported option {s}")));
            }
            _ => paths.push(arg.as_os_str()),
        }
    }
    Ok((paths, is_quiet))
}

fn help(args: &[OsString]) -> bool {
    matches!(args, [a] if a == "--help" || a == "-h")
}

pub(super) fn mount(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if help(args) {
        io.out(format_args!("Usage: mount [--] [SOURCE TARGET]\n"))?;
        return Ok(0);
    }
    let (args, _) = operands(args, false)?;
    let volumes = volumes::local_volumes()?;
    if args.is_empty() {
        for m in listing(&volumes) {
            io.out(format_args!(
                "{} on {} type {}\n",
                display_storage_path(&m.source),
                display_storage_path(&m.target),
                m.fs_type().unwrap_or_else(|| "-".into())
            ))?;
        }
        return Ok(0);
    }
    let [source, target] = args.as_slice() else {
        return Err(invalid("expected SOURCE TARGET"));
    };
    let source = resolve_source(shell, &volumes, source)?;
    let path = mount_target(shell, target)?;
    if exact(&volumes, &path)?.is_some() {
        return Err(invalid(format!("{} is already mounted", path.display())));
    }
    if path.parent().is_some() {
        // Inspect the last component itself, not the target of a junction.
        let folder: PathBuf = path.components().collect();
        let entry = fs::symlink_metadata(&folder)?;
        if !entry.is_dir() || entry.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid("target must be an existing empty directory"));
        }
        if fs::read_dir(&folder)?.next().transpose()?.is_some() {
            return Err(invalid("target directory is not empty"));
        }
    } else if volumes::drive_in_use(&path)? {
        // Mapped and substituted drive letters are absent from local_volumes.
        return Err(invalid(format!("{} is already assigned", path.display())));
    }
    volumes::attach(path.as_os_str(), &source)?;
    Ok(0)
}

pub(super) fn umount(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if help(args) {
        io.out(format_args!("Usage: umount [--] TARGET\n"))?;
        return Ok(0);
    }
    let (args, _) = operands(args, false)?;
    let [arg] = args.as_slice() else {
        return Err(invalid("expected one mount target"));
    };
    let path = mount_target(shell, arg)?;
    if exact(&volumes::local_volumes()?, &path)?.is_none() {
        return Err(invalid(format!(
            "{} is not a local mount point",
            path.display()
        )));
    }
    volumes::detach(path.as_os_str())?;
    Ok(0)
}

pub(super) fn mountpoint(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if help(args) {
        io.out(format_args!("Usage: mountpoint [-q|--quiet] [--] PATH\n"))?;
        return Ok(0);
    }
    let (args, quiet) = operands(args, true)?;
    let [arg] = args.as_slice() else {
        return Err(invalid("expected one path"));
    };
    let check = || -> io::Result<bool> {
        let path = path_operand(shell, arg)?;
        if exact(&volumes::local_volumes()?, &path)?.is_some() {
            return Ok(true);
        }
        fs::metadata(path)?;
        Ok(false)
    };
    let mounted = match check() {
        Ok(value) => value,
        Err(_) if quiet => return Ok(1),
        Err(e) => return Err(e),
    };
    if !quiet {
        io.out(format_args!(
            "{} is {}a mountpoint\n",
            arg.to_string_lossy(),
            if mounted { "" } else { "not " }
        ))?;
    }
    Ok(if mounted { 0 } else { 32 })
}

#[derive(Clone, Copy)]
enum Column {
    Target,
    Source,
    Fstype,
}

impl Column {
    fn name(self) -> &'static str {
        match self {
            Self::Source => "SOURCE",
            Self::Target => "TARGET",
            Self::Fstype => "FSTYPE",
        }
    }
    fn value(self, mount: &Mount) -> String {
        match self {
            Self::Source => display_storage_path(&mount.source),
            Self::Target => display_storage_path(&mount.target),
            Self::Fstype => mount.fs_type().unwrap_or_else(|| "-".into()),
        }
    }
}

pub(super) fn findmnt(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    if help(args) {
        io.out(format_args!(
            "Usage: findmnt [-n] [-o TARGET,SOURCE,FSTYPE] [-T PATH | -M MOUNTPOINT]\n"
        ))?;
        return Ok(0);
    }
    let mut columns = vec![Column::Target, Column::Source, Column::Fstype];
    let mut headings = true;
    let mut lookup = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let option = arg.to_str().ok_or_else(|| invalid("invalid option"))?;
        let (name, inline) = option
            .split_once('=')
            .map_or((option, None), |(k, v)| (k, Some(v)));
        let (flags, inline) = match name {
            "--noheadings" if inline.is_none() => ("n", None),
            "--output" => ("o", inline),
            "--target" => ("T", inline),
            "--mountpoint" => ("M", inline),
            _ if option.starts_with('-') && !option.starts_with("--") && option.len() > 1 => {
                (&option[1..], None)
            }
            _ if option == "--" && args.len() == 0 => break,
            _ => return Err(invalid(format!("unsupported argument {option}"))),
        };
        let mut chars = flags.chars();
        while let Some(c) = chars.next() {
            if c == 'n' {
                headings = false;
                continue;
            }
            if !matches!(c, 'o' | 'T' | 'M') {
                return Err(invalid(format!("unsupported option -{c}")));
            }
            let rest = chars.as_str();
            let value = inline
                .or_else(|| (!rest.is_empty()).then_some(rest))
                .map(OsStr::new)
                .or_else(|| args.next().map(OsString::as_os_str))
                .ok_or_else(|| invalid(format!("-{c} requires an argument")))?;
            if c == 'o' {
                columns = value
                    .to_string_lossy()
                    .split(',')
                    .map(|name| {
                        [Column::Source, Column::Target, Column::Fstype]
                            .into_iter()
                            .find(|col| col.name().eq_ignore_ascii_case(name))
                            .ok_or_else(|| invalid(format!("unknown output column '{name}'")))
                    })
                    .collect::<io::Result<_>>()?;
            } else if lookup.replace((c, path_operand(shell, value)?)).is_some() {
                return Err(invalid("specify only one target lookup"));
            }
            break;
        }
    }
    let volumes = volumes::local_volumes()?;
    let rows = match lookup {
        None => listing(&volumes),
        Some(('T', path)) => containing(&volumes, &path)?.into_iter().collect(),
        Some((_, path)) => exact(&volumes, &path)?.into_iter().collect(),
    };
    if rows.is_empty() {
        return Ok(1);
    }
    if headings {
        io.out(format_args!(
            "{}\n",
            columns
                .iter()
                .map(|c| c.name())
                .collect::<Vec<_>>()
                .join("\t")
        ))?;
    }
    for row in &rows {
        io.out(format_args!(
            "{}\n",
            columns
                .iter()
                .map(|c| c.value(row))
                .collect::<Vec<_>>()
                .join("\t")
        ))?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Utility;

    #[test]
    #[ignore = "requires volume mount permissions and WINSH_TEST_MOUNT_SOURCE on another local volume"]
    fn live_folder_mount_round_trip() -> io::Result<()> {
        let cwd = std::env::current_dir()?;
        let shell = Shell::with_environment(cwd.clone(), std::env::vars_os())?;
        let input = std::env::var_os("WINSH_TEST_MOUNT_SOURCE").expect("existing mount path");
        let table = volumes::local_volumes()?;
        let original =
            exact(&table, &mount_target(&shell, &input)?)?.expect("existing local mount");
        let host = containing(&table, &cwd)?.expect("mounted workspace volume");
        assert_ne!(
            host.source, original.source,
            "choose a volume other than the workspace volume"
        );
        // Never recursively delete a test directory which may be a mount point.
        struct Alias {
            path: PathBuf,
            root: OsString,
            source: OsString,
        }
        impl Drop for Alias {
            fn drop(&mut self) {
                if volumes::volume_name(&self.root)
                    .is_ok_and(|s| s.eq_ignore_ascii_case(&self.source))
                {
                    let _ = volumes::detach(&self.root);
                }
                let _ = fs::remove_dir(&self.path);
            }
        }
        let path = tempfile::Builder::new()
            .prefix("winsh mount test ")
            .tempdir_in(cwd)?
            .keep();
        let root = mount_target(&shell, path.as_os_str())?.into_os_string();
        let alias = Alias {
            path,
            root,
            source: original.source.clone(),
        };
        let arg = alias.path.as_os_str().to_owned();
        let mut io = ShellIo::inherited();
        assert_eq!(
            Utility::Mount.run(&shell, &[original.source.clone(), arg.clone()], &mut io)?,
            0
        );
        assert_eq!(volumes::volume_name(&alias.root)?, original.source);
        assert_eq!(
            Utility::Mountpoint.run(&shell, &["-q".into(), arg.clone()], &mut io)?,
            0
        );
        assert_eq!(
            Utility::Findmnt.run(&shell, &["-M".into(), arg.clone()], &mut io)?,
            0
        );
        assert_eq!(
            Utility::Umount.run(&shell, std::slice::from_ref(&arg), &mut io)?,
            0
        );
        assert_eq!(
            Utility::Mountpoint.run(&shell, &["-q".into(), arg], &mut io)?,
            32
        );
        assert_eq!(volumes::volume_name(&original.target)?, original.source);
        assert!(alias.path.is_dir());
        Ok(())
    }
}
