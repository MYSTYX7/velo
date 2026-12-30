//! Printable cards use the same artwork as the viewer. Only the last card is exported.

use std::fmt::Write as _;

use chrono::{Datelike, NaiveDate};
use resvg::{tiny_skia, usvg};
use velo_core::Wrapped;

const INK: &str = "#17122e";
const PAPER: &str = "#fff9ea";
const MINT: &str = "#98f9d0";
const LILAC: &str = "#d6afff";

fn number(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// "1 use", "2 uses".
fn counted(value: u64, one: &str, many: &str) -> String {
    format!("{} {}", number(value), if value == 1 { one } else { many })
}

fn label(name: &str) -> String {
    let clean = name.chars().filter(|c| !c.is_control());
    let mut result: String = clean.take(17).collect();
    if name.chars().count() > 17 {
        result.push('…');
    }
    result
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn personality(stats: &Wrapped) -> (&'static str, String) {
    let hour = stats.hours.iter().enumerate().max_by_key(|(_, n)| *n);
    let Some((h, &count)) = hour else {
        return (crate::tr!(WrappedQuiet), String::new());
    };
    if count == 0 {
        return (
            crate::tr!(WrappedListener),
            crate::tr!(WrappedNoOutgoing).into(),
        );
    }
    let title = match h {
        5..=10 => crate::tr!(WrappedEarly),
        11..=16 => crate::tr!(WrappedDay),
        17..=21 => crate::tr!(WrappedEvening),
        _ => crate::tr!(WrappedNight),
    };
    let clock = (h + 11) % 12 + 1;
    let period = if h < 12 { "AM" } else { "PM" };
    (title, crate::tr!(wrapped_most_active, clock, period))
}

/// The size at which `value` fits across a card.
fn fitting(size: usize, value: &str) -> usize {
    // An escaped `&` is drawn as one character.
    let entities = value.matches("&amp;").count() * 4
        + (value.matches("&lt;").count() + value.matches("&gt;").count()) * 3;
    size.min(570 / (value.chars().count() - entities).max(1))
}

/// How wide `value` is drawn.
fn advance(options: &usvg::Options<'_>, size: usize, value: &str) -> f32 {
    let mut card = Card::blank("#000");
    card.text(200, 100, size, "#000", value);
    card.0.push_str("</g></svg>");
    let Ok(tree) = usvg::Tree::from_str(&card.0, options) else {
        return 0.0;
    };
    let mut nodes: Vec<_> = tree.root().children().iter().collect();
    while let Some(node) = nodes.pop() {
        match node {
            usvg::Node::Text(text) => return text.bounding_box().width(),
            usvg::Node::Group(group) => nodes.extend(group.children()),
            _ => {}
        }
    }
    0.0
}

/// Every font of the computer, those nearest to the cards' own first: the
/// first that has a letter draws it, and that could be a hairline.
#[cfg(not(target_family = "wasm"))]
fn load_system_fonts(fonts: &mut usvg::fontdb::Database) {
    fonts.load_system_fonts();
    let mut faces: Vec<_> = fonts.faces().cloned().collect();
    faces.sort_by_key(|face| {
        let family = |word| face.families.iter().any(|(name, _)| name.contains(word));
        (
            // These have a box or a bitmap for every letter there is.
            family("LastResort") || family("Unifont"),
            face.style != usvg::fontdb::Style::Normal,
            face.weight.0.abs_diff(600),
            face.monospaced || family("Serif"),
        )
    });
    let mut sorted = usvg::fontdb::Database::new();
    for face in faces {
        sorted.push_face_info(face);
    }
    *fonts = sorted;
}

struct Card(String);

impl Card {
    fn blank(color: &str) -> Self {
        Self(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="800" height="1200" viewBox="0 0 400 600">
            <rect width="400" height="600" rx="18" fill="{color}"/>
            <g font-family="IBM Plex Sans" font-weight="600">"#
        ))
    }

    fn new(index: usize, color: &str, ink: &str) -> Self {
        let mut card = Self::blank(color);
        for i in 0..8 {
            let alpha = if i <= index { "1" } else { ".22" };
            let x = 20 + 46 * i;
            let _ = write!(
                card.0,
                r#"<rect x="{x}" y="16" width="38" height="4" rx="2" fill="{ink}" opacity="{alpha}"/>"#
            );
        }
        card.text(90, 48, 17, ink, "VELO WRAPPED");
        card.text(350, 48, 16, ink, &format!("0{}/08", index + 1));
        card
    }

    fn text(&mut self, x: impl std::fmt::Display, y: usize, size: usize, color: &str, value: &str) {
        let _ = write!(
            self.0,
            r#"<text x="{x}" y="{y}" font-size="{size}" text-anchor="middle" fill="{color}">{value}</text>"#
        );
    }

    fn center(&mut self, y: usize, size: usize, color: &str, value: &str) {
        self.text(200, y, fitting(size, value), color, value);
    }

    /// Text around `x` that may hold a person's name in any script.
    ///
    /// The drawing library takes the script of a whole line from its first
    /// letter, so Hindi after a Latin word loses its joined letters and has
    /// its vowels in the wrong place. Those Latin words are drawn on their own.
    fn name(
        &mut self,
        options: &usvg::Options<'_>,
        (x, y): (usize, usize),
        size: usize,
        color: &str,
        value: &str,
    ) {
        let latin: usize = value
            .split_inclusive(' ')
            .take_while(|word| word.is_ascii())
            .map(str::len)
            .sum();
        let (first, rest) = value.split_at(latin);
        let first = first.trim_end();
        if first.is_empty() || rest.is_empty() {
            return self.text(x, y, size, color, value);
        }
        let (left, right) = (advance(options, size, first), advance(options, size, rest));
        let gap = size as f32 * 0.25;
        let start = x as f32 - (left + gap + right) / 2.0;
        self.text(start + left / 2.0, y, size, color, first);
        self.text(start + left + gap + right / 2.0, y, size, color, rest);
    }

    fn path(&mut self, color: &str, d: &str) {
        let _ = write!(self.0, r#"<path fill="{color}" d="{d}"/>"#);
    }

    fn ribbon(&mut self, color: &str, d: &str) {
        let _ = write!(
            self.0,
            r#"<path fill="none" stroke="{color}" stroke-width="26" stroke-linecap="round" d="{d}"/>"#
        );
    }

    fn pill(&mut self, y: usize, color: &str) {
        let _ = write!(
            self.0,
            r#"<rect x="24" y="{y}" width="352" height="58" fill="{color}" rx="14"/>"#
        );
    }

    fn png(mut self, options: &usvg::Options<'_>) -> Option<Vec<u8>> {
        self.0.push_str("</g></svg>");
        let tree = usvg::Tree::from_str(&self.0, options).ok()?;
        let mut pixels = tiny_skia::Pixmap::new(800, 1200)?;
        resvg::render(&tree, tiny_skia::Transform::default(), &mut pixels.as_mut());
        pixels.encode_png().ok()
    }
}

fn calendar(stats: &Wrapped) -> Card {
    let mut c = Card::new(6, "#062f21", PAPER);
    c.center(115, 40, PAPER, crate::tr!(WrappedYear));
    let peak = stats.days.iter().copied().max().unwrap_or(1).max(1);
    let shades = ["#184b36", "#247c45", "#42ae54", "#8fdb54", "#c4fa6f"];
    for month in 0..12 {
        let x = 26 + month % 3 * 121;
        let y = 160 + month / 3 * 92;
        let first = NaiveDate::from_ymd_opt(stats.year, month as u32 + 1, 1).unwrap();
        c.text(
            x + 42,
            y,
            13,
            PAPER,
            &crate::utils::month(first.month0(), true),
        );
        for day in 0..31 {
            let Some(date) = first.with_day(day + 1) else {
                continue;
            };
            let Some(&n) = stats.days.get(date.ordinal0() as usize) else {
                continue;
            };
            let offset = first.weekday().num_days_from_monday() as usize + day as usize;
            let left = x + (offset % 7) * 12;
            let top = y + 7 + (offset / 7) * 11;
            let color = shades[(n * 4).div_ceil(peak) as usize];
            let _ = write!(
                c.0,
                r#"<rect x="{left}" y="{top}" width="10" height="9" fill="{color}"/>"#
            );
        }
    }
    let days = stats.days.iter().filter(|&&n| n > 0).count();
    c.pill(520, PAPER);
    c.center(
        560,
        32,
        INK,
        &counted(
            days as u64,
            crate::tr!(WrappedActiveDay),
            crate::tr!(WrappedActiveDays),
        ),
    );
    c
}

fn favorite(stats: &Wrapped) -> Card {
    let mut c = Card::new(2, "#ffb384", INK);
    c.center(133, 63, INK, crate::tr!(WrappedFavourite));
    c.center(194, 65, INK, "emoji");
    c.path(
        "#ef3927",
        "M55 295 Q0 255 30 240 Q45 235 55 253 Q95 221 89 257Z",
    );
    c.path(
        "#ef3927",
        "M338 414 Q285 372 313 360 Q328 353 338 372 Q381 340 373 382Z",
    );
    if let Some((glyph, count)) = &stats.emoji {
        if let Some(bytes) = crate::components::wrapped_bitmap(glyph) {
            let data = velo_core::base64::encode(bytes);
            let _ = write!(
                c.0,
                r#"<image x="76" y="214" width="248" height="230" xlink:href="data:image/png;base64,{data}"/>"#
            );
        } else {
            c.center(370, 96, INK, &label(glyph));
        }
        c.pill(462, PAPER);
        c.center(
            505,
            42,
            INK,
            &counted(*count, crate::tr!(WrappedUse), crate::tr!(WrappedUses)),
        );
    } else {
        c.center(355, 30, INK, crate::tr!(WrappedNoEmoji));
    }
    c
}

fn portrait(stats: &Wrapped) -> Card {
    let mut c = Card::new(5, "#261338", PAPER);
    let (title, time) = personality(stats);
    c.path(
        "#ffdf80",
        "M112 87 A91 91 0 1 0 241 200 A105 105 0 0 1 112 87",
    );
    c.path(PAPER, "M310 81l6 21 19 6-19 6-6 21-6-21-19-6 19-6Z");
    c.path(
        LILAC,
        "M107 158 Q153 197 200 177 Q247 197 293 158 L293 285 A93 93 0 0 1 107 285Z",
    );
    c.path(
        PAPER,
        "M200 241a43 43 0 1 1-86 0a43 43 0 1 1 86 0m86 0a43 43 0 1 1-86 0a43 43 0 1 1 86 0",
    );
    c.path(
        INK,
        "M132 234q25 26 50 0q-25 48-50 0M218 234q25 26 50 0q-25 48-50 0",
    );
    c.path("#ffb946", "M182 272l18 22 18-22Z");
    c.ribbon("#8c57bb", "M55 376Q185 421 345 362");
    c.center(478, 68, PAPER, title);
    c.pill(510, LILAC);
    c.center(547, 24, INK, &time);
    c
}

fn recap(stats: &Wrapped) -> Card {
    let mut c = Card::new(7, LILAC, INK);
    c.ribbon(INK, "M-12 132C90 16 148 202 206 106S326 156 415 81");
    c.center(224, 68, INK, &crate::tr!(wrapped_my_year, stats.year));
    let days = stats.streak.as_ref().map_or(0, |pair| pair.1);
    for (y, value) in [
        (
            266,
            counted(
                stats.sent + stats.received,
                crate::tr!(WrappedMessage),
                crate::tr!(WrappedMessages),
            ),
        ),
        (344, crate::tr!(wrapped_streak, days)),
        (422, personality(stats).0.to_owned()),
    ] {
        c.pill(y, PAPER);
        c.center(y + 40, 33, INK, &value);
    }
    c.ribbon(INK, "M-10 532C113 641 104 462 215 550S352 504 410 567");
    c
}

#[cfg(not(target_family = "wasm"))]
fn needs_fallback(stats: &Wrapped) -> bool {
    let top = stats.top.iter().any(|(name, _)| !name.is_ascii());
    top || stats.streak.as_ref().is_some_and(|(s, _)| !s.is_ascii())
}

pub(super) fn render(stats: &Wrapped) -> Option<Vec<Vec<u8>>> {
    let mut options = usvg::Options::default();
    let font = include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf");
    options.fontdb_mut().load_font_data(font.to_vec());
    #[cfg(not(target_family = "wasm"))]
    if needs_fallback(stats) {
        load_system_fonts(options.fontdb_mut());
    }
    let mut intro = Card::new(0, "#231863", PAPER);
    intro.ribbon(LILAC, "M-9 165C115 20 288 210 241 149S361 86 411 135");
    intro.ribbon(MINT, "M-9 110Q93 171 187 126T416 166");
    intro.center(284, 92, PAPER, &number(stats.sent + stats.received));
    let messages = if stats.sent + stats.received == 1 {
        "message"
    } else {
        "messages"
    };
    intro.center(340, 60, PAPER, messages);
    intro.center(407, 30, MINT, &crate::tr!(wrapped_sent, number(stats.sent)));
    intro.center(
        451,
        30,
        LILAC,
        &crate::tr!(wrapped_received, number(stats.received)),
    );
    intro.ribbon(MINT, "M-15 486Q179 596 263 519T421 497");
    intro.center(578, 25, PAPER, &stats.year.to_string());

    let mut top = Card::new(1, MINT, INK);
    top.center(147, 64, INK, crate::tr!(WrappedTopChats));
    for (i, (name, count)) in stats.top.iter().take(5).enumerate() {
        let y = 183 + i * 74;
        top.pill(y, INK);
        top.text(50, y + 37, 21, MINT, &(i + 1).to_string());
        top.name(&options, (164, y + 37), 18, PAPER, &label(name));
        top.text(317, y + 37, 18, MINT, &number(*count));
    }
    top.ribbon(
        INK,
        "M-15 574Q22 541 55 574T125 574T195 574T265 574T335 574T405 574",
    );

    let mut streak = Card::new(3, "#ffda42", INK);
    streak.path(
        "#f44123",
        "M85 376Q-20 280 103 131Q102 215 156 166L202 63Q291 122 274 215L326 150Q415 351 301 389Z",
    );
    streak.path(
        PAPER,
        "M60 293L106 265L80 202L146 218L181 158L222 212L300 180L294 244L359 290L301 323L320 389L241 374L200 422L148 374L66 394L101 329Z",
    );
    if let Some((name, days)) = &stats.streak {
        streak.center(292, 88, INK, &days.to_string());
        streak.center(
            345,
            52,
            INK,
            if *days == 1 {
                crate::tr!(WrappedOneDay)
            } else {
                crate::tr!(WrappedDays)
            },
        );
        streak.center(474, 39, INK, crate::tr!(WrappedStreak));
        let with = crate::tr!(wrapped_with, label(name));
        streak.name(&options, (200, 526), fitting(31, &with), INK, &with);
    }

    let mut busy = Card::new(4, "#164ccd", PAPER);
    busy.pill(94, "#ff5143");
    busy.path(PAPER, "M24 144H376V349H24Z");
    if let Some((day, count)) = stats.busiest.filter(|pair| pair.1 > 0) {
        let date = NaiveDate::from_yo_opt(stats.year, day as u32 + 1)?;
        busy.center(250, 118, INK, &date.day().to_string());
        busy.center(
            319,
            68,
            INK,
            &crate::utils::month(date.month0(), true).to_uppercase(),
        );
        busy.center(438, 56, PAPER, crate::tr!(WrappedBusiest));
        busy.pill(468, "#ffdb63");
        busy.center(509, 36, INK, &crate::tr!(wrapped_sent, number(count)));
    } else {
        busy.center(250, 28, INK, crate::tr!(WrappedNoneSent));
        busy.center(438, 48, PAPER, crate::tr!(WrappedBusiest));
    }
    [
        intro,
        top,
        favorite(stats),
        streak,
        busy,
        portrait(stats),
        calendar(stats),
        recap(stats),
    ]
    .into_iter()
    .map(|card| card.png(&options))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_includes_the_entire_last_minute_in_local_time() {
        let period = Wrapped::period(2026);
        let last = NaiveDate::from_ymd_opt(2026, 12, 23)
            .unwrap()
            .and_hms_milli_opt(23, 59, 59, 999)
            .unwrap();
        assert!(period.contains(&last.date()));
        let midnight = last + chrono::Duration::milliseconds(1);
        assert!(!period.contains(&midnight.date()));
        assert!(period.contains(&period.start));
        assert!(!period.contains(&period.start.pred_opt().unwrap()));
    }

    #[test]
    fn season_spans_the_new_year() {
        let season = |y, m, d| Wrapped::season(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        assert_eq!(season(2026, 12, 23), None);
        assert_eq!(season(2026, 12, 24), Some(2026));
        assert_eq!(season(2027, 1, 7), Some(2026));
        assert_eq!(season(2027, 1, 8), None);
    }

    /// Hindi is written with marks that sit beside their letter, and drawing
    /// them on top of each other made names unreadable. Says nothing on a
    /// computer without a font for it.
    #[test]
    fn letters_of_one_syllable_do_not_lie_on_top_of_each_other() {
        let width = |text: &str| {
            let mut options = usvg::Options::default();
            options.fontdb_mut().load_system_fonts();
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="60"><text y="40" font-size="30">{text}</text></svg>"#
            );
            let tree = usvg::Tree::from_str(&svg, &options).unwrap();
            tree.root().abs_bounding_box().width()
        };
        let (syllable, letter) = (width("रि"), width("र"));
        if letter > 1.0 {
            assert!(syllable > letter * 1.2, "{syllable} beside {letter}");
        }
    }

    /// "with सिंह" was drawn as "with संहि".
    #[test]
    fn a_hindi_name_after_latin_words_keeps_its_letters_in_order() {
        let options = usvg::Options::default();
        let mut card = Card::blank(PAPER);
        card.name(&options, (200, 40), 30, INK, "with Raj सिंह & Co");
        assert!(card.0.contains(">with Raj</text>"));
        assert!(card.0.contains(">सिंह & Co</text>"));
        for whole in ["with Raj", "सिंह Raj"] {
            let mut card = Card::blank(PAPER);
            card.name(&options, (200, 40), 30, INK, whole);
            assert!(card.0.contains(&format!(">{whole}</text>")));
        }
    }

    #[test]
    fn one_of_something_is_not_plural() {
        assert_eq!(counted(1, "use", "uses"), "1 use");
        assert_eq!(
            counted(1200, "active day", "active days"),
            "1,200 active days"
        );
    }

    #[test]
    fn eight_cards_and_no_contact_names_in_export() {
        let stats = Wrapped {
            year: 2024,
            days: vec![1; 358],
            sent: 421,
            received: 1500,
            emoji: Some(("😂".into(), 15)),
            top: vec![("Mira & <friends>".into(), 42)],
            streak: Some(("Mira".into(), 12)),
            busiest: Some((357, 30)),
            ..Default::default()
        };
        assert!(!recap(&stats).0.contains("Mira"));
        let images = render(&stats).unwrap();
        assert_eq!(images.len(), 8);
        for bytes in images {
            assert!(bytes.starts_with(b"\x89PNG"));
        }
    }
}
