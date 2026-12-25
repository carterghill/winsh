//! Last-resort Windows PowerShell commands. Never evaluate the winsh source as PS.
use crate::{
    Shell, ShellIo, Utility, builtins, exec, expand, redirect,
    syntax::{CommandKind, PipeKind, ScriptPipeline, WordPartKind},
};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io,
    path::PathBuf,
    process::Command,
    sync::OnceLock,
};

fn flags(interactive: bool) -> impl Iterator<Item = &'static str> {
    ["-NoLogo", "-NoProfile"]
        .into_iter()
        .chain((!interactive).then_some("-NonInteractive"))
        .chain(["-Command"])
}

const DISCOVER: &str = r#"
foreach ($module in 'Utility','Management','Security','Host') {
    Import-Module ($PSHOME + '\Modules\Microsoft.PowerShell.' + $module) -ErrorAction SilentlyContinue
}
# Enumerate available cmdlets from module metadata. Resolving aliases can
# load modules, so only inspect aliases from the imported set, last for precedence.
Get-Command -CommandType Cmdlet -ErrorAction SilentlyContinue | ForEach-Object {
    $_.Name + ' ' + $_.Name
}
Get-Command -ListImported -CommandType Alias | ForEach-Object {
    if ($_.ResolvedCommand.CommandType -eq 'Cmdlet') { $_.Name + ' ' + $_.ResolvedCommand.Name }
}"#;

struct Catalog {
    host: PathBuf,
    names: HashMap<String, String>,
}

fn discover() -> Option<Catalog> {
    let host = PathBuf::from(std::env::var_os("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let output = Command::new(&host)
        .args(flags(false))
        .arg(DISCOVER)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let names = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (name, target) = line.split_once(' ')?;
            valid_name(target).then(|| (name.to_ascii_lowercase(), target.to_owned()))
        })
        .collect();
    Some(Catalog { host, names })
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

static CATALOG: OnceLock<Option<Catalog>> = OnceLock::new();

pub(crate) fn lookup(shell: &Shell, name: &OsStr) -> Option<&'static str> {
    if !shell.options.powershell || shell.source_depth != 0 || !valid_name(name.to_str()?) {
        return None;
    }
    if !matches!(exec::command_path(shell, name), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return None;
    }
    CATALOG
        .get_or_init(discover)
        .as_ref()?
        .names
        .get(&name.to_str()?.to_ascii_lowercase())
        .map(String::as_str)
}

fn stage(target: &str, args: &[OsString]) -> String {
    let mut script = format!("& '{target}'");
    for arg in args {
        let value = arg.to_string_lossy();
        script.push(' ');
        if value.strip_prefix('-').is_some_and(|flag| {
            flag.starts_with(|c: char| c.is_ascii_alphabetic()) && valid_name(flag)
        }) {
            script.push_str(&value);
        } else {
            // PowerShell recognizes typographic apostrophes as quote delimiters too.
            script.push('\'');
            for c in value.chars() {
                if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
                    script.push(c);
                }
                script.push(c);
            }
            script.push('\'');
        }
    }
    script
}

fn invocation(shell: &Shell, script: String, io: &ShellIo) -> Vec<OsString> {
    let host = &CATALOG.get().unwrap().as_ref().unwrap().host;
    let input = if io.piped_input() { "$input | " } else { "" };
    let mut args = vec![host.as_os_str().to_owned()];
    // Foreground pipeline workers reopen CONIN$ instead of inheriting stdin.
    // Require a visible prompt as well as a terminal to read the reply from.
    let interactive =
        shell.options.interactive_parameters && io.is_terminal(0) && io.is_terminal(1);
    args.extend(flags(interactive).map(OsString::from));
    args.push(
        format!("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); {input}{script}")
            .into(),
    );
    args
}

pub(crate) fn single(shell: &Shell, args: &[OsString], io: &ShellIo) -> Option<Vec<OsString>> {
    Some(invocation(
        shell,
        stage(lookup(shell, &args[0])?, &args[1..]),
        io,
    ))
}

// Commit only after checking every stage. Expanding while probing would run
// command substitutions twice if a later stage required a native pipeline.
pub(crate) fn pipeline(
    shell: &Shell,
    pipeline: &ScriptPipeline,
    streams: &ShellIo,
) -> io::Result<Option<i32>> {
    if !shell.options.powershell || pipeline.connections.contains(&PipeKind::StdoutAndStderr) {
        return Ok(None);
    }
    let mut stages = Vec::new();
    for (i, command) in pipeline.commands.iter().enumerate() {
        let CommandKind::Simple(simple) = &command.kind else {
            return Ok(None);
        };
        if simple.call_target.is_some()
            || !command.redirections.is_empty()
            || (!simple.redirections.is_empty() && i + 1 != pipeline.commands.len())
        {
            return Ok(None);
        }
        let Some(first) = simple.words.first() else {
            return Ok(None);
        };
        let [part] = first.parts.as_slice() else {
            return Ok(None);
        };
        let WordPartKind::Text(name) = &part.kind else {
            return Ok(None);
        };
        if shell.aliases.contains_key(name)
            || shell.functions.contains_key(name)
            || builtins::recognizes(name.as_ref())
            || Utility::from_name(name.as_ref()).is_some()
        {
            return Ok(None);
        }
        let Some(target) = lookup(shell, name.as_ref()) else {
            return Ok(None);
        };
        stages.push((target, simple));
    }
    let mut io = streams.try_clone()?;
    let mut scripts = Vec::new();
    for (target, simple) in stages {
        let mut session = shell.subshell();
        let mut args = Vec::new();
        for word in &simple.words[1..] {
            match expand::fields(word, &mut session, &mut io, true) {
                Ok(fields) => args.extend(fields),
                Err(e) => return Ok(Some(session.expansion_failure(e, &mut io)?.status())),
            }
        }
        if let Some(failure) = redirect::apply(&mut session, &simple.redirections, &mut io)? {
            return Ok(Some(failure.status()));
        }
        scripts.push(stage(target, &args));
    }
    exec::run(shell, &invocation(shell, scripts.join(" | "), &io), &mut io).map(Some)
}
