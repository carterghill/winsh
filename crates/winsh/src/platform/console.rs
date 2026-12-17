//! Temporary console modes and key events for interactive utilities.
#![allow(unsafe_code)]

use std::{fs::File, io, os::windows::io::AsRawHandle};
use winapi_util::console::{mode, set_mode};
use windows_sys::Win32::{
    System::Console::{
        ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        INPUT_RECORD, KEY_EVENT, ReadConsoleInputW,
    },
    UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP},
};

pub(crate) struct ConsoleMode<'a>(&'a File, u32);

impl<'a> ConsoleMode<'a> {
    pub(crate) fn output(file: &'a File) -> io::Result<Self> {
        let original = mode(file)?;
        set_mode(file, original | ENABLE_VIRTUAL_TERMINAL_PROCESSING)?;
        Ok(Self(file, original))
    }

    pub(crate) fn input(file: &'a File) -> io::Result<Self> {
        let original = mode(file)?;
        // Read arrow keys as key events and Ctrl+C as a cancellation key.
        set_mode(
            file,
            original & !(ENABLE_PROCESSED_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT),
        )?;
        Ok(Self(file, original))
    }
}

impl Drop for ConsoleMode<'_> {
    fn drop(&mut self) {
        let _ = set_mode(self.0, self.1);
    }
}

pub(crate) enum MenuKey {
    Up,
    Down,
    Enter,
    Cancel,
}

pub(crate) fn menu_key(input: &File) -> io::Result<MenuKey> {
    loop {
        let mut record = INPUT_RECORD::default();
        let mut count = 0;
        // SAFETY: the borrowed console handle is live and the buffer holds one record.
        if unsafe { ReadConsoleInputW(input.as_raw_handle(), &mut record, 1, &mut count) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if count == 0 || u32::from(record.EventType) != KEY_EVENT {
            continue;
        }
        // SAFETY: KEY_EVENT identifies the active union member of this wide input record.
        let key = unsafe { record.Event.KeyEvent };
        if key.bKeyDown == 0 {
            continue;
        }
        match key.wVirtualKeyCode {
            VK_UP => return Ok(MenuKey::Up),
            VK_DOWN => return Ok(MenuKey::Down),
            VK_RETURN => return Ok(MenuKey::Enter),
            VK_ESCAPE => return Ok(MenuKey::Cancel),
            // SAFETY: ReadConsoleInputW populated the UTF-16 character member.
            _ if unsafe { key.uChar.UnicodeChar } == 3 => return Ok(MenuKey::Cancel),
            _ => {}
        }
    }
}
