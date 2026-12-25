//! The winsh shell engine, independent of its terminal frontend.

pub mod syntax;

mod aliases;
mod arithmetic;
mod builtins;
mod completion;
mod conditional;
pub mod config;
mod controls;
mod editor;
mod exec;
mod expand;
mod glob;
mod history;
mod ifs;
mod jobs;
mod language_builtins;
mod lookup;
mod manual;
mod pipeline;
mod platform;
#[cfg(windows)]
mod powershell;
mod prompt;
mod redirect;
mod shell;
#[cfg(windows)]
mod startup;
mod streams;
mod traps;
#[cfg(windows)]
mod update;
mod utilities;
mod variables;

pub use completion::CompletionContext;
pub use jobs::{interrupt_foreground, stop_foreground};
pub use prompt::Prompt;
pub use shell::{Outcome, Shell};
pub use streams::ShellIo;
pub use traps::notify_signal;
pub use utilities::Utility;
