//! The window manager's window menu, as GTK and Chromium ask for it on a right-click in a
//! client-side title bar: `_GTK_SHOW_WINDOW_MENU` at the pointer's root position. Mutter, KWin
//! and Xfwm answer it; a window manager that doesn't ignores it. And the `lower` titlebar action.

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, StackMode};

/// Asks for the menu at (x, y) in the window's physical pixels. Send it after the press is
/// released: the window manager grabs the pointer for its menu, and the press's implicit grab
/// belongs to winit's connection.
pub(crate) fn show(window: &winit::window::Window, x: i32, y: i32) -> Option<()> {
    let id = x11_id(window)?;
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

fn x11_id(window: &winit::window::Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(w) => u32::try_from(w.window).ok(),
        RawWindowHandle::Xcb(w) => Some(w.window.get()),
        _ => None,
    }
}
