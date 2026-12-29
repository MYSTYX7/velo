//! Velo: the emoji Windows has no picture for.
//!
//! Segoe UI Emoji is as old as the Windows it came with, so an emoji newer
//! than that is an empty box in any text. The app may add a colour emoji font
//! of its own; text then takes from it exactly what the system's font lacks,
//! and nothing else changes its look.
//!
//! Such a font (Noto Color Emoji) keeps a PNG of each glyph and no outline,
//! which DirectWrite measures as empty, so those are measured and drawn here.

use anyhow::{Context as _, Result};
use gpui::{Bounds, DevicePixels, GlyphId, RenderGlyphParams, point, size};
use gpui_util::ResultExt as _;
use windows::{
    Win32::Graphics::DirectWrite::{
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_GLYPH_IMAGE_DATA, DWRITE_GLYPH_IMAGE_FORMATS_PNG, DWRITE_UNICODE_RANGE,
        IDWriteFactory5, IDWriteFontCollection1, IDWriteFontFace3, IDWriteFontFace4,
        IDWriteFontFallback,
    },
    core::{HSTRING, Interface as _, w},
};

/// The fonts an app may add for this, by family.
const FAMILY: windows::core::PCWSTR = w!("Noto Color Emoji");
const SYSTEM_FAMILY: windows::core::PCWSTR = w!("Segoe UI Emoji");
/// Where only emoji live. Below it are digits and signs that text fonts draw.
const EMOJI: std::ops::RangeInclusive<u32> = 0x1F000..=0x1FFFF;

/// The system's own fallback, with the emoji it lacks taken from `custom`.
/// `None` when `custom` has no such font.
///
/// An update can bring the system's font emoji its fallback does not know of,
/// and those are empty boxes as well, so that font is asked once more at the
/// end.
pub(crate) fn fallback(
    factory: &IDWriteFactory5,
    system: &IDWriteFontCollection1,
    custom: &IDWriteFontCollection1,
) -> Result<Option<IDWriteFontFallback>> {
    let ours = covered(custom, FAMILY)?;
    if ours.is_empty() {
        return Ok(None);
    }
    let theirs = covered(system, SYSTEM_FAMILY)?;
    let missing = ranges(
        ours.iter()
            .copied()
            .filter(|c| theirs.binary_search(c).is_err()),
    );
    let theirs = ranges(theirs.into_iter());
    unsafe {
        let builder = factory.CreateFontFallbackBuilder()?;
        if !missing.is_empty() {
            builder.AddMapping(&missing, &[FAMILY.as_ptr()], custom, None, None, 1.0)?;
        }
        builder.AddMappings(&factory.GetSystemFontFallback()?)?;
        if !theirs.is_empty() {
            builder.AddMapping(&theirs, &[SYSTEM_FAMILY.as_ptr()], system, None, None, 1.0)?;
        }
        Ok(Some(builder.CreateFontFallback()?))
    }
}

/// The emoji a family has, in order. Empty when there is no such family.
fn covered(collection: &IDWriteFontCollection1, family: windows::core::PCWSTR) -> Result<Vec<u32>> {
    let fonts = unsafe {
        collection.GetFontSet()?.GetMatchingFonts(
            &HSTRING::from_wide(family.as_wide()),
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        )?
    };
    if unsafe { fonts.GetFontCount() } == 0 {
        return Ok(Vec::new());
    }
    let face = unsafe { fonts.GetFontFaceReference(0)?.CreateFontFace()? };
    let mut count = 0;
    // Answers with an error and the count it needs.
    unsafe { face.GetUnicodeRanges(None, &mut count) }.ok();
    let mut ranges = vec![DWRITE_UNICODE_RANGE::default(); count as usize];
    unsafe { face.GetUnicodeRanges(Some(&mut ranges), &mut count)? };
    Ok(ranges
        .iter()
        .flat_map(|r| r.first.max(*EMOJI.start())..=r.last.min(*EMOJI.end()))
        .collect())
}

/// Characters in order, as ranges.
fn ranges(characters: impl Iterator<Item = u32>) -> Vec<DWRITE_UNICODE_RANGE> {
    let mut ranges: Vec<DWRITE_UNICODE_RANGE> = Vec::new();
    for character in characters {
        match ranges.last_mut() {
            Some(range) if range.last + 1 == character => range.last = character,
            _ => ranges.push(DWRITE_UNICODE_RANGE {
                first: character,
                last: character,
            }),
        }
    }
    ranges
}

/// The PNG a font keeps for a glyph, and where it goes.
pub(crate) struct Picture {
    png: Vec<u8>,
    pub(crate) bounds: Bounds<DevicePixels>,
}

/// `None` for a glyph that has no PNG, as every glyph of the system's own
/// emoji font.
pub(crate) fn picture(face: &IDWriteFontFace3, params: &RenderGlyphParams) -> Option<Picture> {
    let face = face.cast::<IDWriteFontFace4>().ok()?;
    let GlyphId(glyph) = params.glyph_id;
    let glyph = u16::try_from(glyph).ok()?;
    let em = params.font_size.as_f32() * params.scale_factor;
    let pixels = (em.ceil() as u32).max(1);
    unsafe {
        let formats = face.GetGlyphImageFormats(glyph, 0, u32::MAX).ok()?;
        if !formats.contains(DWRITE_GLYPH_IMAGE_FORMATS_PNG) {
            return None;
        }
        let mut data = DWRITE_GLYPH_IMAGE_DATA::default();
        let mut held = std::ptr::null_mut();
        face.GetGlyphImageData(
            glyph,
            pixels,
            DWRITE_GLYPH_IMAGE_FORMATS_PNG,
            &mut data,
            &mut held,
        )
        .log_err()?;
        let png = (!data.imageData.is_null()).then(|| {
            std::slice::from_raw_parts(data.imageData.cast::<u8>(), data.imageDataSize as usize)
                .to_vec()
        });
        face.ReleaseGlyphImageData(held);
        let scale = em / data.pixelsPerEm.max(1) as f32;
        let scaled = |length: i32| DevicePixels((length as f32 * scale).round() as i32);
        Some(Picture {
            png: png?,
            bounds: Bounds {
                origin: point(
                    scaled(-data.horizontalLeftOrigin.x),
                    scaled(-data.horizontalLeftOrigin.y),
                ),
                size: size(
                    scaled(data.pixelSize.width as i32),
                    scaled(data.pixelSize.height as i32),
                ),
            },
        })
    }
}

impl Picture {
    /// The picture at its size, as blue, green, red and straight alpha.
    pub(crate) fn pixels(&self) -> Result<Vec<u8>> {
        let mut image = image::load_from_memory_with_format(&self.png, image::ImageFormat::Png)
            .context("an emoji's picture")?
            .into_rgba8();
        // Scaled with the colours weighted by alpha, or the edges take on the
        // colour of what cannot be seen.
        for pixel in image.pixels_mut() {
            let alpha = pixel[3] as u16;
            for channel in 0..3 {
                pixel[channel] = (pixel[channel] as u16 * alpha / 255) as u8;
            }
        }
        let mut image = image::imageops::resize(
            &image,
            self.bounds.size.width.0.max(1) as u32,
            self.bounds.size.height.0.max(1) as u32,
            image::imageops::FilterType::CatmullRom,
        );
        for pixel in image.pixels_mut() {
            let alpha = pixel[3] as u16;
            if alpha > 0 {
                for channel in 0..3 {
                    pixel[channel] = (pixel[channel] as u16 * 255 / alpha).min(255) as u8;
                }
            }
            pixel.0.swap(0, 2);
        }
        Ok(image.into_raw())
    }
}
