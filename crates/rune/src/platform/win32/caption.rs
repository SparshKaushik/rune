//! The system's part of a [`Chrome::caption`](crate::Chrome::caption) window on Windows.
//!
//! Resize borders: like Electron's frameless windows with a thick frame, the window keeps the
//! standard frame's left, right and bottom borders, which DWM leaves invisible, so those edges
//! resize from just outside the window. Only the top joins the client area, for the app's own
//! caption and top resize band. Winit sizes an undecorated window as if it had no borders, so
//! the window grows by them wherever winit sets its size, keeping the client the size asked for.
//!
//! Snap layouts: Windows 11 opens them over a window's maximize button only when hit testing
//! calls that spot `HTMAXBUTTON`, but the app draws the button. This subclass answers
//! `WM_NCHITTEST` with `HTMAXBUTTON` over the `.window_maximize()` button and passes the
//! non-client mouse messages that follow to winit as client ones, so the button still hovers,
//! presses and clicks as the app drew it. They never reach `DefWindowProc`, which would
//! hot-track caption buttons the frameless window doesn't have.

use std::cell::Cell;
use std::rc::Rc;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GWL_STYLE, GetClientRect, GetCursorPos, GetWindowLongW, GetWindowRect, HTMAXBUTTON, IsIconic, IsZoomed,
    MINMAXINFO, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos, WM_DPICHANGED, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WS_THICKFRAME,
};

const ID: usize = 0x5255_4e43;
// windows-sys keeps these behind features this crate doesn't otherwise need.
const MK_LBUTTON: WPARAM = 0x0001;
const WM_MOUSELEAVE: u32 = 0x02A3;

struct State {
    hwnd: HWND,
    /// The button in client pixels: left, top, right, bottom.
    button: Cell<Option<[i32; 4]>>,
    /// Non-client leave tracking is armed for the button.
    tracking: Cell<bool>,
    /// The kept frame borders in pixels, left, right and bottom, as the last `WM_NCCALCSIZE`
    /// sized them: none while maximized, minimized or full screen.
    borders: Cell<[i32; 3]>,
    /// The DPI winit last sized the window for.
    dpi: Cell<u32>,
}

pub(crate) struct Caption {
    state: Rc<State>,
}

impl Caption {
    pub(crate) fn new(window: &winit::window::Window) -> Option<Self> {
        let hwnd = super::hwnd(window)?;
        let dpi = (window.scale_factor() * 96.0).round() as u32;
        let state = Rc::new(State { hwnd, button: Cell::new(None), tracking: Cell::new(false), borders: Cell::new([0; 3]), dpi: Cell::new(dpi) });
        // SAFETY: `Drop` removes the subclass before `state` goes, on the window's thread.
        let installed = unsafe { SetWindowSubclass(hwnd, Some(subclass), ID, Rc::as_ptr(&state) as usize) } != 0;
        if !installed { return None }
        // SAFETY: recomputes the frame of a window this thread owns, through the subclass.
        unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
        regrow(&state);
        Some(Self { state })
    }

    /// Grows the window by its borders after winit set its size to the client size it wants.
    pub(crate) fn regrow(&self) {
        regrow(&self.state);
    }

    /// The maximize button as last drawn, `[left, top, right, bottom]` in window points.
    pub(crate) fn set_maximize_button(&self, rect: Option<[f32; 4]>, scale: f32) {
        self.state.button.set(rect.map(|r| client_pixels(r, scale)));
    }
}

impl Drop for Caption {
    fn drop(&mut self) {
        // SAFETY: removes the callback installed in `new`, on the same thread.
        unsafe { RemoveWindowSubclass(self.state.hwnd, Some(subclass), ID) };
    }
}

/// The client pixels a rect in points covers.
pub(crate) fn client_pixels(r: [f32; 4], scale: f32) -> [i32; 4] {
    [(r[0] * scale).floor() as i32, (r[1] * scale).floor() as i32, (r[2] * scale).ceil() as i32, (r[3] * scale).ceil() as i32]
}

pub(crate) fn contains(r: [i32; 4], (x, y): (i32, i32)) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

/// A mouse message's `lParam` for a client point.
pub(crate) fn client_lparam((x, y): (i32, i32)) -> LPARAM {
    ((u32::from(y as u16) << 16) | u32::from(x as u16)) as LPARAM
}

fn to_client(hwnd: HWND, mut p: POINT) -> (i32, i32) {
    // SAFETY: converts a point in place for a window this thread owns.
    unsafe { ScreenToClient(hwnd, &mut p) };
    (p.x, p.y)
}

/// A non-client message's screen point, in client pixels.
fn message_point(hwnd: HWND, lparam: LPARAM) -> (i32, i32) {
    to_client(hwnd, POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 })
}

fn cursor(hwnd: HWND) -> Option<(i32, i32)> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: writes the cursor position into `p`.
    (unsafe { GetCursorPos(&mut p) } != 0).then(|| to_client(hwnd, p))
}

fn in_client(hwnd: HWND, p: (i32, i32)) -> bool {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: writes the client rect of a window this thread owns into `r`.
    unsafe { GetClientRect(hwnd, &mut r) != 0 && contains([r.left, r.top, r.right, r.bottom], p) }
}

/// The window rect of a client at `client`, given the borders kept beside and below it.
fn grown([l, t, r, b]: [i32; 4], [left, right, bottom]: [i32; 3]) -> [i32; 4] {
    [l - left, t, r + right, b + bottom]
}

fn regrow(state: &State) {
    let borders = state.borders.get();
    // SAFETY: reads the state of a window this thread owns.
    if borders == [0; 3] || unsafe { IsZoomed(state.hwnd) } != 0 { return }
    let mut w = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: writes the window rect of a window this thread owns into `w`.
    if unsafe { GetWindowRect(state.hwnd, &mut w) } == 0 { return }
    let [l, t, r, b] = grown([w.left, w.top, w.right, w.bottom], borders);
    // SAFETY: moves and sizes a window this thread owns.
    unsafe { SetWindowPos(state.hwnd, std::ptr::null_mut(), l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
}

/// Whether the window keeps its borders now: restored, with the resizable frame full screen drops.
fn keeps_borders(hwnd: HWND) -> bool {
    // SAFETY: reads the style and state of a window this thread owns.
    unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0 && IsZoomed(hwnd) == 0 && IsIconic(hwnd) == 0 }
}

fn track(hwnd: HWND, flags: u32) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: hwnd, dwHoverTime: 0 };
    // SAFETY: `t` describes a window this thread owns.
    unsafe { TrackMouseEvent(&mut t) };
}

unsafe extern "system" fn subclass(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _: usize, data: usize) -> LRESULT {
    // SAFETY: `Caption` removes this callback before dropping the state.
    let state = unsafe { &*(data as *const State) };
    let on_button = |p| state.button.get().is_some_and(|r| contains(r, p));
    let maximize = wparam == HTMAXBUTTON as WPARAM;
    let forward = |message, wparam| unsafe { DefSubclassProc(hwnd, message, wparam, client_lparam(message_point(hwnd, lparam))) };
    match message {
        WM_NCCALCSIZE if wparam != 0 && keeps_borders(hwnd) => {
            // SAFETY: `lparam` is the `NCCALCSIZE_PARAMS` this message carries.
            let params = unsafe { &mut *(lparam as *mut NCCALCSIZE_PARAMS) };
            let window = params.rgrc[0];
            // SAFETY: the system's own frame for the window's style, written into `params`.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
            let client = &mut params.rgrc[0];
            client.top = window.top;
            state.borders.set([client.left - window.left, window.right - client.right, window.bottom - client.bottom]);
            return 0;
        }
        WM_NCCALCSIZE if wparam != 0 => state.borders.set([0; 3]),
        WM_GETMINMAXINFO => {
            // SAFETY: the next window procedure fills the `MINMAXINFO` in `lparam`.
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            let [l, r, b] = state.borders.get();
            // SAFETY: `lparam` is the `MINMAXINFO` this message carries.
            let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            // Winit's limits are for the client; the borders sit outside it.
            info.ptMinTrackSize.x += l + r;
            info.ptMinTrackSize.y += b;
            info.ptMaxTrackSize.x = info.ptMaxTrackSize.x.saturating_add(l + r);
            info.ptMaxTrackSize.y = info.ptMaxTrackSize.y.saturating_add(b);
            return result;
        }
        WM_DPICHANGED => {
            // SAFETY: winit resizes the window for the new DPI.
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            // Winit leaves a window alone when the DPI didn't change.
            let dpi = (wparam & 0xffff) as u32;
            if state.dpi.replace(dpi) != dpi { regrow(state); }
            return result;
        }
        WM_NCHITTEST if on_button(message_point(hwnd, lparam)) => return HTMAXBUTTON as LRESULT,
        WM_NCMOUSEMOVE if maximize => {
            if !state.tracking.replace(true) { track(hwnd, TME_LEAVE | TME_NONCLIENT); }
            return forward(WM_MOUSEMOVE, 0);
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if maximize => return forward(WM_LBUTTONDOWN, MK_LBUTTON),
        // Winit captures the pointer on the press, so the release normally arrives as a client one.
        WM_NCLBUTTONUP if maximize => return forward(WM_LBUTTONUP, 0),
        // Winit's client tracking reports a leave as the pointer crosses onto the button, which is
        // still the window as far as the app knows.
        WM_MOUSELEAVE if cursor(hwnd).is_some_and(on_button) => return 0,
        WM_NCMOUSELEAVE if state.tracking.replace(false) => match cursor(hwnd) {
            // Back onto the client area: arm the client leave winit no longer has.
            Some(p) if in_client(hwnd, p) && !on_button(p) => track(hwnd, TME_LEAVE),
            // SAFETY: the window procedure this subclass sits on, with a message it handles.
            _ => {
                unsafe { DefSubclassProc(hwnd, WM_MOUSELEAVE, 0, 0) };
            }
        },
        _ => {}
    }
    // SAFETY: passes the message on to the next window procedure.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
