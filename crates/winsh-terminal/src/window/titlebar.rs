use super::{DEFAULT_BACKGROUND, DEFAULT_FOREGROUND, rgb};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
};

const BAR: u32 = rgb(31, 35, 43);
const EDGE: u32 = rgb(52, 58, 69);
const HOVER: u32 = rgb(47, 53, 64);
const MUTED: u32 = rgb(168, 176, 190);
pub(super) const ACCENT: u32 = rgb(125, 211, 196);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Tab(usize),
    CloseTab(usize),
    New,
    Previous,
    Next,
    Find,
    Older,
    Newer,
    CloseFind,
    Minimize,
    Maximize,
    CloseWindow,
}

pub(super) fn px(dpi: u32, value: i32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

pub(super) struct Layout {
    dpi: u32,
    pub width: i32,
    pub height: i32,
    pub resize_height: i32,
    pub first: usize,
    pub end: usize,
    items: Vec<(Control, RECT)>,
    motion: Option<Motion>,
}

const SLIDE_TIME: Duration = Duration::from_millis(180);

pub(super) struct TabDrag {
    index: usize,
    origin: i32,
    offset: i32,
    threshold: i32,
    pub moving: bool,
    pointer: i32,
    scroll_at: Instant,
}

impl super::State {
    pub(super) fn begin_tab_drag(&mut self, index: usize, x: i32) {
        if self.tabs.len() < 2 {
            return;
        }
        let Some((_, r)) = self
            .layout
            .items
            .iter()
            .find(|(c, _)| *c == Control::Tab(index))
        else {
            return;
        };
        // SAFETY: this only queries the system drag distance.
        let threshold = unsafe { super::GetSystemMetricsForDpi(super::SM_CXDRAG, self.dpi) };
        self.tab_drag = Some(TabDrag {
            index,
            origin: x,
            offset: x - r.left,
            threshold: threshold.max(1),
            moving: false,
            pointer: x,
            scroll_at: Instant::now(),
        });
    }

    pub(super) fn scroll_tab_drag(&mut self, now: Instant) -> bool {
        let Some(drag) = &self.tab_drag else {
            return false;
        };
        let [left, right] = self.layout.strip_edges();
        let can_scroll = (drag.pointer < left && self.layout.first > 0)
            || (drag.pointer >= right && self.layout.end < self.tabs.len());
        drag.moving && can_scroll && now >= drag.scroll_at && self.drag_tab(drag.pointer, now)
    }

    pub(super) fn drag_tab(&mut self, x: i32, now: Instant) -> bool {
        let Some(drag) = &mut self.tab_drag else {
            return false;
        };
        if !drag.moving && (x - drag.origin).abs() < drag.threshold {
            return false;
        }
        let from = drag.index;
        let mut layout = Layout::new(
            self.dpi,
            self.layout.width,
            self.tabs.len(),
            from,
            self.layout.first,
            self.maximized,
        );
        let [left, right] = layout.strip_edges();
        let width = (right - left) / (layout.end - layout.first) as i32;
        if width <= 0 {
            return false;
        }
        // Move when the dragged tab's center crosses a slot boundary.
        let floating = (x - drag.offset).clamp(left, right - width);
        let mut to = layout.first + ((floating - left + width / 2) / width) as usize;
        if !drag.moving || (left..right).contains(&x) {
            drag.scroll_at = now + SLIDE_TIME;
        } else if now >= drag.scroll_at {
            if x < left {
                to = layout.first.saturating_sub(1);
            } else {
                to = layout.end.min(self.tabs.len() - 1);
            }
            layout = Layout::new(
                self.dpi,
                layout.width,
                self.tabs.len(),
                to,
                layout.first,
                self.maximized,
            );
            drag.scroll_at = now + SLIDE_TIME;
        }
        if from != to {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
            self.active = if self.active == from {
                to
            } else {
                let after_removal = self.active - usize::from(from < self.active);
                after_removal + usize::from(to <= after_removal)
            };
        }
        // Paint the moving tab above its neighbors, including its close button.
        let (control, mut r) = layout.items.remove(to - layout.first);
        r.left = floating;
        r.right = floating + width;
        layout.items.push((control, r));
        self.layout = layout;
        self.hover = Some(control);
        self.pressed = None;
        drag.moving = true;
        drag.index = to;
        drag.pointer = x;
        true
    }

    pub(super) fn finish_tab_drag(&mut self) {
        if self.tab_drag.take().is_some_and(|drag| drag.moving) {
            self.relayout(self.layout.width, false);
        }
    }
}

struct Motion {
    start: Instant,
    // Horizontal edges at the start and end, in the same order as the controls.
    edges: Vec<([i32; 2], [i32; 2])>,
}

impl Layout {
    pub fn new(
        dpi: u32,
        width: i32,
        count: usize,
        active: usize,
        first: usize,
        maximized: bool,
    ) -> Self {
        let s = |n| px(dpi, n);
        let height = s(42);
        let resize_height = if maximized { 0 } else { s(5) };
        let caption_width = s(46);
        let caption_left = width - 3 * caption_width;
        let mut x = s(8);
        // Always leave a drag target between the tab tools and window controls.
        let available = (caption_left - x - s(36) - s(34)).max(0);
        let overflow = count > (available / s(112)).max(1) as usize;
        let available = (available - if overflow { 2 * s(26) } else { 0 }).max(0);
        let visible = count.min((available / s(112)).max(1) as usize);
        let first = first
            .min(count - visible)
            .min(active)
            .max((active + 1).saturating_sub(visible));
        let end = first + visible;
        let mut items = Vec::new();
        let tab_width = (available / visible.max(1) as i32).min(s(190));
        for index in first..end {
            items.push((Control::Tab(index), rect(x, s(6), x + tab_width, height)));
            x += tab_width;
        }
        x += s(3);
        if overflow {
            for control in [Control::Previous, Control::Next] {
                items.push((control, rect(x, s(8), x + s(26), height - s(4))));
                x += s(26);
            }
        }
        items.push((Control::New, rect(x, s(8), x + s(31), height - s(4))));
        for (i, control) in [Control::Minimize, Control::Maximize, Control::CloseWindow]
            .into_iter()
            .enumerate()
        {
            let left = caption_left + i as i32 * caption_width;
            items.push((control, rect(left, 0, left + caption_width, height - 1)));
        }
        Self {
            dpi,
            width,
            height,
            resize_height,
            first,
            end,
            items,
            motion: None,
        }
    }

    pub fn remove_tab(&mut self, removed: usize) {
        // Match surviving sessions across the index shift, even mid-slide.
        self.motion = None;
        self.items.retain_mut(|(control, _)| match control {
            Control::Tab(i) if *i == removed => false,
            Control::Tab(i) if *i > removed => {
                *i -= 1;
                true
            }
            _ => true,
        });
        self.first -= usize::from(removed < self.first);
    }

    fn strip_edges(&self) -> [i32; 2] {
        let left = px(self.dpi, 8);
        let tools = self
            .items
            .iter()
            .find(|(c, _)| !matches!(c, Control::Tab(_)))
            .unwrap();
        [left, tools.1.left - px(self.dpi, 3)]
    }

    // Keep each session's current on-screen position as its next slide starts.
    pub fn swap_tabs(&mut self, from: usize, to: usize) {
        for (control, _) in &mut self.items {
            match control {
                Control::Tab(i) if *i == from => *i = to,
                Control::Tab(i) if *i == to => *i = from,
                _ => {}
            }
        }
    }

    pub fn slide_from(&mut self, old: &Layout, active: usize, now: Instant) {
        let [left, right] = self.strip_edges();
        // Keep tabs leaving the viewport visible until they reach its edge.
        let tool_index = self.end - self.first;
        self.items.splice(
            tool_index..tool_index,
            old.items.iter().filter_map(|&(c, mut r)| {
                let Control::Tab(i) = c else { return None };
                if (self.first..self.end).contains(&i) || r.left == r.right {
                    return None;
                }
                r.left = if i < self.first { left } else { right };
                r.right = r.left;
                Some((c, r))
            }),
        );

        // Paint and hit-test the selected tab above its neighbor as they cross.
        self.items[active - self.first..].rotate_left(1);
        let [old_left, old_right] = old.strip_edges();
        let mut edges = Vec::with_capacity(self.items.len());
        for (control, r) in &mut self.items {
            let end = [r.left, r.right];
            let start = if let Some((_, previous)) = old.items.iter().find(|(c, _)| c == control) {
                [previous.left, previous.right]
            } else {
                let edge = match *control {
                    Control::Tab(i) if i < old.first => old_left,
                    Control::Tab(_) => old_right,
                    _ => old_right + px(self.dpi, 3),
                };
                [edge, edge]
            };
            edges.push((start, end));
            [r.left, r.right] = start;
        }
        if edges.iter().any(|(start, end)| start != end) {
            self.motion = Some(Motion { start: now, edges });
        }
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        let Some(motion) = &self.motion else {
            return false;
        };
        let t = (now - motion.start).as_secs_f64() / SLIDE_TIME.as_secs_f64();
        let remaining = (1.0 - t).max(0.0).powi(2);
        for ((_, r), &(start, end)) in self.items.iter_mut().zip(&motion.edges) {
            let edge =
                |i: usize| end[i] + (f64::from(start[i] - end[i]) * remaining).round() as i32;
            r.left = edge(0);
            r.right = edge(1);
        }
        if t >= 1.0 {
            self.motion = None;
            self.items.retain(
                |(c, _)| !matches!(c, Control::Tab(i) if !(self.first..self.end).contains(i)),
            );
        }
        true
    }

    fn controls(&self) -> impl DoubleEndedIterator<Item = (Control, RECT)> + '_ {
        let s = |n| px(self.dpi, n);
        self.items.iter().flat_map(move |&(control, r)| {
            let close = match control {
                Control::Tab(i) if r.right - r.left >= s(68) => Some((
                    Control::CloseTab(i),
                    rect(r.right - s(32), s(11), r.right - s(6), self.height - s(5)),
                )),
                _ => None,
            };
            std::iter::once((control, r)).chain(close)
        })
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Control> {
        // Paint the buttons to the top edge while leaving the resize border free for dragging.
        if y < self.resize_height {
            return None;
        }
        self.controls()
            .rev()
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(control, _)| control)
    }

    pub fn paint(&self, dc: HDC, state: &super::State) {
        let s = |n| px(self.dpi, n);
        // SAFETY: the caller owns this memory DC. SaveDC restores every GDI selection.
        unsafe {
            let saved = SaveDC(dc);
            let brush = GetStockObject(DC_BRUSH);
            SelectObject(dc, brush);
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetBkMode(dc, TRANSPARENT as i32);
            let fill = |r: RECT, color| {
                SetDCBrushColor(dc, color);
                FillRect(dc, &r, brush);
            };
            let rounded = |r: RECT, radius, color| {
                SetDCBrushColor(dc, color);
                RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
            };
            fill(rect(0, 0, self.width, self.height), BAR);
            fill(rect(0, self.height - 1, self.width, self.height), EDGE);
            for (control, r) in self.controls() {
                if r.left >= r.right {
                    continue;
                }
                let hovered = state.hover == Some(control);
                let color = if hovered { DEFAULT_FOREGROUND } else { MUTED };
                let glyph = match control {
                    Control::Tab(index) => {
                        let active = index == state.active;
                        let hot = hovered || state.hover == Some(Control::CloseTab(index));
                        if active || hot {
                            let surface = if active { DEFAULT_BACKGROUND } else { HOVER };
                            rounded(r, s(12), if active { EDGE } else { surface });
                            let inside = rect(r.left + 1, r.top + 1, r.right - 1, r.bottom);
                            rounded(inside, s(10), surface);
                            fill(
                                rect(inside.left, r.bottom - s(8), inside.right, r.bottom),
                                surface,
                            );
                        } else if index + 1 != state.active {
                            fill(
                                rect(r.right - 1, r.top + s(9), r.right, r.bottom - s(8)),
                                EDGE,
                            );
                        }
                        let x = r.left + s(10);
                        if x + s(20) > r.right {
                            continue;
                        }
                        let y = (r.top + r.bottom - s(18)) / 2;
                        rounded(
                            rect(x, y, x + s(20), y + s(18)),
                            s(8),
                            if active { rgb(32, 58, 57) } else { EDGE },
                        );
                        let pen = CreatePen(PS_SOLID, s(1), if active { ACCENT } else { MUTED });
                        let previous = SelectObject(dc, pen);
                        let caret = [
                            POINT {
                                x: x + s(5),
                                y: y + s(5),
                            },
                            POINT {
                                x: x + s(9),
                                y: y + s(9),
                            },
                            POINT {
                                x: x + s(5),
                                y: y + s(13),
                            },
                        ];
                        Polyline(dc, caret.as_ptr(), caret.len() as i32);
                        MoveToEx(dc, x + s(10), y + s(13), std::ptr::null_mut());
                        LineTo(dc, x + s(15), y + s(13));
                        SelectObject(dc, previous);
                        DeleteObject(pen);
                        let label = rect(r.left + s(36), r.top, r.right - s(33), r.bottom);
                        draw_text(
                            dc,
                            state.fonts.label(),
                            &state.tabs[index].title,
                            label,
                            if active { DEFAULT_FOREGROUND } else { MUTED },
                            DT_END_ELLIPSIS,
                        );
                        continue;
                    }
                    Control::CloseTab(index) => {
                        if index != state.active
                            && !hovered
                            && state.hover != Some(Control::Tab(index))
                        {
                            continue;
                        }
                        "\u{e711}"
                    }
                    Control::New => "\u{e710}",
                    Control::Previous => "\u{e76b}",
                    Control::Next => "\u{e76c}",
                    Control::Find | Control::Older | Control::Newer | Control::CloseFind => {
                        continue;
                    }
                    Control::Minimize => "\u{e921}",
                    Control::Maximize if state.maximized => "\u{e923}",
                    Control::Maximize => "\u{e922}",
                    Control::CloseWindow => "\u{e8bb}",
                };
                if hovered {
                    let pressed = state.pressed == Some(control);
                    let surface = if pressed { EDGE } else { HOVER };
                    match control {
                        Control::CloseWindow if pressed => fill(r, rgb(146, 40, 51)),
                        Control::CloseWindow => fill(r, rgb(180, 49, 62)),
                        Control::Minimize | Control::Maximize => fill(r, surface),
                        _ => rounded(r, s(9), surface),
                    }
                }
                draw_text(dc, state.fonts.icon(), glyph, r, color, DT_CENTER);
            }
            RestoreDC(dc, saved);
        }
    }
}

pub(super) fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) fn draw_text(
    dc: HDC,
    font: HFONT,
    text: &str,
    mut r: RECT,
    color: u32,
    flags: DRAW_TEXT_FORMAT,
) {
    // DrawTextW can read the first UTF-16 unit even with an explicit count
    // of zero. An empty Vec has no readable first unit.
    if text.is_empty() || r.right <= r.left || r.bottom <= r.top {
        return;
    }
    let units: Vec<_> = text.encode_utf16().collect();
    // SAFETY: the DC and font are live, and DrawTextW only reads the specified units.
    unsafe {
        SelectObject(dc, font);
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            units.as_ptr(),
            units.len() as i32,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | flags,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::State;
    use std::{path::PathBuf, ptr};

    fn bounds(layout: &Layout, control: Control) -> RECT {
        layout.controls().find(|(c, _)| *c == control).unwrap().1
    }

    #[test]
    fn closing_mid_slide_keeps_each_surviving_tab_and_close_button_together() {
        let now = Instant::now();
        let mut old = Layout::new(96, 1200, 5, 4, 0, false);
        let original = bounds(&old, Control::Tab(3));
        old.remove_tab(1);
        let mut moving = Layout::new(96, 1200, 4, 3, 0, false);
        moving.slide_from(&old, 3, now);
        assert_eq!(bounds(&moving, Control::Tab(2)).left, original.left);
        let halfway = now + SLIDE_TIME / 2;
        assert!(moving.advance(halfway));
        let tab = bounds(&moving, Control::Tab(2));
        let close = bounds(&moving, Control::CloseTab(2));
        assert_eq!(moving.hit(tab.left + 10, 20), Some(Control::Tab(2)));
        assert_eq!(moving.hit(close.left, 20), Some(Control::CloseTab(2)));
        assert_eq!(close.right, tab.right - 6);

        moving.remove_tab(0);
        let mut next = Layout::new(96, 1200, 3, 2, 0, false);
        let target = bounds(&next, Control::Tab(1)).left;
        next.slide_from(&moving, 2, halfway);
        assert_eq!(bounds(&next, Control::Tab(1)).left, tab.left);
        assert!(target < tab.left && tab.left < original.left);
        assert!(next.advance(halfway + SLIDE_TIME));
        assert_eq!(bounds(&next, Control::Tab(1)).left, target);
        assert!(!next.advance(halfway + SLIDE_TIME));
    }

    #[test]
    fn keyboard_swap_keeps_the_selected_tab_on_top_and_can_reverse_mid_slide() {
        let now = Instant::now();
        let mut old = Layout::new(96, 1000, 3, 1, 0, false);
        let start = bounds(&old, Control::Tab(1)).left;
        let end = bounds(&old, Control::Tab(0)).left;
        old.swap_tabs(1, 0);
        let mut moving = Layout::new(96, 1000, 3, 0, 0, false);
        moving.slide_from(&old, 0, now);
        assert_eq!(bounds(&moving, Control::Tab(0)).left, start);
        let during = now + SLIDE_TIME / 3;
        assert!(moving.advance(during));
        let x = bounds(&moving, Control::Tab(0)).left;
        assert!(end < x && x < start);
        assert_eq!(moving.hit(start, 20), Some(Control::Tab(0)));
        moving.swap_tabs(0, 1);
        let mut reverse = Layout::new(96, 1000, 3, 1, 0, false);
        reverse.slide_from(&moving, 1, during);
        assert_eq!(bounds(&reverse, Control::Tab(1)).left, x);
        assert!(reverse.advance(during + SLIDE_TIME));
        assert_eq!(bounds(&reverse, Control::Tab(1)).left, start);
        assert_eq!(bounds(&reverse, Control::Tab(0)).left, end);
    }

    #[test]
    fn dragging_reorders_sessions_without_changing_the_active_session() {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let mut state = State::new(&program, &[], 96, None).unwrap();
        state.activate(Control::New).unwrap();
        state.activate(Control::New).unwrap();
        state.select(1);
        state.relayout(1000, false);
        let sessions: Vec<_> = state.tabs.iter().map(|tab| tab.terminal.clone()).collect();
        let first = bounds(&state.layout, Control::Tab(0)).left + 30;
        let last = bounds(&state.layout, Control::Tab(2)).left + 30;
        let now = Instant::now();
        state.pressed = Some(Control::Tab(0));
        state.begin_tab_drag(0, first);
        assert!(!state.drag_tab(first, now));
        state.finish_tab_drag();
        assert_eq!(state.pressed, Some(Control::Tab(0)));

        state.begin_tab_drag(0, first);
        assert!(state.drag_tab(last, now));
        assert_eq!(state.pressed, None);
        state.finish_tab_drag();
        for (tab, original) in state.tabs.iter().zip([1, 2, 0]) {
            assert!(std::sync::Arc::ptr_eq(&tab.terminal, &sessions[original]));
        }
        assert_eq!(state.active, 0);
        state.begin_tab_drag(2, last);
        assert!(state.drag_tab(first, now));
        state.finish_tab_drag();
        assert_eq!(state.active, 1);
        assert!(std::sync::Arc::ptr_eq(
            &state.current().terminal,
            &sessions[1]
        ));
    }

    #[test]
    fn dragging_the_active_tab_past_the_edge_scrolls_after_a_delay() {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let mut state = State::new(&program, &[], 96, None).unwrap();
        state.activate(Control::New).unwrap();
        state.activate(Control::New).unwrap();
        state.select(0);
        state.relayout(500, false);
        let session = state.current().terminal.clone();
        let [left, right] = state.layout.strip_edges();
        let now = Instant::now();
        state.begin_tab_drag(0, left + 30);
        assert!(state.drag_tab(right + 5, now));
        assert_eq!(state.active, 1);
        assert!(!state.scroll_tab_drag(now));
        assert!(state.scroll_tab_drag(now + SLIDE_TIME));
        state.finish_tab_drag();
        assert_eq!((state.layout.first, state.active), (1, 2));
        assert!(std::sync::Arc::ptr_eq(&state.current().terminal, &session));
        assert!(!state.scroll_tab_drag(now + SLIDE_TIME * 2));
    }

    #[test]
    fn arrow_clicks_step_from_the_active_tab_and_wrap_at_both_ends() {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let mut state = State::new(&program, &[], 96, None).unwrap();
        state.activate(Control::New).unwrap();
        state.activate(Control::New).unwrap();
        state.select(0);
        state.relayout(500, false);
        assert_eq!((state.layout.first, state.layout.end), (0, 2));

        for (arrow, expected) in [
            (Control::Next, 1),
            (Control::Next, 2),
            (Control::Next, 0),
            (Control::Previous, 2),
            (Control::Previous, 1),
            (Control::Previous, 0),
        ] {
            let r = bounds(&state.layout, arrow);
            let hit = state
                .layout
                .hit((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            state.activate(hit.unwrap()).unwrap();
            assert_eq!(state.active, expected);
            assert!((state.layout.first..state.layout.end).contains(&expected));
        }
    }

    #[test]
    fn overflow_scroll_reveals_the_incoming_tab_and_retires_the_outgoing_tab() {
        let now = Instant::now();
        let old = Layout::new(144, 1200, 12, 0, 0, false);
        let incoming = old.end;
        let mut next = Layout::new(144, 1200, 12, incoming, 0, false);
        next.slide_from(&old, incoming, now);
        let initial = bounds(&next, Control::Tab(incoming));
        assert_eq!(initial.left, initial.right);
        next.advance(now + SLIDE_TIME / 2);
        for index in 0..=incoming {
            let r = bounds(&next, Control::Tab(index));
            assert!(r.left < r.right);
            assert_eq!(next.hit(r.left, r.top + 1), Some(Control::Tab(index)));
            if index < incoming {
                assert_eq!(r.right, bounds(&next, Control::Tab(index + 1)).left);
            }
        }
        next.advance(now + SLIDE_TIME);
        assert!(next.controls().all(|(c, _)| c != Control::Tab(0)));
        assert_eq!(next.first, 1);
    }

    #[test]
    fn caption_button_highlights_reach_the_top_edge() {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        for dpi in [96, 192] {
            let mut state = State::new(&program, &[], dpi, None).unwrap();
            state.relayout(px(dpi, 800), false);
            // SAFETY: the bitmap stays selected in the memory DC only while painting and sampling.
            unsafe {
                let dc = CreateCompatibleDC(ptr::null_mut());
                let bitmap =
                    CreateBitmap(state.layout.width, state.layout.height, 1, 32, ptr::null());
                assert!(!dc.is_null() && !bitmap.is_null());
                let previous = SelectObject(dc, bitmap);
                for &(control, r) in &state.layout.items {
                    if !matches!(
                        control,
                        Control::Minimize | Control::Maximize | Control::CloseWindow
                    ) {
                        continue;
                    }
                    let x = r.left + 1;
                    let y = state.layout.resize_height;
                    assert_eq!(state.layout.hit(x, 0), None);
                    assert_eq!(state.layout.hit(x, y), Some(control));
                    state.hover = Some(control);
                    for pressed in [None, Some(control)] {
                        state.pressed = pressed;
                        state.layout.paint(dc, &state);
                        let highlight = GetPixel(dc, x, y);
                        assert_ne!(highlight, CLR_INVALID);
                        assert_ne!(highlight, BAR);
                        assert_eq!(GetPixel(dc, x, 0), highlight, "{control:?} at {dpi} DPI");
                    }
                }
                SelectObject(dc, previous);
                DeleteObject(bitmap);
                DeleteDC(dc);
            }
        }
    }

    #[test]
    fn crowded_title_bar_keeps_the_active_tab_and_window_controls_reachable() {
        for dpi in [96, 120, 144, 192] {
            for width in [404, 800, 1100] {
                let mut first = 0;
                for active in (0..20).chain((0..20).rev()) {
                    let layout = Layout::new(dpi, px(dpi, width), 20, active, first, false);
                    first = layout.first;
                    assert!((first..layout.end).contains(&active));
                    for (control, r) in layout.controls() {
                        assert!(r.left >= 0 && r.right <= layout.width && r.left < r.right);
                        assert_eq!(
                            layout.hit((r.left + r.right) / 2, (r.top + r.bottom) / 2),
                            Some(control)
                        );
                    }
                    let y = layout.height / 2;
                    let new = layout
                        .items
                        .iter()
                        .find(|(c, _)| *c == Control::New)
                        .unwrap()
                        .1;
                    assert_eq!(layout.hit(new.right + px(dpi, 10), y), None);
                    assert_eq!(layout.hit(new.left, layout.height), None);
                }
            }
        }
    }
}
