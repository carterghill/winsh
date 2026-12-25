//! Install verified release binaries without closing any terminals.
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, IsTerminal},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE,
    System::SystemInformation::GetSystemDirectoryW,
};

use crate::ShellIo;

#[cfg(any(winsh_setup, test))]
mod integration;

const RELEASES: &str = "https://api.github.com/repos/carterghill/winsh/releases?per_page=100";
const DOWNLOAD: &str = "https://github.com/carterghill/winsh/releases/download";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_BINARY: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

fn latest(releases: Vec<Release>) -> Option<(Version, Release)> {
    releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|release| {
            let tag = &release.tag_name;
            let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
            version.pre.is_empty().then_some((version, release))
        })
        .max_by(|(a, _), (b, _)| a.cmp_precedence(b))
}

fn binary<'a>(
    release: &'a Release,
    version: &Version,
    target: &str,
    program: &str,
) -> io::Result<&'a Asset> {
    // Use the binary target even when Windows is emulating x64 on ARM64.
    let arch = match target {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => return Err(io::Error::other("unsupported winsh architecture")),
    };
    let name = format!("{program}-{version}-{arch}.exe");
    let binary = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| io::Error::other(format!("release is missing {name}")))?;
    let valid_digest = binary
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    if !(1..=MAX_BINARY).contains(&binary.size) || !valid_digest {
        return Err(io::Error::other(format!(
            "missing or invalid checksum or size for {name}"
        )));
    }
    Ok(binary)
}

pub(crate) fn run(
    shell: &mut crate::Shell,
    args: &[OsString],
    io: &mut ShellIo,
) -> io::Result<i32> {
    match args {
        [] => {}
        [arg] if arg == "-h" || arg == "--help" => {
            io.out(format_args!(
                "Usage: update\nCheck GitHub for a newer winsh version and install it in place without closing open terminals.\n"
            ))?;
            return Ok(0);
        }
        _ => {
            io.err(format_args!("Usage: update\n"))?;
            return Ok(2);
        }
    }

    io.out(format_args!("Checking GitHub for winsh updates...\n"))?;
    let metadata = fetch(RELEASES, 4 * 1024 * 1024, 15)?;
    check(&metadata, CURRENT, io, shell)
}

fn check(
    metadata: &[u8],
    current: &str,
    io: &mut ShellIo,
    shell: &mut crate::Shell,
) -> io::Result<i32> {
    let releases = serde_json::from_slice(metadata)
        .map_err(|_| io::Error::other("invalid release response from GitHub"))?;
    let Some((version, release)) = latest(releases) else {
        io.out(format_args!("No stable winsh releases found on GitHub.\n"))?;
        return Ok(0);
    };
    let current = Version::parse(current).expect("Cargo package version is valid");
    if !version.cmp_precedence(&current).is_gt() {
        io.out(format_args!("winsh {current} is up to date.\n"))?;
        return Ok(0);
    }
    let exe = env::current_exe()?;
    let terminal = exe.with_file_name("winsh-terminal.exe");
    let shell_asset = binary(&release, &version, env::consts::ARCH, "winsh")?;
    let terminal_asset = binary(&release, &version, env::consts::ARCH, "winsh-terminal")?;
    io.out(format_args!(
        "winsh {version} is available (running: {current}).\n"
    ))?;
    // The release script records a one-line description. Never let remote
    // control characters change the terminal or the prompt.
    if let Some(line) = release
        .body
        .as_deref()
        .and_then(|s| s.trim().lines().next())
    {
        let mut chars = line.chars().filter(|ch| !ch.is_control());
        let mut notes: String = chars.by_ref().take(400).collect();
        if chars.next().is_some() {
            notes.push_str("...");
        }
        io.out(format_args!("Release notes: {notes}\n"))?;
    }
    if !io.inherits_console_input() || !io.output_file()?.is_some_and(|file| file.is_terminal()) {
        io.out(format_args!(
            "Run update in an interactive terminal to install it.\n"
        ))?;
        return Ok(0);
    }
    if exe.file_name() != Some("winsh.exe".as_ref()) || !terminal.is_file() {
        return Err(io::Error::other(
            "update requires winsh.exe beside winsh-terminal.exe",
        ));
    }
    let dir = exe.parent().unwrap();
    let _lock = lock_installation(dir)?;
    // A different tab may already have upgraded this installation.
    let installed = installed_version(&exe)?;
    if version.cmp_precedence(&installed).is_gt() {
        let stage = tempfile::Builder::new().prefix(".winsh-").tempdir_in(dir)?;
        for (asset, name) in [
            (shell_asset, "winsh.exe"),
            (terminal_asset, "winsh-terminal.exe"),
        ] {
            io.out(format_args!(
                "Downloading and verifying {}...\n",
                asset.name
            ))?;
            let url = format!("{DOWNLOAD}/{}/{}", release.tag_name, asset.name);
            let bytes = fetch(&url, asset.size, 180)?;
            verify(asset, &bytes)?;
            fs::write(stage.path().join(name), bytes)?;
        }
        install(stage.path(), &exe, &terminal)?;
        io.out(format_args!("Installed winsh {version}.\n"))?;
    } else {
        io.out(format_args!("winsh {installed} is already installed.\n"))?;
    }
    io.out(format_args!(
        "New tabs use the updated shell. Terminal changes apply to new windows.\n"
    ))?;
    shell.resume_update = true;
    if shell.has_update_blocking_jobs() {
        io.out(format_args!(
            "This tab will switch shells once its job list is empty.\n"
        ))?;
    }
    Ok(0)
}

fn lock_installation(dir: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(dir.join(".winsh-update.lock"))
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("cannot lock installation for update: {e}"),
            )
        })
}

fn installed_version(exe: &Path) -> io::Result<Version> {
    let installed = Command::new(exe).arg("--version").output()?;
    std::str::from_utf8(&installed.stdout)
        .ok()
        .and_then(|s| s.trim().strip_prefix("winsh "))
        .and_then(|s| Version::parse(s).ok())
        .filter(|_| installed.status.success())
        .ok_or_else(|| io::Error::other("cannot determine installed winsh version"))
}

fn verify(asset: &Asset, bytes: &[u8]) -> io::Result<()> {
    let digest = format!("sha256:{:x}", Sha256::digest(bytes));
    if bytes.len() as u64 != asset.size
        || !asset
            .digest
            .as_ref()
            .is_some_and(|d| d.eq_ignore_ascii_case(&digest))
    {
        return Err(io::Error::other(
            "binary verification failed, update cancelled",
        ));
    }
    Ok(())
}

// Don't trust a curl.exe on the session's PATH or a user's curl configuration
// to fetch both the expected digest and executable.
#[allow(unsafe_code)]
fn system_curl() -> io::Result<PathBuf> {
    let mut dir = [0u16; 260];
    // SAFETY: dir is writable for the supplied number of UTF-16 code units.
    let len = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if len == 0 || len >= dir.len() {
        return Err(io::Error::other(
            "cannot locate the Windows system directory",
        ));
    }
    Ok(PathBuf::from(OsString::from_wide(&dir[..len])).join("curl.exe"))
}

fn fetch(url: &str, limit: u64, timeout: u32) -> io::Result<Vec<u8>> {
    let output = Command::new(system_curl()?)
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "10",
            "--max-time",
            &timeout.to_string(),
            "--max-filesize",
            &limit.to_string(),
            "--user-agent",
            concat!("winsh/", env!("CARGO_PKG_VERSION")),
            url,
        ])
        .output()
        .map_err(|e| io::Error::other(format!("cannot run Windows curl.exe: {e}")))?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "GitHub request failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    if output.stdout.len() as u64 > limit {
        return Err(io::Error::other("GitHub response exceeds size limit"));
    }
    Ok(output.stdout)
}

// Running Windows images can be renamed but not overwritten. Keep their
// backups outside the temporary directory so even a failed rollback leaves
// the original files available. Publish the shell (our version marker) last.
fn install(stage: &Path, exe: &Path, terminal: &Path) -> io::Result<()> {
    let dir = exe.parent().unwrap();
    let old = dir.join(".winsh-previous");
    fs::create_dir_all(&old)?;
    for entry in fs::read_dir(&old)?.flatten() {
        let name = entry.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".old"))
            .and_then(|s| {
                s.strip_prefix("shell-")
                    .or_else(|| s.strip_prefix("terminal-"))
            })
            && id.parse::<u32>().is_ok()
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    let pid = std::process::id();
    let previous = old.join(format!("terminal-{pid}.old"));
    let previous_shell = old.join(format!("shell-{pid}.old"));
    swap(&stage.join("winsh-terminal.exe"), terminal, &previous)?;
    if let Err(error) = swap(&stage.join("winsh.exe"), exe, &previous_shell) {
        rename_image(&previous, terminal).map_err(|rollback| {
            io::Error::other(format!(
                "shell update failed: {error}, terminal rollback from {} failed: {rollback}",
                previous.display()
            ))
        })?;
        return Err(error);
    }
    // Windows may retain the mappings until the last old window closes.
    let _ = fs::remove_file(previous);
    let _ = fs::remove_file(previous_shell);
    Ok(())
}

fn swap(source: &Path, dest: &Path, backup: &Path) -> io::Result<()> {
    rename_image(dest, backup)?;
    if let Err(error) = rename_image(source, dest) {
        rename_image(backup, dest).map_err(|rollback| {
            io::Error::other(format!(
                "update failed: {error}, rollback from {} failed: {rollback}",
                backup.display()
            ))
        })?;
        return Err(error);
    }
    Ok(())
}

// A just-launched executable can briefly be open without delete sharing.
// Retry only the blocked rename, since earlier swaps may already have succeeded.
fn rename_image(from: &Path, to: &Path) -> io::Result<()> {
    for delay in [10, 20, 40, 80, 160, 320, 640, 1000] {
        match fs::rename(from, to) {
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};

    const RELEASES_JSON: &[u8] = br#"[
        {"tag_name":"v4.0.0","draft":true,"prerelease":false,"assets":[]},
        {"tag_name":"v3.0.0","draft":false,"prerelease":true,"assets":[]},
        {"tag_name":"v2.0.0-rc.1","draft":false,"prerelease":false,"assets":[]},
        {"tag_name":"nightly","draft":false,"prerelease":false,"assets":[]},
        {"tag_name":"1.9.0","draft":false,"prerelease":false,"assets":[]},
        {"tag_name":"v1.10.0","draft":false,"prerelease":false,"body":"Faster startup\u001b\n","assets":[
            {"name":"winsh-1.10.0-arm64.exe","size":3,
             "digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
            {"name":"winsh-terminal-1.10.0-arm64.exe","size":3,"digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
            {"name":"winsh-terminal-1.10.0-amd64.exe","size":3,"digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
            {"name":"winsh-1.10.0-amd64.exe","size":3,
             "digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}
        ]}
    ]"#;

    fn report(metadata: &[u8], current: &str) -> io::Result<String> {
        let mut output = tempfile::tempfile()?;
        let mut io = ShellIo::inherited().with_stdout(output.try_clone()?);
        let mut shell = crate::Shell::new()?;
        assert_eq!(check(metadata, current, &mut io, &mut shell)?, 0);
        assert!(!shell.resume_update);
        output.rewind()?;
        let mut result = String::new();
        output.read_to_string(&mut result)?;
        Ok(result)
    }

    #[test]
    fn only_newer_stable_versions_are_offered_and_redirected_output_never_prompts() {
        let output = report(RELEASES_JSON, "1.9.0").unwrap();
        assert!(output.contains("1.10.0 is available"));
        assert!(output.contains("Release notes: Faster startup\n"));
        assert!(!output.contains("[y/N]"));
        for current in ["1.10.0", "1.10.0+local", "2.0.0"] {
            assert!(
                report(RELEASES_JSON, current)
                    .unwrap()
                    .contains("up to date")
            );
        }
        assert!(report(b"[]", "1.0.0").unwrap().contains("No stable"));
        assert!(report(b"bad response", "1.0.0").is_err());
    }

    #[test]
    fn exact_build_architecture_and_version_are_required() {
        let (version, mut release) =
            latest(serde_json::from_slice(RELEASES_JSON).unwrap()).unwrap();
        for (target, arch) in [("aarch64", "arm64"), ("x86_64", "amd64")] {
            for program in ["winsh", "winsh-terminal"] {
                assert_eq!(
                    binary(&release, &version, target, program).unwrap().name,
                    format!("{program}-1.10.0-{arch}.exe")
                );
            }
        }
        assert!(binary(&release, &version, "x86", "winsh").is_err());
        release.assets.pop();
        assert!(binary(&release, &version, "x86_64", "winsh").is_err());
        release.assets[0].name = "winsh-1.9.0-arm64.exe".into();
        assert!(binary(&release, &version, "aarch64", "winsh").is_err());
    }

    #[test]
    fn download_must_match_size_and_github_digest() {
        let (version, mut release) =
            latest(serde_json::from_slice(RELEASES_JSON).unwrap()).unwrap();
        let asset = binary(&release, &version, "aarch64", "winsh").unwrap();
        verify(asset, b"abc").unwrap();
        assert!(verify(asset, b"xyz").is_err());
        release.assets[0].size = 4;
        assert!(verify(&release.assets[0], b"abc").is_err());
        release.assets[0].digest = None;
        assert!(binary(&release, &version, "aarch64", "winsh").is_err());
    }

    #[test]
    fn session_state_survives_one_handoff() {
        use std::io::Write;
        let mut shell = crate::Shell::new().unwrap();
        let mut streams = ShellIo::inherited();
        shell
            .run(
                "x=hello; export y=world; f() { echo \"$x $y\"; }; alias a=f; trap 'echo bye' EXIT",
                &mut streams,
            )
            .unwrap();
        shell.resume_update = true;
        let state = shell.take_update_state().unwrap().unwrap();
        assert!(shell.take_update_state().unwrap().is_none());
        let mut input = tempfile::tempfile().unwrap();
        input
            .write_all(&(state.len() as u64).to_le_bytes())
            .unwrap();
        input.write_all(&state).unwrap();
        input.rewind().unwrap();
        let mut next = crate::Shell::new().unwrap();
        next.resume_after_update(input).unwrap();
        assert_eq!(next.cwd(), shell.cwd());
        assert_eq!(next.traps.actions, shell.traps.actions);
        assert!(next.aliases.contains_key("a"));
        let mut output = tempfile::tempfile().unwrap();
        next.run("f", &mut streams.with_stdout(output.try_clone().unwrap()))
            .unwrap();
        output.rewind().unwrap();
        let mut result = String::new();
        output.read_to_string(&mut result).unwrap();
        assert_eq!(result.trim(), "hello world");
    }

    #[test]
    fn rename_waits_for_temporary_sharing_violation() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("winsh.exe");
        let backup = dir.path().join("shell.old");
        fs::write(&exe, b"original").unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&exe)
            .unwrap();
        assert_eq!(
            fs::rename(&exe, &backup).unwrap_err().raw_os_error(),
            Some(ERROR_SHARING_VIOLATION as i32)
        );
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(lock);
        });
        let result = rename_image(&exe, &backup);
        release.join().unwrap();
        result.unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"original");
    }

    #[test]
    fn replace_running_image_and_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(dir.path()).unwrap();
        let exe = dir.path().join("winsh.exe");
        let terminal = dir.path().join("winsh-terminal.exe");
        fs::write(&exe, b"original").unwrap();
        fs::write(&terminal, b"old").unwrap();
        fs::write(stage.path().join("winsh-terminal.exe"), b"new").unwrap();
        assert!(install(stage.path(), &exe, &terminal).is_err());
        assert_eq!(fs::read(&terminal).unwrap(), b"old");
        assert_eq!(fs::read(&exe).unwrap(), b"original");
        fs::copy(system_curl().unwrap(), &exe).unwrap();
        let mut child = Command::new(&exe)
            .args(["--disable", "--config", "-"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        fs::write(stage.path().join("winsh.exe"), b"new").unwrap();
        fs::write(stage.path().join("winsh-terminal.exe"), b"new").unwrap();
        let result = install(stage.path(), &exe, &terminal);
        let _ = child.kill();
        child.wait().unwrap();
        result.unwrap();
        assert_eq!(fs::read(exe).unwrap(), b"new");
        assert_eq!(fs::read(terminal).unwrap(), b"new");
    }
}
