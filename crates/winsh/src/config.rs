use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};
use tempfile::{Builder, NamedTempFile};

pub struct Config {
    name: &'static str,
    defaults: &'static [u8],
}

pub const PROFILE: Config = Config {
    name: "winshrc",
    defaults: include_bytes!("../winshrc"),
};

pub fn edit_target(flag: &str) -> Option<Config> {
    match flag {
        "--edit-winshrc" => Some(PROFILE),
        "--edit-settings" => Some(SETTINGS),
        "--edit-keymap" => Some(KEYMAP),
        _ => None,
    }
}

pub fn edit(
    shell: &mut crate::Shell,
    config: Config,
    io: &mut crate::ShellIo,
) -> io::Result<crate::Outcome> {
    let dir = shell
        .config_dir()
        .ok_or_else(|| io::Error::other("could not locate the winsh configuration directory"))?;
    let path = dir.join(config.name);
    if !path.try_exists()? {
        fs::create_dir_all(&dir)?;
        let mut temp = NamedTempFile::new_in(&dir)?;
        temp.write_all(config.defaults)?;
        if let Err(error) = temp.persist_noclobber(&path)
            && error.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error.error);
        }
    }
    crate::editor::open(shell, &path, io)
}

pub const SETTINGS: Config = Config {
    name: "settings.json",
    defaults: include_bytes!("../../winsh-terminal/assets/settings.json"),
};
pub const KEYMAP: Config = Config {
    name: "keymap.json",
    defaults: include_bytes!("../../winsh-terminal/assets/keymap.json"),
};

pub fn restore(dir: &Path, files: &[Config]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    // Prepare every replacement and backup before changing either live file.
    let mut pending = Vec::new();
    for config in files {
        let path = dir.join(config.name);
        let mut replacement = NamedTempFile::new_in(dir)?;
        replacement.write_all(config.defaults)?;
        let exists = match File::open(&path) {
            Ok(mut source) => {
                let mut backup = Builder::new()
                    .prefix(&format!("{}.", config.name))
                    .suffix(".bak")
                    .tempfile_in(dir)?;
                io::copy(&mut source, &mut backup)?;
                backup.as_file().sync_all()?;
                let (_, saved) = backup.keep()?;
                writeln!(io::stdout(), "Backup saved to {}", saved.display())?;
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{}: {error}", path.display()),
                ));
            }
        };
        pending.push((path, replacement, exists));
    }
    for (path, replacement, exists) in pending {
        if exists {
            replacement.persist(&path)?;
        } else {
            replacement.persist_noclobber(&path)?;
        }
        writeln!(io::stdout(), "Restored {}", path.display())?;
    }
    Ok(())
}
