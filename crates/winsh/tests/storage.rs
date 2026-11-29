#![cfg(windows)]

use serde_json::Value;
use std::{
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn run(dir: &Path, command: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_winsh"))
        .current_dir(dir)
        .args(["--utility", command])
        .args(args)
        .output()
        .unwrap()
}
fn output(dir: &Path, command: &str, args: &[&str]) -> String {
    let out = run(dir, command, args);
    assert!(
        out.status.success(),
        "{command} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

#[test]
fn du_depth_hardlinks_and_junctions() -> io::Result<()> {
    let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let dir = temp.path();
    fs::create_dir_all(dir.join("data/sub/deeper"))?;
    fs::write(dir.join("data/sub/deeper/a file"), [0; 701])?;
    fs::hard_link(
        dir.join("data/sub/deeper/a file"),
        dir.join("data/sub/link"),
    )?;
    fs::write(dir.join("data/tiny"), [0; 12])?;
    // A junction back to the root must not add the destination's size again.
    let link = Command::new("cmd.exe")
        .current_dir(dir)
        .args(["/d", "/c", "mklink", "/J", r"data\sub\back", "data"])
        .output()?;
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    let rows = output(
        dir,
        "du",
        &["--apparent-size", "-B1", "--max-depth=1", "data"],
    );
    assert_eq!(rows, "701\tdata/sub\n713\tdata");
    assert_eq!(output(dir, "du", &["-sxb", "data"]), "713\tdata");
    let rows = output(dir, "du", &["-ab", "data"]);
    assert!(rows.contains("12\tdata/tiny"));
    assert_eq!(
        rows.lines()
            .filter(|r| r.starts_with("701\tdata/sub/link")
                || r.starts_with("701\tdata/sub/deeper/a file"))
            .count(),
        1
    );
    let mixed = run(dir, "du", &["-b", "missing", "data/tiny"]);
    assert!(!mixed.status.success());
    assert_eq!(mixed.stdout, b"12\tdata/tiny\n");
    Ok(())
}

#[test]
#[allow(unsafe_code)]
fn du_measures_sparse_allocation() -> io::Result<()> {
    use std::{io::Write, os::windows::io::AsRawHandle, ptr};
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED},
        System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE},
    };
    let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let dir = temp.path();
    let mut file = fs::File::create(dir.join("sparse"))?;
    let mut count = 0;
    // SAFETY: only the newly created temporary file is marked sparse; the
    // synchronous control request requires no input or output buffer.
    if unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            ptr::null(),
            0,
            ptr::null_mut(),
            0,
            &mut count,
            ptr::null_mut(),
        )
    } == 0
    {
        let err = io::Error::last_os_error();
        if matches!(
            err.raw_os_error().map(|n| n as u32),
            Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED)
        ) {
            return Ok(());
        }
        return Err(err);
    }
    file.write_all(b"allocated")?;
    file.set_len(32 * 1024 * 1024)?;
    drop(file);
    assert_eq!(output(dir, "du", &["-b", "sparse"]), "33554432\tsparse");
    let row = output(dir, "du", &["-B1", "sparse"]);
    let bytes = row.split('\t').next().unwrap().parse::<u64>().unwrap();
    assert!(bytes < 32 * 1024 * 1024, "{row}");
    Ok(())
}

#[test]
fn blkid_values_match_findmnt_and_lsblk() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let target = output(dir, "findmnt", &["-no", "TARGET", "-T", "."]);
    let uuid = output(dir, "lsblk", &["-dno", "UUID", &target]);
    let root = output(dir, "blkid", &["-U", &uuid]);
    assert_eq!(
        root,
        output(dir, "findmnt", &["-no", "SOURCE", "-M", &target])
    );
    let device = output(dir, "lsblk", &["-dno", "NAME", &root]);
    assert_eq!(
        uuid,
        output(dir, "blkid", &["-s", "UUID", "-o", "value", &device])
    );
    assert_eq!(run(dir, "blkid", &["-U", "missing"]).status.code(), Some(2));
    let script = Command::new(env!("CARGO_BIN_EXE_winsh"))
        .current_dir(dir)
        .args([
            "-c",
            r#"
            target=$(findmnt -no TARGET -T .) &&
            uuid=$(blkid -s UUID -o value "$target") &&
            volume=$(blkid -U "$uuid") &&
            lsblk -dno NAME "$volume"
        "#,
        ])
        .output()
        .unwrap();
    assert!(
        script.status.success(),
        "{}",
        String::from_utf8_lossy(&script.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&script.stdout).trim_end(), device);
}

#[test]
#[ignore = "requires image attachment and mount permissions; WINSH_TEST_IMAGE names an offline, formatted test image"]
fn live_read_only_image_lifecycle() -> io::Result<()> {
    let source = PathBuf::from(env::var_os("WINSH_TEST_IMAGE").expect("test image path"));
    let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let dir = fs::canonicalize(temp.path())?;
    let filename = format!(
        "image with spaces.{}",
        source.extension().and_then(OsStr::to_str).unwrap()
    );
    fs::copy(&source, dir.join(&filename))?;
    // Keep the mount target outside the recursively cleaned temporary directory.
    let alias = tempfile::Builder::new()
        .prefix("image mount ")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))?
        .keep();
    let host = std::path::absolute(alias)?;
    let alias = host.join("mounted folder");
    fs::create_dir(&alias)?;
    struct Cleanup<'a> {
        dir: &'a Path,
        image: &'a str,
        alias: &'a Path,
        attached: bool,
        mounted: bool,
    }
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            if self.mounted {
                let _ = run(self.dir, "umount", &[self.alias.to_str().unwrap()]);
            }
            if self.attached {
                let _ = run(self.dir, "diskimage", &["detach", self.image]);
            }
            let _ = fs::remove_dir(self.alias);
            let _ = fs::remove_dir(self.alias.parent().unwrap());
        }
    }
    let mut guard = Cleanup {
        dir: &dir,
        image: &filename,
        alias: &alias,
        attached: false,
        mounted: false,
    };
    let disk = output(&dir, "diskimage", &["attach", &filename]);
    guard.attached = true;
    assert_eq!(output(&dir, "diskimage", &["path", &filename]), disk);
    assert!(
        !run(&dir, "diskimage", &["attach", &filename])
            .status
            .success()
    );
    let tree: Value = serde_json::from_str(&output(
        &dir,
        "lsblk",
        &["-Jfo", "NAME,TYPE,UUID,FSTYPE,LABEL", &disk],
    ))?;
    let root = &tree["blockdevices"][0];
    let volume = if filename.to_ascii_lowercase().ends_with(".iso") {
        root
    } else {
        let parts = root["children"].as_array().expect("partitioned image");
        assert!(parts.len() >= 2, "use a multi-partition VHD/VHDX");
        parts
            .iter()
            .find(|p| p["fstype"].is_string())
            .expect("formatted partition")
    };
    let uuid = volume["uuid"].as_str().unwrap();
    let src = output(&dir, "blkid", &["-U", uuid]);
    if let Some(label) = volume["label"].as_str() {
        assert_eq!(output(&dir, "blkid", &["-L", label]), src);
    }
    let target = alias.to_str().unwrap();
    output(&dir, "mount", &[&src, target]);
    guard.mounted = true;
    assert_eq!(
        output(&dir, "findmnt", &["-no", "SOURCE", "-M", target]),
        src
    );
    assert!(fs::write(alias.join("winsh read-only check"), b"test").is_err());
    let host_path = host.to_str().unwrap();
    assert!(output(&dir, "du", &["-sxb", host_path]).starts_with("0\t"));
    let inside = output(&dir, "du", &["-sb", target]);
    let outside = output(&dir, "du", &["-sb", host_path]);
    assert_eq!(inside.split('\t').next(), outside.split('\t').next());
    assert!(
        !inside.starts_with("0\t"),
        "fixture must contain at least one nonempty file"
    );
    output(&dir, "umount", &[target]);
    guard.mounted = false;
    assert_eq!(output(&dir, "diskimage", &["path", &filename]), disk);
    output(&dir, "diskimage", &["detach", &filename]);
    guard.attached = false;
    assert!(
        !run(&dir, "diskimage", &["path", &filename])
            .status
            .success()
    );
    Ok(())
}
