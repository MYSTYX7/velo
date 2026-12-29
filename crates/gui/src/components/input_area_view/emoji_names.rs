//! Emoji by name: `:laugh` offers the emoji for it in a small bar.
use super::*;
use crate::components::{emoji_art, emoji_grid};
use std::ops::Range;

/// The most emoji a name offers.
const MOST: usize = 24;
/// How many of them the bar shows at once.
const IN_SIGHT: usize = 5;
/// The letters it takes before the bar opens. `:D` and `:p` stay as they are.
const LETTERS: usize = 2;

gpui::actions!(velo, [NextEmoji, PreviousEmoji, AcceptEmoji]);

pub(super) fn init_bindings(cx: &mut App) {
    let context = Some("EmojiNames > Input");
    cx.bind_keys([
        gpui::KeyBinding::new("right", NextEmoji, context),
        gpui::KeyBinding::new("left", PreviousEmoji, context),
        // The field would indent with it.
        gpui::KeyBinding::new("tab", AcceptEmoji, context),
    ]);
}

#[derive(Default)]
pub(super) struct Picker {
    /// Places in the catalog.
    matches: Vec<usize>,
    selected: usize,
    /// The first one in sight.
    first: usize,
    /// Where the `:` is.
    start: usize,
    /// What the wheel has turned since the bar last moved.
    turned: f32,
}

impl Picker {
    pub(super) fn visible(&self) -> bool {
        !self.matches.is_empty()
    }

    fn last_first(&self) -> usize {
        self.matches.len().saturating_sub(IN_SIGHT)
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        // One more stays in sight on either side, so the edge that fades is
        // never the chosen one.
        self.first = self
            .first
            .clamp(
                (index + 2).saturating_sub(IN_SIGHT),
                index.saturating_sub(1),
            )
            .min(self.last_first());
    }

    fn step(&mut self, forward: bool) {
        let len = self.matches.len();
        if len > 0 {
            let step = if forward { 1 } else { len - 1 };
            self.select((self.selected + step) % len);
        }
    }

    /// Move the bar. The chosen one stays among those in sight.
    fn scroll(&mut self, by: isize) {
        self.first = self.first.saturating_add_signed(by).min(self.last_first());
        let from = self.first + usize::from(self.first > 0);
        let to = self.first + IN_SIGHT - 1 - usize::from(self.first < self.last_first());
        self.selected = self
            .selected
            .clamp(from, to)
            .min(self.matches.len().saturating_sub(1));
    }
}

/// The `:name` that ends at the cursor. A time, a link and a face are none:
/// the `:` has to start a word, and letters have to follow it.
fn trigger(text: &str, cursor: usize) -> Option<Range<usize>> {
    let prefix = text.get(..cursor)?;
    let start = prefix.rfind(':')?;
    let name = &prefix[start + 1..];
    let opens = prefix[..start]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"') || c as u32 >= 0x2190);
    // Marks belong to the letter before them in Hindi, and are not letters.
    let named = name.starts_with(char::is_alphabetic)
        && !name.contains(|c: char| {
            c.is_whitespace() || (c.is_ascii_punctuation() && !"_-".contains(c))
        });
    (opens && named && name.chars().count() >= LETTERS).then_some(start..cursor)
}

impl InputAreaView {
    pub(super) fn dismiss_emoji_names(&mut self, cx: &mut Context<Self>) {
        if self.emoji_names.visible() {
            self.emoji_names.matches.clear();
            cx.notify();
        }
    }

    fn emoji_name_range(&self, cx: &App) -> Option<Range<usize>> {
        let field = self.input.read(cx);
        if self.mentions.visible() || self.dictating() || !field.selected_range().is_empty() {
            return None;
        }
        trigger(&field.text().to_string(), field.cursor())
    }

    pub(super) fn refresh_emoji_names(&mut self, cx: &mut Context<Self>) {
        let Some(range) = self.emoji_name_range(cx) else {
            self.dismiss_emoji_names(cx);
            return;
        };
        let text = self.input.read(cx).text().to_string();
        let matches = emoji_grid::by_name(&text[range.start + 1..range.end], MOST);
        self.emoji_names = Picker {
            matches,
            start: range.start,
            ..Default::default()
        };
        cx.notify();
    }

    pub(super) fn accept_emoji_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_emoji_name(self.emoji_names.selected, window, cx);
    }

    fn pick_emoji_name(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let glyph = self.emoji_names.matches.get(index).copied();
        self.dismiss_emoji_names(cx);
        let (Some(glyph), Some(range)) = (
            glyph.and_then(emoji_grid::glyph_at),
            self.emoji_name_range(cx),
        ) else {
            return;
        };
        self.input.update(cx, |field, cx| {
            let text = field.text().to_string();
            // The field takes its ranges as the system does, in UTF-16.
            let units = |to: usize| text[..to].encode_utf16().count();
            let range = units(range.start)..units(range.end);
            field.replace_text_in_range(Some(range), glyph, window, cx);
        });
        emoji_grid::record(glyph);
        window.focus(&self.focus_handle(cx), cx);
    }

    pub(super) fn with_emoji_names(
        &self,
        el: gpui::Div,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let picker = &self.emoji_names;
        let cell = metrics.scaled(38.);
        let high = metrics.scaled(36.);
        let ground = cx.theme().popover;
        let chosen = cx.theme().foreground.opacity(0.13);
        let hover = cx.theme().foreground.opacity(0.07);
        let shown = picker.matches.len().min(IN_SIGHT);
        let (more_before, more_after) = (picker.first > 0, picker.first < picker.last_first());
        let cells = picker
            .matches
            .iter()
            .enumerate()
            .skip(picker.first)
            .take(IN_SIGHT)
            .map(|(i, &glyph)| {
                div()
                    .id(("emoji-name", i))
                    .flex_none()
                    .w(cell)
                    .h(high)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(high / 2.)
                    .cursor_pointer()
                    .map(|el| {
                        if i == picker.selected {
                            el.bg(chosen)
                        } else {
                            el.hover(move |el| el.bg(hover))
                        }
                    })
                    .child(emoji_art::glyph(glyph, metrics.scaled(23.)))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            view.pick_emoji_name(i, window, cx);
                        }),
                    )
            });
        // The one at the edge fades where there are more behind it.
        let fade = |angle: f32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(cell)
                .bg(gpui::linear_gradient(
                    angle,
                    gpui::linear_color_stop(ground.opacity(0.), 0.),
                    gpui::linear_color_stop(ground.opacity(0.85), 1.),
                ))
        };
        let arrow = |id: &'static str, icon, by: isize| {
            div()
                .id(id)
                .flex_none()
                .w(metrics.scaled(22.))
                .h(high)
                .flex()
                .items_center()
                .justify_center()
                .rounded(metrics.radius_sm())
                .cursor_pointer()
                .text_color(cx.theme().muted_foreground)
                .hover(move |el| el.bg(hover))
                .child(gpui_component::Icon::new(icon).size(metrics.icon_small()))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        view.emoji_names.scroll(by);
                        cx.notify();
                    }),
                )
        };
        let bar = div()
            .id("emoji-names")
            .flex()
            .items_center()
            .gap(metrics.space_xxs())
            .p(metrics.scaled(5.))
            .pr(metrics.space_md())
            .bg(ground)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(metrics.scaled(24.))
            .shadow_lg()
            .occlude()
            .children(more_before.then(|| arrow("emoji-names-back", IconName::ChevronLeft, -3)))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .flex()
                    .w(cell * shown as f32)
                    .children(cells)
                    .children(more_before.then(|| fade(270.).left_0()))
                    .children(more_after.then(|| fade(90.).right_0())),
            )
            .children(more_after.then(|| arrow("emoji-names-on", IconName::ChevronRight, 3)))
            .child(Self::tab_key(metrics, cx))
            .on_scroll(cx.listener(move |view, event: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                let turned = event.delta.pixel_delta(cell);
                let turned = if turned.x.abs() > turned.y.abs() {
                    turned.x
                } else {
                    turned.y
                };
                let picker = &mut view.emoji_names;
                picker.turned -= turned / cell;
                let by = picker.turned.trunc();
                if by != 0. {
                    picker.turned -= by;
                    picker.scroll(by as isize);
                    cx.notify();
                }
            }));
        let popup = self.above_typed(picker.start, metrics.scaled(18.), bar, metrics, cx);
        let entity = cx.entity();
        el.relative()
            .child(popup)
            .on_action(cx.listener(|view, _: &NextEmoji, _, cx| {
                view.emoji_names.step(true);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &PreviousEmoji, _, cx| {
                view.emoji_names.step(false);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &AcceptEmoji, window, cx| {
                view.accept_emoji_name(window, cx);
            }))
            .capture_key_down(move |event, window, cx| {
                if event.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                let key = event.keystroke.key.as_str();
                entity.update(cx, |view, cx| match key {
                    "escape" if view.emoji_names.visible() => {
                        view.dismiss_emoji_names(cx);
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                    "home" | "end" | "up" | "down" => view.dismiss_emoji_names(cx),
                    _ => {}
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_after_a_colon_opens_the_bar() {
        assert_eq!(trigger("so good :laugh", 14), Some(8..14));
        assert_eq!(trigger(":la later", 3), Some(0..3));
        assert_eq!(trigger("(:heart", 7), Some(1..7));
        assert_eq!(trigger("😂:joy", 8), Some(4..8));
        assert_eq!(trigger(":thumbs_up", 10), Some(0..10));
        assert_eq!(trigger("तुम :हंसी", "तुम :हंसी".len()), Some(10..23));
        for text in [
            ":",
            ":l",
            ":D",
            ":)",
            ":-)",
            ":'(",
            "at 10:30",
            "https://velo",
            "note:this",
            ":la la",
            ":la\nla",
            ":30",
            "::",
            ":la:",
        ] {
            assert_eq!(trigger(text, text.len()), None, "{text}");
        }
    }

    fn bar(len: usize) -> Picker {
        Picker {
            matches: (0..len).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_chosen_one_is_never_at_an_edge_with_more_behind_it() {
        for len in 1..12 {
            let mut bar = bar(len);
            for turn in 0..len * 5 {
                bar.step(turn < len * 3);
                let (at, last) = (bar.selected, len - 1);
                assert!(at >= bar.first && at < bar.first + IN_SIGHT);
                assert!(at > bar.first || bar.first == 0);
                assert!(at + 1 < bar.first + IN_SIGHT || at == last);
                assert!(bar.first <= bar.last_first());
            }
        }
    }

    #[test]
    fn scrolling_stops_at_the_ends_and_takes_the_choice_along() {
        let mut names = bar(8);
        names.scroll(2);
        assert_eq!((names.first, names.selected), (2, 3));
        names.scroll(9);
        assert_eq!((names.first, names.selected), (3, 4));
        names.scroll(-9);
        assert_eq!((names.first, names.selected), (0, 3));
        let mut few = bar(2);
        few.scroll(3);
        assert_eq!((few.first, few.selected), (0, 0));
    }
}
