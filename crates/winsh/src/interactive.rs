//! Line editing and per-user history for the interactive CLI.
use std::{
    borrow::Cow,
    env, fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    task::Poll,
};

use rustyline::{
    Changeset, CompletionType, Config, Context, Editor, Event, EventHandler, Helper,
    completion::{Completer, Pair},
    error::ReadlineError,
    highlight::{CmdKind, Highlighter},
    hint::Hinter,
    history::{DefaultHistory, SearchDirection},
    line_buffer::LineBuffer,
    validate::Validator,
};
#[cfg(windows)]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use winsh::{CompletionContext, Prompt, Shell, ShellIo};

use crate::console;
mod selection;
use selection::InputSelection;

struct ShellCompleter {
    session: CompletionContext,
    pending: String,
    prompt: Prompt,
    updated: OnceLock<Prompt>,
    autosuggestions: bool,
    selection: InputSelection,
}

impl Completer for ShellCompleter {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        if self.selection.has_edit() {
            return Ok((
                pos,
                vec![Pair {
                    display: String::new(),
                    replacement: String::new(),
                }],
            ));
        }
        let before = format!("{}{}", self.pending, &line[..pos]);
        let candidates = self
            .session
            .candidates(&before, &line[pos..])
            .into_iter()
            .map(|(display, replacement)| Pair {
                display,
                replacement,
            })
            .collect();
        Ok((pos, candidates))
    }

    fn update(&self, line: &mut LineBuffer, start: usize, elected: &str, changes: &mut Changeset) {
        if !self.selection.apply_edit(line, changes) {
            line.replace(start..line.pos(), elected, changes);
        }
    }
}

impl Hinter for ShellCompleter {
    type Hint = String;

    fn hint(&self, line: &str, _: usize, ctx: &Context<'_>) -> Option<String> {
        if !self.autosuggestions || (line.is_empty() && self.pending.is_empty()) {
            return None;
        }
        let prefix = if self.pending.is_empty() {
            Cow::Borrowed(line)
        } else {
            Cow::Owned(format!("{}{line}", self.pending))
        };
        let history = ctx.history();
        let newest = history.len().checked_sub(1)?;
        let matched = history
            .starts_with(&prefix, newest, SearchDirection::Reverse)
            .ok()??;
        let suffix = matched.entry.strip_prefix(prefix.as_ref())?;
        // History may contain literal terminal controls. Only render command text.
        if suffix.is_empty()
            || suffix
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return None;
        }
        Some(suffix.to_owned())
    }
}
impl Validator for ShellCompleter {}
impl Highlighter for ShellCompleter {
    fn highlight<'l>(&self, line: &'l str, pos: usize) -> Cow<'l, str> {
        self.selection.highlight(line, pos)
    }

    fn highlight_char(&self, _: &str, pos: usize, kind: CmdKind) -> bool {
        self.selection.needs_highlight(pos, kind)
    }

    fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
        Cow::Owned(format!("\x1b[90m{hint}\x1b[39m"))
    }

    fn highlight_prompt<'b, 's: 'b, 'p: 'b>(
        &'s self,
        prompt: &'p str,
        default: bool,
    ) -> Cow<'b, str> {
        Cow::Borrowed(if default {
            &self.updated.get().unwrap_or(&self.prompt).display
        } else {
            prompt
        })
    }
}
impl Helper for ShellCompleter {
    fn poll_prompt(&self) -> Poll<Option<&str>> {
        self.prompt
            .poll_update()
            .map(|update| update.map(|prompt| self.updated.get_or_init(|| prompt).visible.as_str()))
    }
}

type LineEditor = Editor<ShellCompleter, DefaultHistory>;

pub enum Input {
    Redirected(fs::File),
    Console,
    Edited(Box<CommandEditor>),
}

impl Input {
    pub fn new(interactive: bool, shell: &mut Shell) -> io::Result<Self> {
        if !interactive {
            return console::redirected_stdin().map(Self::Redirected);
        }
        // Screen editing needs a visible prompt and must not write into a pipe.
        // Rustyline falls back to buffered stdin for these terminal types.
        // Keep our cooked reader there so Ctrl+C still cancels a pending read.
        let basic_terminal = env::var("TERM").is_ok_and(|term| {
            ["dumb", "cons25", "emacs"]
                .iter()
                .any(|name| term.eq_ignore_ascii_case(name))
        });
        if !io::stdout().is_terminal() || !io::stderr().is_terminal() || basic_terminal {
            return Ok(Self::Console);
        }
        Ok(Self::Edited(Box::new(CommandEditor::new(shell)?)))
    }

    pub fn read_line(
        &mut self,
        shell: &Shell,
        streams: &mut ShellIo,
        pending: &str,
        line: &mut String,
    ) -> io::Result<usize> {
        if let Self::Redirected(file) = self {
            return console::read_line_unbuffered(file, line);
        }
        if let Self::Edited(editor) = self {
            // A history -c in the preceding command or prompt hook must also
            // remove recall, search and suggestions before the next keystroke.
            if shell.history_is_empty() {
                editor.lines.clear_history().map_err(io::Error::other)?;
            }
            let prompt = shell.render_editable_prompt(!pending.is_empty(), streams)?;
            let visible = prompt.visible.clone();
            if let Some(dir) = shell.config_dir()
                && let Ok(enabled) = read_autosuggestions(&dir.join("settings.json"))
            {
                editor.autosuggestions = enabled;
            }
            let selection = InputSelection::default();
            editor.lines.bind_sequence(
                Event::Any,
                EventHandler::Conditional(Box::new(selection.clone())),
            );
            editor.lines.set_helper(Some(ShellCompleter {
                session: shell.completion_context(),
                pending: pending.to_owned(),
                prompt,
                updated: OnceLock::new(),
                autosuggestions: editor.autosuggestions,
                selection: selection.clone(),
            }));
            let result = {
                #[cfg(windows)]
                let _prompt = console::advertise_prompt();
                editor.lines.readline(&visible)
            };
            selection.clear();
            return match result {
                Ok(source) => {
                    *line = source;
                    #[cfg(windows)]
                    if editor.eof.0.swap(false, Ordering::Relaxed) {
                        return Ok(line.len());
                    }
                    line.push('\n');
                    Ok(line.len())
                }
                Err(ReadlineError::Interrupted) => Err(io::ErrorKind::Interrupted.into()),
                Err(ReadlineError::Eof) => Ok(0),
                Err(error) => Err(io::Error::other(error)),
            };
        }
        let prompt = shell.render_prompt(!pending.is_empty(), streams)?;
        write!(io::stderr(), "{}", prompt.display)?;
        io::stderr().flush()?;
        let read = console::read_line(line);
        if matches!(&read, Ok(0))
            || matches!(&read, Err(e) if e.kind() == io::ErrorKind::Interrupted)
        {
            writeln!(io::stderr())?;
        }
        read
    }

    pub fn remember(&mut self, shell: &mut Shell, source: &str) {
        if !matches!(self, Self::Redirected(_))
            && shell.remember_command(source)
            && let Self::Edited(editor) = self
        {
            editor.remember(source);
        }
    }
}

pub struct CommandEditor {
    lines: LineEditor,
    path: Option<PathBuf>,
    autosuggestions: bool,
    #[cfg(windows)]
    eof: ConsoleEof,
}

// ReadConsoleW delivers any pending text without a newline on Ctrl+Z.
// Rustyline's usual EOF binding only works on an empty buffer.
#[cfg(windows)]
#[derive(Clone, Default)]
struct ConsoleEof(Arc<AtomicBool>);

#[cfg(windows)]
impl rustyline::ConditionalEventHandler for ConsoleEof {
    fn handle(
        &self,
        _: &rustyline::Event,
        _: rustyline::RepeatCount,
        _: bool,
        _: &rustyline::EventContext<'_>,
    ) -> Option<rustyline::Cmd> {
        self.0.store(true, Ordering::Relaxed);
        Some(rustyline::Cmd::AcceptLine)
    }
}

impl CommandEditor {
    fn new(shell: &mut Shell) -> io::Result<Self> {
        let config = Config::builder()
            .completion_type(CompletionType::List)
            .auto_add_history(false)
            // HISTCONTROL is evaluated per command. Keep previously accepted
            // entries intact when loading and merging another tab's history.
            .history_ignore_dups(false)
            .map_err(io::Error::other)?
            .max_history_size(Shell::HISTORY_LIMIT)
            .map_err(io::Error::other)?
            .build();
        let mut lines = LineEditor::with_config(config).map_err(io::Error::other)?;
        #[cfg(windows)]
        let eof = {
            let eof = ConsoleEof::default();
            lines.bind_sequence(
                rustyline::KeyEvent::ctrl('Z'),
                rustyline::EventHandler::Conditional(Box::new(eof.clone())),
            );
            eof
        };
        let path = history_path().filter(|path| match load_history(&mut lines, path) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("winsh: cannot load history {}: {error}", path.display());
                false
            }
        });
        shell.initialize_history(path.clone(), lines.history().into_iter().cloned().collect());
        Ok(Self {
            lines,
            path,
            autosuggestions: true,
            #[cfg(windows)]
            eof,
        })
    }

    fn remember(&mut self, source: &str) {
        if let Ok(true) = self.lines.add_history_entry(source)
            && let Some(path) = &self.path
            && let Err(error) = self.lines.append_history(path)
        {
            eprintln!("winsh: cannot save history {}: {error}", path.display());
            self.path = None;
        }
    }
}

fn read_autosuggestions(path: &Path) -> io::Result<bool> {
    #[derive(Default, serde::Deserialize)]
    struct ShellSettings {
        autosuggestions: Option<bool>,
    }
    #[derive(serde::Deserialize)]
    struct Settings {
        #[serde(default)]
        shell: ShellSettings,
    }
    let json = match fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(true),
        result => result?,
    };
    let settings: Settings = serde_json::from_str(json.trim_start_matches('\u{feff}'))?;
    Ok(settings.shell.autosuggestions.unwrap_or(true))
}

fn load_history(lines: &mut LineEditor, path: &Path) -> rustyline::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Create without truncation so simultaneous first sessions both use the
    // history backend's locked append, even when the file starts out empty.
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?;
    lines.load_history(path)
}

fn history_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("WINSH_HISTORY_FILE") {
        return (!path.is_empty()).then(|| PathBuf::from(path));
    }
    #[cfg(windows)]
    let root = env::var_os("LOCALAPPDATA")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    #[cfg(unix)]
    let root = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/state")));
    root.map(|root| root.join("winsh").join("history"))
}
