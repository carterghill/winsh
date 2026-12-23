//! Each script owns a separate process, working directory, job table and log.
use super::{display_text, load, lock, read_script, valid_name};
use crate::{Shell, ShellIo};
use chrono::Local;
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

fn output(dir: &Path, name: &str, ext: &str) -> PathBuf {
    dir.join("startup/logs")
        .join(format!("script-{name}.{ext}"))
}

pub(super) fn last(dir: &Path, name: &str) -> String {
    let Ok(mut status) = fs::read_to_string(output(dir, name, "status")) else {
        return "never run".into();
    };
    if status.ends_with("running") && lock(&output(dir, name, "lock")).is_ok() {
        status = status.replace("running", "interrupted");
    }
    display_text(&status)
}

pub(super) fn log(dir: &Path, name: &str, io: &mut ShellIo) -> io::Result<i32> {
    let mut file = File::open(output(dir, name, "log"))
        .map_err(|e| io::Error::other(format!("no log available for {name}: {e}")))?;
    io.out(format_args!("{name}: {}\n", last(dir, name)))?;
    const LIMIT: u64 = 64 * 1024;
    if file.metadata()?.len() > LIMIT {
        io.out(format_args!("Showing the last 64 KiB\n"))?;
        file.seek(SeekFrom::End(-(LIMIT as i64)))?;
    }
    let mut buf = Vec::new();
    file.take(LIMIT).read_to_end(&mut buf)?;
    io.out(format_args!(
        "{}\n",
        display_text(&String::from_utf8_lossy(&buf))
    ))?;
    Ok(0)
}

fn worker(dir: &Path, name: &str, manual: bool) -> io::Result<Command> {
    let home = env::var_os("USERPROFILE").ok_or_else(|| io::Error::other("missing USERPROFILE"))?;
    let mut command = Command::new(env::current_exe()?);
    command
        .arg(if manual {
            "--startup-test"
        } else {
            "--startup-worker"
        })
        .arg(name)
        .env("APPDATA", dir.parent().unwrap())
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !manual {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

pub(super) fn test(dir: &Path, name: &str, io: &mut ShellIo) -> io::Result<i32> {
    io.out(format_args!(
        "Running {name}. Use startup log {name} to check output.\n"
    ))?;
    // Keep the test in the caller's console so Ctrl+C reaches long-running
    // programs. Only script output goes to the log. Report worker errors here.
    let result = worker(dir, name, true)?.stderr(Stdio::piped()).output()?;
    if !result.stderr.is_empty() {
        io.err(format_args!("{}", String::from_utf8_lossy(&result.stderr)))?;
        return Ok(1);
    }
    log(dir, name, io)?;
    Ok(result.status.code().unwrap_or(1))
}

impl Shell {
    /// Internal entry point for the windowless launcher and isolated workers.
    #[doc(hidden)]
    pub fn run_startup(&mut self, name: Option<OsString>, manual: bool) -> io::Result<i32> {
        let dir = self
            .config_dir()
            .ok_or_else(|| io::Error::other("missing APPDATA"))?;
        let Some(name) = name else {
            let mut failed = false;
            for (name, entry) in load(&dir)? {
                if entry.enabled
                    && let Err(e) = worker(&dir, &name, false).and_then(|mut cmd| cmd.spawn())
                {
                    failed = true;
                    fs::create_dir_all(dir.join("startup/logs"))?;
                    fs::write(output(&dir, &name, "status"), format!("launch failed: {e}"))?;
                }
            }
            return Ok(i32::from(failed));
        };
        let name = name
            .to_str()
            .filter(|n| valid_name(n))
            .ok_or_else(|| io::Error::other("invalid script name"))?;
        fs::create_dir_all(dir.join("startup/logs"))?;
        let _guard = lock(&output(&dir, name, "lock")).map_err(|e| {
            io::Error::other(format!(
                "cannot start {name}, possibly already running: {e}"
            ))
        })?;
        let status = output(&dir, name, "status");
        let mut log = File::create(output(&dir, name, "log"))?;
        let time = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        fs::write(&status, format!("{time} running"))?;
        // Read once after acquiring the lock. Execute the exact buffer we
        // checked even if another process replaces the file during launch.
        let result = match source(&dir, name, manual) {
            Ok((path, source)) => {
                let mut streams = ShellIo::inherited()
                    .with_stdin(File::open("NUL")?)
                    .with_stdout(log.try_clone()?)
                    .with_stderr(log.try_clone()?);
                self.set_arguments(path.into_os_string(), vec![]);
                let source = source.trim_start_matches('\u{feff}').replace("\r\n", "\n");
                self.run(&source, &mut streams)
                    .and_then(|outcome| self.finish(outcome.status(), &mut streams))
                    .and_then(|code| {
                        // Retain ownership of background jobs until completion.
                        self.jobs.builtin("wait", &[], &mut streams)?;
                        Ok(code)
                    })
            }
            Err(e) => {
                writeln!(log, "Skipped: {e}")?;
                fs::write(status, format!("{time} skipped"))?;
                return Ok(1);
            }
        };
        let code = result.unwrap_or_else(|e| {
            let _ = writeln!(log, "startup: {e}");
            1
        });
        fs::write(status, format!("{time} exit {code}"))?;
        Ok(code)
    }
}

fn source(dir: &Path, name: &str, manual: bool) -> io::Result<(PathBuf, String)> {
    let scripts = load(dir)?;
    match scripts.get(name) {
        Some(entry) if entry.enabled || manual => Ok((entry.path.clone(), entry.checked()?)),
        None if manual && name == "default" => {
            let path = dir.join(super::DEFAULT_FILE);
            let source = read_script(&path)?;
            Ok((path, source))
        }
        _ => Err(io::Error::other("script disabled or removed")),
    }
}
