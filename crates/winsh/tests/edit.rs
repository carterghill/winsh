use std::{env, fs, path::Path, process::Command};

#[test]
fn starter_profile_exports_vim_and_respects_existing_editor() {
    for (initial, expected) in [(None, "vim"), (Some(""), "vim"), (Some("nano"), "nano")] {
        let tmp = tempfile::tempdir().unwrap();
        let mut vars = vec![
            ("APPDATA".into(), tmp.path().into()),
            ("XDG_CONFIG_HOME".into(), tmp.path().into()),
        ];
        if let Some(value) = initial {
            vars.push(("EDITOR".into(), value.into()));
        }
        let mut shell = winsh::Shell::with_environment(tmp.path().into(), vars).unwrap();
        let outcome = shell
            .load_interactive_profile(&mut winsh::ShellIo::inherited())
            .unwrap();
        assert_eq!(outcome.status(), 0);
        assert!(
            shell
                .environment()
                .iter()
                .any(|(key, value)| key == "EDITOR" && value == expected)
        );
    }
}

#[test]
fn portable_shell_can_invoke_itself_without_path() {
    let tmp = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_winsh"))
        .current_dir(tmp.path())
        .env_remove("PATH")
        .args(["-c", "command -v winsh && which -a winsh && winsh --help"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("--edit-winshrc"));
}

#[test]
fn edit_uses_the_first_available_editor_and_preserves_existing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("profile with spaces");
    let dir = root.join("winsh");
    let source = tmp.path().join("editor.rs");
    let editor = tmp
        .path()
        .join(format!("test editor{}", env::consts::EXE_SUFFIX));
    fs::write(&source, r#"
        fn main() {
            let args: Vec<_> = std::env::args_os().collect();
            assert_eq!(args.len(), 2);
            std::io::copy(&mut std::fs::File::open(&args[1]).unwrap(), &mut std::io::stdout()).unwrap();
            std::process::exit(17);
        }
    "#).unwrap();
    assert!(
        Command::new("rustc")
            .arg(source)
            .arg("-o")
            .arg(&editor)
            .status()
            .unwrap()
            .success()
    );
    let run = |flag: &str, primary: &Path, visual: &Path| {
        Command::new(env!("CARGO_BIN_EXE_winsh"))
            .args(["-c", &format!("winsh {flag}")])
            .env("APPDATA", &root)
            .env("XDG_CONFIG_HOME", &root)
            .env("EDITOR", primary)
            .env("VISUAL", visual)
            .env("PATH", tmp.path())
            .output()
            .unwrap()
    };
    let other = env::current_exe().unwrap();
    for (flag, name, defaults) in [
        (
            "--edit-winshrc",
            "winshrc",
            include_bytes!("../winshrc").as_slice(),
        ),
        (
            "--edit-keymap",
            "keymap.json",
            include_bytes!("../../winsh-terminal/assets/keymap.json").as_slice(),
        ),
        (
            "--edit-settings",
            "settings.json",
            include_bytes!("../../winsh-terminal/assets/settings.json").as_slice(),
        ),
    ] {
        let out = run(flag, &editor, &other);
        assert_eq!(out.status.code(), Some(17), "{out:?}");
        assert_eq!(out.stdout, defaults);
        let path = dir.join(name);
        fs::write(&path, b"custom").unwrap();
        for missing in ["", "   ", "missing-editor"] {
            let out = run(flag, Path::new(missing), &editor);
            assert_eq!(out.status.code(), Some(17), "{out:?}");
            assert_eq!(out.stdout, b"custom");
            assert_eq!(fs::read(&path).unwrap(), b"custom");
        }
    }
}
