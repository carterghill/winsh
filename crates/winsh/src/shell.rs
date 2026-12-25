use crate::{
    ShellIo, Utility, builtins,
    controls::OptionScan,
    expand, pipeline, platform, redirect,
    streams::{Stream, pop_line_ending},
    syntax::{self, Command, CommandKind, Script, ScriptPipeline, Word, WordPartKind},
    variables::{self, Assignment, Attributes},
};
use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    io::{self, Read},
    path::{Path, PathBuf},
    thread,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Continue(i32),
    Exit(i32),
}
impl Outcome {
    pub fn status(self) -> i32 {
        match self {
            Self::Continue(s) | Self::Exit(s) => s,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Return(i32),
    Break(usize),
    Continue(usize),
}
#[derive(Clone)]
pub(crate) struct SavedVariable {
    attributes: Option<Attributes>,
    value: Option<OsString>,
    exported: Option<OsString>,
    export_on_assignment: bool,
    option_scan: Option<OptionScan>,
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ShellOptions {
    pub errexit: bool,
    pub nounset: bool,
    pub pipefail: bool,
    pub powershell: bool,
    pub prompt_subst: bool,
    pub interactive_parameters: bool,
}

/// Explicit session state; the engine never changes the host cwd or environment.
#[derive(Clone)]
pub struct Shell {
    pub(crate) history: crate::history::History,
    #[cfg(windows)]
    pub(crate) resume_update: bool,
    pub(crate) shell_pid: u32,
    pub(crate) jobs: crate::jobs::Jobs,
    pub(crate) prompt_git: crate::prompt::StatusProbe,
    pub(crate) cwd: PathBuf,
    pub(crate) environment: Vec<(OsString, OsString)>,
    pub(crate) unassigned_exports: Vec<OsString>,
    pub(crate) options: ShellOptions,
    pub(crate) ignore_errexit: bool,
    pub(crate) variables: BTreeMap<String, OsString>,
    pub(crate) functions: BTreeMap<String, Command>,
    pub(crate) aliases: BTreeMap<String, crate::aliases::Alias>,
    pub(crate) positional: Vec<OsString>,
    pub(crate) attributes: BTreeMap<String, Attributes>,
    pub(crate) option_scan: OptionScan,
    // Binding to reinstate after the current command's OPTIND prefix.
    command_optind: Option<SavedVariable>,
    pub(crate) traps: crate::traps::Traps,
    pub(crate) arg0: OsString,
    pub(crate) flow: Option<Flow>,
    pub(crate) loop_depth: usize,
    pub(crate) function_depth: usize,
    pub(crate) source_depth: usize,
    pub(crate) scopes: Vec<BTreeMap<String, SavedVariable>>,
    pub(crate) substitution_status: Option<i32>,
    pub(crate) cancellation: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) utility_executable: Option<PathBuf>,
    capture_depth: usize,
    script_depth: usize,
    command_string: bool,
    abort_script: bool,
    pub(crate) last_status: i32,
}
impl Shell {
    pub fn new() -> io::Result<Self> {
        Self::with_environment(env::current_dir()?, env::vars_os())
    }
    pub fn with_environment(
        cwd: PathBuf,
        environment: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> io::Result<Self> {
        if !cwd.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "shell working directory must be absolute",
            ));
        }
        platform::require_directory(&cwd)?;
        let mut shell = Self {
            history: Default::default(),
            #[cfg(windows)]
            resume_update: false,
            shell_pid: std::process::id(),
            jobs: Default::default(),
            prompt_git: Default::default(),
            cwd,
            environment: environment.into_iter().collect(),
            unassigned_exports: Vec::new(),
            options: Default::default(),
            ignore_errexit: false,
            variables: BTreeMap::new(),
            functions: BTreeMap::new(),
            aliases: BTreeMap::new(),
            positional: Vec::new(),
            attributes: BTreeMap::new(),
            option_scan: OptionScan::default(),
            command_optind: None,
            traps: Default::default(),
            arg0: "winsh".into(),
            flow: None,
            loop_depth: 0,
            function_depth: 0,
            source_depth: 0,
            scopes: Vec::new(),
            substitution_status: None,
            capture_depth: 0,
            script_depth: 0,
            command_string: false,
            abort_script: false,
            cancellation: None,
            utility_executable: None,
            last_status: 0,
        };
        shell.set_env("PWD", shell.cwd.clone().into_os_string());
        #[cfg(windows)]
        if shell.env("HOME").is_none()
            && let Some(profile) = shell.env("USERPROFILE")
        {
            shell.set_env("HOME", profile.to_owned());
        }
        // A new shell starts with the standard separators, even if its
        // parent exported a custom IFS. Scripts can save and restore $IFS.
        shell.set_var("IFS", crate::ifs::DEFAULT.into());
        shell.set_var("OPTIND", "1".into());
        shell.set_var("OPTERR", "1".into());
        Ok(shell)
    }
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }
    /// Use a winsh executable for utility commands so foreground cancellation
    /// is handled by the OS. Embedded sessions run utilities directly by default.
    pub fn set_utility_executable(&mut self, executable: PathBuf) {
        self.utility_executable = Some(executable);
    }
    pub fn last_status(&self) -> i32 {
        self.last_status
    }
    /// Run the zsh-style hook once per primary prompt, with the command's status.
    pub fn run_precmd(&mut self, io: &mut ShellIo) -> io::Result<Outcome> {
        let status = self.last_status;
        if self.functions.contains_key("precmd") {
            let outcome = self.invoke(&["precmd".into()], io);
            self.last_status = status;
            if let Outcome::Exit(code) = outcome? {
                return Ok(Outcome::Exit(code));
            }
        }
        Ok(Outcome::Continue(status))
    }
    /// Directory containing the per-user startup script and settings.
    pub fn config_dir(&self) -> Option<PathBuf> {
        #[cfg(windows)]
        let root = self
            .env("APPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        #[cfg(unix)]
        let root = self
            .env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                self.home()
                    .map(|p| Path::new(p).join(".config"))
                    .filter(|p| p.is_absolute())
            });
        root.map(|p| p.join("winsh"))
    }
    /// Initialize an interactive session without touching winshrc.
    pub fn load_interactive_defaults(&mut self, io: &mut ShellIo) -> io::Result<()> {
        #[cfg(windows)]
        platform::windows_path::refresh(self, None);
        self.options.interactive_parameters = true;
        self.options.powershell = cfg!(windows);
        if self.var("HISTCONTROL").is_none() {
            self.set_var("HISTCONTROL", "ignoreboth".into());
        }
        self.set_var("PS2", "> ".into());
        self.run("alias ls='ls --color --icons --directories-first'", io)?;
        self.set_var("PS1", "%d $ ".into());
        Ok(())
    }

    /// Load interactive defaults and the user's startup script, seeding it on first use.
    pub fn load_interactive_profile(&mut self, io: &mut ShellIo) -> io::Result<Outcome> {
        self.load_interactive_defaults(io)?;
        if let Some(path) = self.config_dir().map(|dir| dir.join("winshrc")) {
            match crate::prompt::ensure_profile(&path) {
                Ok(()) => {
                    return crate::language_builtins::dispatch(
                        self,
                        "source",
                        &[path.into_os_string()],
                        io,
                    );
                }
                Err(error) => io.err(format_args!("winsh: {}: {error}\n", path.display()))?,
            }
        }
        self.run(crate::prompt::STARTER_PROFILE, io)
    }
    pub fn environment(&self) -> &[(OsString, OsString)] {
        &self.environment
    }
    pub fn set_arguments(&mut self, arg0: OsString, arguments: Vec<OsString>) {
        self.arg0 = arg0;
        self.positional = arguments;
    }
    pub fn run(&mut self, source: &str, io: &mut ShellIo) -> io::Result<Outcome> {
        match syntax::parse_script(source) {
            Ok(script) if self.source_depth > 0 && script.lists.is_empty() => {
                Ok(self.record(Outcome::Continue(0)))
            }
            Ok(script) => self.execute_script(&script, io),
            Err(error) => {
                io.err(format_args!("winsh: {error}\n"))?;
                Ok(self.record(Outcome::Continue(2)))
            }
        }
    }
    /// Run noninteractive -c input, including Bash's top-level nounset status.
    pub fn run_command_string(&mut self, source: &str, io: &mut ShellIo) -> io::Result<Outcome> {
        self.command_string = true;
        let result = self.run(source, io);
        self.command_string = false;
        result
    }

    pub(crate) fn subshell(&self) -> Self {
        let mut child = self.clone();
        child.history.path = None;
        child.flow = None;
        child.command_string = false;
        child.traps = self.traps.subshell();
        child
    }
    pub fn execute(
        &mut self,
        command: &syntax::SimpleCommand,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        self.command(
            &Command {
                kind: CommandKind::Simple(command.clone()),
                redirections: Vec::new(),
            },
            io,
            false,
        )
    }
    pub fn execute_pipeline(
        &mut self,
        pipeline: &syntax::Pipeline,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        self.evaluate_pipeline(
            &ScriptPipeline {
                label: None,
                commands: pipeline
                    .commands
                    .iter()
                    .cloned()
                    .map(|simple| Command {
                        kind: CommandKind::Simple(simple),
                        redirections: Vec::new(),
                    })
                    .collect(),
                connections: pipeline.connections.clone(),
                negated: false,
            },
            io,
        )
    }
    pub fn execute_script(&mut self, script: &Script, io: &mut ShellIo) -> io::Result<Outcome> {
        if self.script_depth == 0 {
            self.abort_script = false;
        }
        self.script_depth += 1;
        let result = self.script(script, io);
        self.script_depth -= 1;
        if self.script_depth == 0 {
            self.abort_script = false;
        }
        result
    }
    fn script(&mut self, script: &Script, io: &mut ShellIo) -> io::Result<Outcome> {
        let mut outcome = Outcome::Continue(self.last_status);
        for list in &script.lists {
            if list.pipelines.is_empty() || list.operators.len() + 1 != list.pipelines.len() {
                io.err(format_args!("winsh: invalid command-list syntax tree\n"))?;
                return Ok(self.record(Outcome::Continue(2)));
            }
            if let Some(label) = &list.background {
                let mut task = list.clone();
                task.background = None;
                outcome = self.launch_list(task, label, io)?;
                continue;
            }
            for (index, pipeline) in list.pipelines.iter().enumerate() {
                if self
                    .cancellation
                    .as_ref()
                    .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
                {
                    return Err(io::Error::other(
                        "pipeline cancelled after host I/O failure",
                    ));
                }
                if index > 0
                    && match list.operators[index - 1] {
                        syntax::ListOperator::And => outcome.status() != 0,
                        syntax::ListOperator::Or => outcome.status() == 0,
                    }
                {
                    continue;
                }
                outcome = self.with_errexit_ignored(
                    index < list.operators.len() || pipeline.negated,
                    |shell| shell.evaluate_pipeline(pipeline, io),
                )?;
                if let signal @ Outcome::Exit(_) = self.pending_signals(io)? {
                    return Ok(signal);
                }
                if matches!(outcome, Outcome::Exit(_)) || self.flow.is_some() || self.abort_script {
                    return Ok(outcome);
                }
            }
        }
        Ok(outcome)
    }
    fn with_errexit_ignored(
        &mut self,
        ignore: bool,
        run: impl FnOnce(&mut Self) -> io::Result<Outcome>,
    ) -> io::Result<Outcome> {
        let previous = self.ignore_errexit;
        self.ignore_errexit |= ignore;
        let result = run(self);
        self.ignore_errexit = previous;
        result
    }
    fn check_failure(&mut self, outcome: Outcome, io: &mut ShellIo) -> io::Result<Outcome> {
        if !matches!(outcome, Outcome::Continue(n) if n != 0)
            || self.ignore_errexit
            || self.flow.is_some()
        {
            return Ok(outcome);
        }
        let outcome = if self.abort_script {
            outcome
        } else {
            self.error_trap(outcome.status(), io)?
        };
        Ok(if self.options.errexit {
            Outcome::Exit(outcome.status())
        } else {
            outcome
        })
    }
    pub(crate) fn evaluate_pipeline(
        &mut self,
        pipeline: &ScriptPipeline,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        if pipeline.commands.is_empty() || pipeline.connections.len() + 1 != pipeline.commands.len()
        {
            io.err(format_args!("winsh: invalid pipeline syntax tree\n"))?;
            return Ok(self.record(Outcome::Continue(2)));
        }
        if self.jobs.interactive && pipeline.uses_subshell() {
            // The worker evaluates the full pipeline, including its negation.
            let outcome = self.launch_pipeline(pipeline, io)?;
            return self.check_failure(outcome, io);
        }
        let outcome = if pipeline.commands.len() == 1 {
            self.command(&pipeline.commands[0], io, false)?
        } else {
            let status = pipeline::run(self, pipeline, io)?;
            self.check_failure(Outcome::Continue(status), io)?
        };
        let outcome = if pipeline.negated && matches!(outcome, Outcome::Continue(_)) {
            Outcome::Continue(i32::from(outcome.status() == 0))
        } else {
            outcome
        };
        Ok(self.record(outcome))
    }
    pub(crate) fn command(
        &mut self,
        command: &Command,
        io: &mut ShellIo,
        pipe_stderr: bool,
    ) -> io::Result<Outcome> {
        let mut streams = io.try_clone()?;
        let result = if let CommandKind::Simple(simple) = &command.kind {
            self.simple(simple, &mut streams, pipe_stderr)
                .and_then(|outcome| self.check_failure(outcome, io))
        } else {
            match redirect::apply(self, &command.redirections, &mut streams)? {
                Some(failure) => self.check_failure(failure, io),
                None => {
                    if pipe_stderr {
                        streams.duplicate(2, 1)?;
                    }
                    self.compound(&command.kind, &mut streams)
                }
            }
        };
        let result = match result {
            Ok(outcome) => Ok(self.record(outcome)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::InvalidInput
                ) =>
            {
                let _ = streams.err(format_args!("winsh: {error}\n"));
                let outcome = self.check_failure(Outcome::Continue(1), io)?;
                Ok(self.record(outcome))
            }
            Err(error) => Err(error),
        };
        io.inherit_retained(&mut streams);
        result
    }
    pub(crate) fn expansion_failure(
        &mut self,
        error: expand::ExpansionError,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        self.abort_script = true;
        io.err(format_args!("winsh: {error}\n"))?;
        Ok(match error.cause {
            expand::ExpansionFailure::Unbound(_)
                if self.command_string && self.source_depth == 0 =>
            {
                Outcome::Exit(127)
            }
            expand::ExpansionFailure::Unbound(_) if !self.jobs.interactive => Outcome::Exit(1),
            expand::ExpansionFailure::Unbound(_) => Outcome::Continue(1),
            expand::ExpansionFailure::Invalid(_) | expand::ExpansionFailure::Arithmetic(_) => {
                Outcome::Continue(2)
            }
        })
    }
    fn simple(
        &mut self,
        simple: &syntax::SimpleCommand,
        io: &mut ShellIo,
        pipe_stderr: bool,
    ) -> io::Result<Outcome> {
        self.substitution_status = None;
        let expanded = crate::aliases::expand(&self.aliases, simple);
        let simple = expanded.as_ref().unwrap_or(simple);
        let assignments: Vec<_> = simple
            .words
            .iter()
            .take(simple.call_target.unwrap_or(simple.words.len()))
            .map_while(assignment)
            .collect();
        let mut compound = BTreeMap::new();
        let prepared = (|| {
            let mut arguments = Vec::new();
            let mut words = simple.words[assignments.len()..].iter();
            if simple.call_target.is_some()
                && let Some(target) = words.next()
            {
                arguments.push(expand::scalar(target, self, io)?);
            }
            for word in words {
                if arguments
                    .first()
                    .and_then(|arg: &OsString| arg.to_str())
                    .is_some_and(variables::is_declaration)
                    && let Some(binding) = assignment(word)
                {
                    if binding.index.is_some()
                        || binding
                            .value
                            .parts
                            .iter()
                            .any(|part| matches!(part.kind, WordPartKind::Array(_)))
                    {
                        compound.insert(arguments.len() - 1, binding);
                        arguments.push(OsString::new());
                    } else {
                        arguments.push(expand::scalar(word, self, io)?);
                    }
                } else {
                    arguments.extend(expand::fields(word, self, io, true)?);
                }
            }
            Ok::<_, expand::ExpansionError>(arguments)
        })();
        let arguments = match prepared {
            Ok(p) => p,
            Err(error) => return self.expansion_failure(error, io),
        };
        let binding = (!arguments.is_empty() && assignments.iter().any(|a| a.name == "OPTIND"))
            .then(|| self.save_var("OPTIND"));
        let enclosing = std::mem::replace(&mut self.command_optind, binding);
        let outcome = self.invoke_with_assignments(
            &arguments,
            assignments,
            &compound,
            &simple.redirections,
            io,
            pipe_stderr,
        );
        if let Some(binding) = std::mem::replace(&mut self.command_optind, enclosing) {
            self.restore_var("OPTIND", binding);
        }
        outcome
    }
    fn invoke_with_assignments(
        &mut self,
        arguments: &[OsString],
        assignments: Vec<Assignment>,
        compound: &BTreeMap<usize, Assignment>,
        redirections: &[syntax::Redirection],
        io: &mut ShellIo,
        pipe_stderr: bool,
    ) -> io::Result<Outcome> {
        let temporary = !arguments.is_empty();
        if temporary {
            if let Some(failure) = redirect::apply(self, redirections, io)? {
                return Ok(failure);
            }
            if pipe_stderr {
                io.duplicate(2, 1)?;
            }
        }
        let mut saved: BTreeMap<String, SavedVariable> = BTreeMap::new();
        for binding in assignments {
            let name = self.parameter_name(&binding.name);
            if let Err(message) = self.writable(name) {
                for (key, value) in saved {
                    self.restore_var(&key, value);
                }
                self.abort_script = !temporary;
                return crate::language_builtins::fail(io, "assignment", message, 1);
            }
            if temporary && name != "OPTIND" {
                saved
                    .entry(name.to_owned())
                    .or_insert_with(|| self.save_var(name));
            }
            if let Err(error) = self.apply_assignment(&binding, io) {
                for (key, value) in saved {
                    self.restore_var(&key, value);
                }
                return self.expansion_failure(error, io);
            }
            if temporary {
                self.export_var(name);
            }
        }
        if !temporary && let Some(failure) = redirect::apply(self, redirections, io)? {
            return Ok(failure);
        }
        let outcome = if compound.is_empty() {
            self.invoke(arguments, io)
        } else {
            variables::declare(
                self,
                arguments[0].to_str().unwrap(),
                &arguments[1..],
                compound,
                io,
            )
        };
        for (name, value) in saved {
            self.restore_var(&name, value);
        }
        outcome
    }
    fn invoke(&mut self, arguments: &[OsString], io: &mut ShellIo) -> io::Result<Outcome> {
        let Some(name) = arguments.first() else {
            return Ok(Outcome::Continue(self.substitution_status.unwrap_or(0)));
        };
        if let Some(body) = name
            .to_str()
            .and_then(|name| self.functions.get(name))
            .cloned()
        {
            if self.function_depth >= 64 {
                io.err(format_args!("winsh: function recursion limit (64)\n"))?;
                return Ok(Outcome::Continue(2));
            }
            let previous = std::mem::replace(&mut self.positional, arguments[1..].to_vec());
            self.function_depth += 1;
            self.scopes.push(BTreeMap::new());
            if let Some(binding) = &mut self.command_optind {
                // A prefix on a function establishes a local option scan.
                binding.option_scan = Some(self.option_scan.clone());
            }
            let err = self.traps.actions.remove(&crate::traps::Event::Err);
            let result = self.command(&body, io, false);
            if let Some(action) = err {
                self.traps
                    .actions
                    .entry(crate::traps::Event::Err)
                    .or_insert(action);
            }
            self.function_depth -= 1;
            self.positional = previous;
            for (name, value) in self.scopes.pop().unwrap() {
                self.restore_var(&name, value);
            }
            if let Some(Flow::Return(status)) = self.flow {
                self.flow = None;
                return Ok(Outcome::Continue(status));
            }
            result
        } else {
            self.invoke_command(arguments, io)
        }
    }
    pub(crate) fn invoke_command(
        &mut self,
        arguments: &[OsString],
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        let name = &arguments[0];
        if builtins::recognizes(name) {
            Ok(pipeline::builtin(self, arguments, io))
        } else if let Some(utility) = Utility::from_name(name) {
            #[cfg(windows)]
            let path_before_install = match (utility, &arguments[1..]) {
                (Utility::Pkg, [verb, _]) if verb == "install" => {
                    platform::windows_path::registered()
                }
                _ => None,
            };
            let status = if let Some(executable) = &self.utility_executable {
                let mut child_args = vec![executable.as_os_str().to_owned(), "--utility".into()];
                child_args.extend_from_slice(arguments);
                self.run_program(&child_args, Some(utility), io)?
            } else {
                utility.run(self, &arguments[1..], io)?
            };
            #[cfg(windows)]
            if let Some(before) = path_before_install {
                platform::windows_path::refresh(self, Some(&before));
            }
            Ok(Outcome::Continue(status))
        } else {
            // Editor setup must source the profile in this shell, not a child.
            if let [program, flag] = arguments
                && let Some(file) = flag.to_str().and_then(crate::config::edit_target)
                && let Some(current) = &self.jobs.executable
                && crate::exec::resolve(self, program).is_ok_and(|path| path == *current)
            {
                return crate::config::edit(self, file, io).or_else(|error| {
                    io.err(format_args!("winsh: {error}\n"))?;
                    Ok(Outcome::Continue(1))
                });
            }
            #[cfg(windows)]
            if let Some(args) = crate::powershell::single(self, arguments, io) {
                return Ok(Outcome::Continue(self.run_program(&args, None, io)?));
            }
            Ok(Outcome::Continue(self.run_program(arguments, None, io)?))
        }
    }
    fn arithmetic_failure(
        &mut self,
        error: expand::ExpansionError,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        // A failed calculation is a command failure. Errors expanding the
        // operands (e.g. ${name:?message}) still stop the current script.
        if !matches!(error.cause, expand::ExpansionFailure::Arithmetic(_)) {
            return self.expansion_failure(error, io);
        }
        io.err(format_args!("winsh: (( )): {error}\n"))?;
        Ok(Outcome::Continue(1))
    }

    fn arithmetic_for(
        &mut self,
        init: &Word,
        condition: &Word,
        update: &Word,
        body: &Script,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        if let Err(error) = expand::arithmetic(init, self, io) {
            return self.arithmetic_failure(error, io);
        }
        // Syntactically omitted conditions are true. An expression which
        // expands to the empty string still evaluates to zero.
        let unconditional = condition
            .parts
            .iter()
            .all(|part| matches!(&part.kind, WordPartKind::Text(s) if s.trim().is_empty()));
        let mut result = Outcome::Continue(0);
        loop {
            if !unconditional {
                match expand::arithmetic(condition, self, io) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error) => return self.arithmetic_failure(error, io),
                }
            }
            result = self.execute_script(body, io)?;
            if self.loop_action(result) {
                break;
            }
            if let Err(error) = expand::arithmetic(update, self, io) {
                return self.arithmetic_failure(error, io);
            }
        }
        Ok(result)
    }

    fn compound(&mut self, kind: &CommandKind, io: &mut ShellIo) -> io::Result<Outcome> {
        match kind {
            CommandKind::Simple(_) => unreachable!(),
            CommandKind::Conditional(condition) => {
                let status = match crate::conditional::evaluate(condition, self, io) {
                    Ok(status) => status,
                    Err(error) => return self.expansion_failure(error, io),
                };
                self.check_failure(Outcome::Continue(status), io)
            }
            CommandKind::Arithmetic(word) => {
                let outcome = match expand::arithmetic(word, self, io) {
                    Ok(value) => Outcome::Continue(i32::from(value == 0)),
                    Err(error) => self.arithmetic_failure(error, io)?,
                };
                self.check_failure(outcome, io)
            }
            CommandKind::ArithmeticFor {
                init,
                condition,
                update,
                body,
            } => {
                self.loop_depth += 1;
                let result = self.arithmetic_for(init, condition, update, body, io);
                self.loop_depth -= 1;
                result
            }
            CommandKind::Function { name, body } => {
                self.functions.insert(name.clone(), *body.clone());
                Ok(Outcome::Continue(0))
            }
            CommandKind::Group {
                body,
                subshell: false,
            } => self.execute_script(body, io),
            CommandKind::Group {
                body,
                subshell: true,
            } => {
                let mut child = self.subshell();
                let mut streams = io.try_clone()?;
                let status = child.execute_script(body, &mut streams)?.status();
                let status = child.finish(status, &mut streams)?;
                self.check_failure(Outcome::Continue(status), io)
            }
            CommandKind::If {
                branches,
                otherwise,
            } => {
                for (condition, body) in branches {
                    let result = self
                        .with_errexit_ignored(true, |shell| shell.execute_script(condition, io))?;
                    if matches!(result, Outcome::Exit(_))
                        || self.flow.is_some()
                        || self.abort_script
                    {
                        return Ok(result);
                    }
                    if result.status() == 0 {
                        return self.execute_script(body, io);
                    }
                }
                match otherwise {
                    Some(body) => self.execute_script(body, io),
                    None => Ok(Outcome::Continue(0)),
                }
            }
            CommandKind::Case { word, arms } => {
                let value = match expand::scalar(word, self, io) {
                    Ok(value) => value,
                    Err(error) => return self.expansion_failure(error, io),
                };
                let value = value.to_string_lossy();
                let mut outcome = Outcome::Continue(0);
                let mut fall_through = false;
                for arm in arms {
                    if !fall_through {
                        let mut matched = false;
                        for pattern in &arm.patterns {
                            let pattern = match expand::case_pattern(pattern, self, io) {
                                Ok(pattern) => pattern,
                                Err(error) => return self.expansion_failure(error, io),
                            };
                            if crate::glob::matches(&pattern, &value) {
                                matched = true;
                                break;
                            }
                        }
                        if !matched {
                            continue;
                        }
                    }
                    outcome = if arm.body.lists.is_empty() {
                        Outcome::Continue(0)
                    } else {
                        self.execute_script(&arm.body, io)?
                    };
                    if matches!(outcome, Outcome::Exit(_))
                        || self.flow.is_some()
                        || self.abort_script
                        || arm.terminator == syntax::CaseTerminator::Break
                    {
                        break;
                    }
                    fall_through = arm.terminator == syntax::CaseTerminator::FallThrough;
                }
                Ok(outcome)
            }
            CommandKind::For { name, words, body } => {
                let values = if let Some(words) = words {
                    let mut values = Vec::new();
                    for word in words {
                        match expand::fields(word, self, io, true) {
                            Ok(fields) => values.extend(fields),
                            Err(e) => {
                                return self.expansion_failure(e, io);
                            }
                        }
                    }
                    values
                } else {
                    self.positional.clone()
                };
                self.loop_depth += 1;
                let result = (|| {
                    let mut outcome = Outcome::Continue(0);
                    for value in values {
                        if let Err(message) = self.assign_value(name, value, false) {
                            return crate::language_builtins::fail(io, "for", message, 1);
                        }
                        outcome = self.execute_script(body, io)?;
                        if self.loop_action(outcome) {
                            break;
                        }
                    }
                    Ok(outcome)
                })();
                self.loop_depth -= 1;
                result
            }
            CommandKind::While {
                condition,
                body,
                until,
            } => {
                self.loop_depth += 1;
                let result = (|| {
                    let mut outcome = Outcome::Continue(0);
                    loop {
                        let test = self.with_errexit_ignored(true, |shell| {
                            shell.execute_script(condition, io)
                        })?;
                        if matches!(test, Outcome::Exit(_))
                            || self.flow.is_some()
                            || self.abort_script
                        {
                            outcome = test;
                            self.loop_action(test);
                            break;
                        }
                        if (test.status() == 0) == *until {
                            break;
                        }
                        outcome = self.execute_script(body, io)?;
                        if self.loop_action(outcome) {
                            break;
                        }
                    }
                    Ok(outcome)
                })();
                self.loop_depth -= 1;
                result
            }
        }
    }
    /// Consume one loop level. Continue(1) advances this loop; larger levels unwind.
    fn loop_action(&mut self, outcome: Outcome) -> bool {
        if self.abort_script {
            return true;
        }
        if matches!(outcome, Outcome::Exit(_)) {
            return true;
        }
        match self.flow {
            Some(Flow::Break(1)) => {
                self.flow = None;
                true
            }
            Some(Flow::Continue(1)) => {
                self.flow = None;
                false
            }
            Some(Flow::Break(n)) => {
                self.flow = Some(Flow::Break(n - 1));
                true
            }
            Some(Flow::Continue(n)) => {
                self.flow = Some(Flow::Continue(n - 1));
                true
            }
            Some(Flow::Return(_)) => true,
            None => false,
        }
    }
    pub(crate) fn capture(&self, source: &str, streams: &ShellIo) -> io::Result<(OsString, i32)> {
        if self.capture_depth >= 32 {
            return Err(io::Error::other("command substitution nesting limit (32)"));
        }
        let (mut reader, writer) = io::pipe()?;
        let mut io = streams.try_clone()?;
        io.set(1, Stream::Writer(writer))?;
        let mut child = self.subshell();
        child.capture_depth += 1;
        child.script_depth = 0;
        child.abort_script = false;
        // Bash clears -e in command substitutions; their caller observes the final status.
        child.options.errexit = false;
        thread::scope(|scope| {
            let collector = scope.spawn(move || {
                let mut bytes = Vec::new();
                reader.read_to_end(&mut bytes)?;
                Ok::<_, io::Error>(bytes)
            });
            let outcome = match syntax::parse_script(source) {
                Ok(script) => {
                    if let Some(redirect) = substitution_input(&script) {
                        child.read_substitution(redirect, &mut io)
                    } else {
                        child.execute_script(&script, &mut io)
                    }
                }
                Err(error) => {
                    io.err(format_args!("winsh: {error}\n"))?;
                    Ok(Outcome::Continue(2))
                }
            };
            let outcome = outcome.and_then(|outcome| child.finish(outcome.status(), &mut io));
            drop(io);
            let mut bytes = collector
                .join()
                .map_err(|_| io::Error::other("capture worker panicked"))??;
            while pop_line_ending(&mut bytes) {}
            if bytes.contains(&0) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "command substitution output contains NUL",
                ));
            }
            let text = String::from_utf8(bytes).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "command substitution output must be UTF-8",
                )
            })?;
            Ok((text.into(), outcome?))
        })
    }
    fn read_substitution(
        &mut self,
        redirect: &syntax::Redirection,
        io: &mut ShellIo,
    ) -> io::Result<Outcome> {
        if let Some(failure) = redirect::apply(self, std::slice::from_ref(redirect), io)? {
            return Ok(failure);
        }
        match io::copy(&mut io.input_file()?, io.output()) {
            Ok(_) => Ok(Outcome::Continue(0)),
            Err(error) => {
                io.err(format_args!("winsh: {error}\n"))?;
                Ok(Outcome::Continue(1))
            }
        }
    }
    pub fn interrupt(&mut self) {
        self.last_status = 130;
    }
    pub(crate) fn record(&mut self, outcome: Outcome) -> Outcome {
        self.last_status = outcome.status();
        outcome
    }
    pub(crate) fn env(&self, name: &str) -> Option<&OsStr> {
        platform::env_value(&self.environment, name)
    }
    // Keep cmd.exe's inherited PROMPT in the child environment. Interactive
    // shell references to PROMPT and PS1 share a single shell parameter.
    pub(crate) fn parameter_name<'a>(&self, name: &'a str) -> &'a str {
        match (self.options.interactive_parameters, name) {
            (true, "PROMPT") => "PS1",
            (true, "PROMPT2") => "PS2",
            _ => name,
        }
    }
    pub(crate) fn var(&self, name: &str) -> Option<&OsStr> {
        if let Some((base, key)) = variables::reference(name) {
            if let Some(array) = self.array(base) {
                return array.get(key);
            }
            return (key == "0").then(|| self.var(base)).flatten();
        }
        if let Some((prefix, key)) = name.split_once(':')
            && prefix.eq_ignore_ascii_case("env")
        {
            return self.env(key);
        }
        let name = self.parameter_name(name);
        if let Some(array) = self.array(name) {
            return array.get("0");
        }
        self.variables
            .get(name)
            .map(OsString::as_os_str)
            .or_else(|| self.env(name))
    }
    pub(crate) fn home(&self) -> Option<&OsStr> {
        self.var("HOME").or_else(|| {
            if cfg!(windows) {
                self.var("USERPROFILE")
            } else {
                None
            }
        })
    }
    pub(crate) fn set_env(&mut self, name: &str, value: OsString) {
        if name == "OPTIND" {
            self.option_scan.assign_index(&value);
        }
        self.unassigned_exports
            .retain(|key| !platform::env_name_eq(key, name));
        self.environment
            .retain(|(key, _)| !platform::env_name_eq(key, name));
        self.environment.push((name.into(), value));
    }
    pub(crate) fn set_var(&mut self, name: &str, value: OsString) {
        let name = self.parameter_name(name);
        let (base, key) = variables::reference(name).unwrap_or((name, "0"));
        if let Some(attrs) = self.attributes.get_mut(base)
            && let Some(array) = attrs.array.as_mut()
        {
            array.put(key, value);
            attrs.initialized = true;
            return;
        }
        if name == "OPTIND" {
            self.option_scan.assign_index(&value);
        }
        if self.env(name).is_some() || self.export_on_assignment(name) {
            self.set_env(name, value);
            self.variables.remove(name);
        } else {
            self.variables.insert(name.into(), value);
        }
    }
    pub(crate) fn unset(&mut self, name: &str) {
        let name = self.parameter_name(name);
        self.attributes.remove(name);
        if name == "OPTIND" {
            self.option_scan.index = 0;
        }
        self.unassigned_exports
            .retain(|key| !platform::env_name_eq(key, name));
        self.variables.remove(name);
        self.environment
            .retain(|(key, _)| !platform::env_name_eq(key, name));
    }
    pub(crate) fn export_on_assignment(&self, name: &str) -> bool {
        self.unassigned_exports
            .iter()
            .any(|key| platform::env_name_eq(key, name))
    }
    pub(crate) fn export_var(&mut self, name: &str) {
        if let Some(attrs) = self.attributes.get_mut(name)
            && attrs.array.is_some()
        {
            attrs.exported = true;
            return;
        }
        if let Some(value) = self.var(name).map(OsStr::to_owned) {
            self.variables.remove(name);
            self.set_env(name, value);
        } else if !self.export_on_assignment(name) {
            self.unassigned_exports.push(name.into());
        }
    }
    fn save_var(&self, name: &str) -> SavedVariable {
        SavedVariable {
            attributes: self.attributes.get(name).cloned(),
            option_scan: None,
            value: self.variables.get(name).cloned(),
            exported: self.env(name).map(OsStr::to_owned),
            export_on_assignment: self.export_on_assignment(name),
        }
    }
    // The first scope to shadow a variable holds its global binding.
    // Temporarily expose that binding for declare -g, even on a failed write.
    pub(crate) fn with_global<T>(&mut self, name: &str, write: impl FnOnce(&mut Self) -> T) -> T {
        let Some(index) = self
            .scopes
            .iter()
            .position(|scope| scope.contains_key(name))
        else {
            return write(self);
        };
        let local = self.save_local(name);
        let global = self.scopes[index].remove(name).unwrap();
        self.restore_var(name, global);
        let result = write(self);
        let updated = self.save_local(name);
        self.scopes[index].insert(name.into(), updated);
        self.restore_var(name, local);
        result
    }

    pub(crate) fn unexport(&mut self, name: &str) {
        if let Some(attrs) = self.attributes.get_mut(name) {
            attrs.exported = false;
        }
        if let Some(value) = self.env(name).map(OsStr::to_owned) {
            self.variables.insert(name.into(), value);
        }
        self.unassigned_exports
            .retain(|key| !platform::env_name_eq(key, name));
        self.environment
            .retain(|(key, _)| !platform::env_name_eq(key, name));
    }
    pub(crate) fn save_local(&self, name: &str) -> SavedVariable {
        let mut saved = self.save_var(name);
        if name == "OPTIND" {
            saved.option_scan = Some(self.option_scan.clone());
        }
        saved
    }
    pub(crate) fn publish_optind(&mut self) {
        let index = self.option_scan.index;
        let value = OsString::from(index.to_string());
        if let Some(saved) = &mut self.command_optind {
            // getopts writes its result to the caller even with a command prefix.
            if saved.exported.is_some() || saved.export_on_assignment {
                saved.exported = Some(value.clone());
                saved.value = None;
            } else {
                saved.value = Some(value.clone());
            }
        }
        self.set_var("OPTIND", value);
        // Publishing index 1 while partway through a group is not an explicit reset.
        self.option_scan.index = index;
    }
    fn restore_var(&mut self, name: &str, saved: SavedVariable) {
        self.unset(name);
        if let Some(attrs) = saved.attributes {
            self.attributes.insert(name.into(), attrs);
        }
        if let Some(v) = saved.value {
            if name == "OPTIND" {
                self.option_scan.assign_index(&v);
            }
            self.variables.insert(name.into(), v);
        }
        if let Some(v) = saved.exported {
            self.set_env(name, v);
        } else if saved.export_on_assignment {
            self.unassigned_exports.push(name.into());
        }
        if let Some(scan) = saved.option_scan {
            self.option_scan = scan;
        }
    }
    pub(crate) fn parameter_is_set(&self, name: &str) -> bool {
        if name == "0" {
            true
        } else if let Ok(n) = name.parse::<usize>() {
            n > 0 && n <= self.positional.len()
        } else if matches!(name, "@" | "*") {
            !self.positional.is_empty()
        } else {
            matches!(name, "?" | "#" | "$" | "-")
                || (name == "!" && self.jobs.last_pid.is_some())
                || self.var(name).is_some()
        }
    }
    pub(crate) fn parameter(&self, name: &str) -> OsString {
        match name {
            "0" => self.arg0.clone(),
            "?" => self.last_status.to_string().into(),
            "#" => self.positional.len().to_string().into(),
            "-" => {
                let mut flags = String::new();
                if self.options.errexit {
                    flags.push('e');
                }
                if self.options.nounset {
                    flags.push('u');
                }
                flags.into()
            }
            "$" => self.shell_pid.to_string().into(),
            "!" => self
                .jobs
                .last_pid
                .map(|pid| pid.to_string())
                .unwrap_or_default()
                .into(),
            "*" | "@" => {
                let separator = self
                    .var("IFS")
                    .filter(|_| name == "*")
                    .map(|v| {
                        v.to_string_lossy()
                            .chars()
                            .next()
                            .map(|c| c.to_string())
                            .unwrap_or_default()
                    })
                    .unwrap_or_else(|| " ".into());
                let mut out = OsString::new();
                for (i, arg) in self.positional.iter().enumerate() {
                    if i > 0 {
                        out.push(&separator);
                    }
                    out.push(arg);
                }
                out
            }
            _ => {
                if let Ok(n) = name.parse::<usize>() {
                    self.positional
                        .get(n.wrapping_sub(1))
                        .cloned()
                        .unwrap_or_default()
                } else {
                    self.var(name).unwrap_or_default().to_owned()
                }
            }
        }
    }
}
// Bash's $(<file) shorthand applies only to a lone stdin file redirection.
fn substitution_input(script: &Script) -> Option<&syntax::Redirection> {
    let [list] = script.lists.as_slice() else {
        return None;
    };
    let [pipeline] = list.pipelines.as_slice() else {
        return None;
    };
    let [command] = pipeline.commands.as_slice() else {
        return None;
    };
    let CommandKind::Simple(simple) = &command.kind else {
        return None;
    };
    let [redirect] = simple.redirections.as_slice() else {
        return None;
    };
    (list.background.is_none()
        && !pipeline.negated
        && simple.words.is_empty()
        && redirect.kind == syntax::RedirectionKind::Input
        && redirect.descriptor.unwrap_or(0) == 0)
        .then_some(redirect)
}

pub(crate) use crate::variables::assignment;
