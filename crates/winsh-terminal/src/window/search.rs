use super::*;
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use titlebar::ACCENT;
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETSEL};

const CURRENT: u32 = rgb(255, 200, 105);

pub(super) const FIELD: u32 = rgb(23, 30, 37);
const OUTLINE: u32 = rgb(79, 157, 149);
const SURFACE: u32 = rgb(36, 45, 54);

/// All coordinates, including the native EDIT, are relative to the client.
pub(super) struct Bar {
    pub bounds: RECT,
    edit: RECT,
    buttons: [(Control, RECT, &'static str); 3],
}

impl State {
    pub(super) fn find_bar(&self) -> Option<Bar> {
        self.search.as_ref()?;
        let s = |n| px(self.dpi, n);
        let (width, height) = self.client_size;
        let margin = s(PADDING);
        let bottom = height - margin;
        let top = bottom - s(46);
        let right = (width - margin).min(margin + s(468));
        if top < self.layout.height || right < margin + s(280) {
            return None;
        }
        let mut x = right - s(8) - 3 * s(30);
        let edit = titlebar::rect(margin + s(38), top + s(14), x - s(110), bottom - s(12));
        let buttons = [
            (Control::Older, "\u{e70e}"),
            (Control::Newer, "\u{e70d}"),
            (Control::CloseFind, "\u{e711}"),
        ]
        .map(|(control, glyph)| {
            let r = titlebar::rect(x, top + s(8), x + s(30), bottom - s(8));
            x = r.right;
            (control, r, glyph)
        });
        Some(Bar {
            bounds: titlebar::rect(margin, top, right, bottom),
            edit,
            buttons,
        })
    }

    pub(super) fn control_at(&self, pt: POINT) -> Option<Control> {
        self.layout
            .hit(pt.x, pt.y)
            .or_else(|| self.find_bar()?.hit(pt))
    }
}

impl Bar {
    fn hit(&self, pt: POINT) -> Option<Control> {
        let inside =
            |r: RECT| (r.left..r.right).contains(&pt.x) && (r.top..r.bottom).contains(&pt.y);
        if !inside(self.bounds) {
            return None;
        }
        self.buttons
            .iter()
            .find(|(_, r, _)| inside(*r))
            .map(|b| b.0)
            .or(Some(Control::Find))
    }

    pub fn paint(&self, dc: HDC, state: &State, search: &Search) {
        use titlebar::{draw_text, rect};
        let s = |n| px(state.dpi, n);
        let r = self.bounds;
        let tools = self.buttons[0].1.left;
        // SAFETY: the window owns the back buffer and fonts. Restore all stock
        // brushes and fonts before the caller blits the completed frame.
        unsafe {
            let saved = SaveDC(dc);
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetBkMode(dc, TRANSPARENT as i32);
            let rounded = |b: RECT, radius, color| {
                SetDCBrushColor(dc, color);
                RoundRect(
                    dc,
                    b.left,
                    b.top,
                    b.right + 1,
                    b.bottom + 1,
                    s(radius),
                    s(radius),
                );
            };
            rounded(
                rect(r.left, r.top + s(3), r.right + s(1), r.bottom + s(3)),
                18,
                rgb(11, 14, 19),
            );
            rounded(r, 18, OUTLINE);
            let edge = s(1);
            rounded(
                rect(r.left + edge, r.top + edge, r.right - edge, r.bottom - edge),
                16,
                SURFACE,
            );
            rounded(
                rect(r.left + s(7), r.top + s(7), tools - s(5), r.bottom - s(7)),
                11,
                FIELD,
            );
            draw_text(
                dc,
                state.fonts.icon(),
                "\u{e721}",
                rect(r.left + s(7), r.top, self.edit.left, r.bottom),
                ACCENT,
                DT_CENTER,
            );
            let status = if search.matches.is_empty() {
                CURRENT
            } else {
                ACCENT
            };
            draw_text(
                dc,
                state.fonts.label(),
                &search.status(),
                rect(self.edit.right + s(3), r.top, tools - s(14), r.bottom),
                status,
                DT_RIGHT,
            );
            for &(control, b, glyph) in &self.buttons {
                let hot = state.hover == Some(control);
                if hot {
                    rounded(
                        b,
                        10,
                        if state.pressed == Some(control) {
                            rgb(53, 95, 92)
                        } else {
                            rgb(56, 72, 80)
                        },
                    );
                }
                draw_text(
                    dc,
                    state.fonts.icon(),
                    glyph,
                    b,
                    if hot { ACCENT } else { DEFAULT_FOREGROUND },
                    DT_CENTER,
                );
            }
            RestoreDC(dc, saved);
        }
    }
}

// The native single-line edit owns text input, IME, clipboard and caret.
// Focus, control creation and edits can re-enter window_proc synchronously.
// Never hold a State reference across those Win32 calls.
pub(super) unsafe fn sync_edit(hwnd: HWND, state: *mut State) {
    unsafe {
        if (*state).search.is_none() {
            let edit = std::mem::take(&mut (*state).edit);
            if !edit.is_null() {
                if GetFocus() == edit {
                    SetFocus(hwnd);
                }
                DestroyWindow(edit);
            }
        } else if (*state).edit.is_null() {
            let edit = CreateWindowExW(
                0,
                w!("EDIT"),
                ptr::null(),
                WS_CHILD | ES_AUTOHSCROLL as u32,
                0,
                0,
                0,
                0,
                hwnd,
                ptr::null_mut(),
                GetModuleHandleW(ptr::null()),
                ptr::null(),
            );
            if edit.is_null() {
                (*state).error = Some(format!(
                    "Could not open Find.\n\n{}",
                    io::Error::last_os_error()
                ));
                let _ = (*state).activate(Control::CloseFind);
                return;
            }
            (*state).edit = edit;
            place_edit(state);
            SendMessageW(edit, EM_SETCUEBANNER, 1, w!("Find in scrollback") as LPARAM);
            ShowWindow(edit, SW_SHOW);
            SetFocus(edit);
        }
    }
}

pub(super) unsafe fn place_edit(state: *mut State) {
    unsafe {
        let edit = (*state).edit;
        if !edit.is_null()
            && let Some(Bar { edit: r, .. }) = (*state).find_bar()
        {
            SendMessageW(edit, WM_SETFONT, (*state).fonts.label() as WPARAM, 0);
            MoveWindow(
                edit,
                r.left,
                r.top,
                (r.right - r.left).max(1),
                r.bottom - r.top,
                1,
            );
        }
    }
}

pub(super) unsafe fn changed(state: *mut State) {
    unsafe {
        let edit = (*state).edit;
        let mut units = vec![0; GetWindowTextLengthW(edit) as usize + 1];
        let n = GetWindowTextW(edit, units.as_mut_ptr(), units.len() as i32);
        let query = String::from_utf16_lossy(&units[..n as usize]);
        let state = &mut *state;
        if let Some(search) = &mut state.search {
            search.set_query(
                &mut state.tabs[state.active].terminal.lock().unwrap(),
                &query,
            );
        }
    }
}

pub(super) unsafe fn handle_key(hwnd: HWND, state: *mut State, code: u16, mods: Modifiers) -> bool {
    unsafe {
        let edit = (*state).edit;
        let action = (*state).action(code, mods);
        let control = match code {
            VK_ESCAPE => Control::CloseFind,
            VK_RETURN | VK_F3 if mods.shift => Control::Newer,
            VK_RETURN | VK_F3 | VK_UP => Control::Older,
            VK_DOWN => Control::Newer,
            VK_A if mods.control && !mods.alt => {
                SendMessageW(edit, EM_SETSEL, 0, -1);
                return true;
            }
            _ => {
                match action {
                    Some(Action::Find) => {
                        SendMessageW(edit, EM_SETSEL, 0, -1);
                    }
                    Some(Action::Paste) => {
                        SendMessageW(edit, WM_PASTE, 0, 0);
                    }
                    Some(
                        Action::Copy
                        | Action::IncreaseFontSize
                        | Action::DecreaseFontSize
                        | Action::ScrollPageUp
                        | Action::ScrollPageDown,
                    ) => {
                        return (*state).shortcut(code, mods, false, hwnd);
                    }
                    _ => return false,
                }
                return true;
            }
        };
        let _ = (*state).activate(control);
        true
    }
}

/// Byte offsets in the lowercased text. Only visible rows need a mapping
/// back to cells, so even a full scrollback doesn't need a second cell grid.
#[derive(Default)]
pub(super) struct Search {
    query: String,
    text: String,
    rows: Vec<Range<usize>>,
    matches: Vec<usize>,
    current: usize,
    revision: Option<u64>,
    next_scan: Option<Instant>,
}

impl Search {
    pub fn status(&self) -> String {
        if self.query.is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "No matches".into()
        } else {
            format!("{} / {}", self.current + 1, self.matches.len())
        }
    }

    pub fn set_query(&mut self, terminal: &mut Terminal, text: &str) {
        self.query.clear();
        self.query.extend(text.chars().flat_map(char::to_lowercase));
        self.scan(terminal, true);
        self.reveal(terminal);
    }

    pub fn refresh(&mut self, terminal: &mut Terminal, now: Instant) -> bool {
        if self.query.is_empty()
            || self.revision == Some(terminal.content_revision())
            || self.next_scan.is_some_and(|next| next > now)
        {
            return false;
        }
        self.scan(terminal, false);
        true
    }

    fn scan(&mut self, terminal: &mut Terminal, newest: bool) {
        self.matches.clear();
        if self.query.is_empty() {
            return;
        }
        if self.revision != Some(terminal.content_revision()) {
            self.text.clear();
            self.rows.clear();
            terminal.search_rows(|row, wrapped| {
                let start = self.text.len();
                if row.is_ascii() {
                    self.text.push_str(row);
                    self.text[start..].make_ascii_lowercase();
                } else {
                    self.text.extend(row.chars().flat_map(char::to_lowercase));
                }
                self.rows.push(start..self.text.len());
                if !wrapped {
                    self.text.push('\n');
                }
            });
            self.revision = Some(terminal.content_revision());
            // Bound work while a command is streaming output.
            self.next_scan = Some(Instant::now() + Duration::from_millis(200));
        }
        self.matches
            .extend(self.text.match_indices(&self.query).map(|(i, _)| i));
        let last = self.matches.len().saturating_sub(1);
        self.current = if newest { last } else { self.current.min(last) };
    }

    pub fn step(&mut self, terminal: &mut Terminal, older: bool) {
        if self.revision != Some(terminal.content_revision()) {
            self.scan(terminal, false);
        }
        let count = self.matches.len();
        if count > 0 {
            self.current = (self.current + if older { count - 1 } else { 1 }) % count;
            self.reveal(terminal);
        }
    }

    fn reveal(&self, terminal: &mut Terminal) {
        let Some(&at) = self.matches.get(self.current) else {
            return;
        };
        let first = self.rows.partition_point(|r| r.end <= at);
        let last = self.rows.partition_point(|r| r.end < at + self.query.len());
        let height = usize::from(terminal.screen().size().0);
        let live = self.rows.len() - height;
        let offset = terminal.screen().scrollback();
        let top = live - offset;
        if first < top || last >= top + height {
            let spare = height.saturating_sub(last + 1 - first);
            let target = first.saturating_sub(spare / 2).min(live);
            terminal.scroll(top as i32 - target as i32);
        }
    }

    /// Leave the shell's grid size and scrollback alone. If the active result
    /// is behind the bar, lift the display just enough to show it above the bar.
    pub fn first_row(&self, state: &State, screen: &vt100::Screen, origin: i32) -> u16 {
        let (Some(&at), Some(bar)) = (self.matches.get(self.current), state.find_bar()) else {
            return 0;
        };
        let end = self.rows.partition_point(|r| r.end < at + self.query.len());
        let height = usize::from(screen.size().0);
        let top = self.rows.len().saturating_sub(height + screen.scrollback());
        if !(top..top + height).contains(&end) {
            return 0;
        }
        let free = bar.bounds.top - px(state.dpi, 8) - origin;
        let visible = (free / state.fonts.height).max(1) as usize;
        (end - top + 1).saturating_sub(visible) as u16
    }

    /// Map folded UTF-8 back onto whole terminal glyphs, including combining
    /// marks and both cells of a wide character. Ignore unused right padding.
    pub fn highlights(&self, screen: &vt100::Screen, row: u16, colors: &mut [Option<u32>]) {
        colors.fill(None);
        if self.matches.is_empty() {
            return;
        }
        let below = usize::from(screen.size().0 - row) + screen.scrollback();
        let Some(index) = self.rows.len().checked_sub(below) else {
            return;
        };
        let line = &self.rows[index];
        let mut at = line.start;
        let mut hit = self
            .matches
            .partition_point(|&start| start + self.query.len() <= at);
        for col in 0..screen.size().1 {
            let Some(&start) = self.matches.get(hit) else {
                break;
            };
            if start >= line.end || at >= line.end {
                break;
            }
            let Some(cell) = screen.cell(row, col) else {
                break;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let text = cell.contents();
            at += if text.is_ascii() {
                text.len().max(1)
            } else {
                text.chars()
                    .flat_map(char::to_lowercase)
                    .map(char::len_utf8)
                    .sum()
            };
            if at > start {
                let color = if hit == self.current { CURRENT } else { ACCENT };
                colors[col as usize] = Some(color);
                if cell.is_wide()
                    && let Some(next) = colors.get_mut(usize::from(col) + 1)
                {
                    *next = Some(color);
                }
                while self
                    .matches
                    .get(hit)
                    .is_some_and(|&i| i + self.query.len() <= at)
                {
                    hit += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn highlights(s: &Search, t: &Terminal, row: u16) -> Vec<Option<u32>> {
        let mut colors = vec![None; t.screen().size().1 as usize];
        s.highlights(t.screen(), row, &mut colors);
        colors
    }

    #[test]
    fn finds_history_and_live_text_and_wraps_in_both_directions() {
        let mut t = Terminal::new(3, 16);
        t.process(b"First hit\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\nHiT \x1b[31mhit");
        let mut s = Search::default();
        s.set_query(&mut t, "HIT");
        assert_eq!(s.status(), "3 / 3");
        assert_eq!(t.screen().scrollback(), 0);
        assert_eq!(&highlights(&s, &t, 2)[0..3], &[Some(ACCENT); 3]);
        assert_eq!(&highlights(&s, &t, 2)[4..7], &[Some(CURRENT); 3]);
        s.step(&mut t, true);
        assert_eq!(s.status(), "2 / 3");
        s.step(&mut t, true);
        assert_eq!(t.screen().scrollback(), 5);
        assert_eq!(&highlights(&s, &t, 0)[6..9], &[Some(CURRENT); 3]);
        assert!(t.copy_contents().starts_with("First hit"));
        s.step(&mut t, true);
        assert_eq!(t.screen().scrollback(), 0);
        s.step(&mut t, false);
        assert_eq!(s.status(), "1 / 3");
        assert_eq!(t.screen().scrollback(), 5);
        s.set_query(&mut t, "missing");
        s.step(&mut t, true);
        assert_eq!(s.status(), "No matches");
        assert_eq!(t.screen().scrollback(), 5);
        assert_eq!(highlights(&s, &t, 0), vec![None; 16]);
        s.set_query(&mut t, "");
        assert_eq!(s.status(), "");
    }

    #[test]
    fn full_scrollback_includes_the_oldest_retained_row_but_no_evicted_text() {
        use crate::terminal::SCROLLBACK_LINES;
        let mut t = Terminal::new(3, 20);
        t.process(b"evicted\r\noldest\r\n");
        t.process(&b"row\r\n".repeat(SCROLLBACK_LINES + 1));
        let mut s = Search::default();
        s.set_query(&mut t, "evicted");
        assert_eq!(s.status(), "No matches");
        s.set_query(&mut t, "oldest");
        assert_eq!(s.status(), "1 / 1");
        assert_eq!(t.screen().scrollback(), SCROLLBACK_LINES);
        assert!(t.screen().contents().starts_with("oldest"));
        s.set_query(&mut t, "row");
        assert_eq!(s.matches.len(), SCROLLBACK_LINES + 1);
        assert_eq!(t.screen().scrollback(), 0);
    }

    #[test]
    fn soft_wrap_across_pages_preserves_unicode_cell_boundaries() {
        let mut t = Terminal::new(2, 6);
        t.process("a\r\nab猫E\u{301}xÜnic\r\node\r\nend\r\n".as_bytes());
        let mut s = Search::default();
        s.set_query(&mut t, "猫e\u{301}Xü");
        assert_eq!(s.status(), "1 / 1");
        assert_eq!(&highlights(&s, &t, 0)[2..], &[Some(CURRENT); 4]);
        assert_eq!(&highlights(&s, &t, 1)[..2], &[Some(CURRENT), None]);
        s.set_query(&mut t, "nicode");
        assert_eq!(s.status(), "No matches");
    }

    #[test]
    fn updates_on_output_resize_and_screen_changes_without_resetting_the_view() {
        let mut t = Terminal::new(2, 8);
        t.process(b"first\r\nsecond\r\nlast");
        t.scroll(1);
        let mut s = Search::default();
        s.set_query(&mut t, "first");
        t.process(b"\r\nfirst");
        let refresh = |s: &mut Search, t: &mut Terminal| {
            assert!(s.refresh(t, Instant::now() + Duration::from_secs(1)));
        };
        refresh(&mut s, &mut t);
        assert_eq!(s.status(), "1 / 2");
        assert_eq!(t.screen().scrollback(), 2);
        t.resize(3, 9);
        refresh(&mut s, &mut t);
        assert_eq!(s.status(), "1 / 2");
        t.process(b"\x1b[?1049h");
        refresh(&mut s, &mut t);
        assert_eq!(s.status(), "No matches");
        t.process(b"\x1b[?1049l");
        refresh(&mut s, &mut t);
        assert_eq!(s.status(), "1 / 2");
    }

    #[test]
    fn bottom_left_bar_preserves_tabs_and_leaves_the_last_match_visible() {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let mut state = State::new(&program, &["/d".into(), "/q".into()], 96, None).unwrap();
        state.activate(Control::New).unwrap();
        state.search = Some(Search::default());
        let mut t = Terminal::new(1, 1);
        for dpi in [96, 120, 144, 192] {
            state.dpi = dpi;
            state.fonts = Fonts::new(dpi, &state.settings.font).unwrap();
            let s = |n| px(dpi, n);
            for (width, height) in [(404, 140), (960, 600)] {
                state.resize(s(width), s(height));
                let bar = state.find_bar().unwrap();
                assert_eq!(bar.bounds.left, s(PADDING));
                assert_eq!(bar.bounds.bottom, s(height) - s(PADDING));
                assert!(bar.bounds.top >= state.layout.height);
                assert!(bar.edit.left < bar.edit.right);
                assert_eq!(
                    state.control_at(POINT { x: s(22), y: s(22) }),
                    Some(Control::Tab(state.layout.first))
                );
                for &(button, r, _) in &bar.buttons {
                    assert_eq!(
                        state.control_at(POINT {
                            x: r.left + 1,
                            y: r.top + 1
                        }),
                        Some(button)
                    );
                }
                let (rows, cols) = state.size;
                t.resize(rows, cols);
                t.process(format!("\x1b[{rows};1Hlast").as_bytes());
                state.search.as_mut().unwrap().set_query(&mut t, "last");
                let origin = state.layout.height + s(PADDING);
                let start = state
                    .search
                    .as_ref()
                    .unwrap()
                    .first_row(&state, t.screen(), origin);
                assert!(start < rows);
                assert!(origin + i32::from(rows - start) * state.fonts.height <= bar.bounds.top);
                assert_eq!(t.screen().scrollback(), 0);
            }
        }
    }

    #[test]
    fn find_shortcut_opens_a_native_edit_and_escape_keeps_the_result_in_view() {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let mut state = State::new(&program, &["/d".into(), "/q".into()], 96, None).unwrap();
        let mut t = Terminal::new(2, 16);
        t.process(b"old text\r\n2\r\n3\r\nnew text\x1b[?1000h");
        state.current_mut().terminal = Arc::new(Mutex::new(t));
        let mods = Modifiers {
            control: true,
            shift: false,
            alt: false,
        };
        // SAFETY: hidden test window, with State alive until WM_NCDESTROY.
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: w!("WinshFindTest"),
                ..Default::default()
            };
            assert_ne!(RegisterClassExW(&class), 0);
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                w!("Test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                800,
                600,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                (&raw mut state).cast(),
            );
            assert!(!hwnd.is_null());
            state.resize(800, 600);
            assert!(state.shortcut(VK_F, mods, false, hwnd));
            sync_edit(hwnd, &raw mut state);
            assert!(!state.edit.is_null());
            let dc = CreateCompatibleDC(ptr::null_mut());
            let bitmap = CreateBitmap(800, 600, 1, 32, ptr::null());
            assert!(!dc.is_null() && !bitmap.is_null());
            let previous = SelectObject(dc, bitmap);
            // The first repaint (empty count) used to crash inside DrawTextW.
            let bar = state.find_bar().unwrap();
            bar.paint(dc, &state, state.search.as_ref().unwrap());
            assert_eq!(GetPixel(dc, bar.bounds.left + 30, bar.bounds.top), OUTLINE);
            // A mouse-aware application must not capture the wheel during Find.
            let grid = state.current().terminal.clone();
            let pt = POINT {
                x: PADDING,
                y: state.layout.height + PADDING,
            };
            state.mouse_wheel(pt, 120, Modifiers::default(), std::ptr::null_mut());
            assert_eq!(grid.lock().unwrap().screen().scrollback(), 2);
            for unit in "text".encode_utf16() {
                SendMessageW(state.edit, WM_CHAR, unit as WPARAM, 1);
            }
            assert_eq!(state.search.as_ref().unwrap().status(), "2 / 2");
            assert_eq!(grid.lock().unwrap().screen().scrollback(), 0);
            assert!(handle_key(
                hwnd,
                &raw mut state,
                VK_RETURN,
                Modifiers::default()
            ));
            assert_eq!(state.search.as_ref().unwrap().status(), "1 / 2");
            state.paint_terminal(dc);
            bar.paint(dc, &state, state.search.as_ref().unwrap());
            let background = |column| GetPixel(dc, pt.x + column * state.fonts.width, pt.y);
            assert_eq!(background(3), DEFAULT_BACKGROUND);
            assert_eq!(background(4), CURRENT);
            SetWindowTextW(state.edit, w!(""));
            assert!(state.search.as_ref().unwrap().status().is_empty());
            bar.paint(dc, &state, state.search.as_ref().unwrap());
            SelectObject(dc, previous);
            DeleteObject(bitmap);
            DeleteDC(dc);
            assert!(handle_key(
                hwnd,
                &raw mut state,
                VK_ESCAPE,
                Modifiers::default()
            ));
            sync_edit(hwnd, &raw mut state);
            assert!(state.edit.is_null());
            assert!(state.search.is_none());
            assert!(
                state
                    .current()
                    .terminal
                    .lock()
                    .unwrap()
                    .screen()
                    .contents()
                    .starts_with("old text")
            );
            DestroyWindow(hwnd);
            UnregisterClassW(class.lpszClassName, instance);
        }
    }
}
