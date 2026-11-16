//! Application icon, embedded in the executable and set on the window (title bar, taskbar,
//! macOS Dock). The image already has the rounded-square shape and the transparent margin of
//! a macOS icon; it is produced by `examples/gen_icon.rs`.

use eframe::egui::IconData;

/// Master icon, 1024 × 1024 RGBA.
const ICON_PNG: &[u8] = include_bytes!("../assets/icon/icon-1024.png");

/// Decodes the embedded icon. `None` if the image cannot be read: the app then starts with the
/// platform's default icon, which is not worth an error dialog.
pub fn app_icon() -> Option<IconData> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    let mut reader = decoder.read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    rgba.truncate(info.buffer_size());
    Some(IconData {
        rgba,
        width: info.width,
        height: info.height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_decodes_with_rounded_transparent_corners() {
        let icon = app_icon().expect("embedded icon decodes");
        assert_eq!((icon.width, icon.height), (1024, 1024));
        assert_eq!(icon.rgba.len(), 1024 * 1024 * 4);
        let alpha = |x: usize, y: usize| icon.rgba[(y * 1024 + x) * 4 + 3];
        // Margin and rounded corners are transparent; the body is opaque.
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(110, 110), 0, "corner of the body must be rounded");
        assert_eq!(alpha(512, 512), 255);
        assert_eq!(alpha(512, 105), 255, "sides are straight up to the edge");
    }
}
