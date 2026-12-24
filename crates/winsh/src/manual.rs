//! Offline help. Looking up a command must never run it or load the user's profile.
use crate::ShellIo;
use std::{ffi::OsString, io};

mod pages;
#[cfg(windows)]
mod windows;

const TOUR: &str = "\
Using the manual
  man [COMMAND]      Read about a command or topic. Try 'man ls' or 'man prompt'.
  man -k [KEYWORD]   Search names and summaries. Try 'man -k file'.
  help --all         List all commands and topics in the manual

At the prompt
  Tab                Complete a command, path or manual topic
  Up arrow           Recall a previous command
  Right arrow        Accept the gray suggestion at the end of the line

Shell guides
  man alias          How do I see what an alias expands to?
  man type           Which command will run? Use 'which' for files on PATH.
  man history        How do I reuse commands from earlier sessions?
  man prompt         What do the Git symbols and colors mean?
  man paths          How do I run a program whose path contains spaces?
  man jobs           How do I run a command in the background?
  man pipelines      How do I send output to a file or another command?

Configuration files
  man winshrc        Change the welcome message, prompt and aliases
";

#[cfg(windows)]
const WINDOWS_TOUR: &str =
    "  man settings.json  Change the font, command suggestions and new tab folder
  Both files live in %APPDATA%\\winsh.

Windows guides
  man startup        How do I run .sh scripts at Windows sign-in?
  man pkg            How do I install software with WinGet?
  man ip             How do I find my local and public IP addresses?
  man update         What happens when I update winsh?
  man terminal       How do I switch tabs or change keyboard shortcuts?
  man -k volume      Which commands work with disks and volumes?
";

struct Page {
    names: &'static [&'static str],
    summary: &'static str,
    usage: &'static str,
    example: &'static str,
}

const fn page(
    names: &'static [&'static str],
    summary: &'static str,
    usage: &'static str,
    example: &'static str,
) -> Page {
    Page {
        names,
        summary,
        usage,
        example,
    }
}

fn entries() -> impl Iterator<Item = (&'static str, &'static Page)> {
    let pages = pages::PAGES.iter();
    #[cfg(windows)]
    let pages = pages.chain(windows::PAGES);
    pages.flat_map(|page| page.names.iter().map(move |&name| (name, page)))
}

pub(super) fn names() -> impl Iterator<Item = &'static str> {
    entries().map(|(name, _)| name)
}

pub(super) fn run(command: &str, args: &[OsString], io: &mut ShellIo) -> io::Result<i32> {
    let query = match args {
        [] => {
            io.out(format_args!("{TOUR}"))?;
            #[cfg(windows)]
            io.out(format_args!("{WINDOWS_TOUR}"))?;
            return Ok(0);
        }
        [flag] if flag == "--all" => String::new(),
        [flag, word] if flag == "-k" && !word.is_empty() => word.to_string_lossy().to_lowercase(),
        [topic] if !topic.to_string_lossy().starts_with('-') => {
            if let Some((name, page)) = entries().find(|(name, _)| topic == *name) {
                io.out(format_args!(
                    "{name} - {}\n\n{}\n\nEXAMPLES\n    {}\n",
                    page.summary,
                    page.usage.trim_end(),
                    page.example
                ))?;
                return Ok(0);
            }
            io.err(format_args!(
                "{command}: no manual entry for '{}'. Try help --all.\n",
                topic.to_string_lossy()
            ))?;
            return Ok(1);
        }
        _ => {
            io.err(format_args!(
                "Usage: {command} [COMMAND] | {command} -k [KEYWORD] | {command} --all\n"
            ))?;
            return Ok(2);
        }
    };
    let mut matches: Vec<_> = entries()
        .filter(|(name, page)| {
            name.contains(&query) || page.summary.to_lowercase().contains(&query)
        })
        .collect();
    if matches.is_empty() {
        io.err(format_args!(
            "{command}: no matches for '{query}'. Try help --all.\n"
        ))?;
        return Ok(1);
    }
    matches.sort_unstable_by_key(|&(name, _)| name);
    for (name, page) in matches {
        io.out(format_args!("{name:18} {}\n", page.summary))?;
    }
    Ok(0)
}

#[test]
fn every_command_has_one_page() {
    let mut seen = std::collections::HashSet::new();
    for name in names() {
        assert!(seen.insert(name), "duplicate manual page for {name}");
    }
    for name in
        crate::builtins::names().chain(crate::Utility::COMMANDS.iter().map(|&(name, _)| name))
    {
        assert!(seen.contains(name), "missing manual page for {name}");
    }
}
