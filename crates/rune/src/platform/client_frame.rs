//! A [`ClientFrame`](crate::ClientFrame), as Chromium keeps one for Electron's frameless
//! windows. On X11 the margin goes in `_GTK_FRAME_EXTENTS`, so the window manager places, snaps
//! and maximizes the visible window, and an input shape lets clicks on the shadow past the
//! resize band through. On Wayland the vendored winit keeps it outside the xdg window geometry
//! (`WindowExtWayland::set_shadow_margin`).

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{AtomEnum, ClipOrdering, ConnectionExt as _, PropMode, Rectangle};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

struct X {
    connection: RustConnection,
    /// `_NET_WM_CM_S<screen>`, owned while a compositing manager runs.
    compositor: u32,
    extents: u32,
    edges: u32,
    shape: bool,
}

fn x() -> Option<&'static X> {
    static CONNECTION: std::sync::OnceLock<Option<X>> = std::sync::OnceLock::new();
    CONNECTION.get_or_init(|| {
        let (connection, screen) = x11rb::connect(None).ok()?;
        let atom = |name: &[u8]| connection.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
        let compositor = atom(format!("_NET_WM_CM_S{screen}").as_bytes())?;
        let extents = atom(b"_GTK_FRAME_EXTENTS")?;
        let edges = atom(b"_GTK_EDGE_CONSTRAINTS")?;
        let shape = connection.extension_information(x11rb::protocol::shape::X11_EXTENSION_NAME).ok().flatten().is_some();
        Some(X { connection, compositor, extents, edges, shape })
    }).as_ref()
}

/// Whether a compositing manager draws translucent windows, which the margin's shadow needs.
pub(crate) fn compositing() -> bool {
    x().and_then(|x| x.connection.get_selection_owner(x.compositor).ok()?.reply().ok()).is_some_and(|r| r.owner != x11rb::NONE)
}

/// A window's frame, kept in step with its size and state.
pub(crate) struct Frame {
    spec: crate::ClientFrame,
    /// The X11 window and the extents last set on it; `None` on Wayland.
    x11: Option<(u32, Option<[u32; 4]>)>,
}

impl Frame {
    pub(crate) fn new(window: &winit::window::Window, spec: crate::ClientFrame, wayland: bool) -> Option<Self> {
        let x11 = if wayland { None } else { Some((super::x11::window_menu::x11_id(window)?, None)) };
        Some(Self { spec, x11 })
    }

    /// Applies the margin for the window's size and state and publishes it; true when it changed.
    /// On Wayland the window's inner size changes with it.
    pub(crate) fn sync(&mut self, window: &winit::window::Window) -> bool {
        let plain = window.is_maximized() || window.fullscreen().is_some();
        let margin = match &mut self.x11 {
            Some((id, extents)) => {
                let Some(x) = x() else { return false };
                let scale = window.scale_factor();
                let pixels = if plain || tiled_x11(x, *id) { [0; 4] } else { self.spec.pixels(scale) };
                sync_x11(x, *id, extents, pixels, self.spec, window);
                pixels.map(|v| (f64::from(v) / scale) as f32)
            }
            None => {
                use winit::platform::wayland::WindowExtWayland;
                let plain = plain || window.is_tiled();
                let margin = if plain { [0; 4] } else { self.spec.insets.map(|v| v.round().max(0.0) as u32) };
                window.set_shadow_margin(margin, self.spec.input.round().max(0.0) as u32);
                margin.map(|v| v as f32)
            }
        };
        crate::tooling::set_client_frame_margin(margin)
    }
}

fn sync_x11(x: &X, id: u32, extents: &mut Option<[u32; 4]>, pixels: [u32; 4], spec: crate::ClientFrame, window: &winit::window::Window) {
    let c = &x.connection;
    let plain = pixels == [0; 4];
    if *extents != Some(pixels) {
        let [l, t, r, b] = pixels;
        let _ = if plain { c.delete_property(id, x.extents) } else { c.change_property32(PropMode::REPLACE, id, x.extents, AtomEnum::CARDINAL, &[l, r, t, b]) };
        if plain && x.shape { let _ = c.shape_mask(SO::SET, SK::INPUT, id, 0, 0, x11rb::NONE); }
        *extents = Some(pixels);
    }
    if !plain && x.shape {
        let size = window.inner_size();
        let [rx, ry, rw, rh] = spec.input_rect((size.width, size.height), window.scale_factor());
        let rect = Rectangle { x: rx as i16, y: ry as i16, width: rw as u16, height: rh as u16 };
        let _ = c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, id, 0, 0, &[rect]);
    }
    let _ = c.flush();
}

/// Whether the window manager tiled the window against an edge (`_GTK_EDGE_CONSTRAINTS`' tiled
/// bits), where Chromium draws no shadow.
fn tiled_x11(x: &X, id: u32) -> bool {
    let reply = x.connection.get_property(false, id, x.edges, AtomEnum::CARDINAL, 0, 1).ok().and_then(|c| c.reply().ok());
    reply.and_then(|r| r.value32()?.next()).is_some_and(tiled)
}

/// `_GTK_EDGE_CONSTRAINTS` keeps a tiled bit at each edge's first of four (top, right, bottom,
/// left).
fn tiled(constraints: u32) -> bool {
    constraints & 0x55 != 0
}

#[cfg(test)]
#[test]
fn edge_constraints_tiled_bits() {
    // Mutter's: tiled left and right (half-screen), only resizable ones, and none.
    assert!(tiled(0x40 | 0x04));
    assert!(tiled(0x01));
    assert!(!tiled(0x02 | 0x08 | 0x20 | 0x80));
    assert!(!tiled(0));
}
