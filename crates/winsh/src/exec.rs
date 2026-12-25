use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
};

use crate::{Shell, ShellIo, platform};

impl Shell {
    /// Open a file with the preferred terminal editor, inheriting the console.
    pub fn open_editor(&self, path: &Path) -> io::Result<i32> {
        let default = if cfg!(windows) { "notepad.exe" } else { "vi" };
        let mut failures = Vec::new();
        for editor in [
            self.var("EDITOR"),
            self.var("VISUAL"),
            Some(OsStr::new(default)),
        ]
        .into_iter()
        .flatten()
        .filter(|name| !name.as_encoded_bytes().trim_ascii().is_empty())
        {
            // Treat the entire value as an executable, including spaces in paths.
            let child = resolve(self, editor).and_then(|program| {
                Command::new(program)
                    .arg(path)
                    .current_dir(self.cwd())
                    .env_clear()
                    .envs(self.environment.iter().cloned())
                    .spawn()
            });
            match child {
                Ok(mut child) => return child.wait().map(platform::exit_status),
                Err(error) => failures.push(format!("{}: {error}", editor.to_string_lossy())),
            }
        }
        Err(io::Error::other(format!(
            "cannot launch editor: {}",
            failures.join(", ")
        )))
    }
}

pub(crate) enum Spawned {
    Running(ChildProcess),
    Complete(i32),
    Failed(i32),
}

/// A failed host operation must never abandon an already-started native child.
pub(crate) struct ChildProcess {
    child: Child,
    waited: bool,
}

impl ChildProcess {
    pub(crate) fn wait(&mut self) -> io::Result<i32> {
        let status = self.child.wait()?;
        self.waited = true;
        Ok(platform::exit_status(status))
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        if !self.waited {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(crate) fn run(shell: &Shell, arguments: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    wait(shell, spawn(shell, arguments, io)?)
}

pub(crate) fn wait(shell: &Shell, process: Spawned) -> io::Result<i32> {
    match process {
        Spawned::Running(mut child) => {
            if let Some(cancel) = &shell.cancellation {
                loop {
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        return Err(io::Error::other(
                            "pipeline cancelled after host I/O failure",
                        ));
                    }
                    if let Some(status) = child.child.try_wait()? {
                        child.waited = true;
                        return Ok(platform::exit_status(status));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            } else {
                child.wait()
            }
        }
        Spawned::Complete(status) | Spawned::Failed(status) => Ok(status),
    }
}

pub(crate) fn spawn(
    shell: &Shell,
    arguments: &[OsString],
    io: &mut ShellIo,
) -> io::Result<Spawned> {
    let program = &arguments[0];
    let executable = match resolve(shell, program) {
        Ok(path) => path,
        Err(error) => {
            io.err(format_args!(
                "winsh: {}: {error}\n",
                program.to_string_lossy()
            ))?;
            return Ok(Spawned::Failed(
                if error.kind() == io::ErrorKind::NotFound {
                    127
                } else {
                    126
                },
            ));
        }
    };
    // .sh is winsh's explicit script dispatch policy. Never ask Windows file
    // associations or another shell to reinterpret its source or arguments.
    if executable
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("sh"))
    {
        if shell.source_depth >= 32 {
            io.err(format_args!("winsh: script nesting limit (32)\n"))?;
            return Ok(Spawned::Failed(2));
        }
        let source = match fs::read_to_string(&executable) {
            Ok(source) => source,
            Err(error) => {
                io.err(format_args!(
                    "winsh: {}: {error}\n",
                    program.to_string_lossy()
                ))?;
                return Ok(Spawned::Failed(126));
            }
        };
        let mut child = Shell::with_environment(shell.cwd.clone(), shell.environment.clone())?;
        child.source_depth = shell.source_depth + 1;
        child.cancellation = shell.cancellation.clone();
        child.jobs = shell.jobs.clone();
        child.traps = shell.traps.script_child();
        child
            .utility_executable
            .clone_from(&shell.utility_executable);
        child.set_arguments(program.clone(), arguments[1..].to_vec());
        let source = source.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let mut streams = io.try_clone()?;
        let status = child.run(&source, &mut streams)?.status();
        return Ok(Spawned::Complete(child.finish(status, &mut streams)?));
    }
    // For Windows batch launchers, let std handle cmd.exe argument escaping.
    let mut child = Command::new(executable);
    child
        .args(&arguments[1..])
        .current_dir(&shell.cwd)
        .env_clear()
        .envs(shell.environment.iter().map(|(key, value)| (key, value)));
    io.configure(&mut child)?;
    match platform::spawn(&mut child) {
        Ok(child) => Ok(Spawned::Running(ChildProcess {
            child,
            waited: false,
        })),
        Err(error) => {
            io.err(format_args!(
                "winsh: {}: {error}\n",
                program.to_string_lossy()
            ))?;
            // Resolution succeeded; failure to start is an execution failure.
            Ok(Spawned::Failed(126))
        }
    }
}

pub(crate) fn resolve(shell: &Shell, program: &OsStr) -> io::Result<PathBuf> {
    platform::absolute(shell.cwd(), &command_path(shell, program)?)
}

pub(crate) fn command_path(shell: &Shell, program: &OsStr) -> io::Result<PathBuf> {
    if program.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "empty command name",
        ));
    }
    let path = Path::new(program);
    let lookup = |absolute: &Path, spelling: &Path| {
        for path in candidates(absolute) {
            match executable_file(&path) {
                Ok(()) => return Ok(command_spelling(spelling, &path)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::NotFound.into())
    };
    if explicit_path(path) {
        return lookup(&platform::absolute(&shell.cwd, path)?, path);
    }

    search_path(shell, program, lookup).or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound
            && let Some(path) = winsh_fallback(shell, program)
        {
            return Ok(path);
        }
        Err(error)
    })
}

// Portable terminals launch the shell by absolute path without installing it on PATH.
fn winsh_fallback(shell: &Shell, program: &OsStr) -> Option<PathBuf> {
    #[cfg(windows)]
    let is_winsh =
        program.eq_ignore_ascii_case("winsh") || program.eq_ignore_ascii_case("winsh.exe");
    #[cfg(unix)]
    let is_winsh = program == "winsh";
    if !is_winsh {
        return None;
    }
    let path = shell.jobs.executable.as_ref()?;
    executable_file(path).ok()?;
    Some(path.clone())
}

fn command_spelling(spelling: &Path, found: &Path) -> PathBuf {
    match found.file_name() {
        Some(name) if Some(name) != spelling.file_name() => spelling.with_file_name(name),
        _ => spelling.to_owned(),
    }
}

/// Enumerate shadowed launchers as well as the first executable in each directory.
pub(crate) fn all_command_paths(shell: &Shell, program: &OsStr) -> Vec<PathBuf> {
    let mut matches = Vec::new();
    let mut check = |spelling: &Path| {
        if let Ok(absolute) = platform::absolute(shell.cwd(), spelling) {
            for path in candidates(&absolute) {
                if executable_file(&path).is_ok() {
                    matches.push(command_spelling(spelling, &path));
                }
            }
        }
    };
    if explicit_path(Path::new(program)) {
        check(Path::new(program));
    } else if !program.is_empty() {
        for spelling in path_entries(shell, program) {
            check(&spelling);
        }
        if matches.is_empty()
            && let Some(path) = winsh_fallback(shell, program)
        {
            matches.push(path);
        }
    }
    matches
}

fn explicit_path(path: &Path) -> bool {
    let program = path.as_os_str();
    path.is_absolute()
        || path.components().count() > 1
        || program.as_encoded_bytes().contains(&b'/')
        || (cfg!(windows) && program.as_encoded_bytes().contains(&b'\\'))
}
fn path_entries<'a>(shell: &'a Shell, program: &'a OsStr) -> impl Iterator<Item = PathBuf> + 'a {
    shell
        .var("PATH")
        .into_iter()
        .flat_map(env::split_paths)
        .map(move |directory| {
            if directory.as_os_str().is_empty() {
                Path::new(".").join(program)
            } else {
                directory.join(program)
            }
        })
}

fn search_path<T>(
    shell: &Shell,
    program: &OsStr,
    candidate: impl Fn(&Path, &Path) -> io::Result<T>,
) -> io::Result<T> {
    let mut failure = None;
    for spelling in path_entries(shell, program) {
        let path = platform::absolute(&shell.cwd, &spelling)?;
        match candidate(&path, &spelling) {
            Ok(path) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => failure = Some(error),
        }
    }
    Err(failure.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "command not found")))
}

pub(crate) fn source_file(shell: &Shell, name: &OsStr) -> io::Result<fs::File> {
    let path = Path::new(name);
    if !explicit_path(path) && !name.is_empty() {
        match search_path(shell, name, |p, _| {
            if fs::metadata(p)?.is_file() {
                fs::File::open(p)
            } else {
                Err(io::ErrorKind::NotFound.into())
            }
        }) {
            Ok(found) => return Ok(found),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    fs::File::open(platform::stream_path(shell.cwd(), path)?)
}

fn candidates(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    #[cfg(windows)]
    let suffixes: &[&str] = match path.extension() {
        // Prefer launchers over an extensionless Unix shim.
        None => &[".exe", ".cmd", ".bat", ""],
        Some(ext) if ext.eq_ignore_ascii_case("exe") => &[""],
        // Honor explicit .cmd/.bat and still allow dotted names like my.tool.exe.
        Some(_) if path.is_file() => &[""],
        Some(_) => &[".exe", ""],
    };
    #[cfg(unix)]
    let suffixes: &[&str] = &[""];
    suffixes.iter().map(move |suffix| {
        let mut candidate = path.as_os_str().to_owned();
        candidate.push(suffix);
        PathBuf::from(candidate)
    })
}

pub(crate) fn executable_file(path: &Path) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "not an executable file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "permission denied",
            ));
        }
    }
    Ok(())
}
