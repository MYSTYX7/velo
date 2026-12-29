//! The two windows of the notification, as Windows sees them.
//!
//! One is as tall as the usable screen and never changes size, so adding a
//! bubble cannot make anything jump. Its *region* follows the pieces: what is
//! between them does not belong to the window at all, and a click there goes
//! to whatever is behind. A region also cuts off soft shadows, so those are
//! drawn by a second window underneath which no click ever reaches.
//!
//! Everything here that makes Windows call back into the window procedure
//! runs from a posted message. GPUI is then not in the middle of an update,
//! and its own handlers for size, activation and visibility can run.

use std::cell::RefCell;

use gpui::{Bounds, Pixels, Point, point, px};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_NCRENDERING_POLICY, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, EnumDisplayMonitors, EqualRgn,
    GetMonitorInfoW, GetWindowRgn, HDC, HMONITOR, MONITORINFO, RDW_INVALIDATE, RGN_OR,
    RedrawWindow, SetWindowRgn,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetAsyncKeyState, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    HWND_TOPMOST, IsWindow, KillTimer, LWA_ALPHA, MA_NOACTIVATE, PostMessageW,
    SPI_GETCLIENTAREAANIMATION, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, WM_APP, WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};

/// Make the windows agree with [`Desk`].
const AGREE: u32 = WM_APP + 0x71;
/// Give the keyboard back.
const GIVE_BACK: u32 = WM_APP + 0x72;
const SUBCLASS: usize = 0x7e11;
const KEYS_UP: usize = 0x7e12;

/// One drawn piece in window coordinates, for the region and the shadows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub bounds: Bounds<Pixels>,
    /// Top left, top right, bottom right, bottom left.
    pub corners: [Pixels; 4],
    pub alpha: f32,
    /// Kept free at both sides, for a piece that moves there.
    pub room: Pixels,
}

struct Desk {
    cards: HWND,
    shadows: HWND,
    pieces: Vec<Piece>,
    /// Where a click asks for the keyboard.
    fields: Vec<Bounds<Pixels>>,
    visible: bool,
    shown: bool,
    width: Pixels,
    placed: (RECT, u32),
    /// Who had the keyboard before the field took it.
    back: HWND,
}

thread_local! {
    static DESK: RefCell<Desk> = const { RefCell::new(Desk {
        cards: std::ptr::null_mut(),
        shadows: std::ptr::null_mut(),
        pieces: Vec::new(),
        fields: Vec::new(),
        visible: false,
        shown: false,
        width: px(0.),
        placed: (RECT { left: 0, top: 0, right: 0, bottom: 0 }, 0),
        back: std::ptr::null_mut(),
    }) };
}

pub fn handle(window: &gpui::Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

pub fn set_width(width: Pixels) {
    DESK.with_borrow_mut(|desk| desk.width = width);
}

/// Forget the windows, which are closing.
pub fn let_go() {
    DESK.with_borrow_mut(|desk| {
        desk.cards = std::ptr::null_mut();
        desk.shadows = std::ptr::null_mut();
        desk.pieces.clear();
        desk.fields.clear();
        desk.visible = false;
        desk.shown = false;
        desk.placed = (RECT::default(), 0);
        desk.back = std::ptr::null_mut();
    });
}

/// Turn a hidden GPUI window into one of the two. Called before it is ever
/// shown and from outside an update of that window.
pub fn adopt(hwnd: HWND, shadows: bool) {
    unsafe {
        SetWindowSubclass(hwnd, Some(procedure), SUBCLASS, usize::from(shadows));
        // GPUI makes a pop-up with an ordinary frame it then hides. Without
        // the frame Windows adds no border, no corners and no shadow.
        let visible = GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_VISIBLE as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP as isize | visible);
        let mut extended =
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        if shadows {
            extended |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, extended as isize);
        if shadows {
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
        for (attribute, value) in [
            (DWMWA_NCRENDERING_POLICY, 1u32),        // no frame effects
            (DWMWA_TRANSITIONS_FORCEDISABLED, 1u32), // no zoom of its own
            (DWMWA_WINDOW_CORNER_PREFERENCE, 1u32),  // square
        ] {
            DwmSetWindowAttribute(hwnd, attribute as u32, (&raw const value).cast(), 4);
        }
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    DESK.with_borrow_mut(|desk| {
        if shadows {
            desk.shadows = hwnd;
        } else {
            desk.cards = hwnd;
        }
    });
}

fn post(message: u32) {
    let hwnd = DESK.with_borrow(|desk| desk.cards);
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, message, 0, 0) };
    }
}

/// Show or hide both windows, soon, without giving either the keyboard.
pub fn set_visible(visible: bool) {
    let changed =
        DESK.with_borrow_mut(|desk| std::mem::replace(&mut desk.visible, visible) != visible);
    if changed {
        post(AGREE);
    }
}

/// Look again whether the screen, its scale or the taskbar changed.
pub fn check_place() {
    if let Some((rect, dpi)) = target()
        && DESK.with_borrow(|desk| desk.visible && !same(desk.placed, (rect, dpi)))
    {
        post(AGREE);
    }
}

/// The pieces of the frame just laid out. Answers whether they are new.
pub fn set_pieces(pieces: Vec<Piece>, fields: Vec<Bounds<Pixels>>) -> bool {
    let changed = DESK.with_borrow_mut(|desk| {
        desk.fields = fields;
        if desk.pieces == pieces {
            return false;
        }
        desk.pieces = pieces;
        true
    });
    if changed {
        post(AGREE);
    }
    changed
}

/// Give the keyboard back to the program it came from, once Enter or Escape
/// is up: a held key would otherwise go on typing in that program.
pub fn give_back() {
    post(GIVE_BACK);
}

pub fn has_keyboard() -> bool {
    let hwnd = DESK.with_borrow(|desk| desk.cards);
    // Null as soon as another program is in front.
    !hwnd.is_null() && unsafe { GetActiveWindow() } == hwnd
}

/// The mouse in the window's own coordinates, wherever it is on the desktop.
pub fn mouse(scale: f32) -> Option<Point<Pixels>> {
    let hwnd = DESK.with_borrow(|desk| desk.cards);
    let mut at = POINT { x: 0, y: 0 };
    let mut rect = RECT::default();
    if unsafe { GetCursorPos(&mut at) == 0 || GetWindowRect(hwnd, &mut rect) == 0 } {
        return None;
    }
    Some(point(
        px((at.x - rect.left) as f32 / scale),
        px((at.y - rect.top) as f32 / scale),
    ))
}

/// Windows' own switch for animation effects.
pub fn animations_wanted() -> bool {
    let mut on: i32 = 1;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0);
    }
    on != 0
}

fn same(a: (RECT, u32), b: (RECT, u32)) -> bool {
    let edges = |r: RECT| (r.left, r.top, r.right, r.bottom);
    a.1 == b.1 && edges(a.0) == edges(b.0)
}

unsafe extern "system" fn collect(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    found: LPARAM,
) -> windows_sys::core::BOOL {
    unsafe { (*(found as *mut Vec<HMONITOR>)).push(monitor) };
    1
}

/// The strip at the right edge of the screen's usable part, and its scale.
fn target() -> Option<(RECT, u32)> {
    let width = DESK.with_borrow(|desk| f32::from(desk.width));
    let mut monitors: Vec<HMONITOR> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            (&raw mut monitors) as LPARAM,
        )
    };
    let info = |monitor: HMONITOR| {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info)
    };
    // The main screen is the one that says so.
    let monitor = monitors
        .into_iter()
        .find(|monitor| info(*monitor).is_some_and(|info| info.dwFlags & 1 != 0))?;
    let work = info(monitor)?.rcWork;
    let (mut dpi, mut unused) = (96, 96);
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused) };
    let wide = (width * dpi as f32 / 96.).round() as i32;
    Some((
        RECT {
            left: (work.right - wide).max(work.left),
            ..work
        },
        dpi,
    ))
}

/// Runs from the message loop only; see the module's head.
fn agree() {
    let Some((rect, dpi)) = target() else { return };
    let (cards, shadows, visible, was_shown, moved) = DESK.with_borrow_mut(|desk| {
        let moved = desk.visible && !same(desk.placed, (rect, dpi));
        let was = desk.shown;
        desk.shown = desk.visible;
        if moved {
            desk.placed = (rect, dpi);
        }
        (desk.cards, desk.shadows, desk.visible, was, moved)
    });
    if cards.is_null() || shadows.is_null() {
        return;
    }
    let quiet = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    unsafe {
        if !visible {
            if was_shown {
                ShowWindow(cards, SW_HIDE);
                ShowWindow(shadows, SW_HIDE);
            }
            return;
        }
        if moved {
            let place = |hwnd: HWND| {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    quiet | SWP_NOZORDER,
                );
            };
            for hwnd in [cards, shadows] {
                place(hwnd);
                // Arriving on a screen of another scale resizes the window.
                place(hwnd);
            }
        }
    }
    let scale = dpi as f32 / 96.;
    let region = DESK.with_borrow(|desk| region(&desk.pieces, scale));
    unsafe {
        // Only for a new shape: a region set in the middle of an animation
        // can throw away the paint message its next frame is waiting for.
        // So that is also asked for again.
        let current = CreateRectRgn(0, 0, 0, 0);
        let same = GetWindowRgn(cards, current) != 0 && EqualRgn(current, region) != 0;
        DeleteObject(current);
        if same {
            DeleteObject(region);
        } else {
            // Windows owns the region from here on.
            SetWindowRgn(cards, region, 0);
        }
        if !same || !was_shown {
            to_the_top(cards, shadows);
            RedrawWindow(
                cards,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE,
            );
        }
    }
}

/// Show both windows above everything, also above other programs that are
/// always on top and have come forward since.
fn to_the_top(cards: HWND, shadows: HWND) {
    let show = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
    unsafe {
        SetWindowPos(cards, HWND_TOPMOST, 0, 0, 0, 0, show);
        SetWindowPos(shadows, cards, 0, 0, 0, 0, show);
    }
}

fn region(pieces: &[Piece], scale: f32) -> windows_sys::Win32::Graphics::Gdi::HRGN {
    // One pixel more than the piece, so its smooth edge is not cut to steps.
    let edge = |v: Pixels, out: i32| (f32::from(v) * scale).round() as i32 + out;
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for piece in pieces {
            let (left, top) = (
                edge(piece.bounds.left() - piece.room, -1),
                edge(piece.bounds.top(), -1),
            );
            let (right, bottom) = (
                edge(piece.bounds.right() + piece.room, 1),
                edge(piece.bounds.bottom(), 1),
            );
            let most = (right - left).min(bottom - top);
            let round = |corner: Pixels| edge(corner * 2., 0).min(most);
            let (middle_x, middle_y) = ((left + right) / 2, (top + bottom) / 2);
            // Each quarter with its own corner.
            for (corner, x, y) in [
                (piece.corners[0], (left, middle_x), (top, middle_y)),
                (piece.corners[1], (middle_x, right), (top, middle_y)),
                (piece.corners[2], (middle_x, right), (middle_y, bottom)),
                (piece.corners[3], (left, middle_x), (middle_y, bottom)),
            ] {
                let d = round(corner);
                let whole = CreateRoundRectRgn(left, top, right + 1, bottom + 1, d, d);
                let quarter = CreateRectRgn(x.0, y.0, x.1, y.1);
                CombineRgn(quarter, quarter, whole, 1); // RGN_AND
                CombineRgn(all, all, quarter, RGN_OR);
                DeleteObject(whole);
                DeleteObject(quarter);
            }
        }
        all
    }
}

fn wants_keyboard(lparam: LPARAM) -> bool {
    let (x, y) = ((lparam & 0xffff) as i16, ((lparam >> 16) & 0xffff) as i16);
    DESK.with_borrow(|desk| {
        let scale = desk.placed.1.max(1) as f32 / 96.;
        let at = point(px(f32::from(x) / scale), px(f32::from(y) / scale));
        desk.fields.iter().any(|field| field.contains(&at))
    })
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    shadows: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(procedure), subclass);
            }
            // All of it is content.
            WM_NCCALCSIZE if wparam != 0 => return 0,
            // GPUI answers "activate" to every click. Only the field may.
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_LBUTTONDOWN if shadows == 0 && wants_keyboard(lparam) => {
                let before = GetForegroundWindow();
                if before != hwnd {
                    DESK.with_borrow_mut(|desk| desk.back = before);
                    // Allowed: this click is the last thing the person did.
                    SetForegroundWindow(hwnd);
                    SetFocus(hwnd);
                }
            }
            AGREE if shadows == 0 => {
                agree();
                return 0;
            }
            GIVE_BACK if shadows == 0 => {
                return_keyboard(hwnd);
                return 0;
            }
            WM_TIMER if wparam == KEYS_UP => {
                KillTimer(hwnd, KEYS_UP);
                return_keyboard(hwnd);
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

fn return_keyboard(hwnd: HWND) {
    unsafe {
        if [VK_RETURN, VK_ESCAPE]
            .into_iter()
            .any(|key| GetAsyncKeyState(i32::from(key)) < 0)
        {
            SetTimer(hwnd, KEYS_UP, 15, None);
            return;
        }
        let back =
            DESK.with_borrow_mut(|desk| std::mem::replace(&mut desk.back, std::ptr::null_mut()));
        // Not if the person has already gone somewhere else by themselves.
        if GetForegroundWindow() == hwnd && IsWindow(back) != 0 {
            SetForegroundWindow(back);
            let (cards, shadows, shown) =
                DESK.with_borrow(|desk| (desk.cards, desk.shadows, desk.shown));
            if shown {
                to_the_top(cards, shadows);
            }
        }
    }
}
