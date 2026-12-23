//! Opt-in sign-in scripts. Only entries in startup.json are candidates.
//! Keep the approved text for review, never execute it as a fallback.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{Shell, ShellIo, exec, platform};

mod registration;
mod runner;

use registration::Registration;

const DEFAULT_FILE: &str = r"startup\startup.sh";
const HELP: &str = "\
Usage: startup [list]
       startup edit|enable|disable|review|remove|run|log [NAME]
       startup add [FILE.sh]    Without a path, name a new script and edit it in Vim
       startup disable --all
Omit NAME for the default script. See man startup for approval and logging.
";
const TEMPLATE: &str = "\
# Runs at Windows sign-in only after you approve it with startup enable.
# Start in your user profile. Use absolute paths or cd first.
# printf 'Hello from winsh!\\n'
# cd ~/projects/dashboard && npm run dev
";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    enabled: bool,
    sha256: String,
    approved: String,
}
type Scripts = BTreeMap<String, Entry>;

fn digest(source: &str) -> String {
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

fn read_script(path: &Path) -> io::Result<String> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular script file"));
    }
    const LIMIT: u64 = 1024 * 1024;
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT || text.contains('\0') {
        return Err(io::Error::other(
            "expected a UTF-8 script up to 1 MiB without NUL bytes",
        ));
    }
    Ok(text)
}

impl Entry {
    fn checked(&self) -> io::Result<String> {
        let source = read_script(&self.path)?;
        if digest(&source) != self.sha256 || source != self.approved {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "modified, use startup review",
            ));
        }
        Ok(source)
    }
    fn state(&self) -> &'static str {
        if !self.enabled {
            return "disabled";
        }
        match self.checked() {
            Ok(_) => "enabled",
            Err(e) if e.kind() == io::ErrorKind::NotFound => "missing",
            Err(e) if e.kind() == io::ErrorKind::InvalidData => "modified",
            Err(_) => "unreadable",
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name.trim() == name
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "._- ".contains(c))
        && name != "."
        && name != ".."
}

fn load(dir: &Path) -> io::Result<Scripts> {
    let bytes = match fs::read(dir.join("startup.json")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Scripts::new()),
        result => result?,
    };
    let scripts: Scripts = serde_json::from_slice(&bytes)
        .map_err(|e| io::Error::other(format!("invalid startup.json: {e}")))?;
    for (name, entry) in &scripts {
        if !valid_name(name) || !entry.path.is_absolute() || digest(&entry.approved) != entry.sha256
        {
            return Err(io::Error::other("invalid startup.json entry"));
        }
    }
    Ok(scripts)
}

fn lock(path: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(path)
}

fn save(dir: &Path, scripts: &Scripts) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut temp, scripts)?;
    temp.as_file().sync_all()?;
    temp.persist(dir.join("startup.json"))?;
    Ok(())
}

fn commit(
    dir: &Path,
    before: &Scripts,
    after: &Scripts,
    approving: bool,
    register: &dyn Fn(bool) -> io::Result<bool>,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let _guard = lock(&dir.join("startup.lock"))?;
    if load(dir)? != *before {
        return Err(io::Error::other(
            "startup settings changed during review, try again",
        ));
    }
    // Disable in the manifest first. Even if Windows refuses cleanup, a
    // stale launcher cannot execute a disabled script.
    let enabled = after.values().any(|s| s.enabled);
    let installed = approving && register(true)?;
    if let Err(e) = save(dir, after) {
        if installed {
            register(false)?;
        }
        return Err(e);
    }
    if !enabled {
        register(false)?;
    }
    Ok(())
}

fn display_text(source: &str) -> String {
    let mut out = String::new();
    for c in source.chars() {
        if (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

fn show_review(
    io: &mut ShellIo,
    name: &str,
    path: &Path,
    old: Option<&Entry>,
    source: &str,
) -> io::Result<()> {
    io.out(format_args!(
        "Script {name}  {}\n",
        display_text(&path.to_string_lossy())
    ))?;
    if let Some(old) = old.filter(|s| s.approved != source) {
        io.out(format_args!(
            "--- Previously approved\n{}\n",
            display_text(&old.approved.replace("\r\n", "\n"))
        ))?;
    }
    io.out(format_args!(
        "+++ Current script\n{}\n",
        display_text(&source.replace("\r\n", "\n"))
    ))
}

fn prompt(io: &mut ShellIo, message: &str) -> io::Result<String> {
    if !io.inherits_console_input() || !io.is_terminal(1) {
        return Err(io::Error::other("startup requires an interactive terminal"));
    }
    io.out(format_args!("{message}"))?;
    io.output().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

fn confirm(io: &mut ShellIo, name: &str) -> io::Result<bool> {
    let action = match registration::status()? {
        Registration::Current => "Run",
        Registration::Missing => "Enable startup scripts and run",
        Registration::Legacy => "Repair the sign-in launcher and run",
    };
    let answer = prompt(
        io,
        &format!("{action} {name} as your user at Windows sign-in? [y/N] "),
    )?;
    Ok(matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes"))
}

fn new_script_path(dir: &Path, filename: &str) -> io::Result<PathBuf> {
    let stem = if filename.to_ascii_lowercase().ends_with(".sh") {
        &filename[..filename.len() - 3]
    } else {
        filename
    };
    // Validate before joining so a drive, path separator or alternate data
    // stream can never redirect the editor outside the scripts folder.
    if !valid_name(stem) || stem.ends_with('.') || stem.eq_ignore_ascii_case("startup") {
        return Err(io::Error::other(
            "choose a new script name without a path (startup.sh is reserved)",
        ));
    }
    let device = stem
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            device
                .strip_prefix("COM")
                .or_else(|| device.strip_prefix("LPT")),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
    {
        return Err(io::Error::other("reserved Windows device name"));
    }
    let path = dir.join("startup").join(format!("{stem}.sh"));
    match fs::symlink_metadata(&path) {
        Ok(_) => Err(io::Error::other(format!(
            "{} already exists. Use startup add with its path to review it.",
            path.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(e) => Err(e),
    }
}

fn create_in_vim(shell: &Shell, path: &Path) -> io::Result<bool> {
    let vim = exec::resolve(shell, "vim.exe".as_ref())
        .map_err(|e| io::Error::other(format!("cannot find vim.exe on PATH: {e}")))?;
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder)?;
    // Let Vim create the file on write so :q! leaves no placeholder.
    let status = Command::new(vim)
        .env_clear()
        .envs(shell.environment.iter().cloned())
        .current_dir(folder)
        .arg("--")
        .arg(path)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("Vim exited with {status}")));
    }
    path.try_exists()
}

fn edit(shell: &Shell, path: &Path) -> io::Result<()> {
    let editor = shell
        .var("VISUAL")
        .or_else(|| shell.var("EDITOR"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "notepad.exe".as_ref());
    let status = Command::new(exec::resolve(shell, editor)?)
        .arg(path)
        .current_dir(shell.cwd())
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("editor exited with {status}")));
    }
    Ok(())
}

pub(crate) fn run(shell: &Shell, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    match manage(shell, args, io, confirm, &registration::set) {
        Ok(status) => Ok(status),
        Err(e) => {
            io.err(format_args!("winsh: startup: {e}\n"))?;
            Ok(1)
        }
    }
}

fn manage(
    shell: &Shell,
    args: &[OsString],
    io: &mut ShellIo,
    confirm: fn(&mut ShellIo, &str) -> io::Result<bool>,
    register: &dyn Fn(bool) -> io::Result<bool>,
) -> io::Result<i32> {
    let action = args.first().map_or(Some("list"), |a| a.to_str());
    let Some(action) = action.filter(|a| match *a {
        "list" | "-h" | "--help" => args.len() <= 1,
        "add" => args.len() <= 2,
        "edit" | "review" | "enable" | "disable" | "remove" | "run" | "log" => args.len() <= 2,
        _ => false,
    }) else {
        io.err(format_args!("{HELP}"))?;
        return Ok(2);
    };
    if matches!(action, "-h" | "--help") {
        io.out(format_args!("{HELP}"))?;
        return Ok(0);
    }
    let dir = shell
        .config_dir()
        .ok_or_else(|| io::Error::other("missing absolute APPDATA"))?;
    let default = dir.join(DEFAULT_FILE);
    let all = action == "disable" && args.get(1).is_some_and(|s| s == "--all");
    let before = match load(&dir) {
        Err(e) if all => {
            register(false)?;
            return Err(io::Error::other(format!(
                "removed sign-in launcher, cannot update settings: {e}"
            )));
        }
        other => other?,
    };
    if action == "list" {
        let launcher = match registration::status() {
            Ok(Registration::Current) => "registered".to_string(),
            Ok(Registration::Missing) => "off".to_string(),
            Ok(Registration::Legacy) => {
                "legacy path (use startup enable NAME to repair)".to_string()
            }
            Err(e) => format!("unavailable ({e})"),
        };
        io.out(format_args!(
            "Windows sign-in launcher: {launcher}\nDefault script: {}\n",
            default.display()
        ))?;
        if before.is_empty() {
            io.out(format_args!(
                "No registered scripts. Try startup edit, then startup enable.\n"
            ))?;
        }
        for (name, s) in &before {
            io.out(format_args!(
                "{name:<18} {:<12} {}  {}\n",
                s.state(),
                runner::last(&dir, name),
                s.path.display()
            ))?;
        }
        return Ok(0);
    }
    let mut scripts = before.clone();
    if all {
        for s in scripts.values_mut() {
            s.enabled = false;
        }
        commit(&dir, &before, &scripts, false, register)?;
        io.out(format_args!("Disabled all sign-in scripts.\n"))?;
        return Ok(0);
    }
    let creating = action == "add" && args.len() == 1;
    let (name, added) = if action == "add" {
        let path = if creating {
            let filename = prompt(io, "Script filename (.sh optional, Enter to cancel): ")?;
            if filename.is_empty() {
                return Ok(0);
            }
            new_script_path(&dir, &filename)?
        } else {
            platform::absolute(shell.cwd(), Path::new(&args[1]))?
        };
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("sh"))
        {
            return Err(io::Error::other("expected a .sh file"));
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if name == "default" || scripts.contains_key(&name) {
            return Err(io::Error::other(
                "script name reserved or already registered",
            ));
        }
        (name, Some(path))
    } else {
        (
            args.get(1)
                .map_or_else(|| "default".into(), |s| s.to_string_lossy().to_lowercase()),
            None,
        )
    };
    if !valid_name(&name) {
        return Err(io::Error::other(
            "use a script name with letters, digits, spaces, dots, underscores or hyphens",
        ));
    }
    let old = before.get(&name);
    let path = match (old, added) {
        (Some(s), _) => s.path.clone(),
        (_, Some(path)) => path,
        _ if name == "default" && matches!(action, "edit" | "enable" | "run" | "log") => default,
        _ => return Err(io::Error::other(format!("unknown script: {name}"))),
    };
    match action {
        "log" => return runner::log(&dir, &name, io),
        "run" => return runner::test(&dir, &name, io),
        "disable" => scripts.get_mut(&name).unwrap().enabled = false,
        "remove" => {
            scripts.remove(&name);
        }
        _ => {
            if creating && !create_in_vim(shell, &path)? {
                io.out(format_args!("No script saved. No settings changed.\n"))?;
                return Ok(0);
            }
            if action == "edit" {
                if old.is_none() {
                    fs::create_dir_all(path.parent().unwrap())?;
                    match File::create_new(&path) {
                        Ok(mut f) => f.write_all(TEMPLATE.as_bytes())?,
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                        Err(e) => return Err(e),
                    }
                }
                edit(shell, &path)?;
                if !old.is_some_and(|s| s.enabled) {
                    io.out(format_args!(
                        "To approve at sign-in, run startup enable {name}\n"
                    ))?;
                    return Ok(0);
                }
            }
            let source = read_script(&path)
                .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?;
            if action == "edit" && old.is_some_and(|s| s.approved == source) {
                return Ok(0);
            }
            if before.iter().any(|(n, s)| {
                n != &name && same_file::is_same_file(&s.path, &path).unwrap_or(false)
            }) {
                return Err(io::Error::other(
                    "file already registered under another name",
                ));
            }
            show_review(io, &name, &path, old, &source)?;
            if !confirm(io, &name)? {
                if creating {
                    io.out(format_args!("Saved without enabling. To review later, run startup add \"$APPDATA/winsh/startup/{}\"\n",path.file_name().unwrap().to_string_lossy()))?;
                    return Ok(0);
                }
                io.out(format_args!("Cancelled. No settings changed.\n"))?;
                return Ok(1);
            }
            scripts.insert(
                name.clone(),
                Entry {
                    path,
                    enabled: true,
                    sha256: digest(&source),
                    approved: source,
                },
            );
        }
    }
    commit(
        &dir,
        &before,
        &scripts,
        !matches!(action, "disable" | "remove"),
        register,
    )?;
    let state = scripts.get(&name).map_or("removed", Entry::state);
    io.out(format_args!("{name}: {state}\n"))?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn new_script_names_stay_in_the_scripts_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let expected = root.join("startup").join("Morning Job.sh");
        for name in ["Morning Job", "Morning Job.sh", "Morning Job.SH"] {
            assert_eq!(new_script_path(root, name).unwrap(), expected);
        }
        for invalid in [
            "../outside",
            r"..\outside.sh",
            r"C:\other.sh",
            "a:b",
            "NUL.sh",
            "COM1.txt",
            "startup.sh",
            ".sh",
        ] {
            assert!(new_script_path(root, invalid).is_err(), "{invalid}");
        }
        fs::create_dir(root.join("startup")).unwrap();
        fs::write(expected, "existing").unwrap();
        assert!(new_script_path(root, "Morning Job").is_err());
    }

    #[test]
    fn approval_review_and_master_switch() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let shell =
            Shell::with_environment(root.to_owned(), [("APPDATA".into(), root.into())]).unwrap();
        let dir = shell.config_dir().unwrap();
        let default = dir.join(DEFAULT_FILE);
        fs::create_dir_all(default.parent().unwrap()).unwrap();
        fs::write(&default, "echo default").unwrap();
        let path = root.join("Backup Job.sh");
        fs::write(&path, "echo first").unwrap();
        let output = root.join("out");
        let mut streams = ShellIo::inherited().with_stdout(File::create(&output).unwrap());
        let registered = Cell::new(false);
        let register = |enable| Ok(registered.replace(enable) != enable);
        let mut invoke = |args: &[&str], answer: bool| {
            let args: Vec<_> = args.iter().map(OsString::from).collect();
            manage(
                &shell,
                &args,
                &mut streams,
                if answer {
                    |_, _| Ok(true)
                } else {
                    |_, _| Ok(false)
                },
                &register,
            )
            .unwrap()
        };
        let add = &["add", "Backup Job.sh"];
        assert_eq!(invoke(add, false), 1);
        assert!(!registered.get());
        assert!(load(&dir).unwrap().is_empty());
        assert_eq!(invoke(add, true), 0);
        assert!(registered.get());
        assert_eq!(invoke(&["enable"], true), 0);
        fs::write(&path, "echo second").unwrap();
        let review = &["review", "backup job"];
        assert_eq!(invoke(review, false), 1);
        assert_eq!(load(&dir).unwrap()["backup job"].state(), "modified");
        let text = fs::read_to_string(output).unwrap();
        assert!(
            text.contains("--- Previously approved\necho first\n+++ Current script\necho second")
        );
        assert_eq!(invoke(review, true), 0);
        assert_eq!(
            load(&dir).unwrap()["backup job"].checked().unwrap(),
            "echo second"
        );
        invoke(&["disable", "backup job"], false);
        assert!(registered.get());
        invoke(&["disable", "--all"], false);
        assert!(!registered.get());
        assert!(load(&dir).unwrap().values().all(|e| !e.enabled));
        invoke(&["enable", "backup job"], true);
        assert!(registered.get());
        invoke(&["remove", "backup job"], false);
        assert!(!registered.get());
        assert!(path.exists());
        assert!(!load(&dir).unwrap().contains_key("backup job"));
    }

    #[test]
    fn invalid_settings_and_stale_reviews_fail_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let empty = Scripts::new();
        let mut changed = Scripts::new();
        let mut entry = Entry {
            path: dir.join("test.sh"),
            enabled: true,
            approved: "echo ok".into(),
            sha256: digest("echo ok"),
        };
        changed.insert("test".into(), entry.clone());
        save(dir, &changed).unwrap();
        assert!(commit(dir, &empty, &empty, true, &|_| panic!("stale review")).is_err());
        entry.sha256.clear();
        changed.insert("test".into(), entry);
        save(dir, &changed).unwrap();
        assert!(load(dir).is_err());
        assert!(!valid_name("../other"));
        assert!(!display_text("\x1b[2J").contains('\x1b'));
    }
}
