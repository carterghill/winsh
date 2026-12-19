use super::{
    DEFAULT_FOREGROUND, PADDING, State, px, rgb,
    titlebar::{ACCENT, draw_text, rect},
};
use std::time::{Duration, Instant};
use windows_sys::Win32::Graphics::Gdi::*;

const LIFETIME: Duration = Duration::from_millis(1500);
const FADE: Duration = Duration::from_millis(180);

#[derive(Default)]
pub(super) struct CopyNotice {
    expires: Option<Instant>,
    opacity: u8,
}

impl CopyNotice {
    pub fn show(&mut self, now: Instant) {
        self.expires = Some(now + LIFETIME);
        self.opacity = 255;
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        let Some(expires) = self.expires else {
            return false;
        };
        let remaining = expires.saturating_duration_since(now);
        if remaining >= FADE {
            return false;
        }
        self.opacity = (255 * remaining.as_millis() / FADE.as_millis()) as u8;
        if self.opacity == 0 {
            self.expires = None;
        }
        true
    }

    pub fn paint(&self, dc: HDC, state: &State) {
        if self.opacity == 0 {
            return;
        }
        let s = |n| px(state.dpi, n);
        let (w, h) = (s(88), s(30));
        let x = state.client_size.0 - s(PADDING) - w;
        let y = state.client_size.1 - s(PADDING) - h;
        if x < 0 || y < state.layout.height {
            return;
        }

        // Start with the underlying cells so the rounded corners and fade
        // preserve whatever text, selection or cursor is beneath the notice.
        // SAFETY: both DCs are local to this paint. Deselect the bitmap before
        // deleting it. The stock objects and window fonts are borrowed.
        unsafe {
            let layer = CreateCompatibleDC(dc);
            if layer.is_null() {
                return;
            }
            let bitmap = CreateCompatibleBitmap(dc, w, h);
            if bitmap.is_null() {
                DeleteDC(layer);
                return;
            }
            let previous = SelectObject(layer, bitmap);
            BitBlt(layer, 0, 0, w, h, dc, x, y, SRCCOPY);
            SelectObject(layer, GetStockObject(DC_BRUSH));
            SelectObject(layer, GetStockObject(DC_PEN));
            SetDCBrushColor(layer, rgb(32, 58, 57));
            SetDCPenColor(layer, rgb(65, 113, 108));
            RoundRect(layer, 0, 0, w, h, s(12), s(12));
            SetBkMode(layer, TRANSPARENT as i32);
            draw_text(
                layer,
                state.fonts.icon(),
                "\u{e73e}",
                rect(s(10), 0, s(26), h),
                ACCENT,
                DT_CENTER,
            );
            draw_text(
                layer,
                state.fonts.label(),
                "Copied",
                rect(s(30), 0, w - s(8), h),
                DEFAULT_FOREGROUND,
                DT_CENTER,
            );
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: self.opacity,
                AlphaFormat: 0,
            };
            GdiAlphaBlend(dc, x, y, w, h, layer, 0, 0, w, h, blend);
            SelectObject(layer, previous);
            DeleteObject(bitmap);
            DeleteDC(layer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Terminal;
    use crate::window::CopyScope;
    use std::{
        path::PathBuf,
        ptr,
        sync::{Arc, Mutex},
    };

    fn state(dpi: u32) -> State {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap());
        State::new(&program, &["/d".into(), "/q".into()], dpi, None).unwrap()
    }

    #[test]
    fn only_a_successful_write_confirms_the_selection() {
        let mut state = state(96);
        let tab = state.current_mut();
        let mut grid = Terminal::new(2, 12);
        grid.process(b"some text");
        tab.terminal = Arc::new(Mutex::new(grid));
        tab.copy(CopyScope::SelectionOnly, |_| panic!("no selection"));
        tab.copy(CopyScope::SelectionOrScreen, |text| {
            assert_eq!(text, "some text");
            false
        });
        tab.terminal.lock().unwrap().select((0, 5), (0, 9));
        tab.copy(CopyScope::SelectionOnly, |_| false);
        assert_eq!(tab.copy_notice.opacity, 0);
        tab.copy(CopyScope::SelectionOnly, |text| {
            assert_eq!(text, "text");
            true
        });
        assert_eq!(tab.copy_notice.opacity, 255);
        assert_eq!(tab.terminal.lock().unwrap().copy_contents(), "text");
    }

    #[test]
    fn copying_again_during_the_fade_restarts_the_notice() {
        let mut notice = CopyNotice::default();
        let start = Instant::now();
        notice.show(start);
        assert!(!notice.advance(start + LIFETIME - FADE));
        let again = start + LIFETIME - FADE / 2;
        assert!(notice.advance(again));
        assert!((1..255).contains(&notice.opacity));
        notice.show(again);
        assert!(!notice.advance(start + LIFETIME));
        assert_eq!(notice.opacity, 255);
        assert!(notice.advance(again + LIFETIME));
        assert_eq!(notice.opacity, 0);
        assert!(!notice.advance(again + LIFETIME));
    }

    #[test]
    fn notice_fades_over_the_bottom_right_with_a_scaled_margin() {
        for dpi in [96, 192] {
            let mut state = state(dpi);
            let s = |n| px(dpi, n);
            let (w, h) = (s(320), s(160));
            state.client_size = (w, h);
            let start = Instant::now();
            state.current_mut().copy_notice.show(start);
            // SAFETY: this offscreen bitmap stays selected until sampling is done.
            unsafe {
                let dc = CreateCompatibleDC(ptr::null_mut());
                let bitmap = CreateBitmap(w, h, 1, 32, ptr::null());
                assert!(!dc.is_null() && !bitmap.is_null());
                let previous = SelectObject(dc, bitmap);
                let sample = |state: &State| {
                    PatBlt(dc, 0, 0, w, h, BLACKNESS);
                    state.current().copy_notice.paint(dc, state);
                    let y = h - s(PADDING + 15);
                    assert_eq!(GetPixel(dc, w - s(PADDING) + 1, y), 0);
                    assert_eq!(GetPixel(dc, w - s(16), h - s(PADDING) + 1), 0);
                    GetPixel(dc, w - s(16), y)
                };
                let solid = sample(&state);
                assert_eq!(solid, rgb(32, 58, 57));
                state
                    .current_mut()
                    .copy_notice
                    .advance(start + LIFETIME - FADE / 2);
                assert!((1..solid).contains(&sample(&state)));
                state.current_mut().copy_notice.advance(start + LIFETIME);
                assert_eq!(sample(&state), 0);
                SelectObject(dc, previous);
                DeleteObject(bitmap);
                DeleteDC(dc);
            }
        }
    }
}
