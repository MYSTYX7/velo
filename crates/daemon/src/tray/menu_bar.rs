//! The picture in the macOS menu bar.
//!
//! macOS asks for one shape in one colour and paints it itself: dark on a
//! light bar, light on a dark one, and the right shade while the menu is open.
//! So this is the speech bubble of Velo's logo with its V cut out, in black.
//! It is faint while disconnected, and has a dot in its corner while something
//! waits to be read.

use std::sync::LazyLock;

use crate::state::TrayState;

/// Twice the eighteen points a menu bar draws it at, for a sharp screen.
pub const SIDE: u32 = 36;
/// How much of the shape shows while the connection is down.
const FAINT: f32 = 0.43;

/// The bubble, as how much of it covers each pixel. The logo is a white bubble
/// on green, so how white a pixel is says how much bubble is there.
static BUBBLE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let png = include_bytes!("../../../../packaging/linux/io.github.RuchinAudichya.Velo.png");
    let logo = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("the packaged Velo logo is a PNG")
        .into_rgba8();
    // The bubble alone, without the green tile's edge.
    let side = logo.width() * 170 / 256;
    let (left, top) = (logo.width() * 43 / 256, logo.height() * 43 / 256);
    let shape = image::GrayImage::from_fn(side, side, |x, y| {
        let image::Rgba([red, _, _, alpha]) = *logo.get_pixel(left + x, top + y);
        // The green has a little red in it, which is not bubble.
        let white = u16::from(red.saturating_sub(34)) * 255 / 221;
        image::Luma([(white * u16::from(alpha) / 255) as u8])
    });
    image::imageops::resize(&shape, SIDE, SIDE, image::imageops::FilterType::Lanczos3).into_raw()
});

/// The icon for `state`: black, and only its cover differs from pixel to pixel.
#[must_use]
pub fn picture(state: &TrayState) -> Vec<u8> {
    let waiting = state.connected && state.shown_unread() > 0;
    BUBBLE
        .iter()
        .enumerate()
        .flat_map(|(at, &cover)| {
            let mut cover = f32::from(cover);
            if waiting {
                let across = (at as u32 % SIDE) as f32 - 29.0;
                let down = (at as u32 / SIDE) as f32 - 6.5;
                // How far inside a circle this is, which softens its edge.
                let inside = |radius: f32| (radius + 0.5 - across.hypot(down)).clamp(0.0, 1.0);
                // A ring of nothing keeps the dot apart from the bubble.
                cover = cover * (1.0 - inside(9.0)) + 255.0 * inside(6.0);
            } else if !state.connected {
                cover *= FAINT;
            }
            let cover = cover.min(255.0) as u8;
            [0, 0, 0, cover]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(connected: bool, unread: u32) -> Vec<u8> {
        picture(&TrayState { connected, unread })
    }

    fn cover(picture: &[u8], x: u32, y: u32) -> u8 {
        picture[((y * SIDE + x) * 4 + 3) as usize]
    }

    #[test]
    fn it_is_the_bubble_of_the_logo_with_the_v_cut_out() {
        let idle = of(true, 0);
        assert_eq!(idle.len(), (SIDE * SIDE * 4) as usize);
        assert!(idle.as_chunks::<4>().0.iter().all(|p| p[..3] == [0, 0, 0]));
        assert_eq!(cover(&idle, 0, 0), 0, "the corner is empty");
        assert!(cover(&idle, 18, 10) > 240, "the bubble is there");
        assert!(cover(&idle, 18, 24) < 20, "the foot of the V is a hole");
    }

    #[test]
    fn each_state_looks_different_and_a_stale_count_is_not_shown() {
        assert_ne!(of(true, 3), of(true, 0));
        assert_ne!(of(false, 0), of(true, 0));
        assert_eq!(of(false, 3), of(false, 0));
    }

    /// Writes the three states where they can be looked at.
    #[test]
    #[ignore = "writes pictures to the folder in VELO_REVIEW_OUT"]
    fn write_for_a_look() {
        let out = std::path::PathBuf::from(std::env::var("VELO_REVIEW_OUT").unwrap());
        for (name, picture) in [
            ("idle", of(true, 0)),
            ("waiting", of(true, 3)),
            ("offline", of(false, 0)),
        ] {
            image::RgbaImage::from_raw(SIDE, SIDE, picture)
                .unwrap()
                .save(out.join(format!("{name}.png")))
                .unwrap();
        }
    }
}
