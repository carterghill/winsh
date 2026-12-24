use crate::input::kitty::KeyboardMode;
use std::ops::Range;
use std::path::{Path, PathBuf};
use vt100::{Callbacks, Parser, Screen};

#[cfg(windows)]
mod graphics;

pub const SCROLLBACK_LINES: usize = 5_000;

/// A real cell grid, updated incrementally even when UTF-8 or escape sequences
/// arrive across multiple pipe reads.
pub struct Terminal {
    #[cfg(windows)]
    pub(crate) graphics: graphics::Graphics,
    parser: Parser<Responses>,
    dirty: bool,
    content_revision: u64,
    selection: Option<Selection>,
    view_revision: u64,
}

struct Selection {
    // Relative to the viewport. During a drag, the anchor can move offscreen.
    start: (i32, u16),
    end: (i32, u16),
    text: String,
}

impl Selection {
    // Editors can redraw wrapped rows with absolute cursor moves. On the
    // alternate screen, infer a wrap when a single inter-word space falls
    // on either side of the edge. Keep blank rows and indentation separate.
    fn editor_word_wrap(screen: &Screen, row: u16) -> bool {
        let cols = screen.size().1;
        if !screen.alternate_screen() || cols < 2 {
            return false;
        }
        let space = |r, c| screen.cell(r, c).is_some_and(|cell| cell.contents() == " ");
        let text = |r, c| {
            screen.cell(r, c).is_some_and(|cell| {
                cell.is_wide_continuation() || (cell.has_contents() && cell.contents() != " ")
            })
        };
        (space(row, cols - 1) && text(row, cols - 2) && text(row + 1, 0))
            || (space(row + 1, 0) && text(row, cols - 1) && text(row + 1, 1))
    }

    fn append_rows(
        text: &mut String,
        screen: &Screen,
        (first, start_col): (u16, u16),
        (bottom, end_col): (u16, u16),
        continues: bool,
    ) {
        let cols = screen.size().1;
        // Full-screen programs can repaint the grid in one write. ConPTY then
        // marks even blank rows as soft wraps. Look for repeated right padding
        // before inferring line breaks, since a single wrap can fall in spaces.
        let padded = |row| {
            cols >= 2
                && [cols - 2, cols - 1]
                    .into_iter()
                    .all(|col| screen.cell(row, col).is_some_and(|c| c.contents() == " "))
        };
        let padded_grid = screen.alternate_screen()
            || (first..=bottom).filter(|&row| padded(row)).nth(1).is_some();
        if !padded_grid || (first == bottom && !continues && text.is_empty()) {
            text.push_str(&screen.contents_between(first, start_col, bottom, end_col));
            if continues && !screen.row_wrapped(bottom) {
                text.push('\n');
            }
            return;
        }

        let rows = screen.rows(0, cols).skip(usize::from(first));
        for (row, mut line) in (first..=bottom).zip(rows) {
            let left = if row == first { start_col } else { 0 };
            let right = if row == bottom { end_col } else { cols };
            if left != 0 || right != cols {
                line = screen.contents_between(row, left, row, right);
            }

            let padding = right == cols && padded(row);
            if padding {
                line.truncate(line.trim_end_matches(' ').len());
                // A blank row also ends a preceding line that filled the width.
                if line.is_empty() && !text.is_empty() && !text.ends_with('\n') {
                    text.truncate(text.trim_end_matches(' ').len());
                    text.push('\n');
                }
            }
            text.push_str(&line);
            if (row < bottom || continues)
                && (padding || (!screen.row_wrapped(row) && !Self::editor_word_wrap(screen, row)))
            {
                text.push('\n');
            }
        }
    }

    fn contents(screen: &mut Screen, start: (i32, u16), end: (i32, u16)) -> Option<String> {
        let (rows, cols) = screen.size();
        let mut text = String::new();
        if start.0 >= 0 && end.0 < i32::from(rows) {
            Self::append_rows(
                &mut text,
                screen,
                (start.0 as u16, start.1),
                (end.0 as u16, end.1),
                false,
            );
            return Some(text);
        }

        // vt100 exposes one viewport at a time. Read the range a page at a
        // time under the terminal lock, preserving soft wraps across pages.
        let original = screen.scrollback();
        let mut row = start.0 - original as i32;
        let last = end.0 - original as i32;
        if last >= i32::from(rows) {
            return None;
        }
        let mut col = start.1;
        while row <= last {
            let offset = (-row).max(0) as usize;
            screen.set_scrollback(offset);
            let first = row.max(0) as u16;
            if screen.scrollback() != offset {
                screen.set_scrollback(original);
                return None;
            }
            let count = (last - row + 1).min(i32::from(rows - first));
            let bottom = first + (count - 1) as u16;
            row += count;
            let end_col = if row > last { end.1 } else { cols };
            Self::append_rows(
                &mut text,
                screen,
                (first, col),
                (bottom, end_col),
                row <= last,
            );
            col = 0;
        }
        screen.set_scrollback(original);
        Some(text)
    }
}

impl Terminal {
    pub fn new(rows: u16, columns: u16) -> Self {
        Self {
            #[cfg(windows)]
            graphics: graphics::Graphics::default(),
            parser: Parser::new_with_callbacks(
                rows.max(1),
                columns.max(1),
                SCROLLBACK_LINES,
                Responses::default(),
            ),
            dirty: true,
            content_revision: 0,
            selection: None,
            view_revision: 0,
        }
    }

    /// Replies go back into ConPTY's input channel, never onto the display.
    pub fn process(&mut self, bytes: &[u8]) -> Vec<u8> {
        let alternate = self.screen().alternate_screen();
        // vt100 recognizes CSI boundaries but lacks forward/back tab commands
        // and has no public cursor setter. Pause at their possible final bytes
        // so a move requested by the callback precedes the next printed cell.
        for part in bytes.split_inclusive(|b| matches!(b, b'I' | b'Z')) {
            #[cfg(windows)]
            self.graphics.process(&mut self.parser, part);
            #[cfg(not(windows))]
            self.parser.process(part);
            if let Some(column) = self.parser.callbacks_mut().tab_column.take() {
                self.parser
                    .process(format!("\x1b[{}G", column + 1).as_bytes());
            }
        }
        if alternate != self.screen().alternate_screen()
            || self.selection.as_ref().is_some_and(|s| {
                Selection::contents(self.parser.screen_mut(), s.start, s.end).as_ref()
                    != Some(&s.text)
            })
        {
            self.change_view();
        }
        self.dirty = true;
        self.content_revision = self.content_revision.wrapping_add(1);
        std::mem::take(&mut self.parser.callbacks_mut().bytes)
    }

    pub fn screen(&self) -> &Screen {
        self.parser.screen()
    }

    pub fn win32_input_mode(&self) -> bool {
        self.parser.callbacks().win32_input_mode
    }

    pub fn kitty_keyboard_flags(&self) -> u16 {
        self.parser.callbacks().keyboard[usize::from(self.screen().alternate_screen())].flags()
    }

    pub fn paste_mode(&self) -> crate::input::PasteMode {
        use crate::input::PasteMode;
        if self.screen().bracketed_paste() {
            PasteMode::Bracketed
        } else if self.win32_input_mode() {
            PasteMode::Win32
        } else {
            PasteMode::Plain
        }
    }

    pub fn resize(&mut self, rows: u16, columns: u16) {
        self.content_revision = self.content_revision.wrapping_add(1);
        self.change_view();
        self.parser
            .screen_mut()
            .set_size(rows.max(1), columns.max(1));
        self.dirty = true;
    }

    #[cfg(windows)]
    pub(crate) fn content_revision(&self) -> u64 {
        self.content_revision
    }

    /// Walk history followed by the live screen, visiting each physical row
    /// once. vt100 exposes only a viewport, including a partial final page.
    #[cfg(windows)]
    pub(crate) fn search_rows(&mut self, mut visit: impl FnMut(&str, bool)) {
        let screen = self.parser.screen_mut();
        let (height, width) = screen.size();
        let saved = screen.scrollback();
        screen.set_scrollback(SCROLLBACK_LINES);
        loop {
            let offset = screen.scrollback();
            let count = if offset == 0 {
                height as usize
            } else {
                offset.min(height as usize)
            };
            for (row, text) in screen.rows(0, width).take(count).enumerate() {
                visit(&text, screen.row_wrapped(row as u16));
            }
            if offset == 0 {
                break;
            }
            screen.set_scrollback(offset - count);
        }
        screen.set_scrollback(saved);
    }

    pub fn scroll(&mut self, lines: i32) {
        if self.scroll_viewport(lines) != 0 {
            self.change_view();
        }
    }

    /// Move the viewport and return the actual row displacement for a drag anchor.
    pub(crate) fn scroll_viewport(&mut self, lines: i32) -> i32 {
        let current = self.screen().scrollback();
        let next = current.saturating_add_signed(lines as isize);
        self.parser.screen_mut().set_scrollback(next);
        let moved = self.screen().scrollback() as i32 - current as i32;
        self.dirty |= moved != 0;
        moved
    }

    pub fn follow_output(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
        self.change_view();
        self.dirty = true;
    }

    fn change_view(&mut self) {
        self.selection = None;
        self.view_revision = self.view_revision.wrapping_add(1);
    }

    pub fn view_revision(&self) -> u64 {
        self.view_revision
    }

    /// Select between two visible character boundaries, in either direction.
    pub fn select(&mut self, anchor: (u16, u16), end: (u16, u16)) {
        let (rows, cols) = self.screen().size();
        let clamp = |(r, c): (u16, u16)| (r.min(rows - 1), c.min(cols));
        let anchor = clamp(anchor);
        self.select_drag((i32::from(anchor.0), anchor.1), clamp(end));
    }

    pub(crate) fn select_drag(&mut self, anchor: (i32, u16), end: (u16, u16)) {
        let end = (i32::from(end.0), end.1);
        let (start, end) = (anchor.min(end), anchor.max(end));
        self.selection = if start == end {
            None
        } else {
            Selection::contents(self.parser.screen_mut(), start, end).map(|text| Selection {
                start,
                end,
                text,
            })
        };
        self.dirty = true;
    }

    pub fn selected_columns(&self, row: u16) -> Option<Range<u16>> {
        let row = i32::from(row);
        let s = self.selection.as_ref()?;
        if !(s.start.0..=s.end.0).contains(&row) {
            return None;
        }
        let left = if row == s.start.0 { s.start.1 } else { 0 };
        let right = if row == s.end.0 {
            s.end.1
        } else {
            self.screen().size().1
        };
        Some(left..right)
    }

    pub fn copy_contents(&self) -> String {
        if let Some(selection) = &self.selection {
            return selection.text.clone();
        }
        let (rows, cols) = self.screen().size();
        let mut text = String::new();
        Selection::append_rows(&mut text, self.screen(), (0, 0), (rows - 1, cols), false);
        text.truncate(text.trim_end_matches('\n').len());
        text
    }

    #[cfg(windows)]
    pub(crate) fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn take_title(&mut self) -> Option<String> {
        self.parser.callbacks_mut().title.take()
    }

    pub fn reported_directory(&self) -> Option<&Path> {
        self.parser.callbacks().directory.as_deref()
    }
}

#[derive(Default)]
struct Responses {
    bytes: Vec<u8>,
    tab_column: Option<u16>,
    title: Option<String>,
    directory: Option<PathBuf>,
    win32_input_mode: bool,
    keyboard: [KeyboardMode; 2],
}

impl Callbacks for Responses {
    fn set_window_title(&mut self, _: &mut Screen, title: &[u8]) {
        self.title = Some(
            String::from_utf8_lossy(title)
                .chars()
                .filter(|ch| !ch.is_control())
                .take(256)
                .collect(),
        );
    }

    fn unhandled_osc(&mut self, screen: &mut Screen, params: &[&[u8]]) {
        // vt100 splits on every semicolon, including ones inside a folder name.
        if let [b"0" | b"2", parts @ ..] = params
            && parts.len() > 1
        {
            self.set_window_title(screen, &parts.join(&b';'));
        } else if let [b"9", b"9", parts @ ..] = params {
            let joined = parts.join(&b';');
            if let Ok(path) = std::str::from_utf8(&joined) {
                let path = path
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(path);
                if Path::new(path).is_absolute() && !path.chars().any(char::is_control) {
                    self.directory = Some(PathBuf::from(path));
                }
            }
        }
    }

    fn unhandled_escape(&mut self, _: &mut Screen, i1: Option<u8>, _: Option<u8>, ch: u8) {
        if i1.is_none() && ch == b'Z' {
            self.bytes.extend_from_slice(b"\x1b[?1;2c");
        }
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        ch: char,
    ) {
        if i2.is_some() {
            return;
        }
        if ch == 'u' {
            self.keyboard[usize::from(screen.alternate_screen())].dispatch(
                i1,
                params,
                &mut self.bytes,
            );
            return;
        }
        if i1 == Some(b'?') && matches!(ch, 'h' | 'l') && params.contains(&&[9001][..]) {
            self.win32_input_mode = ch == 'h';
            return;
        }
        let parameter = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        if i1.is_none() && matches!(ch, 'I' | 'Z') && matches!(params, [] | [[_]]) {
            // Use the same eight-column stops as vt100's horizontal tab.
            // A pending wrap still places the cursor on the last visible cell.
            let last = screen.size().1 - 1;
            let col = screen.cursor_position().1.min(last);
            let count = parameter.max(1);
            self.tab_column = Some(if ch == 'Z' {
                // On a stop, go to the preceding one, not the current one.
                (col.saturating_sub(1) / 8).saturating_sub(count - 1) * 8
            } else {
                (col / 8).saturating_add(count).saturating_mul(8).min(last)
            });
            return;
        }
        let response = match (i1, parameter, ch) {
            (None, 5, 'n') => "\x1b[0n".to_owned(),
            (None | Some(b'?'), 6, 'n') => {
                let (row, column) = screen.cursor_position();
                let private = if i1.is_some() { "?" } else { "" };
                format!("\x1b[{private}{};{}R", row + 1, column + 1)
            }
            (None, 0, 'c') => "\x1b[?1;2c".to_owned(),
            (Some(b'>'), 0, 'c') => "\x1b[>0;1;0c".to_owned(),
            (None, 18, 't') => {
                let (rows, columns) = screen.size();
                format!("\x1b[8;{rows};{columns}t")
            }
            _ => return,
        };
        self.bytes.extend_from_slice(response.as_bytes());
    }
}
