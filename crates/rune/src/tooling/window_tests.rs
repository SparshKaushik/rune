#[test]
fn transparent_png_unpremultiplies_in_linear_space() {
    let mut pixels = [188, 0, 0, 128, 255, 255, 255, 0, 12, 34, 56, 255];
    super::straight_alpha(&mut pixels);
    assert_eq!(pixels, [255, 0, 0, 128, 0, 0, 0, 0, 12, 34, 56, 255]);
}

#[test]
fn client_frame_takes_the_pointer_only_near_the_content() {
    // Chromium's restored frame insets for Electron's frameless windows.
    let frame = super::ClientFrame { insets: [16.0, 10.0, 16.0, 32.0], input: 10.0 };
    assert_eq!(frame.pixels(1.5), [24, 15, 24, 48]);
    // Content at 16..984 x 10..768 of a 1000 x 800 window; 10 px around it takes the pointer.
    assert_eq!(frame.input_rect((1000, 800), 1.0), [6, 0, 988, 778]);
    assert_eq!(frame.input_rect((2000, 1600), 2.0), [12, 0, 1976, 1556]);
    // Smaller than its own margin: nothing to take the pointer, never a negative size.
    assert_eq!(frame.input_rect((10, 10), 1.0), [6, 0, 0, 0]);
}
