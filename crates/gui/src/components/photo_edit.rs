//! What happens to a photo between choosing it and sending it: a turn, a
//! crop, and the size it goes out at.
//!
//! WhatsApp sends photos at one of two sizes. *Standard* is about 1600
//! pixels on the long edge, small and quick; *HD* keeps up to 4096. A photo
//! already inside the limit, untouched, goes exactly as it was picked: no
//! re-encoding, so nothing is lost that did not have to be.
//!
//! Pure functions over bytes, so they run off the UI thread and are tested
//! without a window.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView as _, ImageDecoder as _};

/// The size a photo is sent at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhotoQuality {
    /// About 1600 pixels on the long edge: what WhatsApp sends by default.
    #[default]
    Standard,
    /// Up to 4096 pixels on the long edge.
    Hd,
}

impl PhotoQuality {
    fn long_edge(self) -> u32 {
        match self {
            Self::Standard => 1600,
            Self::Hd => 4096,
        }
    }

    fn jpeg_quality(self) -> u8 {
        match self {
            Self::Standard => 82,
            Self::Hd => 92,
        }
    }
}

/// The shape the crop frame keeps while it is dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CropShape {
    /// Any shape.
    #[default]
    Free,
    /// The shape the picture already has.
    Original,
    Square,
    /// 4:5, the tall shape phones post in.
    Portrait,
    /// 16:9.
    Wide,
}

impl CropShape {
    pub const ALL: [Self; 5] = [
        Self::Free,
        Self::Original,
        Self::Square,
        Self::Portrait,
        Self::Wide,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Free => crate::tr!(CropFree),
            Self::Original => crate::tr!(AttachOriginal),
            Self::Square => crate::tr!(AttachSquare),
            Self::Portrait => "4:5",
            Self::Wide => "16:9",
        }
    }

    /// Width over height of a frame of this shape, where both are measured
    /// in parts of a picture whose own ratio is `picture`.
    pub fn lock(self, picture: f32) -> Option<f32> {
        let ratio = match self {
            Self::Free => return None,
            Self::Original => return Some(1.0),
            Self::Square => 1.0,
            Self::Portrait => 4.0 / 5.0,
            Self::Wide => 16.0 / 9.0,
        };
        Some(ratio / picture.max(f32::EPSILON))
    }
}

/// The part of a picture that is kept, in parts of its width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropArea {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The side or corner of the frame that is dragged: -1, 0 or 1 each way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropHandle {
    pub x: i8,
    pub y: i8,
}

impl CropHandle {
    /// Corners first, so they win where they meet a side.
    pub const ALL: [Self; 8] = [
        Self { x: -1, y: -1 },
        Self { x: 1, y: -1 },
        Self { x: -1, y: 1 },
        Self { x: 1, y: 1 },
        Self { x: 0, y: -1 },
        Self { x: 0, y: 1 },
        Self { x: -1, y: 0 },
        Self { x: 1, y: 0 },
    ];
}

impl CropArea {
    pub const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };

    /// The largest centred frame of a locked shape.
    pub fn largest(lock: Option<f32>) -> Self {
        let Some(lock) = lock else {
            return Self::FULL;
        };
        let (w, h) = if lock >= 1.0 {
            (1.0, 1.0 / lock)
        } else {
            (lock, 1.0)
        };
        Self {
            x: (1.0 - w) / 2.0,
            y: (1.0 - h) / 2.0,
            w,
            h,
        }
    }

    /// Whether nothing is cut off.
    pub fn is_full(self) -> bool {
        self.w > 0.999 && self.h > 0.999
    }

    /// The same part after the picture took a quarter turn clockwise.
    fn turned(self) -> Self {
        Self {
            x: (1.0 - self.y - self.h).max(0.0),
            y: self.x,
            w: self.h,
            h: self.w,
        }
    }

    /// Slide the frame, keeping it inside the picture.
    pub fn moved(self, dx: f32, dy: f32) -> Self {
        Self {
            x: (self.x + dx).clamp(0.0, (1.0 - self.w).max(0.0)),
            y: (self.y + dy).clamp(0.0, (1.0 - self.h).max(0.0)),
            ..self
        }
    }

    /// Drag one side or corner by a distance from where the frame was.
    /// `min` is the smallest width and height.
    pub fn dragged(
        self,
        handle: CropHandle,
        (dx, dy): (f32, f32),
        lock: Option<f32>,
        min: (f32, f32),
    ) -> Self {
        // The room between the side that stays and the picture's edge.
        let room = |side: i8, start: f32, length: f32| match side {
            -1 => start + length,
            1 => 1.0 - start,
            _ => 1.0,
        };
        let (room_w, room_h) = (
            room(handle.x, self.x, self.w),
            room(handle.y, self.y, self.h),
        );
        let wish_w = self.w + dx * f32::from(handle.x);
        let wish_h = self.h + dy * f32::from(handle.y);
        let (w, h) = match lock {
            None => (
                wish_w.max(min.0.min(room_w)).min(room_w),
                wish_h.max(min.1.min(room_h)).min(room_h),
            ),
            Some(lock) => {
                let wish = match (handle.x, handle.y) {
                    (_, 0) => wish_w,
                    (0, _) => wish_h * lock,
                    _ => wish_w.max(wish_h * lock),
                };
                let most = room_w.min(room_h * lock);
                let least = min.0.max(min.1 * lock).min(most);
                let w = wish.clamp(least, most);
                (w, w / lock)
            }
        };
        // The opposite side stays; a direction not dragged keeps its middle.
        let place = |side: i8, start: f32, before: f32, after: f32| {
            let start = match side {
                -1 => start + before - after,
                1 => start,
                _ => start + (before - after) / 2.0,
            };
            start.clamp(0.0, (1.0 - after).max(0.0))
        };
        Self {
            x: place(handle.x, self.x, self.w, w),
            y: place(handle.y, self.y, self.h, h),
            w,
            h,
        }
    }

    /// The kept pixels of a picture of this size.
    pub fn pixels(self, (width, height): (u32, u32)) -> (u32, u32, u32, u32) {
        let span = |start: f32, length: f32, full: u32| {
            let from =
                ((f64::from(start) * f64::from(full)).round() as u32).min(full.saturating_sub(1));
            let to = ((f64::from(start + length) * f64::from(full)).round() as u32)
                .clamp(from + 1, full.max(from + 1));
            (from, to - from)
        };
        let (x, w) = span(self.x, self.w, width);
        let (y, h) = span(self.y, self.h, height);
        (x, y, w, h)
    }
}

/// The edits on one photo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhotoEdit {
    /// Quarter turns clockwise, 0 to 3.
    pub turns: u8,
    pub shape: CropShape,
    /// The part kept of the turned picture; `None` keeps all of it.
    pub area: Option<CropArea>,
}

impl PhotoEdit {
    pub fn is_identity(self) -> bool {
        self.turns.is_multiple_of(4) && self.area.is_none()
    }

    /// A quarter turn more. The same part of the picture stays kept, so a
    /// frame that was 4:5 or 16:9 lies on its side afterwards.
    pub fn rotated(self) -> Self {
        Self {
            turns: (self.turns + 1) % 4,
            shape: match self.shape {
                CropShape::Portrait | CropShape::Wide => CropShape::Free,
                shape => shape,
            },
            area: self.area.map(CropArea::turned),
        }
    }

    /// The size of an upright picture once it is only turned.
    pub fn turned_size(self, (width, height): (u32, u32)) -> (u32, u32) {
        if self.turns.is_multiple_of(2) {
            (width, height)
        } else {
            (height, width)
        }
    }

    /// The size of an upright picture with every edit applied.
    pub fn size(self, picture: (u32, u32)) -> (u32, u32) {
        let turned = self.turned_size(picture);
        self.area.map_or(turned, |area| {
            let (_, _, width, height) = area.pixels(turned);
            (width, height)
        })
    }
}

/// The size of a picture as it is shown: the header only, with the camera's
/// orientation tag applied.
pub fn upright_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    let sideways = matches!(
        decoder.orientation(),
        Ok(image::metadata::Orientation::Rotate90
            | image::metadata::Orientation::Rotate270
            | image::metadata::Orientation::Rotate90FlipH
            | image::metadata::Orientation::Rotate270FlipH)
    );
    Some(if sideways {
        (height, width)
    } else {
        (width, height)
    })
}

/// Decode, upright according to the camera's orientation tag.
fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?
        .into_decoder()
        .map_err(|error| error.to_string())?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// Apply turns and crop.
fn transform(mut picture: DynamicImage, edit: PhotoEdit) -> DynamicImage {
    picture = match edit.turns % 4 {
        1 => picture.rotate90(),
        2 => picture.rotate180(),
        3 => picture.rotate270(),
        _ => picture,
    };
    if let Some(area) = edit.area {
        let (x, y, width, height) = area.pixels(picture.dimensions());
        picture = picture.crop_imm(x, y, width, height);
    }
    picture
}

fn fit(picture: DynamicImage, long_edge: u32) -> DynamicImage {
    let (width, height) = picture.dimensions();
    if width.max(height) <= long_edge {
        picture
    } else {
        picture.resize(long_edge, long_edge, image::imageops::FilterType::Lanczos3)
    }
}

fn jpeg(picture: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    // JPEG has no transparency: what was see-through becomes white, the way
    // WhatsApp's own apps flatten a PNG.
    let rgba = picture.to_rgba8();
    let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
    for (out, pixel) in rgb.pixels_mut().zip(rgba.pixels()) {
        let alpha = u16::from(pixel[3]);
        let over = |channel: u8| ((u16::from(channel) * alpha + 255 * (255 - alpha)) / 255) as u8;
        *out = image::Rgb([over(pixel[0]), over(pixel[1]), over(pixel[2])]);
    }
    let mut bytes = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode_image(&rgb)
        .map_err(|error| error.to_string())?;
    Ok(bytes.into_inner())
}

/// What to send for a photo: `None` when the bytes as picked are already
/// right, otherwise a JPEG with the edits and the size applied.
///
/// # Errors
///
/// The photo could not be decoded or encoded.
pub fn prepare(
    bytes: &[u8],
    edit: PhotoEdit,
    quality: PhotoQuality,
) -> Result<Option<Vec<u8>>, String> {
    let (width, height) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?
        .into_dimensions()
        .map_err(|error| error.to_string())?;
    let inside = width.max(height) <= quality.long_edge();
    // A standard photo should also be small: a huge file under the pixel
    // limit (an uncompressed PNG screenshot) is worth recompressing.
    let light = quality == PhotoQuality::Hd || bytes.len() <= 1_500_000;
    if edit.is_identity() && inside && light {
        return Ok(None);
    }
    let picture = transform(decode(bytes)?, edit);
    jpeg(&fit(picture, quality.long_edge()), quality.jpeg_quality()).map(Some)
}

/// The edited photo to draw on screen, no larger than `long_edge`. Decode on
/// the background executor.
///
/// # Errors
///
/// The photo could not be decoded.
pub fn preview(bytes: &[u8], edit: PhotoEdit, long_edge: u32) -> Result<image::RgbaImage, String> {
    let picture = decode(bytes)?;
    // Scaled before it is turned, by what the kept part needs, so a small
    // crop stays sharp and a large photo is not copied at full size.
    let (width, height) = edit.size(picture.dimensions());
    let picture = if width.max(height) > long_edge {
        let scale = f64::from(long_edge) / f64::from(width.max(height));
        let side = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
        picture.thumbnail_exact(side(picture.width()), side(picture.height()))
    } else {
        picture
    };
    Ok(transform(picture, edit).into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([10, 120, 200, 255]));
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(picture)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn dimensions(bytes: &[u8]) -> (u32, u32) {
        image::load_from_memory(bytes).unwrap().dimensions()
    }

    #[test]
    fn a_small_untouched_photo_goes_as_picked() {
        let original = png(800, 600);
        assert_eq!(
            prepare(&original, PhotoEdit::default(), PhotoQuality::Standard).unwrap(),
            None
        );
        assert_eq!(
            prepare(&original, PhotoEdit::default(), PhotoQuality::Hd).unwrap(),
            None
        );
    }

    #[test]
    fn standard_fits_the_long_edge_and_hd_keeps_more() {
        let original = png(3000, 2000);
        let standard = prepare(&original, PhotoEdit::default(), PhotoQuality::Standard)
            .unwrap()
            .unwrap();
        assert_eq!(dimensions(&standard), (1600, 1067));
        assert_eq!(
            prepare(&original, PhotoEdit::default(), PhotoQuality::Hd).unwrap(),
            None,
            "inside HD's limit and untouched"
        );
    }

    #[test]
    fn a_turn_swaps_the_sides_and_a_square_crop_is_square() {
        let original = png(400, 200);
        let turned = PhotoEdit::default().rotated();
        let sent = prepare(&original, turned, PhotoQuality::Hd)
            .unwrap()
            .unwrap();
        assert_eq!(dimensions(&sent), (200, 400));
        let cut = |shape: CropShape, picture: f32| PhotoEdit {
            shape,
            area: Some(CropArea::largest(shape.lock(picture))),
            ..PhotoEdit::default()
        };
        let sent = prepare(&original, cut(CropShape::Square, 2.0), PhotoQuality::Hd)
            .unwrap()
            .unwrap();
        assert_eq!(dimensions(&sent), (200, 200));
        let sent = prepare(&png(400, 400), cut(CropShape::Wide, 1.0), PhotoQuality::Hd)
            .unwrap()
            .unwrap();
        assert_eq!(dimensions(&sent), (400, 225));
    }

    /// Four differently coloured quarters: red, green over blue, white.
    fn quarters() -> Vec<u8> {
        let picture = image::RgbaImage::from_fn(400, 200, |x, y| {
            image::Rgba(match (x < 200, y < 100) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 255, 255],
            })
        });
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(picture)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_crop_is_of_the_turned_picture_and_a_later_turn_keeps_the_same_part() {
        // Turned once clockwise, blue is at the top left and red beside it.
        let blue = PhotoEdit {
            area: Some(CropArea {
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 0.5,
            }),
            ..PhotoEdit::default().rotated()
        };
        let is_blue = |bytes: &[u8]| {
            image::load_from_memory(bytes)
                .unwrap()
                .to_rgb8()
                .pixels()
                .all(|p| p[2] > 230 && p[0] < 25 && p[1] < 25)
        };
        let sent = prepare(&quarters(), blue, PhotoQuality::Hd)
            .unwrap()
            .unwrap();
        assert_eq!(dimensions(&sent), (100, 200));
        assert!(is_blue(&sent));

        let mut edit = blue;
        for size in [(200, 100), (100, 200), (200, 100), (100, 200)] {
            edit = edit.rotated();
            let sent = prepare(&quarters(), edit, PhotoQuality::Hd)
                .unwrap()
                .unwrap();
            assert_eq!(dimensions(&sent), size);
            assert_eq!(edit.size((400, 200)), size);
            assert!(is_blue(&sent), "the kept part moved at {edit:?}");
        }
        assert_eq!(edit.turns, blue.turns);
    }

    #[test]
    fn the_preview_shows_what_is_sent_and_stays_small() {
        let edit = PhotoEdit {
            area: Some(CropArea {
                x: 0.5,
                y: 0.0,
                w: 0.5,
                h: 0.5,
            }),
            ..PhotoEdit::default()
        };
        let drawn = preview(&quarters(), edit, 50).unwrap();
        assert_eq!(drawn.dimensions(), (50, 25));
        assert!(drawn.pixels().all(|p| p[1] > 230 && p[0] < 25));
    }

    fn inside(area: CropArea) -> bool {
        area.x >= 0.0
            && area.y >= 0.0
            && area.x + area.w <= 1.0001
            && area.y + area.h <= 1.0001
            && area.w > 0.0
            && area.h > 0.0
    }

    #[test]
    fn the_frame_stays_in_the_picture_and_keeps_its_shape() {
        for shape in CropShape::ALL {
            for picture in [0.4, 1.0, 2.5] {
                let lock = shape.lock(picture);
                let start = CropArea::largest(lock)
                    .dragged(CropHandle { x: 1, y: 1 }, (-0.4, -0.4), lock, (0.1, 0.1))
                    .moved(0.1, 0.05);
                assert!(inside(start));
                for handle in CropHandle::ALL {
                    for step in [(-2.0, -2.0), (0.1, -0.05), (2.0, 2.0), (-0.1, 0.3)] {
                        let area = start.dragged(handle, step, lock, (0.1, 0.1));
                        assert!(inside(area), "{shape:?} {handle:?} {step:?} {area:?}");
                        if let Some(lock) = lock {
                            assert!((area.w / area.h / lock - 1.0).abs() < 0.001);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn dragging_a_side_leaves_the_opposite_one_where_it_is() {
        let start = CropArea {
            x: 0.2,
            y: 0.2,
            w: 0.5,
            h: 0.5,
        };
        let area = start.dragged(CropHandle { x: -1, y: 0 }, (0.1, 0.4), None, (0.1, 0.1));
        assert!((area.x - 0.3).abs() < 0.0001 && (area.w - 0.4).abs() < 0.0001);
        assert_eq!((area.y, area.h), (start.y, start.h));
        let moved = start.moved(3.0, -3.0);
        assert_eq!((moved.x, moved.y, moved.w, moved.h), (0.5, 0.0, 0.5, 0.5));
    }

    #[test]
    fn four_turns_are_no_turn() {
        let mut edit = PhotoEdit::default();
        for _ in 0..4 {
            edit = edit.rotated();
        }
        assert!(edit.is_identity());
    }
}
