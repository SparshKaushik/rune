//! The window manager's window menu, as GTK and Chromium ask for it on a right-click in a
//! client-side title bar: `_GTK_SHOW_WINDOW_MENU` at the pointer's root position. Mutter, KWin
//! and Xfwm answer it; a window manager that doesn't ignores it. And the `lower` titlebar action.

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, StackMode};

/// Asks for the menu at (x, y) in the window's physical pixels, on the press as Chromium does.
/// The press's implicit pointer grab belongs to winit's connection and would keep the window
/// manager from grabbing the pointer for its menu, so it is released first.
pub(crate) fn show(window: &winit::window::Window, x: i32, y: i32) -> Option<()> {
    let id = x11_id(window)?;
    #[cfg(target_os = "linux")]
    ungrab(window);
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let at = connection.translate_coordinates(id, root, x as i16, y as i16).ok()?.reply().ok()?;
    let atom = connection.intern_atom(false, b"_GTK_SHOW_WINDOW_MENU").ok()?.reply().ok()?.atom;
    let data = [0, i32::from(at.dst_x) as u32, i32::from(at.dst_y) as u32, 0, 0];
    let event = ClientMessageEvent::new(32, id, atom, data);
    connection.send_event(false, root, EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT, event).ok()?;
    connection.flush().ok()
}

/// Puts the window below the others, as `XLowerWindow` does for Chromium; the window manager
/// restacks its frame.
pub(crate) fn lower(window: &winit::window::Window) -> Option<()> {
    let id = x11_id(window)?;
    let (connection, _) = x11rb::connect(None).ok()?;
    connection.configure_window(id, &ConfigureWindowAux::new().stack_mode(StackMode::BELOW)).ok()?;
    connection.flush().ok()
}

/// `XUngrabPointer` on winit's Xlib display, which X11 also applies to the XInput2 implicit grab
/// a press takes for the same client.
#[cfg(target_os = "linux")]
fn ungrab(window: &winit::window::Window) -> Option<()> {
    use std::ffi::{c_int, c_ulong, c_void};
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    let RawDisplayHandle::Xlib(handle) = window.display_handle().ok()?.as_raw() else { return None };
    let display = handle.display?.as_ptr();
    static XLIB: std::sync::OnceLock<Option<libloading::Library>> = std::sync::OnceLock::new();
    // SAFETY: libX11's public C signatures; `display` is winit's open display for this window,
    // used on the event loop's thread that owns it.
    unsafe {
        let xlib = XLIB.get_or_init(|| libloading::Library::new("libX11.so.6").ok()).as_ref()?;
        let ungrab = xlib.get::<unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int>(b"XUngrabPointer\0").ok()?;
        let flush = xlib.get::<unsafe extern "C" fn(*mut c_void) -> c_int>(b"XFlush\0").ok()?;
        ungrab(display, 0);
        flush(display);
    }
    Some(())
}

pub(crate) fn x11_id(window: &winit::window::Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(w) => u32::try_from(w.window).ok(),
        RawWindowHandle::Xcb(w) => Some(w.window.get()),
        _ => None,
    }
}
