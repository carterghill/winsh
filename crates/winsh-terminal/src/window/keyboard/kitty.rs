//! Encode negotiated keyboard events before ConPTY reduces modified keys
//! to legacy VT bytes. Leave ordinary layout text on the existing input path.
use super::KeyboardState;
use crate::input::kitty::{ALL_KEYS, ALTERNATES, DISAMBIGUATE, EVENTS, TEXT};
use std::io::Write;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Default)]
struct KeyCode {
    number: u32,
    shifted: Option<char>,
    base: Option<char>,
    suffix: u8,
}

// IME commits and injected Unicode have no corresponding physical key.
pub(in crate::window) fn committed_text(text: String, flags: u16) -> Vec<u8> {
    if flags & (ALL_KEYS | TEXT) != (ALL_KEYS | TEXT)
        || text.is_empty()
        || text.chars().any(char::is_control)
    {
        return text.into_bytes();
    }
    let mut output = Vec::new();
    KeyCode::new(0, b'u').report(0, 1, &text, &mut output);
    output
}

impl KeyCode {
    fn new(number: u32, suffix: u8) -> Self {
        Self {
            number,
            suffix,
            ..Self::default()
        }
    }

    fn report(&self, modifiers: u16, event: u8, text: &str, output: &mut Vec<u8>) {
        output.extend_from_slice(b"\x1b[");
        if self.number != 1 || self.suffix == b'u' || modifiers != 0 || event != 1 {
            write!(output, "{}", self.number).unwrap();
        }
        if self.shifted.is_some() || self.base.is_some() {
            output.push(b':');
            if let Some(shifted) = self.shifted {
                write!(output, "{}", shifted as u32).unwrap();
            }
            if let Some(base) = self.base {
                write!(output, ":{}", base as u32).unwrap();
            }
        }
        if modifiers != 0 || event != 1 {
            write!(output, ";{}", 1 + modifiers).unwrap();
            if event != 1 {
                write!(output, ":{event}").unwrap();
            }
        } else if !text.is_empty() {
            output.push(b';');
        }
        for (index, ch) in text.chars().enumerate() {
            output.push(if index == 0 { b';' } else { b':' });
            write!(output, "{}", ch as u32).unwrap();
        }
        output.push(self.suffix);
    }
}

impl KeyboardState {
    /// None delegates to native/legacy input. An empty result consumes the
    /// message without producing a key, e.g. an unrequested release event.
    pub(in crate::window) fn kitty_key(
        &self,
        code: u16,
        lparam: isize,
        down: bool,
        flags: u16,
    ) -> Option<Vec<u8>> {
        let all = flags & ALL_KEYS != 0;
        let events = flags & EVENTS != 0;
        let disambiguate = all || flags & DISAMBIGUATE != 0;
        let extended = lparam & (1 << 24) != 0;
        let scan = (lparam as u32 >> 16) & 0xff;
        let count = (lparam as u16).max(1);
        let mods = self.modifiers();
        let super_key = self.pressed(VK_LWIN) || self.pressed(VK_RWIN);
        let mut modifiers = u16::from(mods.shift)
            | u16::from(mods.alt) << 1
            | u16::from(mods.control) << 2
            | u16::from(super_key) << 3;

        if !all && matches!(code, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN) {
            // In particular, release of Alt can commit Alt+numpad text.
            return None;
        }
        if !disambiguate && !events {
            return None;
        }
        if !down && !events {
            return Some(Vec::new());
        }
        let shortcut = mods.alt || mods.control || super_key;
        let mut text = String::new();
        let key = if let Some(key) = functional(code, scan, extended) {
            if !disambiguate && key.suffix == b'u' {
                return None;
            }
            // Printable keypad input stays text unless explicitly requested.
            if matches!(key.number, 57399..=57413 | 57415 | 57416) && !shortcut {
                if !all {
                    return None;
                }
                if down && flags & TEXT != 0 {
                    text = self.printable(code, scan, true).unwrap_or_default();
                }
            }
            // Keep unmodified Enter, Tab and Backspace usable even if a
            // disambiguating program failed to restore the terminal mode.
            if !all && key.suffix == b'u' && matches!(key.number, 9 | 13 | 127) {
                if !down {
                    return Some(Vec::new());
                }
                if modifiers == 0 {
                    return Some(vec![key.number as u8; usize::from(count)]);
                }
            }
            key
        } else {
            if !all && (!disambiguate || !shortcut) {
                return None;
            }
            // Ctrl+Alt can produce a printable AltGr character on Windows.
            let altgr = mods.control && mods.alt;
            if !all && altgr && self.printable(code, scan, false).is_some() {
                return None;
            }
            let mut key = layout_key(code, scan, mods.shift && flags & ALTERNATES != 0)?;
            if flags & ALTERNATES != 0 {
                key.base = us_key(scan).filter(|&ch| ch as u32 != key.number);
            }
            // Only commit layout state here when we own all text input.
            if all && down && (!shortcut || altgr) {
                text = self.printable(code, scan, true).unwrap_or_default();
            }
            key
        };
        if flags & TEXT == 0 {
            text.clear();
        }
        modifiers |= u16::from(self.0[VK_CAPITAL as usize] & 1) << 6
            | u16::from(self.0[VK_NUMLOCK as usize] & 1) << 7;
        let mut output = Vec::new();
        for i in 0..count {
            let event = if !down {
                3
            } else if events && (i > 0 || lparam & (1 << 30) != 0) {
                2
            } else {
                1
            };
            key.report(modifiers, event, &text, &mut output);
        }
        Some(output)
    }

    // A pending dead key also belongs to the layout's text input path.
    fn printable(&self, code: u16, scan: u32, commit: bool) -> Option<String> {
        let mut units = [0; 16];
        let n = self.translate(code, scan, commit, &mut units);
        if n < 0 {
            return Some(String::new());
        }
        let text = String::from_utf16_lossy(&units[..n as usize]);
        (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
    }
}

fn layout_key(code: u16, scan: u32, shifted: bool) -> Option<KeyCode> {
    let mut state = KeyboardState([0; 256]);
    let mut character = |shift: bool| {
        state.0[VK_SHIFT as usize] = if shift { 0x80 } else { 0 };
        let mut units = [0; 16];
        let n = state.translate(code, scan, false, &mut units);
        char::decode_utf16(units[..n.unsigned_abs() as usize].iter().copied())
            .next()?
            .ok()
            .filter(|c| !c.is_control())
    };
    let primary = character(false)?;
    let mut key = KeyCode::new(primary as u32, b'u');
    if shifted {
        key.shifted = character(true).filter(|&c| c != primary);
    }
    Some(key)
}

// Physical PC-101 key for shortcut matching on non-US layouts.
fn us_key(scan: u32) -> Option<char> {
    let (row, start): (&[u8], _) = match scan {
        0x02..=0x0d => (b"1234567890-=", 0x02),
        0x10..=0x1b => (b"qwertyuiop[]", 0x10),
        0x1e..=0x29 => (b"asdfghjkl;'`", 0x1e),
        0x2b..=0x35 => (b"\\zxcvbnm,./", 0x2b),
        _ => return None,
    };
    Some(char::from(row[(scan - start) as usize]))
}

// https://sw.kovidgoyal.net/kitty/keyboard-protocol/#functional-key-definitions
fn functional(code: u16, scan: u32, extended: bool) -> Option<KeyCode> {
    let number = match code {
        VK_UP if extended => return Some(KeyCode::new(1, b'A')),
        VK_DOWN if extended => return Some(KeyCode::new(1, b'B')),
        VK_RIGHT if extended => return Some(KeyCode::new(1, b'C')),
        VK_LEFT if extended => return Some(KeyCode::new(1, b'D')),
        VK_CLEAR => return Some(KeyCode::new(1, b'E')),
        VK_END if extended => return Some(KeyCode::new(1, b'F')),
        VK_HOME if extended => return Some(KeyCode::new(1, b'H')),
        VK_F1 => return Some(KeyCode::new(1, b'P')),
        VK_F2 => return Some(KeyCode::new(1, b'Q')),
        VK_F3 => return Some(KeyCode::new(13, b'~')), // CSI R is a cursor position reply.
        VK_F4 => return Some(KeyCode::new(1, b'S')),
        VK_F5..=VK_F12 => {
            let n = [15, 17, 18, 19, 20, 21, 23, 24][usize::from(code - VK_F5)];
            return Some(KeyCode::new(n, b'~'));
        }
        VK_INSERT if extended => return Some(KeyCode::new(2, b'~')),
        VK_DELETE if extended => return Some(KeyCode::new(3, b'~')),
        VK_PRIOR if extended => return Some(KeyCode::new(5, b'~')),
        VK_NEXT if extended => return Some(KeyCode::new(6, b'~')),
        VK_RETURN if extended => 57414,
        VK_RETURN => 13,
        VK_TAB => 9,
        VK_BACK => 127,
        VK_ESCAPE => 27,
        VK_CAPITAL => 57358,
        VK_SCROLL => 57359,
        VK_NUMLOCK => 57360,
        VK_SNAPSHOT => 57361,
        VK_PAUSE => 57362,
        VK_APPS => 57363,
        VK_F13..=VK_F24 => 57376 + u32::from(code - VK_F13),
        VK_NUMPAD0..=VK_NUMPAD9 => 57399 + u32::from(code - VK_NUMPAD0),
        VK_DECIMAL => 57409,
        VK_DIVIDE => 57410,
        VK_MULTIPLY => 57411,
        VK_SUBTRACT => 57412,
        VK_ADD => 57413,
        VK_OEM_NEC_EQUAL => 57415,
        VK_SEPARATOR => 57416,
        VK_LEFT => 57417,
        VK_RIGHT => 57418,
        VK_UP => 57419,
        VK_DOWN => 57420,
        VK_PRIOR => 57421,
        VK_NEXT => 57422,
        VK_HOME => 57423,
        VK_END => 57424,
        VK_INSERT => 57425,
        VK_DELETE => 57426,
        VK_MEDIA_PLAY_PAUSE => 57430,
        VK_MEDIA_STOP => 57432,
        VK_MEDIA_NEXT_TRACK => 57435,
        VK_MEDIA_PREV_TRACK => 57436,
        VK_VOLUME_DOWN => 57438,
        VK_VOLUME_UP => 57439,
        VK_VOLUME_MUTE => 57440,
        VK_SHIFT if scan == 0x36 => 57447,
        VK_SHIFT => 57441,
        VK_CONTROL if extended => 57448,
        VK_CONTROL => 57442,
        VK_MENU if extended => 57449,
        VK_MENU => 57443,
        VK_LWIN => 57444,
        VK_RWIN => 57450,
        _ => return None,
    };
    Some(KeyCode::new(number, b'u'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_text_uses_the_existing_layout_path_and_shortcuts_use_csi_u() {
        let mut keys = KeyboardState([0; 256]);
        let flags = DISAMBIGUATE | ALTERNATES;
        assert_eq!(keys.kitty_key(VK_A, 0x1e0001, true, flags), None);
        assert_eq!(keys.kitty_key(VK_NUMPAD1, 1, true, flags), None);
        keys.0[VK_CONTROL as usize] = 0x80;
        assert_eq!(
            keys.kitty_key(VK_SPACE, 0x390001, true, flags).unwrap(),
            b"\x1b[32;5u"
        );
        assert_eq!(
            keys.kitty_key(VK_RETURN, 1, true, flags).unwrap(),
            b"\x1b[13;5u"
        );
        assert_eq!(keys.kitty_key(VK_RETURN, 1, true, ALTERNATES), None);
        assert_eq!(
            keys.kitty_key(VK_TAB, 1, true, flags).unwrap(),
            b"\x1b[9;5u"
        );
        keys.0[VK_SHIFT as usize] = 0x80;
        assert_eq!(
            keys.kitty_key(VK_BACK, 1, true, flags).unwrap(),
            b"\x1b[127;6u"
        );
    }

    #[test]
    fn navigation_keypad_and_function_keys_keep_distinct_codes() {
        let keys = KeyboardState([0; 256]);
        let press = |code, extended| {
            let message = if extended { 0x01000001 } else { 1 };
            keys.kitty_key(code, message, true, DISAMBIGUATE).unwrap()
        };
        assert_eq!(press(VK_UP, true), b"\x1b[A");
        assert_eq!(press(VK_UP, false), b"\x1b[57419u");
        assert_eq!(press(VK_RETURN, true), b"\x1b[57414u");
        assert_eq!(press(VK_F3, false), b"\x1b[13~");
        assert_eq!(press(VK_F12, false), b"\x1b[24~");
    }

    #[test]
    fn event_types_and_modifier_keys_are_opt_in() {
        let mut keys = KeyboardState([0; 256]);
        let flags = DISAMBIGUATE | EVENTS;
        keys.0[VK_SHIFT as usize] = 0x80;
        assert_eq!(
            keys.kitty_key(VK_RETURN, 2, true, flags).unwrap(),
            b"\x1b[13;2u\x1b[13;2:2u"
        );
        assert_eq!(keys.kitty_key(VK_RETURN, 1, false, flags).unwrap(), b"");
        assert_eq!(
            keys.kitty_key(VK_RETURN, 1, false, flags | ALL_KEYS)
                .unwrap(),
            b"\x1b[13;2:3u"
        );
        assert_eq!(
            keys.kitty_key(VK_UP, 0x41000001, true, flags).unwrap(),
            b"\x1b[1;2:2A"
        );
        assert_eq!(
            keys.kitty_key(VK_SHIFT, 0x360001, true, flags | ALL_KEYS)
                .unwrap(),
            b"\x1b[57447;2u"
        );
        keys.0[VK_SHIFT as usize] = 0;
        assert_eq!(
            keys.kitty_key(VK_SHIFT, 0x360001, false, flags | ALL_KEYS)
                .unwrap(),
            b"\x1b[57447;1:3u"
        );
    }

    #[test]
    fn alternate_keys_and_associated_text_use_unicode_codepoints() {
        let keys = KeyboardState([0; 256]);
        assert_eq!(
            keys.kitty_key(VK_SPACE, 0x390001, true, ALL_KEYS | TEXT)
                .unwrap(),
            b"\x1b[32;;32u"
        );
        let mut key = KeyCode::new('ф' as u32, b'u');
        key.base = us_key(0x1e);
        let mut out = Vec::new();
        key.report(4, 1, "", &mut out);
        assert_eq!(out, b"\x1b[1092::97;5u");
        out.clear();
        key.shifted = Some('Ф');
        key.report(1, 2, "Ф", &mut out);
        assert_eq!(out, b"\x1b[1092:1060:97;2:2;1060u");
        assert_eq!(
            committed_text("🦀ø".into(), ALL_KEYS | TEXT),
            b"\x1b[0;;129408:248u"
        );
        assert_eq!(committed_text("🦀ø".into(), DISAMBIGUATE), "🦀ø".as_bytes());
    }
}
