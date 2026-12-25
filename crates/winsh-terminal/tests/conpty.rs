#![cfg(windows)]
#![allow(unsafe_code)]

use std::{
    env,
    ffi::OsString,
    io::{self, BufRead, IsTerminal, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Console::{
            CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE,
        },
        Threading::{
            CREATE_BREAKAWAY_FROM_JOB, DETACHED_PROCESS, OpenProcess, PROCESS_SYNCHRONIZE,
            PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
        },
    },
};
use winsh_terminal::{
    input::PasteMode,
    session::{Event, Session},
    terminal::Terminal,
};

struct Harness {
    session: Session,
    terminal: Arc<Mutex<Terminal>>,
}

impl Harness {
    fn new() -> Self {
        let terminal = Arc::new(Mutex::new(Terminal::new(12, 80)));
        let arguments: Vec<OsString> = [
            "--ignored",
            "--exact",
            "fixture",
            "--nocapture",
            "--test-threads=1",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let session = Session::spawn(
            &env::current_exe().unwrap(),
            &arguments,
            12,
            80,
            Arc::clone(&terminal),
        )
        .unwrap();
        let harness = Self { session, terminal };
        harness.wait_for("READY");
        harness
    }

    fn contents(&self) -> String {
        self.terminal.lock().unwrap().screen().contents()
    }

    fn shell(history: &Path) -> Self {
        let profile = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let config = profile.path().join("winsh");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(config.join("winshrc"), "PROMPT='%d $ '\n").unwrap();
        let harness = Self::shell_with_profile(history, profile.path());
        wait_for_prompt(&harness);
        harness
    }

    fn shell_with_profile(history: &Path, appdata: &Path) -> Self {
        Self::shell_with_options(history, appdata, "")
    }

    fn shell_with_options(history: &Path, appdata: &Path, options: &str) -> Self {
        let shell = Path::new(env!("CARGO_BIN_EXE_winsh-terminal")).with_file_name("winsh.exe");
        assert!(
            shell.is_file(),
            "build the workspace first: {}",
            shell.display()
        );
        // Isolate this child from the developer's history and startup script.
        let args = [
            OsString::from("-c"),
            OsString::from(format!(
                r#"WINSH_HISTORY_FILE="$1" APPDATA="$3" USERNAME=tester HOST=workstation.example "$2" {options}"#,
            )),
            OsString::from("test"),
            history.into(),
            shell.clone().into(),
            appdata.into(),
        ];
        let terminal = Arc::new(Mutex::new(Terminal::new(40, 160)));
        let session = Session::spawn(&shell, &args, 40, 160, Arc::clone(&terminal)).unwrap();
        Self { session, terminal }
    }

    fn enter(&self, command: &str) {
        self.session
            .write(format!("{command}\r").into_bytes())
            .unwrap();
    }

    fn wait_for(&self, text: &str) {
        self.wait_for_screen(text, |screen| screen.contents().contains(text));
    }

    fn wait_for_screen(&self, expected: &str, matches: impl Fn(&vt100::Screen) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if matches(self.terminal.lock().unwrap().screen()) {
                return;
            }
            while let Some(event) = self.session.try_event() {
                match event {
                    Event::Error(error) => panic!("{error}; screen: {}", self.contents()),
                    Event::Exited(status) => {
                        panic!(
                            "exited {status} before {expected:?}; screen: {}",
                            self.contents()
                        )
                    }
                    Event::Resized(_, _) => {}
                }
            }
            assert!(
                Instant::now() < deadline,
                "waiting for {expected:?}; screen: {}",
                self.contents()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn finish(&self) {
        self.session.write(b"quit\r".to_vec()).unwrap();
        self.wait_for_exit(0);
    }

    fn wait_for_exit(&self, expected: i32) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.session.try_event() {
                Some(Event::Exited(status)) => {
                    assert_eq!(status, expected);
                    return;
                }
                Some(Event::Error(error)) => panic!("{error}"),
                _ => {}
            }
            assert!(Instant::now() < deadline, "session did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn conpty_provides_a_console_and_round_trips_unicode_input() {
    let harness = Harness::new();
    harness.wait_for("SIZE=80x12");
    harness
        .session
        .write("hello café 日本語 🦀\r".as_bytes().to_vec())
        .unwrap();
    harness.wait_for("RECEIVED=hello café 日本語 🦀");
    let mode = harness.terminal.lock().unwrap().paste_mode();
    let paste = harness
        .session
        .clipboard_input("• café — 日本語 🦀\r\n", mode);
    harness.session.write(paste).unwrap();
    harness.wait_for("RECEIVED=• café — 日本語 🦀");
    harness.finish();
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn powershell_fallback_accepts_foreground_prompts() {
    let h = Harness::shell(Path::new(""));
    h.enter("Read-Host -Prompt First");
    h.wait_for("First: ");
    h.enter("hello");
    h.wait_for_screen("Read-Host output", |screen| {
        screen.contents().lines().any(|line| line.trim() == "hello")
    });
    h.enter("Read-Host -Prompt Second | Select-Object -ExpandProperty Length");
    h.wait_for("Second: ");
    h.enter("hello");
    h.wait_for_screen("pipeline output", |screen| {
        screen.contents().lines().any(|line| line.trim() == "5")
    });
    h.enter("Read-Host -Prompt Hidden | cat");
    h.wait_for("PSInvalidOper");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
fn resizing_changes_the_child_console_and_terminal_grid() {
    let harness = Harness::new();
    harness.session.resize(20, 100);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match harness.session.try_event() {
            Some(Event::Resized(20, 100)) => break,
            Some(Event::Error(error)) => panic!("{error}"),
            _ => {}
        }
        assert!(Instant::now() < deadline, "resize did not complete");
        thread::sleep(Duration::from_millis(10));
    }
    harness.session.write(b"size\r".to_vec()).unwrap();
    harness.wait_for("SIZE=100x20");
    assert_eq!(harness.terminal.lock().unwrap().screen().size(), (20, 100));
    harness.finish();
}

#[test]
fn closing_a_session_terminates_its_native_descendants() {
    let harness = Harness::new();
    harness.session.write(b"spawn\r".to_vec()).unwrap();
    harness.wait_for("DESCENDANT=");
    let contents = harness.contents();
    let id: u32 = contents
        .split("DESCENDANT=")
        .nth(1)
        .unwrap()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap();
    // SAFETY: request only wait access to the fixture's descendant. The handle
    // stays valid after its process exits and is closed exactly once below.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) };
    assert!(!process.is_null(), "descendant must still be running");
    let start = Instant::now();
    drop(harness);
    // SAFETY: valid owned process handle; bounded wait verifies tree cleanup.
    let result = unsafe { WaitForSingleObject(process, 5_000) };
    // SAFETY: release the uniquely owned handle acquired above.
    unsafe { CloseHandle(process) };
    assert_eq!(result, WAIT_OBJECT_0);
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn explicitly_detached_children_outlive_their_terminal_session() {
    let harness = Harness::new();
    harness.enter("spawn-detached");
    harness.wait_for("DETACHED-READY");
    let contents = harness.contents();
    let process_id = contents
        .split("DETACHED=")
        .nth(1)
        .unwrap()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap();
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, process_id) };
    assert!(!handle.is_null());
    let detached = unsafe { OwnedHandle::from_raw_handle(handle) };
    drop(harness);
    let status = unsafe { WaitForSingleObject(detached.as_raw_handle(), 100) };
    let terminated = unsafe { TerminateProcess(detached.as_raw_handle(), 0) };
    let finished = unsafe { WaitForSingleObject(detached.as_raw_handle(), 5_000) };
    assert_eq!(status, WAIT_TIMEOUT);
    assert_ne!(terminated, 0);
    assert_eq!(finished, WAIT_OBJECT_0);
}

#[test]
fn failed_process_start_returns_an_error_without_hanging() {
    let terminal = Arc::new(Mutex::new(Terminal::new(12, 80)));
    let directory = env::temp_dir(); // Exists, but cannot be executed.
    assert!(Session::spawn(&directory, &[], 12, 80, terminal).is_err());
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_pkg_chooses_an_exact_package_or_cancels_without_installing() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../winsh/tests/support/child.rs");
    let build = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--edition=2024")
        .arg(fixture)
        .arg("-o")
        .arg(tmp.path().join("winget.exe"))
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let h = Harness::shell(Path::new(""));
    // Only the fixture is on PATH. No package manager or network is needed.
    let path = tmp.path().display().to_string().replace('\'', "'\\''");
    h.enter(&format!("export PATH='{path}'; pkg install blender"));
    h.wait_for("Select a package  1/4");
    h.session.write(b"\x1b[B".to_vec()).unwrap();
    h.wait_for("> BlenderFoundation.Blender.LTS.4.2");
    h.session.write(b"\x1b[A".to_vec()).unwrap();
    h.wait_for("Select a package  1/4");
    h.session.write(b"\x1b".to_vec()).unwrap();
    h.wait_for("Install cancelled.");
    wait_for_prompt(&h);
    assert!(!h.contents().contains("winget install"));
    h.enter("echo cancelled-$?");
    h.wait_for("cancelled-130");

    h.enter("pkg install blender");
    h.wait_for("Select a package  1/4");
    h.session.write(vec![3]).unwrap();
    wait_for_prompt(&h);
    assert!(!h.contents().contains("winget install"));

    h.enter("WINSH_TEST_INSTALL_STATUS=17 pkg install blender");
    h.wait_for("Select a package  1/4");
    h.session.write(b"\x1b[A\r".to_vec()).unwrap();
    h.wait_for("winget install\n[--id]\n[9PP3C07GTVRH]\n[--exact]\n[--source]\n[msstore]");
    wait_for_prompt(&h);
    h.enter("echo result-$?");
    h.wait_for("result-17");
    h.enter("pkg install 'one & two'");
    h.wait_for("winget install\n[--query]\n[one & two]");
    h.enter("pkg install blender | cat");
    h.wait_for("winget install\n[--query]\n[blender]");
    h.enter("pkg install AntiGravity");
    h.wait_for("Select a package  1/3");
    h.session.write(b"\x1b[B".to_vec()).unwrap();
    h.wait_for("> Google.AntigravityCLI");
    h.session.write(b"\r".to_vec()).unwrap();
    h.wait_for("winget install\n[--id]\n[Google.AntigravityCLI]\n[--exact]\n[--source]\n[winget]");
    wait_for_prompt(&h);
    h.enter("pkg install agy");
    h.wait_for("Select a package  1/1");
    h.session.write(b"\x1b".to_vec()).unwrap();
    wait_for_prompt(&h);
    h.enter("pkg install google.antigravity");
    h.wait_for("winget install\n[--id]\n[Google.Antigravity]\n[--exact]");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_editor_setup_installs_and_sources_in_the_same_shell() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = tmp.path();
    let fixture = root.join("mock.rs");
    let bin = root.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(
        &fixture,
        r#"
        fn main() {
            let exe = std::env::current_exe().unwrap();
            let args: Vec<_> = std::env::args().skip(1).collect();
            if exe.ends_with("winget.exe") {
                if args[0] == "search" { std::process::exit(1); }
                assert_eq!(args, ["install", "--query", "nano"]);
                if std::env::var_os("TEST_FAIL_INSTALL").is_some() {
                    std::process::exit(17);
                }
                std::fs::copy(&exe, exe.with_file_name("nano.exe")).unwrap();
                println!("installed nano fixture");
            } else {
                println!("{} opened {}", std::env::var("EDITOR").unwrap(),
                    std::path::Path::new(&args[0]).file_name().unwrap().to_string_lossy());
            }
        }
    "#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(&fixture)
            .arg("-o")
            .arg(bin.join("winget.exe"))
            .status()
            .unwrap()
            .success()
    );
    std::fs::copy(bin.join("winget.exe"), bin.join("vim.exe")).unwrap();
    std::fs::create_dir(root.join("winsh")).unwrap();
    let profile = root.join("winsh/winshrc");
    let original = "PROMPT='%d $ '\r\nexport PATH=\"$APPDATA/bin\"\r\nexport EDITOR=missing\r\nloaded=\"x$loaded\"";
    std::fs::write(&profile, original).unwrap();
    let h = Harness::shell_with_profile(Path::new(""), root);
    wait_for_prompt(&h);
    h.enter("winsh --edit-settings");
    h.wait_for("Editor (Enter to cancel)");
    assert!(h.contents().contains("1) Use vim"));
    assert!(h.contents().contains("pkg install nano"));
    h.enter("");
    wait_for_prompt(&h);
    assert_eq!(std::fs::read_to_string(&profile).unwrap(), original);
    h.enter("export TEST_FAIL_INSTALL=1; winsh --edit-keymap");
    h.wait_for_screen("second editor menu", |s| {
        s.contents().matches("Enter to cancel").count() == 2
    });
    h.enter("2");
    wait_for_prompt(&h);
    h.enter("echo failed-$?");
    h.wait_for("failed-17");
    assert_eq!(std::fs::read_to_string(&profile).unwrap(), original);
    h.enter("unset TEST_FAIL_INSTALL; winsh --edit-keymap");
    h.wait_for_screen("retry editor setup", |s| {
        s.contents().matches("Enter to cancel").count() == 3
    });
    h.enter("2");
    h.wait_for("nano opened keymap.json");
    assert!(h.contents().contains("installed nano fixture"));
    h.enter("echo active-$EDITOR-$loaded");
    h.wait_for("active-nano-xx");
    h.enter("winsh --edit-winshrc");
    h.wait_for("nano opened winshrc");
    assert_eq!(
        std::fs::read_to_string(&profile).unwrap(),
        format!("{original}\r\nexport EDITOR=nano\r\n")
    );
    h.enter("unset EDITOR; winsh --edit-settings");
    h.wait_for("2) Use nano");
    h.enter("vim");
    h.wait_for("vim opened settings.json");
    h.enter("exit 0");
    h.wait_for_exit(0);
    assert_eq!(
        std::fs::read_to_string(profile).unwrap(),
        format!("{original}\r\nexport EDITOR=nano\r\nexport EDITOR=vim\r\n")
    );
}

#[test]
#[ignore = "requires cargo build --workspace and vim.exe on PATH"]
fn winsh_startup_add_opens_vim_and_waits_for_save() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let config = tmp.path().join("winsh");
    std::fs::create_dir(&config).unwrap();
    std::fs::write(
        config.join("winshrc"),
        "PROMPT='%d $ '\nexport EDITOR=vim\nexport VIMINIT='set viminfo= laststatus=2 statusline=VIM-READY'\n",
    )
    .unwrap();
    let h = Harness::shell_with_profile(Path::new(""), tmp.path());
    wait_for_prompt(&h);
    h.enter("startup add");
    h.wait_for("Script filename");
    h.enter("Morning Job");
    h.wait_for("VIM-READY");
    // Sending Escape and ':' together can be decoded as Alt+: by ConPTY.
    h.session.write(b"iecho morning".to_vec()).unwrap();
    h.wait_for("-- INSERT --");
    h.session.write(vec![0x1b]).unwrap();
    h.wait_for_screen("normal mode", |s| !s.contents().contains("-- INSERT --"));
    h.enter(":wq");
    h.wait_for("Windows sign-in? [y/N]");
    assert!(h.contents().contains("echo morning"));
    h.enter("");
    h.wait_for("Saved without enabling");
    h.enter("exit 0");
    h.wait_for_exit(0);
    let saved = std::fs::read_to_string(config.join("startup/Morning Job.sh")).unwrap();
    assert_eq!(saved.trim(), "echo morning");
    assert!(!config.join("startup.json").exists());
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_startup_approval_defaults_to_no() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let config = tmp.path().join("winsh");
    std::fs::create_dir_all(config.join("startup")).unwrap();
    std::fs::write(config.join("winshrc"), "PROMPT='%d $ '\n").unwrap();
    std::fs::write(config.join("startup/startup.sh"), "echo reviewed\n").unwrap();
    let h = Harness::shell_with_profile(Path::new(""), tmp.path());
    wait_for_prompt(&h);
    h.enter("startup enable");
    h.wait_for("Windows sign-in? [y/N]");
    assert!(h.contents().contains("echo reviewed"));
    h.enter("");
    h.wait_for("Cancelled. No settings changed.");
    h.enter("exit 0");
    h.wait_for_exit(0);
    assert!(!config.join("startup.json").exists());
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_interactive_ls_uses_profile_icons_colors_and_a_column_major_grid() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let config = tmp.path().join("winsh");
    std::fs::create_dir(&config).unwrap();
    std::fs::write(config.join("winshrc"), "\u{feff}alias show='ls'\r\n").unwrap();
    let listing = tmp.path().join("listing");
    for folder in ["Downloads", "Pictures", "Public"] {
        std::fs::create_dir_all(listing.join(folder)).unwrap();
    }
    for file in ["aaa.log", "zzz.log"] {
        std::fs::write(listing.join(file), "").unwrap();
    }
    let h = Harness::shell_with_profile(Path::new(""), tmp.path());
    wait_for_prompt(&h);
    h.enter(&format!(
        "cd '{}'",
        listing.display().to_string().replace('\'', "'\\''")
    ));
    h.enter("COLUMNS=25 show");
    h.wait_for("\u{f115}  Public");
    let contents = h.contents();
    assert!(
        contents.contains("\u{f024d}  Downloads  \u{f18d}  aaa.log"),
        "{contents}"
    );
    assert!(
        contents.contains("\u{f024f}  Pictures   \u{f18d}  zzz.log"),
        "{contents}"
    );
    {
        let term = h.terminal.lock().unwrap();
        let screen = term.screen();
        let row = (0..screen.size().0)
            .find(|&r| screen.cell(r, 0).unwrap().contents() == "\u{f024d}")
            .unwrap();
        assert!(matches!(
            screen.cell(row, 3).unwrap().fgcolor(),
            vt100::Color::Idx(4 | 12)
        ));
    }
    h.enter("show | cat");
    h.wait_for("\nDownloads\nPictures\nPublic\naaa.log\nzzz.log");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_no_rc_skips_a_profile_that_exits() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let profile = tmp.path().join("winsh/winshrc");
    std::fs::create_dir(profile.parent().unwrap()).unwrap();
    std::fs::write(&profile, "exit 42\n").unwrap();
    let h = Harness::shell_with_options(Path::new(""), tmp.path(), "--no-rc");
    wait_for_prompt(&h);
    h.enter("exit 0");
    h.wait_for_exit(0);
    assert_eq!(std::fs::read_to_string(profile).unwrap(), "exit 42\n");
    Harness::shell_with_profile(Path::new(""), tmp.path()).wait_for_exit(42);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_new_profile_and_custom_prompt_in_a_live_terminal() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let h = Harness::shell_with_profile(Path::new(""), tmp.path());
    h.wait_for("winsh-terminal ");
    assert_eq!(
        h.terminal.lock().unwrap().take_title().as_deref(),
        Some("winsh-terminal")
    );
    let profile = std::fs::read_to_string(tmp.path().join("winsh/winshrc")).unwrap();
    assert!(
        profile.find("# PROMPT='%d $ '").unwrap()
            < profile.find("\nPROMPT='$(winsh_powerline)'").unwrap()
    );
    {
        let terminal = h.terminal.lock().unwrap();
        let screen = terminal.screen();
        let row = (0..screen.size().0)
            .find(|&r| screen.cell(r, 1).unwrap().contents() == "\u{f17a}")
            .unwrap();
        let joins = (0..screen.size().1)
            .map(|c| screen.cell(row, c).unwrap())
            .filter(|cell| cell.contents() == "")
            .collect::<Vec<_>>();
        assert!(joins.len() >= 2);
        assert_eq!(joins[0].fgcolor(), vt100::Color::Rgb(224, 229, 234));
        assert_eq!(joins[0].bgcolor(), vt100::Color::Rgb(59, 133, 134));
        assert_eq!(joins.last().unwrap().bgcolor(), vt100::Color::Default);
    }
    h.enter(
        "label() { printf 'folder-%s' '%1~'; }; PS1='%F{cyan}$(label)%f [%?]> '; cd src; false",
    );
    // A long Git branch can wrap the preceding command onto a row starting with 'f'.
    h.wait_for_screen("cyan folder-src [1]> prompt", |screen| {
        screen
            .rows(0, screen.size().1)
            .enumerate()
            .any(|(row, line)| {
                line.starts_with("folder-src [1]>")
                    && matches!(
                        screen.cell(row as u16, 0).unwrap().fgcolor(),
                        vt100::Color::Idx(6 | 14)
                    )
            })
    });
    assert_eq!(
        h.terminal.lock().unwrap().reported_directory(),
        Some(env::current_dir().unwrap().join("src").as_path())
    );
    assert_eq!(
        h.terminal.lock().unwrap().take_title().as_deref(),
        Some("src")
    );
    // Edit in the middle of a line following a colored prompt.
    h.session.write(b"echo ac\x1b[Db\r".to_vec()).unwrap();
    h.wait_for("\nabc\nfolder-src [0]>");
    // The terminal's word actions send Alt+Left and Alt+Right to the editor.
    h.session
        .write(b"echo alpha bravo charlie\x1b[1;3D\x1b[1;3DX\x1b[1;3CY\r".to_vec())
        .unwrap();
    h.wait_for("\nalpha XbravoY charlie\nfolder-src [0]>");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_late_git_redraw_reflows_multiline_input_and_preserves_cursor() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join(".git")).unwrap();
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::create_dir(root.join("winsh")).unwrap();
    std::fs::write(
        root.join("winsh/winshrc"),
        r#"cd "$APPDATA"
PATH="$APPDATA;$PATH"
label() { winsh_prompt_info; printf '%s' "$prompt_branch$prompt_git_changes$prompt_git_tracking"; }
setopt PROMPT_SUBST
PROMPT='%F{cyan}$(label)%f> '
"#,
    )
    .unwrap();
    // Hold the probe until the history entry is on screen with the cursor
    // inside its second line. The new counts push the first line over 160.
    std::fs::write(root.join("git.cmd"), r#"@echo off
powershell.exe -NoProfile -Command "for ($i=0; $i -lt 200 -and !(Test-Path release); $i++) { Start-Sleep -Milliseconds 50 }; [Console]::Write('1 MM file'+[char]0+'? other')"
"#).unwrap();
    let history = root.join("history");
    let first = format!("echo '{}", "a".repeat(143));
    std::fs::write(&history, format!("#V2\n{first}\\nend'\n")).unwrap();
    let h = Harness::shell_with_profile(&history, root);
    h.wait_for("main …>");
    h.session.write(b"\x1b[A\x1b[D\x1b[D".to_vec()).unwrap();
    h.wait_for_screen("cursor inside end", |screen| {
        screen.contents().contains("end'") && screen.cursor_position().1 == 2
    });
    let row = h.terminal.lock().unwrap().screen().cursor_position().0;
    std::fs::write(root.join("release"), "").unwrap();
    h.wait_for_screen("reflowed Git prompt", |screen| {
        screen.cursor_position() == (row + 1, 2)
            && screen
                .contents()
                .lines()
                .map(str::trim_end)
                .collect::<String>()
                .contains(&format!("main +1 !1 ?1> {first}end'"))
            && !screen.contents().contains("…")
    });
    h.session.write(b"X\r".to_vec()).unwrap();
    h.wait_for("enXd'");
    h.wait_for("\nenXd\n");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_prompt_uses_one_edit_for_plain_clipboard_text_only() {
    let h = Harness::shell(Path::new(""));
    let text = "wrapped text ".repeat(80);
    assert_eq!(h.session.clipboard_input(&text, PasteMode::Win32), b"\x16");
    assert_eq!(
        h.session.clipboard_input("a\r\nb", PasteMode::Win32),
        b"a\rb"
    );
    assert_eq!(h.session.clipboard_input("", PasteMode::Win32), b"");
    assert_eq!(
        h.session.clipboard_input("abc", PasteMode::Bracketed),
        b"\x1b[200~abc\x1b[201~"
    );
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires Node.js and cargo build --workspace in the same target directory"]
fn winsh_pasted_readline_text_redraws_once_after_editing() {
    let h = Harness::shell(Path::new(""));
    h.enter(concat!(
        "node -e \"",
        "const input = require('node:readline').createInterface({",
        "input: process.stdin, output: process.stdout, terminal: false}); ",
        "input.question('Description: ', text => {input.close(); ",
        "console.log(text === 'abcdefgh'.repeat(60) + '!' ",
        "? 'accepted once' : 'unexpected answer');});\""
    ));
    h.wait_for("\nDescription:");
    let notes = "abcdefgh".repeat(60);
    let paste = h.session.clipboard_input(
        &format!("{notes}x"),
        h.terminal.lock().unwrap().paste_mode(),
    );
    assert_eq!(paste, format!("{notes}x").as_bytes());
    h.session.write(paste).unwrap();
    h.wait_for("ghx");
    h.session.write(b"\x7f!".to_vec()).unwrap();
    h.wait_for("gh!");
    let screen = h.contents().replace('\n', "");
    let (_, description) = screen.rsplit_once("Description: ").unwrap();
    assert_eq!(description.trim_end(), format!("{notes}!"));
    h.enter("");
    h.wait_for("\naccepted once");
    wait_for_prompt(&h);
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires Node.js, Vim and cargo build --workspace in the same target directory"]
fn winsh_pasted_release_description_preserves_markdown() {
    let h = Harness::shell(Path::new(""));
    h.session.resize(30, 100);
    h.wait_for_screen("100 columns", |screen| screen.size() == (30, 100));
    // Only load the questions. The release entry point performs real Git operations.
    h.enter(concat!(
        "node --input-type=module -e \"",
        "import { prompt } from '../../scripts/release-prompt.mjs'; ",
        "const {version, notes} = await prompt('0.1.0'); ",
        "const item = '• First — ' + 'wrapped text '.repeat(16) + 'end\\n  detail\\n\\n'; ",
        "console.log(version === '0.1.1' && notes === '## Changes\\n\\n' + item.repeat(5) + '### Fixes' ",
        "? 'accepted once' : JSON.stringify(notes));\""
    ));
    h.wait_for("Release version");
    h.enter("0.1.1");
    h.wait_for("INSERT");
    let item = format!(
        "• First — {}end\r\n  detail\r\n\r\n",
        "wrapped text ".repeat(16)
    );
    let notes = format!("## Changes\r\n\r\n{}### Fixes", item.repeat(5));
    // Copy from a wider TUI that repaints full rows, including blank cells.
    let mut source = Terminal::new(30, 104);
    for line in notes.lines() {
        let width = line.chars().count().max(1).next_multiple_of(104);
        source.process(format!("{line:width$}").as_bytes());
    }
    source.select((0, 0), (27, 9));
    let copied = source.copy_contents();
    assert_eq!(copied, notes.replace("\r\n", "\n"));
    let mode = h.terminal.lock().unwrap().paste_mode();
    h.session
        .write(
            h.session
                .clipboard_input(&copied.replace('\n', "\r\n"), mode),
        )
        .unwrap();
    h.wait_for("### Fixes");
    {
        let mut terminal = h.terminal.lock().unwrap();
        let screen = terminal.screen();
        for row in [2, 7, 12, 17, 22] {
            assert_eq!(screen.cell(row, 0).unwrap().contents(), "•");
            assert_eq!(screen.cell(row + 3, 2).unwrap().contents(), "d");
        }
        assert_eq!(screen.cell(27, 0).unwrap().contents(), "#");
        terminal.select((27, 9), (0, 0));
        assert_eq!(terminal.copy_contents(), copied);
    }
    // After native key events, send a physical Escape press and release too.
    h.session
        .write(b"\x1b[27;1;27;1;0;1_\x1b[27;1;27;0;0;1_".to_vec())
        .unwrap();
    h.wait_for_screen("normal mode", |screen| {
        !screen.contents().contains("INSERT")
    });
    h.enter(":wq");
    h.wait_for("\naccepted once");
    wait_for_prompt(&h);
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires Node.js, Vim and cargo build --workspace in the same target directory"]
fn winsh_release_prompt_cancels_on_empty_or_aborted_notes() {
    for (text, command) in [("   ", ":wq"), ("draft", ":cq")] {
        let h = Harness::shell(Path::new(""));
        h.enter(concat!(
            "node --input-type=module -e \"",
            "import { prompt } from '../../scripts/release-prompt.mjs'; ",
            "await prompt('0.1.0').catch(error => console.log(error.message));\""
        ));
        h.wait_for("Release version");
        h.enter("0.1.1");
        h.wait_for("INSERT");
        h.session.write(text.as_bytes().to_vec()).unwrap();
        h.session.write(vec![0x1b]).unwrap();
        h.wait_for_screen("normal mode", |screen| {
            !screen.contents().contains("INSERT")
        });
        h.enter(command);
        h.wait_for("Release cancelled.");
        wait_for_prompt(&h);
        h.enter("exit 0");
        h.wait_for_exit(0);
    }
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_shift_arrows_select_and_edit_prompt_text() {
    let h = Harness::shell(Path::new(""));
    h.session
        .write("echo café-x tail".as_bytes().to_vec())
        .unwrap();
    h.wait_for("café-x tail");
    // Start between é and -, select left one grapheme, then reverse past the anchor.
    h.session
        .write(b"\x1b[1;3D\x1b[1;3D\x1b[D\x1b[1;2D".to_vec())
        .unwrap();
    let selected = |screen: &vt100::Screen| {
        let row = screen.cursor_position().0;
        (0..screen.size().1)
            .filter_map(|col| screen.cell(row, col))
            .filter(|cell| cell.inverse())
            .map(|cell| cell.contents())
            .collect::<String>()
    };
    h.wait_for_screen("highlighted é", |screen| selected(screen) == "é");
    h.session.write(b"\x1b[1;2C\x1b[1;4C".to_vec()).unwrap();
    h.wait_for_screen("highlighted -x", |screen| selected(screen) == "-x");
    h.session.write(b"!\r".to_vec()).unwrap();
    h.wait_for("\ncafé! tail\n");
    // Physical Shift+Alt+Left selects only the last word. Delete removes it.
    h.session
        .write(b"echo one two\x1b[37;75;0;1;274;1_\x1b[37;75;0;0;274;1_".to_vec())
        .unwrap();
    h.wait_for_screen("highlighted two", |screen| selected(screen) == "two");
    h.session.write(b"\x1b[3~done\r".to_vec()).unwrap();
    h.wait_for("\none done\n");
    // Collapse to the left edge, then select twice toward the right and backspace.
    h.session
        .write(b"echo abcdef\x1b[1;4D\x1b[D\x1b[1;2C\x1b[1;2C\x7f\r".to_vec())
        .unwrap();
    h.wait_for("\ncdef\n");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_interactive_powershell_fallback() {
    let h = Harness::shell(Path::new(""));
    h.enter("type IrM");
    h.wait_for("IrM is PowerShell Invoke-RestMethod");
    h.enter("Write-Output '6000 + 543' | iex");
    h.wait_for("6543");
    h.enter("set +o powershell; iex");
    h.wait_for("iex: command not found");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_interactive_smoke() {
    let harness = Harness::shell(Path::new(""));

    // Cancel an unfinished quoted command, then run a native foreground child.
    harness.enter("pwd 'unfinished");
    harness.wait_for("\n>");
    // A painted prompt can precede the next console read. Wait for input echo
    // before sending Ctrl+C so this exercises an active multiline read.
    harness.session.write(b"pending-input".to_vec()).unwrap();
    harness.wait_for("> pending-input");
    // A physical Ctrl+C in native keyboard mode must still cancel the editor.
    harness
        .session
        .write(b"\x1b[67;46;3;1;8;1_\x1b[67;46;3;0;8;1_".to_vec())
        .unwrap();
    wait_for_prompt(&harness);
    harness.enter(r#"trap 'echo trapped-"interrupt"' INT"#);
    harness.enter(r#"powershell.exe -NoLogo -NoProfile -Command 'Write-Output ("foreground-" + "ready"); Start-Sleep 60'"#);
    harness.wait_for("foreground-ready");
    harness
        .session
        .write(b"\x1b[67;46;3;1;8;1_\x1b[67;46;3;0;8;1_".to_vec())
        .unwrap();
    harness.wait_for("trapped-interrupt");
    wait_for_prompt(&harness);
    harness.enter("trap - INT");
    harness.enter(
        r#"powershell.exe -NoLogo -NoProfile -Command 'Write-Output ("after-" + "interrupt")'"#,
    );
    harness.wait_for("after-interrupt");
    // Interrupt both native pipeline stages, then verify another command runs.
    harness.enter(concat!(
        r#"powershell.exe -NoLogo -NoProfile -Command 'Write-Output ("pipeline-" + "ready"); Start-Sleep 60'"#,
        " | powershell.exe -NoLogo -NoProfile -Command ",
        "'while ($null -ne ($line = [Console]::ReadLine())) { [Console]::WriteLine($line) }'",
    ));
    harness.wait_for("pipeline-ready");
    harness.session.write(vec![3]).unwrap();
    wait_for_prompt(&harness);
    harness.enter(r#"powershell.exe -NoLogo -NoProfile -Command 'Write-Output ("after-pipeline-" + "interrupt")'"#);
    harness.wait_for("after-pipeline-interrupt");
    for line in [
        "check() {",
        "for label in language; do",
        r#"printf '%s-%s\n' "$label" "$1""#,
        "done",
        "}",
        "check passed",
    ] {
        harness.enter(line);
    }
    harness.wait_for("language-passed");
    for line in [
        "case ready in",
        "r*) cat <<DOC",
        "interactive-$((4+5))",
        "DOC",
        ";;",
        "esac",
    ] {
        harness.enter(line);
    }
    harness.wait_for("\ninteractive-9");
    harness.enter("PATH='' ls -d . | cat | grep -nF .");
    harness.wait_for("1:.");
    harness.enter(r"printf 'ok\nError from pipeline\n' | cat | grep -in '^error'");
    harness.wait_for("2:Error from pipeline");
    harness.enter("grep -n needle");
    harness.enter("needle from console");
    harness.wait_for("1:needle from console");
    harness.session.write(vec![3]).unwrap();
    wait_for_prompt(&harness);
    harness.enter(r#"printf 'utility-status-%s\n' "$?""#);
    harness.wait_for("utility-status-130");
    harness.enter("exit 42");
    harness.wait_for_exit(42);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_file_operations_round_trip_in_the_terminal() {
    let work = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
        .unwrap()
        .join(format!(
            "terminal-files-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir(&work).unwrap();
    let h = Harness::shell(Path::new(""));
    h.enter(&format!(
        "cd '{}' && export PATH='' && echo cwd-ready",
        work.to_str().unwrap().replace('\'', "'\\''")
    ));
    h.wait_for("\ncwd-ready");
    h.enter(
        "mkdir -p 'project/src' && touch 'project/src/notes' && echo shipped >project/src/notes",
    );
    h.enter("cp -r project copy && mv copy/src/notes copy/done && grep -rn shipped copy");
    h.wait_for("\ncopy/done:1:shipped");
    h.enter("rm -r project copy && echo cleaned-up");
    h.wait_for("\ncleaned-up");
    h.enter("exit");
    h.wait_for_exit(0);
    std::fs::remove_dir(work).unwrap(); // Both directory trees must be gone.
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_follows_appended_and_truncated_logs_and_interrupts_utilities() {
    use std::io::Write;
    let work = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let path = std::path::absolute(work.path().join("test log")).unwrap();
    std::fs::write(&path, "first\ninitial-record\n").unwrap();
    let h = Harness::shell(Path::new(""));
    h.enter(&format!(
        "tail -fn1 '{}'",
        path.display().to_string().replace('\'', "'\\''")
    ));
    h.wait_for("\ninitial-record");
    assert!(!h.contents().contains("\nfirst"));
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"new-record\r\n")
        .unwrap();
    h.wait_for("\nnew-record");
    std::fs::write(&path, "reset\n").unwrap();
    h.wait_for("\nreset");
    h.session.write(vec![3]).unwrap();
    wait_for_prompt(&h);
    h.enter("echo tail-status-$?");
    h.wait_for("\ntail-status-130");
    h.enter("sleep 30 &");
    h.wait_for("] ");
    h.enter("kill $!; wait $!; echo sleep-status-$?");
    h.wait_for("\nsleep-status-143");
    h.enter("head -n 1");
    h.enter("read-from-console");
    h.wait_for("\nread-from-console");
    wait_for_prompt(&h);
    h.enter("exit");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_controls_foreground_and_background_jobs() {
    let h = Harness::shell(Path::new(""));
    h.enter(r#"powershell.exe -NoLogo -NoProfile -Command 'Write-Output ("job-" + "ready"); Start-Sleep 60' | cat"#);
    h.wait_for("\njob-ready");
    h.session.write(vec![26]).unwrap();
    h.wait_for("[1] Stopped");
    wait_for_prompt(&h);
    h.enter("bg %1");
    h.wait_for("[1] Running");
    h.enter("grep -n needle &");
    h.wait_for("[2] ");
    h.enter("echo prompt-still-works");
    h.wait_for("\nprompt-still-works");
    h.enter("fg %2");
    h.enter("needle from foreground");
    h.wait_for("1:needle from foreground");
    h.session.write(vec![3]).unwrap();
    wait_for_prompt(&h);
    h.enter("echo interrupt-$?; jobs %+ | grep -q Running && echo survivor-$?");
    h.wait_for("\ninterrupt-130");
    h.wait_for("\nsurvivor-0");
    h.enter("! true | false && echo negation-works");
    h.wait_for("\nnegation-works");
    h.enter("stop %1; kill %1; wait %1; echo killed-$?");
    h.wait_for("\nkilled-143");
    h.enter("cat -n");
    h.enter("reader-ready");
    h.wait_for("1  reader-ready");
    h.session.write(vec![26]).unwrap();
    h.wait_for("[3] Stopped");
    h.enter("bg; echo reader-in-background");
    h.wait_for("\nreader-in-background");
    h.enter("fg; echo reader-exited-$?");
    h.enter("reader-resumed");
    h.wait_for("2  reader-resumed");
    h.session.write(vec![4]).unwrap();
    h.wait_for("\nreader-exited-0");
    h.enter("exit 0");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_shift_enter_edits_a_second_line_before_execution() {
    let h = Harness::shell(Path::new(""));
    // Simulate an interrupted VT app that left nested keyboard modes active.
    h.terminal.lock().unwrap().process(b"\x1b[>5u\x1b[>31u");
    h.enter("echo returning-to-prompt");
    h.wait_for("\nreturning-to-prompt");
    wait_for_prompt(&h);
    assert_eq!(h.terminal.lock().unwrap().kitty_keyboard_flags(), 0);
    h.session
        .write(b"echo first-part\x1b[13;28;13;1;16;1_echo second-part".to_vec())
        .unwrap();
    h.wait_for("echo second-part");
    assert!(!h.contents().contains("\nfirst-part"));
    h.session.write(vec![b'\r']).unwrap();
    h.wait_for("\nfirst-part\nsecond-part");
    h.enter("exit");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_tab_completes_at_the_prompt() {
    let work = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    std::fs::write(work.path().join("session notes.txt"), "").unwrap();
    let harness = Harness::shell(Path::new(""));
    // Keep both command and filename candidates independent of the host and checkout.
    let dir = work.path().display().to_string().replace('\'', "'\\''");
    harness.enter(&format!("export PATH=''; cd '{dir}' && echo cwd-ready"));
    harness.wait_for("\ncwd-ready");
    harness.enter("pri\t'%s\\n' command-completed");
    harness.wait_for("\ncommand-completed");
    harness.enter("echo input-prefix | gre\tinput");
    harness.wait_for("\ninput-prefix");
    harness.enter("echo 'sess\t");
    harness.wait_for("\nsession notes.txt");
    harness.enter("complete_one() { echo first-result; }; complete_two() { echo second-result; }");
    harness.session.write(b"comple\t\t".to_vec()).unwrap();
    harness.wait_for("\ncomplete_one");
    harness.enter("tw\t");
    harness.wait_for("\nsecond-result");
    harness.enter("exit");
    harness.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_previews_and_accepts_the_latest_matching_history_entry() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let history = tmp.path().join("history");
    let seed = Harness::shell(&history);
    seed.enter("echo café-older");
    seed.enter("echo café-latest");
    seed.enter("exit");
    seed.wait_for_exit(0);

    let h = Harness::shell(&history);
    // Insert a missing letter, then move to the end of the corrected prefix.
    h.session
        .write("echo caé\x1b[Df\x1b[C".as_bytes().to_vec())
        .unwrap();
    h.wait_for_screen("gray suggestion after café", |screen| {
        let (row, col) = screen.cursor_position();
        col > 0
            && screen.cell(row, col - 1).is_some_and(|cell| {
                cell.contents() == "é" && cell.fgcolor() != vt100::Color::Idx(8)
            })
            && screen
                .cell(row, col)
                .is_some_and(|cell| cell.fgcolor() == vt100::Color::Idx(8))
            && screen
                .contents_between(row, col, row, screen.size().1)
                .trim_end_matches(' ')
                == "-latest"
    });
    h.enter("\x1b[C!");
    h.wait_for("\ncafé-latest!");

    // Right inside the typed prefix moves one character. Enter submits only the draft.
    h.enter("echo café\x1b[D\x1b[C?");
    h.wait_for("\ncafé?");
    h.enter("echo caf");
    h.wait_for("\ncaf\n");
    h.enter("exit");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_reloads_the_autosuggestions_setting_at_the_next_prompt() {
    let profile = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = profile.path().join("winsh");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("winshrc"), "PROMPT='%d $ '\n").unwrap();
    let settings = dir.join("settings.json");
    std::fs::write(&settings, r#"{"shell":{"autosuggestions":false}}"#).unwrap();
    let h = Harness::shell_with_profile(Path::new(""), profile.path());
    wait_for_prompt(&h);
    h.enter("echo colorful");
    h.wait_for("\ncolorful");
    h.session.write(b"echo col".to_vec()).unwrap();
    h.wait_for_screen("typed prefix without suggestion", |screen| {
        screen
            .contents()
            .trim_end_matches(' ')
            .ends_with("$ echo col")
    });
    std::fs::write(settings, r#"{"shell":{"autosuggestions":true}}"#).unwrap();
    h.enter("\x1b[C!");
    h.wait_for("\ncol!");
    h.enter("echo colo\x1b[C!");
    h.wait_for("\ncolorful!");
    h.enter("exit");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_suggests_multiline_history_at_both_prompts() {
    let h = Harness::shell(Path::new(""));
    h.enter("echo 'first line");
    h.enter("second line'");
    h.wait_for("\nfirst line\nsecond line");

    h.enter("echo 'fir\x1b[C accepted");
    h.wait_for("\nfirst line\nsecond line accepted");
    h.enter("echo 'first line");
    h.enter("sec\x1b[C again");
    h.wait_for("\nfirst line\nsecond line accepted again");
    h.enter("exit");
    h.wait_for_exit(0);
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_history_privacy_recall_and_clear_across_tabs() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let path = tmp.path().join("history");
    let h = Harness::shell(&path);
    h.enter("echo public-entry");
    h.wait_for("\npublic-entry");
    h.enter(" echo skipped-entry");
    h.wait_for("\nskipped-entry");
    h.enter(" echo 'private-first");
    h.wait_for("\n>");
    h.enter("private-last'");
    h.wait_for("\nprivate-first\nprivate-last");
    h.enter("\x1b[A-again");
    h.wait_for("\npublic-entry-again");
    h.enter(" history | grep public");
    h.wait_for("2  echo public-entry-again");
    wait_for_prompt(&h);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("skipped") && !saved.contains("private"));
    assert!(!saved.contains("history |"));

    let other = Harness::shell(&path);
    h.enter("history -c && echo cleared");
    h.wait_for("\ncleared");
    wait_for_prompt(&h);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    // With an empty editor, Up leaves the current draft untouched.
    h.enter(" echo after-clear\x1b[A");
    h.wait_for("\nafter-clear");
    other.enter("echo new-entry");
    other.wait_for("\nnew-entry");
    let fresh = Harness::shell(&path);
    fresh.enter(" history");
    fresh.wait_for("1  echo new-entry");
    wait_for_prompt(&fresh);
    assert!(!fresh.contents().contains("public-entry"));
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("public-entry") && !saved.contains("cleared"));
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_clear_and_cls_erase_the_visible_screen() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let h = Harness::shell(&tmp.path().join("history"));
    for name in ["clear", "cls"] {
        h.enter("echo marker-before");
        h.wait_for("\nmarker-before");
        h.enter(&format!("{name}; echo marker-after"));
        h.wait_for_screen("cleared screen", |screen| {
            let contents = screen.contents();
            contents.starts_with("marker-after") && !contents.contains("marker-before")
        });
        wait_for_prompt(&h);
    }
}

#[test]
#[ignore = "requires cargo build --workspace in the same target directory"]
fn winsh_history_survives_restarts() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::path::absolute(env!("CARGO_TARGET_TMPDIR"))
        .unwrap()
        .join(format!("history-{}-{nonce}", std::process::id()));
    let first = Harness::shell(&path);
    let second = Harness::shell(&path);
    first.enter("echo 'from");
    first.wait_for("\n>");
    first.enter("first'");
    first.wait_for("\nfrom\nfirst");
    second.enter("echo saved");
    second.wait_for("\nsaved");
    second.enter("echo 'discarded");
    second.wait_for("\n>");
    second.session.write(vec![3]).unwrap();
    wait_for_prompt(&second);
    // Closing the window can kill winsh without giving it a graceful exit.
    drop(first);
    drop(second);

    let fresh = Harness::shell(&path);
    fresh.session.write(b"echo draft\x1b[A".to_vec()).unwrap();
    fresh.wait_for("$ echo saved");
    fresh.session.write(b"\x1b[B".to_vec()).unwrap();
    fresh.wait_for("$ echo draft");
    fresh.session.write(b"\x1b[A again\r".to_vec()).unwrap();
    fresh.wait_for("\nsaved again");
    // Recall the original multiline entry and execute it in the new shell.
    fresh
        .session
        .write(b"\x1b[A\x1b[A\x1b[A\r".to_vec())
        .unwrap();
    fresh.wait_for("\nfrom\nfirst");
    fresh
        .session
        .write(b"echo eof-buffer\x1a".to_vec())
        .unwrap();
    fresh.wait_for("\neof-buffer");
    wait_for_prompt(&fresh);
    fresh.session.write(vec![26]).unwrap();
    fresh.wait_for_exit(0);
    drop(fresh);
    let history = std::fs::read_to_string(&path).unwrap();
    assert!(!history.contains("discarded"));
    std::fs::remove_file(path).unwrap();
}

fn wait_for_prompt(harness: &Harness) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let prompt = format!("{} $", env::current_dir().unwrap().display());
    // The terminal can trim trailing blank cells and scroll old prompts off screen.
    while !harness.contents().trim_end().ends_with(&prompt) {
        assert!(
            Instant::now() < deadline,
            "waiting for {prompt:?}; screen: {}",
            harness.contents()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

// The integration-test executable doubles as its own native console fixture.
// These two entries run only in the child process, never in the normal suite.
#[test]
#[ignore = "subprocess fixture, launched by the ConPTY integration tests"]
fn fixture() {
    assert!(io::stdin().is_terminal());
    assert!(io::stdout().is_terminal());
    print_size();
    println!("READY");
    io::stdout().flush().unwrap();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        match line.as_str() {
            "quit" => break,
            "size" => print_size(),
            "spawn-detached" => {
                let mut child = Command::new(env::current_exe().unwrap())
                    .args(["--ignored", "--exact", "descendant_fixture", "--nocapture"])
                    .creation_flags(CREATE_BREAKAWAY_FROM_JOB | DETACHED_PROCESS)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                println!("DETACHED={} DETACHED-READY", child.id());
                io::stdout().flush().unwrap();
                let _ = child.wait();
            }
            "spawn" => {
                let mut child = Command::new(env::current_exe().unwrap())
                    .args(["--ignored", "--exact", "descendant_fixture", "--nocapture"])
                    .spawn()
                    .unwrap();
                let _ = child.wait();
            }
            _ => println!("RECEIVED={line}"),
        }
        io::stdout().flush().unwrap();
    }
}

fn print_size() {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: this fixture is attached to ConPTY; valid borrowed console handle
    // and initialized output structure.
    assert_ne!(
        unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) },
        0
    );
    println!(
        "SIZE={}x{}",
        info.dwSize.X,
        info.srWindow.Bottom - info.srWindow.Top + 1
    );
}

#[test]
#[ignore = "subprocess fixture, launched by the descendant-cleanup test"]
fn descendant_fixture() {
    println!("DESCENDANT={}", std::process::id());
    io::stdout().flush().unwrap();
    thread::sleep(Duration::from_secs(60));
}
