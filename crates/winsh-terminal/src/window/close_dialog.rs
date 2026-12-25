use super::{
    fonts::Font,
    px, rgb,
    titlebar::{ACCENT, draw_text, rect},
    wide,
};
use std::ptr;
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE},
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const CLOSE: i32 = 100;
const WIDTH: i32 = 300;
const PADDING: i32 = 18;
const FOOTER_TOP: i32 = 2 * PADDING + 66;
const CANCEL_WIDTH: i32 = 80;
const CLOSE_WIDTH: i32 = 112;
const BUTTON_HEIGHT: i32 = 32;
const HEIGHT: i32 = FOOTER_TOP + BUTTON_HEIGHT + 2 * PADDING;
const PANEL: u32 = rgb(31, 35, 43);
const WHITE: u32 = rgb(245, 247, 250);

pub(super) fn dim(dc: HDC, r: RECT) {
    // SAFETY: a new memory DC has a 1x1 bitmap. Stretch one black pixel over the damage.
    unsafe {
        let shade = CreateCompatibleDC(dc);
        if !shade.is_null() {
            PatBlt(shade, 0, 0, 1, 1, BLACKNESS);
            GdiAlphaBlend(
                dc,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                shade,
                0,
                0,
                1,
                1,
                BLENDFUNCTION {
                    SourceConstantAlpha: 132,
                    ..Default::default()
                },
            );
            DeleteDC(shade);
        }
    }
}

// A standard dialog template followed by empty menu, class and title strings.
// Create the controls in WM_INITDIALOG using the owner's physical DPI.
#[repr(C, align(4))]
#[derive(Default)]
struct Template {
    header: DLGTEMPLATE,
    empty: [u16; 3],
}

struct Dialog<'a> {
    dpi: u32,
    title: &'a str,
    action: &'a str,
    heading: Font,
    body: Font,
    label: Font,
}

pub(super) fn show(owner: HWND, dpi: u32, title: &str, action: &str) -> bool {
    let (Ok(heading), Ok(body), Ok(label)) = (
        Font::ui(dpi, 21, true),
        Font::ui(dpi, 14, false),
        Font::ui(dpi, 14, true),
    ) else {
        return false;
    };
    let dialog = Dialog {
        dpi,
        title,
        action,
        heading,
        body,
        label,
    };
    let mut template = Template::default();
    template.header.style = WS_POPUP | WS_CLIPCHILDREN;
    // SAFETY: the template and immutable dialog data live through the modal loop.
    unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(ptr::null()),
            &template.header,
            owner,
            Some(dialog_proc),
            &raw const dialog as LPARAM,
        ) == CLOSE as isize
    }
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // SAFETY: only show creates this dialog. Ignore messages before WM_INITDIALOG.
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
            (&*(lp as *const Dialog)).init(hwnd);
            return 0; // init sets focus explicitly
        }
        let Some(dialog) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Dialog).as_ref()
        else {
            return 0;
        };
        match msg {
            WM_COMMAND => {
                let id = (wp & 0xffff) as i32;
                // Owner-drawn buttons can receive Enter as a generic IDOK command.
                let confirm = id == CLOSE || (id == IDOK && GetFocus() == GetDlgItem(hwnd, CLOSE));
                if confirm || id == IDCANCEL || id == IDOK {
                    EndDialog(hwnd, if confirm { CLOSE } else { IDCANCEL } as isize);
                }
            }
            WM_CLOSE => {
                EndDialog(hwnd, IDCANCEL as isize);
            }
            WM_ERASEBKGND => {}
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if !dc.is_null() {
                    dialog.paint(dc);
                    EndPaint(hwnd, &ps);
                }
            }
            WM_DRAWITEM => dialog.button(&*(lp as *const DRAWITEMSTRUCT)),
            _ => return 0,
        }
        1
    }
}

impl Dialog<'_> {
    unsafe fn init(&self, hwnd: HWND) {
        let s = |n| px(self.dpi, n);
        // SAFETY: the dialog owns the buttons and takes the region on success.
        unsafe {
            let mut owner = RECT::default();
            GetWindowRect(GetWindow(hwnd, GW_OWNER), &mut owner);
            let (width, height) = (s(WIDTH), s(HEIGHT));
            SetWindowTextW(hwnd, wide(self.title).as_ptr());
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                (owner.left + owner.right - width) / 2,
                (owner.top + owner.bottom - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, s(26), s(26));
            if SetWindowRgn(hwnd, region, 0) == 0 {
                DeleteObject(region);
            }
            let close_x = WIDTH - PADDING - CLOSE_WIDTH;
            for (id, label, x, width) in [
                (
                    IDCANCEL,
                    "Cancel",
                    close_x - 10 - CANCEL_WIDTH,
                    CANCEL_WIDTH,
                ),
                (CLOSE, self.action, close_x, CLOSE_WIDTH),
            ] {
                let button = CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    wide(label).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                    s(x),
                    s(FOOTER_TOP + PADDING),
                    s(width),
                    s(BUTTON_HEIGHT),
                    hwnd,
                    id as HMENU,
                    GetModuleHandleW(ptr::null()),
                    ptr::null(),
                );
                if button.is_null() {
                    EndDialog(hwnd, IDCANCEL as isize);
                    return;
                }
                SetWindowSubclass(button, Some(button_proc), 1, 0);
            }
            SetFocus(GetDlgItem(hwnd, IDCANCEL));
        }
    }

    fn paint(&self, dc: HDC) {
        let s = |n| px(self.dpi, n);
        // SAFETY: restore all selected objects before releasing the paint DC.
        unsafe {
            let saved = SaveDC(dc);
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetBkMode(dc, TRANSPARENT as i32);
            SetDCBrushColor(dc, rgb(73, 80, 94));
            FillRect(
                dc,
                &rect(0, 0, s(WIDTH), s(HEIGHT)),
                GetStockObject(DC_BRUSH),
            );
            SetDCBrushColor(dc, PANEL);
            RoundRect(
                dc,
                s(1),
                s(1),
                s(WIDTH) - s(1),
                s(HEIGHT) - s(1),
                s(24),
                s(24),
            );
            // Allow for the space above the visible letters in the heading's line box.
            let heading_top = PADDING - 9;
            draw_text(
                dc,
                self.heading.0,
                self.title,
                rect(
                    s(PADDING),
                    s(heading_top),
                    s(WIDTH - PADDING),
                    s(heading_top + 32),
                ),
                WHITE,
                DT_LEFT,
            );
            for (y, line) in [
                (PADDING + 27, "Any running jobs will stop."),
                (PADDING + 48, "Unsaved work may be lost."),
            ] {
                draw_text(
                    dc,
                    self.body.0,
                    line,
                    rect(s(PADDING), s(y), s(WIDTH - PADDING), s(y + 21)),
                    rgb(188, 196, 210),
                    DT_LEFT,
                );
            }
            SetDCBrushColor(dc, rgb(52, 58, 69));
            FillRect(
                dc,
                &rect(s(1), s(FOOTER_TOP), s(WIDTH) - s(1), s(FOOTER_TOP) + 1),
                GetStockObject(DC_BRUSH),
            );
            RestoreDC(dc, saved);
        }
    }

    fn button(&self, item: &DRAWITEMSTRUCT) {
        let dc = item.hDC;
        let r = item.rcItem;
        let s = |n| px(self.dpi, n);
        let close = item.CtlID == CLOSE as u32;
        // SAFETY: WM_DRAWITEM supplies the live button and its borrowed DC.
        unsafe {
            let saved = SaveDC(dc);
            let mut pt = POINT::default();
            let hot = GetCursorPos(&mut pt) != 0 && WindowFromPoint(pt) == item.hwndItem;
            let pressed = item.itemState & ODS_SELECTED != 0;
            let color = match (close, pressed, hot) {
                (true, true, _) => rgb(155, 40, 53),
                (true, _, true) => rgb(218, 63, 78),
                (true, _, _) => rgb(194, 49, 64),
                (false, true, _) => rgb(45, 51, 61),
                (false, _, true) => rgb(69, 77, 92),
                _ => rgb(53, 60, 73),
            };
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetDCBrushColor(dc, PANEL);
            FillRect(dc, &r, GetStockObject(DC_BRUSH));
            // Draw focus inside the button so both controls keep the same silhouette.
            let inset = if item.itemState & ODS_FOCUS != 0 {
                SetDCBrushColor(dc, ACCENT);
                RoundRect(dc, 0, 0, r.right, r.bottom, s(14), s(14));
                s(1)
            } else {
                0
            };
            SetDCBrushColor(dc, color);
            RoundRect(
                dc,
                inset,
                inset,
                r.right - inset,
                r.bottom - inset,
                s(14) - 2 * inset,
                s(14) - 2 * inset,
            );
            SetBkMode(dc, TRANSPARENT as i32);
            draw_text(
                dc,
                self.label.0,
                if close { self.action } else { "Cancel" },
                r,
                WHITE,
                DT_CENTER,
            );
            RestoreDC(dc, saved);
        }
    }
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: track hover on the button and leave native input handling intact.
    unsafe {
        if msg == WM_MOUSEMOVE {
            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                ..Default::default()
            });
        }
        if matches!(msg, WM_MOUSEMOVE | WM_MOUSELEAVE) {
            InvalidateRect(hwnd, ptr::null(), 0);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
