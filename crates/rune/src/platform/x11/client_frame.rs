//! A [`ClientFrame`](crate::ClientFrame) on X11, as Chromium's X11Window keeps one: the margin
//! goes in `_GTK_FRAME_EXTENTS`, so the window manager places, snaps and maximizes the visible
//! window, and an input shape lets clicks on the shadow past the resize band through.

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
    id: u32,
    extents: Option<[u32; 4]>,
}

impl Frame {
    pub(crate) fn new(window: &winit::window::Window, spec: crate::ClientFrame) -> Option<Self> {
        let id = super::window_menu::x11_id(window)?;
        Some(Self { spec, id, extents: None })
    }

    /// Applies the margin for the window's size and state and publishes it; true when it changed.
    pub(crate) fn sync(&mut self, window: &winit::window::Window) -> bool {
        let Some(x) = x() else { return false };
        let plain = window.is_maximized() || window.fullscreen().is_some() || self.tiled(x);
        let scale = window.scale_factor();
        let pixels = if plain { [0; 4] } else { self.spec.pixels(scale) };
        let c = &x.connection;
        if self.extents != Some(pixels) {
            let [l, t, r, b] = pixels;
            let _ = if plain { c.delete_property(self.id, x.extents) } else { c.change_property32(PropMode::REPLACE, self.id, x.extents, AtomEnum::CARDINAL, &[l, r, t, b]) };
            if plain && x.shape { let _ = c.shape_mask(SO::SET, SK::INPUT, self.id, 0, 0, x11rb::NONE); }
            self.extents = Some(pixels);
        }
        if !plain && x.shape {
            let size = window.inner_size();
            let [rx, ry, rw, rh] = self.spec.input_rect((size.width, size.height), scale);
            let rect = Rectangle { x: rx as i16, y: ry as i16, width: rw as u16, height: rh as u16 };
            let _ = c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, self.id, 0, 0, &[rect]);
        }
        let _ = c.flush();
        crate::tooling::set_client_frame_margin(pixels.map(|v| (f64::from(v) / scale) as f32))
    }

    /// Whether the window manager tiled the window against an edge (`_GTK_EDGE_CONSTRAINTS`'
    /// tiled bits), where Chromium draws no shadow.
    fn tiled(&self, x: &X) -> bool {
        let reply = x.connection.get_property(false, self.id, x.edges, AtomEnum::CARDINAL, 0, 1).ok().and_then(|c| c.reply().ok());
        reply.and_then(|r| r.value32()?.next()).is_some_and(tiled)
    }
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
