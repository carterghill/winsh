use super::settings::{Config, ConfigFile, TerminalSettings};
use crate::input::Modifiers;
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::PathBuf,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Action {
    PreviousTab,
    NextTab,
    MoveTabLeft,
    MoveTabRight,
    NewTab,
    CloseTab,
    Find,
    WordLeft,
    WordRight,
    Copy,
    Paste,
    ScrollPageUp,
    ScrollPageDown,
    IncreaseFontSize,
    DecreaseFontSize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(try_from = "String")]
pub(super) struct Chord {
    code: u16,
    modifiers: Modifiers,
}

// Windows virtual key codes occupy a single byte.
pub(super) const WHEEL_UP: u16 = 0x100;
pub(super) const WHEEL_DOWN: u16 = 0x101;

impl TryFrom<String> for Chord {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let normalized = text.to_ascii_lowercase();
        let mut parts = normalized.rsplit('+').map(str::trim);
        let key = parts.next().unwrap_or_default();
        let code = match key {
            "plus" | "=" => VK_OEM_PLUS,
            "minus" | "-" => VK_OEM_MINUS,
            "add" => VK_ADD,
            "subtract" => VK_SUBTRACT,
            "wheelup" => WHEEL_UP,
            "wheeldown" => WHEEL_DOWN,
            "left" => VK_LEFT,
            "right" => VK_RIGHT,
            "up" => VK_UP,
            "down" => VK_DOWN,
            "home" => VK_HOME,
            "end" => VK_END,
            "pageup" => VK_PRIOR,
            "pagedown" => VK_NEXT,
            "tab" => VK_TAB,
            "insert" => VK_INSERT,
            "delete" => VK_DELETE,
            "backspace" => VK_BACK,
            "enter" => VK_RETURN,
            "space" => VK_SPACE,
            "escape" => VK_ESCAPE,
            _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
                u16::from(key.as_bytes()[0].to_ascii_uppercase())
            }
            _ => key
                .strip_prefix('f')
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|n| (1..=12).contains(n))
                .map(|n| VK_F1 + n - 1)
                .ok_or_else(|| format!("unknown key in {text:?}"))?,
        };
        let mut modifiers = Modifiers::default();
        for part in parts {
            let modifier = match part {
                "ctrl" | "control" => &mut modifiers.control,
                "alt" => &mut modifiers.alt,
                "shift" => &mut modifiers.shift,
                _ => return Err(format!("unknown modifier {part:?} in {text:?}")),
            };
            if *modifier {
                return Err(format!("duplicate modifier {part:?} in {text:?}"));
            }
            *modifier = true;
        }
        Ok(Self { code, modifiers })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(transparent)]
pub(super) struct Keymap(HashMap<Chord, Action>);

impl Keymap {
    pub fn open(path: PathBuf) -> ConfigFile<Self> {
        // Remove the old dev binding only from an untouched starter file.
        let previous = Self::STARTER.replace(
            "  \"ctrl+shift+c\"",
            "\n  \"ctrl+shift+f\": \"find\",\n  \"ctrl+shift+c\"",
        );
        if fs::read(&path).is_ok_and(|bytes| bytes == previous.as_bytes())
            && let Ok(mut temp) = tempfile::NamedTempFile::new_in(path.parent().unwrap())
            && temp.write_all(Self::STARTER.as_bytes()).is_ok()
        {
            let _ = temp.persist(&path);
        }
        ConfigFile::open(path)
    }

    pub fn action(
        &self,
        code: u16,
        modifiers: Modifiers,
        settings: &TerminalSettings,
    ) -> Option<Action> {
        let chord = Chord { code, modifiers };
        // An existing keymap binding for this key always takes priority.
        self.0.get(&chord).copied().or_else(|| {
            [
                (&settings.search_shortcut, Action::Find),
                (
                    &settings.increase_font_size_shortcut,
                    Action::IncreaseFontSize,
                ),
                (
                    &settings.decrease_font_size_shortcut,
                    Action::DecreaseFontSize,
                ),
            ]
            .into_iter()
            .find_map(|(keys, action)| keys.contains(&chord).then_some(action))
        })
    }
}

impl Config for Keymap {
    const STARTER: &'static str = include_str!("../../assets/keymap.json");

    fn parse(json: &str) -> io::Result<Self> {
        Ok(serde_json::from_str(json)?)
    }
}

impl Default for Keymap {
    fn default() -> Self {
        Self::parse(Self::STARTER).expect("the bundled keymap must be valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_bindings_and_keymap_overrides() {
        assert_eq!(
            TerminalSettings::parse(TerminalSettings::STARTER).unwrap(),
            TerminalSettings::default()
        );
        let settings = TerminalSettings::parse(
            r#"{"terminal":{
            "increase_font_size_shortcut":["alt+wheelup","ctrl+i"],
            "decrease_font_size_shortcut":null,
            "search_shortcut":["ctrl+f","ctrl+s"]
        }}"#,
        )
        .unwrap();
        let map = Keymap::parse(r#"{"ctrl+wheelup":"decrease_font_size"}"#).unwrap();
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        assert_eq!(
            map.action(WHEEL_UP, alt, &settings),
            Some(Action::IncreaseFontSize)
        );
        assert_eq!(
            map.action(VK_I, ctrl, &settings),
            Some(Action::IncreaseFontSize)
        );
        assert_eq!(
            map.action(WHEEL_UP, ctrl, &settings),
            Some(Action::DecreaseFontSize)
        );
        assert_eq!(map.action(VK_OEM_PLUS, ctrl, &settings), None);
        assert_eq!(map.action(WHEEL_DOWN, ctrl, &settings), None);
        assert_eq!(map.action(VK_S, ctrl, &settings), Some(Action::Find));
    }

    #[test]
    fn only_the_unmodified_dev_keymap_loses_the_old_find_binding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keymap.json");
        let chord = Modifiers {
            control: true,
            shift: true,
            alt: false,
        };
        let open = || Keymap::open(path.clone()).current.unwrap();
        let previous = Keymap::STARTER.replace(
            "  \"ctrl+shift+c\":",
            "\n  \"ctrl+shift+f\": \"find\",\n  \"ctrl+shift+c\":",
        );
        fs::write(&path, previous).unwrap();
        assert_eq!(
            open().action(VK_F, chord, &TerminalSettings::default()),
            None
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), Keymap::STARTER);
        let custom = r#"{"ctrl+shift+f":"copy","ctrl+shift+g":"find"}"#;
        fs::write(&path, custom).unwrap();
        let map = open();
        let settings = TerminalSettings {
            search_shortcut: vec![Chord {
                code: VK_F,
                modifiers: chord,
            }],
            ..TerminalSettings::default()
        };
        assert_eq!(map.action(VK_F, chord, &settings), Some(Action::Copy));
        assert_eq!(map.action(VK_G, chord, &settings), Some(Action::Find));
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);
    }
}
