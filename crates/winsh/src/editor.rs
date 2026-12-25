use crate::{Outcome, Shell, ShellIo, exec, language_builtins, platform, prompt};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
};

fn configured(shell: &Shell, name: &str) -> Option<PathBuf> {
    let value = shell.var(name)?;
    if value.as_encoded_bytes().trim_ascii().is_empty() {
        return None;
    }
    exec::resolve(shell, value).ok()
}

fn launch(shell: &Shell, program: &Path, path: &Path, io: &ShellIo) -> io::Result<Child> {
    let mut command = Command::new(program);
    command
        .arg(path)
        .current_dir(shell.cwd())
        .env_clear()
        .envs(shell.environment.iter().cloned());
    io.configure(&mut command)?;
    platform::spawn(&mut command)
}

fn save(shell: &mut Shell, editor: &str, io: &mut ShellIo) -> io::Result<Outcome> {
    let profile = shell
        .config_dir()
        .ok_or_else(|| io::Error::other("missing configuration directory"))?
        .join("winshrc");
    prompt::ensure_profile(&profile)?;
    let source = fs::read_to_string(&profile)?;
    let export = format!("export EDITOR={editor}");
    if source.trim_end().lines().next_back().map(str::trim) != Some(&export) {
        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let separator = if source.is_empty() || source.ends_with('\n') {
            ""
        } else {
            newline
        };
        OpenOptions::new()
            .append(true)
            .open(&profile)?
            .write_all(format!("{separator}{export}{newline}").as_bytes())?;
    }
    let outcome = language_builtins::dispatch(shell, "source", &[profile.into_os_string()], io)?;
    if let Outcome::Continue(status) = outcome
        && (status != 0 || shell.var("EDITOR") != Some(editor.as_ref()))
    {
        // Keep the editor available to repair a broken profile.
        io.err(format_args!(
            "winsh: could not apply EDITOR. Check winshrc for errors or an early return.\n"
        ))?;
    }
    Ok(outcome)
}

pub(crate) fn open(shell: &mut Shell, path: &Path, io: &mut ShellIo) -> io::Result<Outcome> {
    let wait = |mut child: Child| {
        child
            .wait()
            .map(|status| Outcome::Continue(platform::exit_status(status)))
    };
    if let Some(program) = configured(shell, "EDITOR") {
        match launch(shell, &program, path, io) {
            Ok(child) => return wait(child),
            Err(error) => io.err(format_args!("winsh: {}: {error}\n", program.display()))?,
        }
    }
    let visual = configured(shell, "VISUAL");
    if !io.inherits_console_input() || !io.is_terminal(1) {
        let program = visual.ok_or_else(|| io::Error::other("set EDITOR or VISUAL to an available executable, or run interactively to choose an editor"))?;
        return wait(launch(shell, &program, path, io)?);
    }

    io.out(format_args!("EDITOR is unset or unavailable. Choose an editor to save in winshrc and reload the profile.\n"))?;
    for (key, name) in [("1", "vim"), ("2", "nano")] {
        if exec::resolve(shell, name.as_ref()).is_ok() {
            io.out(format_args!("  {key}) Use {name}\n"))?;
        } else if cfg!(windows) {
            io.out(format_args!(
                "  {key}) Install and use {name} (pkg install {name})\n"
            ))?;
        } else {
            io.out(format_args!("  {key}) {name} (not installed)\n"))?;
        }
    }
    if let Some(program) = &visual {
        io.out(format_args!(
            "  3) Use VISUAL once ({})\n",
            program.display()
        ))?;
    }
    let name = loop {
        io.out(format_args!("Editor (Enter to cancel): "))?;
        io.output().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        match answer.trim().to_ascii_lowercase().as_str() {
            "1" | "vim" => break "vim",
            "2" | "nano" => break "nano",
            "3" | "visual" => {
                if let Some(program) = &visual {
                    return wait(launch(shell, program, path, io)?);
                }
            }
            "" | "q" | "cancel" => return Ok(Outcome::Continue(1)),
            _ => continue,
        }
    };
    #[cfg(windows)]
    if exec::resolve(shell, name.as_ref()).is_err() {
        let status = shell.invoke_command(&["pkg".into(), "install".into(), name.into()], io)?;
        if status != Outcome::Continue(0) {
            return Ok(status);
        }
    }
    let program = exec::resolve(shell, name.as_ref()).map_err(|_| {
        io::Error::other(format!(
            "{name} is unavailable on PATH. EDITOR was not changed."
        ))
    })?;
    let outcome = save(shell, name, io)?;
    if matches!(outcome, Outcome::Exit(_)) {
        return Ok(outcome);
    }
    wait(launch(shell, &program, path, io)?)
}
