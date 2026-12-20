use std::{
    borrow::Cow,
    ops::Range,
    sync::{Arc, Mutex},
};

use rustyline::{
    At, Changeset, Cmd, ConditionalEventHandler, Event, EventContext, KeyCode, KeyEvent, Modifiers,
    Movement, RepeatCount, Word, highlight::CmdKind, line_buffer::LineBuffer,
};

#[derive(Clone, Default)]
pub(super) struct InputSelection(Arc<Mutex<Selection>>);

#[derive(Default)]
struct Selection {
    anchor: Option<usize>,
    extending: bool,
    visible: bool,
    edit: Option<Edit>,
    #[cfg(windows)]
    advertised: Option<std::os::windows::io::OwnedHandle>,
}

enum Edit {
    Replace(Range<usize>, String),
    MoveTo(usize),
}

impl InputSelection {
    pub fn highlight<'a>(&self, line: &'a str, pos: usize) -> Cow<'a, str> {
        let selection = self.0.lock().unwrap();
        let anchor = selection.anchor.filter(|&a| a != pos);
        if let Some(anchor) = anchor {
            let (start, end) = (anchor.min(pos), anchor.max(pos));
            return Cow::Owned(format!(
                "{}\x1b[7m{}\x1b[27m{}",
                &line[..start],
                &line[start..end],
                &line[end..]
            ));
        }
        Cow::Borrowed(line)
    }

    pub fn clear(&self) {
        *self.0.lock().unwrap() = Selection::default();
    }

    pub fn needs_highlight(&self, pos: usize, kind: CmdKind) -> bool {
        let mut selection = self.0.lock().unwrap();
        // Some default commands do nothing at a line boundary. Keep the
        // visible selection usable until the editor actually redraws it.
        if !selection.extending || kind == CmdKind::ForcedRefresh {
            selection.anchor = None;
        }
        let active = selection.anchor.is_some_and(|anchor| anchor != pos);
        selection.visible = active;
        #[cfg(windows)]
        if !active {
            selection.advertised = None;
        } else if selection.advertised.is_none() {
            selection.advertised = crate::console::advertise_selection();
        }
        active
    }

    // Rustyline key handlers can issue movement commands but only the completion
    // callback has mutable access to an arbitrary range and the undo changeset.
    pub fn has_edit(&self) -> bool {
        self.0.lock().unwrap().edit.is_some()
    }

    pub fn apply_edit(&self, line: &mut LineBuffer, changes: &mut Changeset) -> bool {
        match self.0.lock().unwrap().edit.take() {
            Some(Edit::Replace(range, text)) => line.replace(range, &text, changes),
            Some(Edit::MoveTo(pos)) => line.set_pos(pos),
            None => return false,
        }
        true
    }
}

impl ConditionalEventHandler for InputSelection {
    fn handle(
        &self,
        event: &Event,
        n: RepeatCount,
        positive: bool,
        ctx: &EventContext<'_>,
    ) -> Option<Cmd> {
        let KeyEvent(key, mods) = *event.get(0)?;
        let pos = ctx.pos();
        let mut selection = self.0.lock().unwrap();
        selection.extending = false;
        #[cfg(windows)]
        if (key, mods) == (KeyCode::Char('V'), Modifiers::CTRL) {
            // The clipboard can become unavailable while the paste is queued.
            // Keep the editor and any existing selection intact in that case.
            let Ok(text) = clipboard_win::get_clipboard_string() else {
                return Some(Cmd::Noop);
            };
            if text.is_empty() {
                return Some(Cmd::Noop);
            }
            if let Some(anchor) = selection.anchor.take().filter(|&a| a != pos) {
                selection.edit = Some(Edit::Replace(anchor.min(pos)..anchor.max(pos), text));
                return Some(Cmd::Complete);
            }
            return Some(Cmd::Insert(1, text));
        }
        if matches!(key, KeyCode::Left | KeyCode::Right)
            && matches!(mods, Modifiers::SHIFT | Modifiers::ALT_SHIFT)
        {
            selection.extending = true;
            selection.anchor.get_or_insert(pos);
            let left = (key == KeyCode::Left) == positive;
            let movement = match (left, mods.contains(Modifiers::ALT)) {
                (true, false) => Movement::BackwardChar(n),
                (false, false) => Movement::ForwardChar(n),
                (true, true) => Movement::BackwardWord(n, Word::Emacs),
                (false, true) => Movement::ForwardWord(n, At::AfterEnd, Word::Emacs),
            };
            return Some(Cmd::Move(movement));
        }

        let newline = cfg!(windows) && key == KeyCode::Enter && mods == Modifiers::SHIFT;
        let Some(anchor) = selection.anchor.take().filter(|&a| a != pos) else {
            return newline.then_some(Cmd::Newline);
        };
        let range = anchor.min(pos)..anchor.max(pos);
        selection.edit = Some(match (key, mods) {
            (KeyCode::Left, Modifiers::NONE) => Edit::MoveTo(range.start),
            (KeyCode::Right, Modifiers::NONE) => Edit::MoveTo(range.end),
            (KeyCode::Backspace | KeyCode::Delete, Modifiers::NONE)
            | (KeyCode::Char('H'), Modifiers::CTRL) => Edit::Replace(range, String::new()),
            (KeyCode::Char(c), Modifiers::NONE) => {
                Edit::Replace(range, c.to_string().repeat(n.into()))
            }
            (KeyCode::Esc, Modifiers::NONE) => return Some(Cmd::Repaint),
            #[cfg(windows)]
            (KeyCode::Insert, Modifiers::CTRL) => {
                if clipboard_win::set_clipboard_string(&ctx.line()[range]).is_ok() {
                    crate::console::notify_copy();
                }
                selection.anchor = Some(anchor);
                selection.extending = true;
                return Some(Cmd::Noop);
            }
            _ if newline => Edit::Replace(range, "\n".to_owned()),
            _ => {
                if selection.visible {
                    selection.anchor = Some(anchor);
                }
                return None;
            }
        });
        Some(Cmd::Complete)
    }
}
