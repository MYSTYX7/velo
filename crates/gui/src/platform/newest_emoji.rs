//! Every emoji the panel offers has a picture in text too, on whichever
//! Windows this runs, and those the system lacks are drawn in colour.

use std::sync::Arc;

use gpui::{FontRun, PlatformTextSystem, RenderGlyphParams, font, point, px};

const SIZE: f32 = 16.0;
const SCALE: f32 = 1.5;

fn text_system() -> Arc<dyn PlatformTextSystem> {
    let system = prism_windows::direct_write_text_system().expect("DirectWrite starts");
    system
        .add_fonts(vec![crate::components::EMOJI_FONT.into()])
        .expect("the emoji font loads");
    system
}

#[test]
fn no_emoji_is_an_empty_box() {
    let system = text_system();
    let text_font = system.font_id(&font("Segoe UI")).unwrap();
    let ours = system.font_id(&font("Noto Color Emoji")).unwrap();
    let (mut boxes, mut from_ours) = (Vec::new(), 0);
    for emoji in crate::components::every_emoji() {
        let text = format!("a {emoji} b");
        let runs = [FontRun {
            len: text.len(),
            font_id: text_font,
        }];
        let line = system.layout_line(&text, px(SIZE), &runs);
        for run in &line.runs {
            for glyph in &run.glyphs {
                if glyph.id.0 == 0 {
                    boxes.push(emoji);
                }
                if run.font_id != ours {
                    continue;
                }
                from_ours += 1;
                assert!(glyph.is_emoji, "{emoji} is drawn as a letter");
                let params = RenderGlyphParams {
                    font_id: ours,
                    glyph_id: glyph.id,
                    font_size: px(SIZE),
                    subpixel_variant: point(0, 0),
                    scale_factor: SCALE,
                    is_emoji: true,
                    subpixel_rendering: false,
                    dilation: 0,
                };
                let bounds = system.glyph_raster_bounds(&params).unwrap();
                // As large as the letters beside it, and on their line.
                let em = (SIZE * SCALE) as i32;
                assert!(
                    (em * 3 / 4..=em * 3 / 2).contains(&bounds.size.height.0),
                    "{emoji} {bounds:?}"
                );
                assert!(
                    (-em * 5 / 4..0).contains(&bounds.top().0)
                        && (0..em / 2).contains(&bounds.bottom().0),
                    "{emoji} {bounds:?}"
                );
                let (size, pixels) = system.rasterize_glyph(&params, bounds).unwrap();
                assert_eq!(size, bounds.size);
                assert_eq!(pixels.len(), (size.width.0 * size.height.0 * 4) as usize);
                assert!(
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|pixel| pixel[3] == 255)
                );
            }
        }
    }
    assert!(boxes.is_empty(), "empty boxes: {boxes:?}");
    println!("{from_ours} taken from the added font");
}

/// What the system can draw keeps the system's look.
#[test]
fn a_common_emoji_stays_the_systems() {
    let system = text_system();
    let plain = prism_windows::direct_write_text_system().unwrap();
    for text in [
        "😀",
        "👍🏽",
        "❤️",
        "👨\u{200d}👩\u{200d}👧",
        "1️⃣ 2 # *",
        "नमस्ते",
        "مرحبا",
    ] {
        let glyphs = |system: &Arc<dyn PlatformTextSystem>| {
            let runs = [FontRun {
                len: text.len(),
                font_id: system.font_id(&font("Segoe UI")).unwrap(),
            }];
            let line = system.layout_line(text, px(SIZE), &runs);
            let ids: Vec<_> = line
                .runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.id, glyph.is_emoji)))
                .collect();
            (ids, line.width)
        };
        assert_eq!(glyphs(&system), glyphs(&plain), "{text}");
    }
}
