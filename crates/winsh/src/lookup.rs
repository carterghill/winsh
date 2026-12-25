//! Shared command descriptions for command -v, type and which.
use crate::{Outcome, Shell, ShellIo, Utility, aliases, builtins, exec, language_builtins::fail};
use std::{
    ffi::{OsStr, OsString},
    io,
    path::PathBuf,
};

enum Found<'a> {
    Alias(&'a aliases::Alias),
    Keyword,
    Function,
    Builtin,
    Utility,
    File(PathBuf),
    #[cfg(windows)]
    PowerShell(&'static str),
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Command,
    Description,
    Kind,
    Path,
}

struct Options {
    format: Format,
    all: bool,
    files_only: bool,
    skip_functions: bool,
}

impl Options {
    fn lookup<'a>(&self, shell: &'a Shell, arg: &OsStr) -> Vec<Found<'a>> {
        let mut found = Vec::new();
        if !self.files_only
            && let Some(name) = arg.to_str()
        {
            if let Some(alias) = shell.aliases.get(name) {
                found.push(Found::Alias(alias));
            }
            if matches!(
                name,
                "if" | "then"
                    | "elif"
                    | "else"
                    | "fi"
                    | "for"
                    | "in"
                    | "do"
                    | "done"
                    | "while"
                    | "until"
                    | "case"
                    | "esac"
                    | "{"
                    | "}"
                    | "!"
                    | "[["
                    | "]]"
            ) {
                found.push(Found::Keyword);
            }
            if !self.skip_functions && shell.functions.contains_key(name) {
                found.push(Found::Function);
            }
            if builtins::recognizes(arg) {
                found.push(Found::Builtin);
            } else if Utility::from_name(arg).is_some() {
                found.push(Found::Utility);
            }
        }
        if self.all {
            found.extend(
                exec::all_command_paths(shell, arg)
                    .into_iter()
                    .map(Found::File),
            );
        } else if found.is_empty() {
            if let Ok(path) = exec::command_path(shell, arg) {
                found.push(Found::File(path));
            }
        } else {
            found.truncate(1);
        }
        #[cfg(windows)]
        if found.is_empty()
            && !self.files_only
            && let Some(target) = crate::powershell::lookup(shell, arg)
        {
            found.push(Found::PowerShell(target));
        }
        found
    }
}

impl Found<'_> {
    fn print(&self, name: &str, format: Format, io: &mut ShellIo) -> io::Result<()> {
        if format == Format::Kind {
            let kind = match self {
                Self::Alias(_) => "alias",
                Self::Keyword => "keyword",
                Self::Function => "function",
                Self::Builtin | Self::Utility => "builtin",
                Self::File(_) => "file",
                #[cfg(windows)]
                Self::PowerShell(_) => "powershell",
            };
            return io.out(format_args!("{kind}\n"));
        }
        if let Self::File(path) = self {
            #[cfg(windows)]
            let path = path.to_string_lossy().replace('\\', "/");
            #[cfg(unix)]
            let path = path.display();
            return if format == Format::Description {
                io.out(format_args!("{name} is {path}\n"))
            } else {
                io.out(format_args!("{path}\n"))
            };
        }
        if format == Format::Path {
            return Ok(());
        }
        if format == Format::Command {
            return match self {
                Self::Alias(alias) => aliases::display(name, alias, io),
                _ => io.out(format_args!("{name}\n")),
            };
        }
        let description = match self {
            Self::Alias(alias) => {
                return io.out(format_args!("{name} is aliased to '{}'\n", alias.source));
            }
            Self::Keyword => "a shell keyword",
            Self::Function => "a function",
            Self::Builtin => "a shell builtin",
            Self::Utility => "a bundled winsh utility",
            #[cfg(windows)]
            Self::PowerShell(target) => {
                return io.out(format_args!("{name} is PowerShell {target}\n"));
            }
            Self::File(_) => unreachable!(),
        };
        io.out(format_args!("{name} is {description}\n"))
    }
}

pub(crate) fn describe(
    shell: &Shell,
    command: &str,
    mut args: &[OsString],
    io: &mut ShellIo,
) -> io::Result<Outcome> {
    let mut options = Options {
        format: match command {
            "command" => Format::Command,
            "which" => Format::Path,
            _ => Format::Description,
        },
        files_only: command == "which",
        all: false,
        skip_functions: false,
    };
    // command already consumed its options, including a possible --.
    if command != "command" {
        while let Some(flag) = args.first().and_then(|a| a.to_str()) {
            if !flag.starts_with('-') || flag == "-" {
                break;
            }
            args = &args[1..];
            if flag == "--" {
                break;
            }
            for option in flag[1..].chars() {
                match option {
                    'a' => options.all = true,
                    'f' if command == "type" => options.skip_functions = true,
                    't' if command == "type" => options.format = Format::Kind,
                    'p' | 'P' if command == "type" => {
                        options.format = Format::Path;
                        options.files_only = option == 'P';
                    }
                    _ => return fail(io, command, format!("invalid option: -{option}"), 2),
                }
            }
        }
    }
    if command == "which" && args.is_empty() {
        return fail(io, command, "expected [-a] [--] NAME ...", 2);
    }
    let mut resolved = 0;
    for arg in args {
        let name = arg.to_string_lossy();
        let found = options.lookup(shell, arg);
        if !found.is_empty() {
            resolved += 1;
        } else if options.format == Format::Description {
            io.err(format_args!("winsh: type: {name}: not found\n"))?;
        }
        for item in found {
            item.print(&name, options.format, io)?;
        }
    }
    let success = if command == "command" {
        resolved > 0
    } else {
        resolved == args.len()
    };
    Ok(Outcome::Continue(i32::from(!success)))
}
