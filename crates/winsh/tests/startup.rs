#![cfg(windows)]
//! Exercise the real launcher and workers with a private profile. Never change
//! the test user's Windows sign-in registration.
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn winsh(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_winsh"));
    cmd.env("APPDATA", root)
        .env("USERPROFILE", root)
        .current_dir(root);
    cmd
}

fn entry(path: &Path, text: &str, enabled: bool) -> serde_json::Value {
    json!({"path":path,"approved":text,"sha256":format!("{:x}", Sha256::digest(text.as_bytes())),"enabled":enabled})
}

#[test]
fn login_runs_only_enabled_unchanged_scripts_and_waits_for_jobs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("winsh");
    let folder = dir.join("startup");
    fs::create_dir_all(&folder).unwrap();
    let unwanted = "echo unexpected > unexpected";
    let good = "\u{feff}echo hello\r\necho error >&2\r\necho done > completed &\r\nexit 7\r\n";
    let path = root.join("outside folder.sh");
    fs::write(&path, good).unwrap();
    fs::write(dir.join("winshrc"), unwanted).unwrap();
    fs::write(folder.join("unregistered.sh"), unwanted).unwrap();
    fs::write(folder.join("startup.sh"), unwanted).unwrap();
    fs::write(folder.join("off.sh"), unwanted).unwrap();
    // Exercise a quoted native executable under the profile, as in a
    // virtual environment's server command. No interactive shell or PATH.
    let tools = root.join("my tools");
    fs::create_dir(&tools).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_winsh"), tools.join("winsh.exe")).unwrap();
    let native = r#"& "$env:USERPROFILE\my tools\winsh.exe" -c 'echo native'"#;
    fs::write(folder.join("native.sh"), native).unwrap();
    let scripts = json!({
        "default":entry(&folder.join("startup.sh"),"echo original",true),
        "off":entry(&folder.join("off.sh"),unwanted,false),
        "gone":entry(&folder.join("gone.sh"),unwanted,true),
        "native":entry(&folder.join("native.sh"),native,true),
        "good":entry(&path,good,true)
    });
    fs::write(dir.join("startup.json"), scripts.to_string()).unwrap();
    let status = winsh(root).arg("--startup-login").status().unwrap();
    assert!(status.success());
    let logs = folder.join("logs");
    for (name, expected) in [
        ("good", "exit 7"),
        ("native", "exit 0"),
        ("default", "skipped"),
        ("gone", "skipped"),
    ] {
        let start = Instant::now();
        loop {
            let state =
                fs::read_to_string(logs.join(format!("script-{name}.status"))).unwrap_or_default();
            if state.ends_with(expected) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{name}: {state}, {:?}",
                fs::read_to_string(logs.join(format!("script-{name}.log")))
            );
            thread::sleep(Duration::from_millis(30));
        }
    }
    assert!(!logs.join("script-off.log").exists());
    assert_eq!(
        fs::read_to_string(logs.join("script-native.log"))
            .unwrap()
            .trim(),
        "native"
    );
    assert!(!root.join("unexpected").exists());
    assert_eq!(
        fs::read_to_string(root.join("completed")).unwrap().trim(),
        "done"
    );
    let log = winsh(root)
        .args(["-c", "startup log good"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&log.stdout);
    assert!(
        out.contains("hello") && out.contains("error") && out.contains("exit 7"),
        "{out}"
    );
    let list = winsh(root).args(["-c", "startup list"]).output().unwrap();
    let out = String::from_utf8_lossy(&list.stdout);
    for state in ["modified", "enabled", "disabled", "missing"] {
        assert!(out.contains(state), "{out}");
    }
    let run = winsh(root).args(["-c", "startup run"]).output().unwrap();
    assert!(!run.status.success());
    assert!(!root.join("unexpected").exists());
}

#[test]
fn preview_does_not_register_and_redirected_input_cannot_approve() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let folder = root.join("winsh/startup");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("startup.sh"), "echo preview").unwrap();
    let run = winsh(root).args(["-c", "startup run"]).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("preview"));
    fs::write(root.join("yes"), "yes\n").unwrap();
    for cmd in [
        "startup enable < yes",
        "startup add winsh/startup/startup.sh < yes",
    ] {
        let result = winsh(root).args(["-c", cmd]).output().unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("interactive terminal"),
            "{result:?}"
        );
    }
    assert!(!root.join("winsh/startup.json").exists());
}
