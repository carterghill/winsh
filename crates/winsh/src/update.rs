//! Windows self-update using the two Inno Setup assets published by release.yml.
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, IsTerminal},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows_sys::Win32::System::{
    SystemInformation::GetSystemDirectoryW, Threading::CREATE_BREAKAWAY_FROM_JOB,
};

use crate::ShellIo;

const RELEASES: &str = "https://api.github.com/repos/carterghill/winsh/releases?per_page=100";
const DOWNLOAD: &str = "https://github.com/carterghill/winsh/releases/download";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_INSTALLER: u64 = 64 * 1024 * 1024;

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

fn installer<'a>(release: &'a Release, version: &Version, target: &str) -> io::Result<&'a Asset> {
    // Use the binary target even when Windows is emulating x64 on ARM64.
    let arch = match target {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => return Err(io::Error::other("unsupported winsh architecture")),
    };
    let name = format!("winsh-{version}-{arch}-setup.exe");
    let installer = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| io::Error::other(format!("release is missing {name}")))?;
    let valid_digest = installer
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    if !(1..=MAX_INSTALLER).contains(&installer.size) || !valid_digest {
        return Err(io::Error::other(format!(
            "missing or invalid checksum or size for {name}"
        )));
    }
    Ok(installer)
}

pub(crate) fn run(args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    match args {
        [] => {}
        [arg] if arg == "-h" || arg == "--help" => {
            io.out(format_args!(
                "Usage: update\nCheck GitHub for a newer winsh version and prompt before downloading its installer.\n"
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
    check(&metadata, CURRENT, io)
}

fn check(metadata: &[u8], current: &str, io: &mut ShellIo) -> io::Result<i32> {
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
    let asset = installer(&release, &version, env::consts::ARCH)?;
    io.out(format_args!(
        "winsh {version} is available (installed: {current}).\n"
    ))?;
    // The release script records a one-line description. Never let remote
    // control characters change the terminal or the confirmation prompt.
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
    io.out(format_args!("Download and run {}? [y/N] ", asset.name))?;
    io.output().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !confirmed(&answer) {
        io.out(format_args!("Update cancelled.\n"))?;
        return Ok(0);
    }

    io.out(format_args!(
        "Downloading and verifying {}...\n",
        asset.name
    ))?;
    let url = format!("{DOWNLOAD}/{}/{}", release.tag_name, asset.name);
    let bytes = fetch(&url, asset.size, 180)?;
    verify(asset, &bytes)?;
    launch(&asset.name, &bytes)?;
    io.out(format_args!(
        "Setup started. Close all winsh windows before continuing in Setup.\n"
    ))?;
    Ok(0)
}

fn confirmed(answer: &str) -> bool {
    let answer = answer.trim();
    answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")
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
            "installer verification failed, update cancelled",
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

fn launch(name: &str, bytes: &[u8]) -> io::Result<()> {
    let dir = tempfile::Builder::new().prefix("winsh-update-").tempdir()?;
    let path = dir.path().join(name);
    fs::write(&path, bytes)?;
    // Setup must outlive the terminal's session job to replace the open executables.
    Command::new(&path)
        .arg("/NORESTART")
        .current_dir(dir.path())
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| io::Error::other(format!("could not start Setup: {e}")))?;
    // Inno Setup still needs the file after this process exits.
    let _ = dir.keep();
    Ok(())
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
            {"name":"winsh-1.10.0-arm64-setup.exe","size":3,
             "digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},
            {"name":"winsh-1.10.0-amd64-setup.exe","size":3,
             "digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}
        ]}
    ]"#;

    fn report(metadata: &[u8], current: &str) -> io::Result<String> {
        let mut output = tempfile::tempfile()?;
        let mut io = ShellIo::inherited().with_stdout(output.try_clone()?);
        assert_eq!(check(metadata, current, &mut io)?, 0);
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
            assert_eq!(
                installer(&release, &version, target).unwrap().name,
                format!("winsh-1.10.0-{arch}-setup.exe")
            );
        }
        assert!(installer(&release, &version, "x86").is_err());
        release.assets.pop();
        assert!(installer(&release, &version, "x86_64").is_err());
        release.assets[0].name = "winsh-1.9.0-arm64-setup.exe".into();
        assert!(installer(&release, &version, "aarch64").is_err());
    }

    #[test]
    fn download_must_match_size_and_github_digest() {
        let (version, mut release) =
            latest(serde_json::from_slice(RELEASES_JSON).unwrap()).unwrap();
        let asset = installer(&release, &version, "aarch64").unwrap();
        verify(asset, b"abc").unwrap();
        assert!(verify(asset, b"xyz").is_err());
        release.assets[0].size = 4;
        assert!(verify(&release.assets[0], b"abc").is_err());
        release.assets[0].digest = None;
        assert!(installer(&release, &version, "aarch64").is_err());
    }

    #[test]
    fn only_an_explicit_yes_confirms() {
        for yes in ["Y\r\n", "yes", " Yes "] {
            assert!(confirmed(yes));
        }
        for no in ["", "\r\n", "n", "no", "yes please"] {
            assert!(!confirmed(no));
        }
    }
}
