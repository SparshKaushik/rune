//! Snap layouts for a [`Chrome::caption`](crate::Chrome::caption) window. Windows 11 opens them
//! over a window's maximize button only when hit testing calls that spot `HTMAXBUTTON`, but the
//! app draws the button. This subclass answers `WM_NCHITTEST` with `HTMAXBUTTON` over the
//! `.window_maximize()` button and passes the non-client mouse messages that follow to winit as
//! client ones, so the button still hovers, presses and clicks as the app drew it. They never
//! reach `DefWindowProc`, which would hot-track caption buttons the frameless window doesn't have.

use std::cell::Cell;
use std::rc::Rc;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, HTMAXBUTTON, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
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
}

pub(crate) struct Caption {
    state: Rc<State>,
}

impl Caption {
    pub(crate) fn new(window: &winit::window::Window) -> Option<Self> {
        let hwnd = super::hwnd(window)?;
        let state = Rc::new(State { hwnd, button: Cell::new(None), tracking: Cell::new(false) });
        // SAFETY: `Drop` removes the subclass before `state` goes, on the window's thread.
        let installed = unsafe { SetWindowSubclass(hwnd, Some(subclass), ID, Rc::as_ptr(&state) as usize) } != 0;
        installed.then_some(Self { state })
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
