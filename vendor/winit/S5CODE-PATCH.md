# s5code's winit patch

winit 0.30.13 from crates.io (the previous commit vendors it unmodified) with one change, for
Electron's frameless windows on Wayland: Chromium draws their shadow in a transparent margin
outside the xdg window geometry and resizes from a band of it. Stock winit makes the whole
surface the window geometry on every resize, and exposes neither a way around that nor the
tiled state, where Chromium drops the margin.

- `WindowExtWayland::set_shadow_margin(margin, input)`: the margin goes outside the window
  geometry (`WindowState::resize`), configure sizes gain it (`WindowState::configure`), changing
  it keeps the geometry's size, and the input region covers only `input` around the geometry.
- `WindowExtWayland::is_tiled()`: the last configure's tiled state.

Every change is marked `s5code` in `src/platform/wayland.rs` and
`src/platform_impl/linux/wayland/window/{mod,state}.rs`. To move to a newer winit, vendor it
unmodified in one commit and replay this one.
