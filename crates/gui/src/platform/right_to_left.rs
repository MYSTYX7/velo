//! Arabic and Hebrew, shaped by the text system this platform really uses.
//!
//! The rules for wrapping are tested beside them in `vendor/gpui-fast`, over
//! an invented shaper. What differs between Windows, macOS and Linux is the
//! real one: the order it answers in and where it says each glyph stands.

use std::sync::Arc;

use gpui::{
    Pixels, PlatformTextSystem, SharedString, TextRun, TextSystem, WindowTextSystem, WrappedLine,
    font, px,
};

const SIZE: Pixels = px(16.);

fn platform_text_system() -> Arc<dyn PlatformTextSystem> {
    #[cfg(target_os = "windows")]
    return prism_windows::text_system().expect("DirectWrite starts");
    #[cfg(target_os = "macos")]
    return Arc::new(gpui_apple::AppleTextSystem::new());
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    return gpui_platform::current_platform(true).text_system();
}

fn shape(text: &str, width: Option<f32>) -> WrappedLine {
    let system = WindowTextSystem::new(Arc::new(TextSystem::new(platform_text_system())));
    let run = TextRun {
        len: text.len(),
        font: font(if cfg!(target_os = "windows") {
            "Segoe UI"
        } else if cfg!(target_os = "macos") {
            "Helvetica"
        } else {
            "DejaVu Sans"
        }),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut lines = system
        .shape_text(
            SharedString::from(text.to_owned()),
            SIZE,
            &[run],
            width.map(px),
            None,
        )
        .expect("the text shapes");
    assert_eq!(lines.len(), 1);
    lines.remove(0)
}

/// Where the glyph for the first `needle` in `text` stands.
fn x_of(line: &WrappedLine, text: &str, needle: &str) -> f32 {
    let index = text.find(needle).expect("the needle is in the text");
    line.unwrapped_layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .find(|glyph| glyph.index == index)
        .map(|glyph| f32::from(glyph.position.x))
        .unwrap_or_else(|| panic!("no glyph for {needle:?} in {text:?}"))
}

fn width_of(text: &str) -> f32 {
    f32::from(shape(text, None).unwrapped_layout.width)
}

#[track_caller]
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1., "{a} is not {b}");
}

/// Everything that paints, measures or clicks a line goes through its glyphs
/// from left to right, inside its width.
#[track_caller]
fn stands_in_order(line: &WrappedLine) {
    let layout = &line.unwrapped_layout;
    let mut last = -1.;
    for glyph in layout.runs.iter().flat_map(|run| &run.glyphs) {
        let x = f32::from(glyph.position.x);
        assert!(x >= last - 0.5, "{x} comes after {last}");
        assert!(x <= f32::from(layout.width) + 0.5, "{x} is off the line");
        last = x;
    }
}

#[test]
fn right_to_left_words_run_from_the_right() {
    let text = "دار نور";
    let line = shape(text, None);
    stands_in_order(&line);
    // No two of these letters join into one glyph.
    let letters = ["د", "ا", "ر", "ن", "و"].map(|letter| x_of(&line, text, letter));
    assert!(
        letters.windows(2).all(|pair| pair[0] > pair[1]),
        "{letters:?}"
    );
    // The first letter ends where the line does.
    close(
        x_of(&line, text, "د"),
        f32::from(line.unwrapped_layout.width) - width_of("د"),
    );
}

#[test]
fn right_to_left_text_keeps_numbers_and_latin_words_whole() {
    let text = "דג 123 abc";
    let line = shape(text, None);
    stands_in_order(&line);
    close(x_of(&line, text, "a"), 0.);
    close(x_of(&line, text, "b"), width_of("a"));
    close(x_of(&line, text, "1"), width_of("abc "));
    close(x_of(&line, text, "2"), width_of("abc 1"));
    close(x_of(&line, text, "ג"), width_of("abc 123 "));
    assert!(x_of(&line, text, "ד") > x_of(&line, text, "ג"));
}

#[test]
fn right_to_left_words_inside_english_stay_in_their_place() {
    let text = "hello דג there";
    let line = shape(text, None);
    stands_in_order(&line);
    close(x_of(&line, text, "h"), 0.);
    close(x_of(&line, text, "ג"), width_of("hello "));
    assert!(x_of(&line, text, "ד") > x_of(&line, text, "ג"));
    close(x_of(&line, text, "t"), width_of("hello דג "));
}

#[test]
fn right_to_left_paragraphs_wrap_from_their_first_word() {
    let text = "דג אבן https://example.invalid גשם";
    let width = width_of("דג אבן https://") + 2.;
    let line = shape(text, Some(width));
    stands_in_order(&line);
    assert!(!line.wrap_boundaries().is_empty());
    let row = |needle: &str| {
        let index = text.find(needle).unwrap();
        let at = line.position_for_index(index, px(20.)).unwrap();
        (f32::from(at.y) / 20.) as usize
    };
    assert_eq!(row("ד"), 0, "the first word is on the first row");
    assert!(row("שם") > 0, "the last word is not");
    // The space before an address is not lost with the row that breaks it.
    let first_row = shape("דג אבן", None);
    assert!(f32::from(line.unwrapped_layout.width) >= width_of(text) - 1.);
    stands_in_order(&first_row);
}

/// A window laid out from right to left: the first of a row stands at the
/// right, what is called left is drawn there, and `left_to_right` is spared.
#[gpui::test]
fn a_window_can_be_laid_out_from_the_right(cx: &mut gpui::TestAppContext) {
    use gpui::{IntoElement, ParentElement as _, Styled as _, div};

    struct Row;
    impl gpui::Render for Row {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            use gpui::InteractiveElement as _;
            let part = |name: &'static str| {
                div()
                    .debug_selector(move || name.into())
                    .size(px(20.))
                    .flex_none()
            };
            div()
                .debug_selector(|| "frame".into())
                .w(px(200.))
                .h(px(100.))
                .relative()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .pl(px(10.))
                        .child(part("first"))
                        .child(part("second")),
                )
                .child(part("pinned").absolute().left(px(5.)))
                .child(gpui::left_to_right(
                    div()
                        .w_full()
                        .flex()
                        .child(part("spared"))
                        .child(part("next")),
                ))
        }
    }
    let (_, cx) = cx.add_window_view(|_, _| Row);
    let places = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let frame = cx.debug_bounds("frame").expect("frame").left();
        ["first", "second", "pinned", "spared", "next"]
            .map(|name| f32::from(cx.debug_bounds(name).expect(name).left() - frame))
    };
    assert_eq!(places(cx), [10., 30., 5., 0., 20.]);
    gpui::set_right_to_left(true);
    let mirrored = places(cx);
    gpui::set_right_to_left(false);
    assert_eq!(mirrored, [170., 150., 175., 0., 20.]);
    assert_eq!(places(cx), [10., 30., 5., 0., 20.]);
}
