//! The small picture kept for a bubble.
//!
//! Apart from `geometry`, which the web tests compile without gpui.

use std::sync::Arc;

use gpui::RenderImage;

/// The longest side of a poster kept for a bubble, which draws it smaller.
const POSTER_SIDE: usize = 640;

/// A small copy of a decoded picture, or the picture where it is small.
///
/// Every second or third pixel rather than an average: it is made on the
/// thread that draws the window, once per video.
pub(super) fn poster(image: &Arc<RenderImage>) -> Arc<RenderImage> {
    let size = image.size(0);
    let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
    let step = width.max(height).div_ceil(POSTER_SIDE);
    let Some(bytes) = image.as_bytes(0).filter(|_| step > 1) else {
        return Arc::clone(image);
    };
    let small: Vec<u8> = bytes
        .chunks_exact(width * 4)
        .step_by(step)
        .flat_map(|row| row.as_chunks::<4>().0.iter().step_by(step).flatten())
        .copied()
        .collect();
    let (width, height) = (width.div_ceil(step), height.div_ceil(step));
    ::image::RgbaImage::from_raw(width as u32, height as u32, small).map_or_else(
        || Arc::clone(image),
        |small| {
            Arc::new(RenderImage::new(smallvec::smallvec![::image::Frame::new(
                small
            )]))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poster_is_small_and_keeps_its_shape() {
        let picture = |width, height| {
            Arc::new(RenderImage::new(smallvec::smallvec![::image::Frame::new(
                ::image::RgbaImage::from_fn(width, height, |x, y| {
                    ::image::Rgba([(x / 8) as u8, (y / 8) as u8, 0, 255])
                })
            )]))
        };
        let large = poster(&picture(1080, 1920));
        assert_eq!((large.size(0).width.0, large.size(0).height.0), (360, 640));
        let last = large.as_bytes(0).unwrap().as_chunks::<4>().0.last();
        assert_eq!(last, Some(&[(1077 / 8) as u8, (1917 / 8) as u8, 0, 255]));
        let small = picture(320, 240);
        assert!(Arc::ptr_eq(&poster(&small), &small));
    }
}
