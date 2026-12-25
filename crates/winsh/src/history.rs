use crate::{Shell, ShellIo};
use std::{collections::VecDeque, ffi::OsString, fs, io, path::PathBuf, sync::Arc};

#[derive(Clone, Default)]
pub(crate) struct History {
    // Subshells can list the parent's entries, but only the interactive owner
    // can clear the file. Workers inherit the list without the path.
    pub entries: Arc<VecDeque<String>>,
    pub path: Option<PathBuf>,
}

impl Shell {
    pub const HISTORY_LIMIT: usize = 1000;

    /// Seed the session from the interactive editor's decoded history.
    pub fn initialize_history(&mut self, path: Option<PathBuf>, entries: VecDeque<String>) {
        self.history = History {
            entries: Arc::new(entries),
            path,
        };
    }

    pub fn history_is_empty(&self) -> bool {
        self.history.entries.is_empty()
    }

    /// Filter a complete submission before it reaches recall or persistent storage.
    pub fn remember_command(&mut self, source: &str) -> bool {
        if source.trim().is_empty() {
            return false;
        }
        if let Some(control) = self.var("HISTCONTROL") {
            for option in control.to_string_lossy().split(':') {
                if matches!(option, "ignorespace" | "ignoreboth") && source.starts_with(' ') {
                    return false;
                }
                if matches!(option, "ignoredups" | "ignoreboth")
                    && self
                        .history
                        .entries
                        .back()
                        .is_some_and(|last| last == source)
                {
                    return false;
                }
            }
        }
        let entries = Arc::make_mut(&mut self.history.entries);
        entries.push_back(source.to_owned());
        if entries.len() > Self::HISTORY_LIMIT {
            entries.pop_front();
        }
        true
    }

    pub(crate) fn history_builtin(
        &mut self,
        args: &[OsString],
        io: &mut ShellIo,
    ) -> io::Result<i32> {
        let entries = &self.history.entries;
        let count = match args {
            [] => Some(entries.len()),
            [flag] if flag == "-c" => {
                self.history.entries = Arc::default();
                if let Some(path) = &self.history.path
                    && let Err(error) = clear_file(path)
                {
                    io.err(format_args!(
                        "winsh: history: cannot clear {}: {error}\n",
                        path.display()
                    ))?;
                    return Ok(1);
                }
                return Ok(0);
            }
            [arg] => arg.to_str().and_then(|s| s.parse::<usize>().ok()),
            _ => None,
        };
        let Some(count) = count else {
            io.err(format_args!(
                "winsh: history: expected history [COUNT] or history -c\n"
            ))?;
            return Ok(2);
        };
        for (i, entry) in entries
            .iter()
            .enumerate()
            .skip(entries.len().saturating_sub(count))
        {
            io.out(format_args!("{:5}  {entry}\n", i + 1))?;
        }
        Ok(0)
    }
}

fn clear_file(path: &std::path::Path) -> io::Result<()> {
    // Take the same lock as rustyline's append before truncating the file.
    let file = match fs::OpenOptions::new().write(true).open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    let mut lock = fd_lock::RwLock::new(file);
    lock.write()?.set_len(0)
}
