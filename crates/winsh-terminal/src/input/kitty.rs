//! Kitty progressive keyboard enhancement. Flags are scoped to a screen.
use std::io::Write;

pub(crate) const DISAMBIGUATE: u16 = 1;
pub(crate) const EVENTS: u16 = 2;
pub(crate) const ALTERNATES: u16 = 4;
pub(crate) const ALL_KEYS: u16 = 8;
pub(crate) const TEXT: u16 = 16;
const SUPPORTED: u16 = DISAMBIGUATE | EVENTS | ALTERNATES | ALL_KEYS | TEXT;
const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub(crate) struct KeyboardMode {
    current: u16,
    saved: Vec<u16>,
}

impl KeyboardMode {
    pub fn flags(&self) -> u16 {
        self.current
    }

    pub fn dispatch(&mut self, prefix: Option<u8>, params: &[&[u16]], replies: &mut Vec<u8>) {
        let value = match params {
            [] => 0,
            [[value], ..] => *value,
            _ => return,
        };
        let flags = value & SUPPORTED;
        match prefix {
            Some(b'?') if params.len() <= 1 && value == 0 => {
                write!(replies, "\x1b[?{}u", self.current).expect("writing to Vec");
            }
            Some(b'>') if params.len() <= 1 => {
                if self.saved.len() == MAX_DEPTH {
                    self.saved.remove(0);
                }
                self.saved.push(self.current);
                self.current = flags;
            }
            Some(b'<') if params.len() <= 1 => {
                let count = usize::from(value.max(1));
                if let Some(index) = self.saved.len().checked_sub(count) {
                    self.current = self.saved[index];
                    self.saved.truncate(index);
                } else {
                    self.saved.clear();
                    self.current = 0;
                }
            }
            Some(b'=') => match params {
                [] | [_] | [_, [0 | 1]] => self.current = flags,
                [_, [2]] => self.current |= flags,
                [_, [3]] => self.current &= !flags,
                _ => {}
            },
            _ => {}
        }
    }
}
