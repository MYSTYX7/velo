//! Pictures made into the stickers WhatsApp takes.
//!
//! A sticker is a 512 × 512 WebP of at most 100 KB, or 500 KB when it moves.
//! The window makes them to keep in a pack and the daemon makes them on the
//! way out, so both ask here and a picture one of them accepts is never
//! refused by the other.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder as _, RgbaImage};

/// The width and the height of every sticker.
pub const SIDE: u32 = 512;
/// The most bytes a still sticker may have. WhatsApp counts in thousands.
pub const STATIC_LIMIT: usize = 100_000;
/// The most bytes a moving one may have.
pub const ANIMATED_LIMIT: usize = 500_000;

/// A picture larger than this is not decoded: 8192 × 8192.
const MAX_PIXELS: u64 = 67_108_864;

/// Why a picture is not a sticker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not a picture that can be read.
    Unreadable,
    /// It moves, and is not already the size and weight WhatsApp takes.
    AnimatedTooLarge,
    /// It cannot be made small enough.
    TooDetailed,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Unreadable => "This picture can't be read.",
            Self::AnimatedTooLarge => "An animated sticker has to be 512 × 512 and at most 500 KB.",
            Self::TooDetailed => "This picture is too detailed for a sticker.",
        })
    }
}

impl std::error::Error for Refusal {}

/// Whether these bytes can go out as a sticker exactly as they are.
#[must_use]
pub fn ready(data: &[u8]) -> bool {
    let Ok(decoder) = image::codecs::webp::WebPDecoder::new(Cursor::new(data)) else {
        return false;
    };
    let limit = if decoder.has_animation() {
        ANIMATED_LIMIT
    } else {
        STATIC_LIMIT
    };
    decoder.dimensions() == (SIDE, SIDE) && data.len() <= limit
}

/// Whether these bytes are a WebP that moves.
#[must_use]
pub fn animated(data: &[u8]) -> bool {
    image::codecs::webp::WebPDecoder::new(Cursor::new(data))
        .is_ok_and(|decoder| decoder.has_animation())
}

/// Read a picture the way up it was taken.
///
/// # Errors
///
/// It is not a picture, or far larger than any screen.
pub fn read(data: &[u8]) -> Result<DynamicImage, Refusal> {
    let mut decoder = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| Refusal::Unreadable)?
        .into_decoder()
        .map_err(|_| Refusal::Unreadable)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS || width == 0 || height == 0 {
        return Err(Refusal::Unreadable);
    }
    let turn = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| Refusal::Unreadable)?;
    picture.apply_orientation(turn);
    Ok(picture)
}

/// `data` as a sticker: unchanged when it is one, and otherwise the whole
/// picture in the middle of a clear square.
///
/// # Errors
///
/// See [`Refusal`].
pub fn make(data: &[u8]) -> Result<Vec<u8>, Refusal> {
    if ready(data) {
        return Ok(data.to_vec());
    }
    if animated(data) {
        return Err(Refusal::AnimatedTooLarge);
    }
    encode(&whole(&read(data)?))
}

/// The whole picture in the middle of a clear square.
#[must_use]
pub fn whole(picture: &DynamicImage) -> RgbaImage {
    let fitted = picture
        .resize(SIDE, SIDE, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mut canvas = RgbaImage::new(SIDE, SIDE);
    image::imageops::overlay(
        &mut canvas,
        &fitted,
        i64::from((SIDE - fitted.width()) / 2),
        i64::from((SIDE - fitted.height()) / 2),
    );
    canvas
}

/// What of a picture fills the square, and its outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// The middle of what is kept, in parts of the picture's width and height.
    pub centre: (f32, f32),
    /// 1 keeps the largest square the picture has, 2 half of it.
    pub zoom: f32,
    pub outline: Outline,
}

impl Default for Cut {
    fn default() -> Self {
        Self {
            centre: (0.5, 0.5),
            zoom: 1.0,
            outline: Outline::Rounded,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outline {
    Square,
    #[default]
    Rounded,
    Circle,
}

impl Cut {
    /// The largest useful enlargement.
    pub const MOST_ZOOM: f32 = 4.0;

    /// The kept square of a picture `width` by `height`: its corner and side.
    /// It is always inside the picture.
    #[must_use]
    pub fn square(self, width: u32, height: u32) -> (u32, u32, u32) {
        let zoom = if self.zoom.is_finite() {
            self.zoom
        } else {
            1.0
        };
        let side = ((width.min(height) as f32 / zoom.clamp(1.0, Self::MOST_ZOOM)) as u32).max(1);
        let corner = |centre: f32, whole: u32| {
            let centre = if centre.is_finite() { centre } else { 0.5 };
            let from = centre * whole as f32 - side as f32 / 2.0;
            (from.max(0.0) as u32).min(whole - side)
        };
        (
            corner(self.centre.0, width),
            corner(self.centre.1, height),
            side,
        )
    }

    /// Cut `picture` to its square and outline.
    #[must_use]
    pub fn apply(self, picture: &DynamicImage) -> RgbaImage {
        let (x, y, side) = self.square(picture.width(), picture.height());
        let mut square = picture
            .crop_imm(x, y, side, side)
            .resize_exact(SIDE, SIDE, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let radius = match self.outline {
            Outline::Square => return square,
            Outline::Rounded => SIDE as f32 * 0.14,
            Outline::Circle => SIDE as f32 / 2.0,
        };
        let half = SIDE as f32 / 2.0;
        for (x, y, pixel) in square.enumerate_pixels_mut() {
            // How far the middle of the pixel is outside the outline.
            let dx = (x as f32 + 0.5 - half).abs() - (half - radius);
            let dy = (y as f32 + 0.5 - half).abs() - (half - radius);
            let outside = dx.max(0.0).hypot(dy.max(0.0)) - radius;
            let kept = (0.5 - outside).clamp(0.0, 1.0);
            pixel.0[3] = (f32::from(pixel.0[3]) * kept) as u8;
        }
        square
    }
}

/// Write a finished square as WebP, as good as fits.
///
/// # Errors
///
/// It cannot be made small enough.
pub fn encode(square: &RgbaImage) -> Result<Vec<u8>, Refusal> {
    let mut out = Cursor::new(Vec::new());
    if square
        .write_to(&mut out, image::ImageFormat::WebP)
        .is_ok_and(|()| out.get_ref().len() + ROOM <= STATIC_LIMIT)
    {
        // Drawings and text: every pixel kept.
        return Ok(out.into_inner());
    }
    imp::smaller(square).ok_or(Refusal::TooDetailed)
}

/// Left free for the pack's details.
const ROOM: usize = 1_000;

#[cfg(not(target_family = "wasm"))]
mod imp {
    use image::RgbaImage;

    pub(super) fn smaller(square: &RgbaImage) -> Option<Vec<u8>> {
        let encoder = webp::Encoder::from_rgba(square, square.width(), square.height());
        [90.0, 80.0, 68.0, 55.0, 40.0, 25.0, 10.0]
            .into_iter()
            .map(|quality| encoder.encode(quality))
            .find(|data| data.len() + super::ROOM <= super::STATIC_LIMIT)
            .map(|data| data.to_vec())
    }
}

#[cfg(target_family = "wasm")]
mod imp {
    use std::io::Cursor;

    use image::RgbaImage;

    /// A page has no C encoder, so it gives up shades instead.
    pub(super) fn smaller(square: &RgbaImage) -> Option<Vec<u8>> {
        [2u8, 3, 4, 5].into_iter().find_map(|bits| {
            let mut fewer = square.clone();
            for pixel in fewer.pixels_mut() {
                for shade in &mut pixel.0[..3] {
                    *shade = (*shade >> bits) << bits | (1 << (bits - 1));
                }
            }
            let mut out = Cursor::new(Vec::new());
            fewer.write_to(&mut out, image::ImageFormat::WebP).ok()?;
            (out.get_ref().len() + super::ROOM <= super::STATIC_LIMIT).then(|| out.into_inner())
        })
    }
}

/// Write the pack a sticker belongs to into it, which is what a phone shows
/// under it. A sticker that already says, or has no room, is left as it is.
#[must_use]
pub fn with_pack(sticker: Vec<u8>, id: &str, name: &str, publisher: &str) -> Vec<u8> {
    named(&sticker, id, name, publisher)
        .filter(|named| ready(named))
        .unwrap_or(sticker)
}

fn named(sticker: &[u8], id: &str, name: &str, publisher: &str) -> Option<Vec<u8>> {
    const ALPHA: u8 = 0x10;
    const EXIF: u8 = 0x08;

    let chunks = chunks(sticker)?;
    if chunks.iter().any(|(kind, _)| *kind == b"EXIF") {
        return None;
    }
    let details = serde_json::json!({
        "sticker-pack-id": id,
        "sticker-pack-name": name,
        "sticker-pack-publisher": publisher,
        "emojis": [],
    })
    .to_string();
    // A TIFF with one entry, tag 0x5741, holding the text.
    let mut exif = vec![0x49, 0x49, 0x2a, 0, 8, 0, 0, 0, 1, 0, 0x41, 0x57, 7, 0];
    exif.extend(u32::try_from(details.len()).ok()?.to_le_bytes());
    exif.extend([0x16, 0, 0, 0]);
    exif.extend(details.as_bytes());

    let mut body = b"WEBP".to_vec();
    let mut put = |kind: &[u8; 4], data: &[u8]| -> Option<()> {
        body.extend(kind);
        body.extend(u32::try_from(data.len()).ok()?.to_le_bytes());
        body.extend(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
        Some(())
    };
    if let Some((b"VP8X", header)) = chunks.first() {
        let mut header = header.to_vec();
        *header.first_mut()? |= EXIF;
        put(b"VP8X", &header)?;
    } else {
        let side = (SIDE - 1).to_le_bytes();
        // Only the lossless kind holds clear parts without a chunk that says
        // so, and saying it of a solid picture costs nothing.
        let alpha = if chunks.iter().any(|(kind, _)| *kind == b"VP8L") {
            ALPHA
        } else {
            0
        };
        put(
            b"VP8X",
            &[
                alpha | EXIF,
                0,
                0,
                0,
                side[0],
                side[1],
                side[2],
                side[0],
                side[1],
                side[2],
            ],
        )?;
    }
    for (kind, data) in chunks.iter().filter(|(kind, _)| *kind != b"VP8X") {
        put(kind, data)?;
    }
    put(b"EXIF", &exif)?;
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(body.len()).ok()?.to_le_bytes());
    out.extend(body);
    Some(out)
}

type Chunk<'a> = (&'a [u8; 4], &'a [u8]);

/// The pieces of a WebP file.
fn chunks(data: &[u8]) -> Option<Vec<Chunk<'_>>> {
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WEBP" {
        return None;
    }
    let mut chunks = Vec::new();
    let mut at = 12;
    while let Some(kind) = data.get(at..at + 4) {
        let size = u32::from_le_bytes(data.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let end = (at + 8).checked_add(size)?;
        chunks.push((kind.try_into().ok()?, data.get(at + 8..end)?));
        at = end.checked_add(size % 2)?;
    }
    Some(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise over a gradient, which is as hard to write small as a photo.
    fn photo(width: u32, height: u32) -> DynamicImage {
        let mut seed = 7u32;
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let grain = (seed >> 27) as u8;
            image::Rgb([
                (x * 200 / width) as u8 + grain,
                (y * 200 / height) as u8 + grain,
                90 + grain,
            ])
        }))
    }

    fn png(picture: &DynamicImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_photo_becomes_a_sticker_with_clear_bars() {
        let sticker = make(&png(&photo(1200, 800))).unwrap();
        assert!(ready(&sticker), "{} bytes", sticker.len());
        let picture = read(&sticker).unwrap().to_rgba8();
        assert_eq!(picture.get_pixel(256, 4).0[3], 0, "above the photo");
        assert_eq!(picture.get_pixel(256, 256).0[3], 255);
    }

    #[test]
    fn a_sticker_that_is_ready_is_not_touched() {
        let sticker = make(&png(&photo(600, 600))).unwrap();
        assert_eq!(make(&sticker).unwrap(), sticker);
    }

    #[test]
    fn a_cut_stays_inside_the_picture_and_has_its_outline() {
        let cut = Cut {
            centre: (0.0, 1.0),
            zoom: 2.0,
            outline: Outline::Circle,
        };
        assert_eq!(cut.square(1000, 600), (0, 300, 300));
        assert_eq!(Cut::default().square(1000, 600), (200, 0, 600));
        let odd = Cut {
            centre: (f32::NAN, 9.0),
            zoom: f32::INFINITY,
            outline: Outline::Square,
        };
        let (x, y, side) = odd.square(3, 1);
        assert!(x + side <= 3 && y + side <= 1 && side == 1);

        let square = cut.apply(&photo(1000, 600));
        assert_eq!(square.get_pixel(0, 0).0[3], 0);
        assert_eq!(square.get_pixel(256, 1).0[3], 255);
        let solid = Cut {
            outline: Outline::Square,
            ..cut
        };
        assert_eq!(solid.apply(&photo(50, 60)).get_pixel(0, 0).0[3], 255);
    }

    #[test]
    fn a_pack_is_written_into_both_kinds_and_only_once() {
        let drawing = DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            300,
            300,
            image::Rgba([10, 200, 90, 128]),
        ));
        for picture in [drawing, photo(700, 700)] {
            let plain = make(&png(&picture)).unwrap();
            let named = with_pack(plain.clone(), "mine", "My stickers", "Velo");
            assert!(ready(&named));
            let text = b"\"sticker-pack-name\":\"My stickers\"";
            assert!(named.windows(text.len()).any(|part| part == text));
            assert_eq!(
                read(&named).unwrap().to_rgba8(),
                read(&plain).unwrap().to_rgba8(),
                "the picture itself does not change"
            );
            assert_eq!(with_pack(named.clone(), "other", "Other", ""), named);
        }
        assert_eq!(with_pack(b"nothing".to_vec(), "", "", ""), b"nothing");
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert_eq!(make(b"hello"), Err(Refusal::Unreadable));
        assert_eq!(chunks(b"RIFF\0\0\0\0WEBPVP8 \xff\xff\xff\xff"), None);
    }
}
