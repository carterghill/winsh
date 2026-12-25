use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_winsh"))
        .args(args)
        .env("APPDATA", root)
        .env("XDG_CONFIG_HOME", root)
        .output()
        .unwrap()
}

#[test]
fn resets_are_scoped_and_keep_every_backup() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("winsh");
    let settings = dir.join("settings.json");
    let keymap = dir.join("keymap.json");
    let reset = |flag| {
        let output = run(root.path(), &[flag]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    reset("--reset-settings");
    assert!(!keymap.exists());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::write(&settings, b"invalid json").unwrap();
    fs::write(&keymap, b"custom keys").unwrap();
    fs::write(dir.join("winshrc"), b"untouched").unwrap();
    assert!(reset("--reset-keymap").contains("keymap.json."));
    assert_eq!(fs::read(&settings).unwrap(), b"invalid json");
    assert_eq!(
        fs::read(&keymap).unwrap(),
        include_bytes!("../../winsh-terminal/assets/keymap.json")
    );
    fs::write(&keymap, b"other keys").unwrap();
    assert!(reset("--reset-settings").contains("settings.json."));
    assert_eq!(fs::read(&keymap).unwrap(), b"other keys");
    fs::write(&settings, b"new settings").unwrap();
    reset("--reset-all");
    assert_eq!(
        fs::read(&settings).unwrap(),
        include_bytes!("../../winsh-terminal/assets/settings.json")
    );
    assert_eq!(
        fs::read(&keymap).unwrap(),
        include_bytes!("../../winsh-terminal/assets/keymap.json")
    );
    assert_eq!(fs::read(dir.join("winshrc")).unwrap(), b"untouched");
    let mut backups: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "bak"))
        .map(|p| fs::read_to_string(p).unwrap())
        .collect();
    backups.sort();
    assert_eq!(
        backups,
        ["custom keys", "invalid json", "new settings", "other keys"]
    );
}

#[test]
fn reset_all_leaves_settings_intact_on_bad_arguments_or_unreadable_keymap() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("winsh");
    fs::create_dir_all(dir.join("keymap.json")).unwrap();
    let settings = dir.join("settings.json");
    fs::write(&settings, b"keep").unwrap();
    assert_eq!(
        run(root.path(), &["--reset-all", "extra"]).status.code(),
        Some(2)
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    assert_eq!(run(root.path(), &["--reset-all"]).status.code(), Some(1));
    assert_eq!(fs::read(settings).unwrap(), b"keep");
}
