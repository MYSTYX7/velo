use super::*;
use crate::components::{jid_user, member_label};
use gpui_component::input::{InlineToken, InputContent};
use std::collections::HashMap;
use std::ops::Range;
use velo_core::{GroupMember, GroupRoster, MentionedText, OutgoingMentions, literal_name};

/// The most people the picker lists at once. It draws every row it holds, and
/// a community can have thousands of members.
const MAX_MATCHES: usize = 50;
/// The most rows its height shows, a cut one at either end included.
const ROWS_IN_SIGHT: usize = 7;

gpui::actions!(velo, [NextMention, PreviousMention, AcceptMention]);

pub(super) fn init_bindings(cx: &mut App) {
    let context = Some("MentionPicker > Input");
    cx.bind_keys([
        gpui::KeyBinding::new("down", NextMention, context),
        gpui::KeyBinding::new("up", PreviousMention, context),
        // The field would indent with it.
        gpui::KeyBinding::new("tab", AcceptMention, context),
    ]);
}

#[derive(Default)]
pub(super) struct Picker {
    group: Option<String>,
    members: Vec<GroupMember>,
    matches: Vec<InlineToken>,
    /// What was typed to find them, and where its `@` is.
    query: String,
    start: usize,
    selected: usize,
    scroll: gpui::ScrollHandle,
    /// The people in sight, as the app last heard, and the avatar cache keys
    /// it answered with.
    in_sight: Vec<String>,
    pictures: HashMap<String, String>,
}

impl Picker {
    pub(super) fn visible(&self) -> bool {
        !self.matches.is_empty()
    }

    fn people_in_sight(&self) -> Vec<String> {
        self.matches
            .iter()
            .skip(self.scroll.top_item())
            .take(ROWS_IN_SIGHT)
            .map(|token| token.id().as_str())
            .filter(|id| *id != "@all")
            .map(str::to_owned)
            .collect()
    }

    fn can_mention_all(&self) -> bool {
        self.group.is_some()
            && (self.members.len() <= 32 || self.members.iter().any(|m| m.is_self && m.is_admin))
    }

    fn allows(&self, id: &str) -> bool {
        if id == "@all" {
            self.can_mention_all()
        } else {
            self.group.is_some() && self.members.iter().any(|m| !m.is_self && m.jid == id)
        }
    }

    fn search(&self, query: &str) -> Vec<InlineToken> {
        let query = query.to_lowercase();
        // A number is typed with whatever spacing its owner likes.
        let compact: String = query.split_whitespace().collect();
        let mut matches = Vec::new();
        let everyone = crate::tr!(MentionEveryone).to_lowercase();
        let everyone = (self.can_mention_all()
            && ("all".starts_with(&query) || everyone.starts_with(&query)))
        .then(|| InlineToken::new("@all", "@all"));
        // Everybody is told only when it was asked for in full. Anything
        // shorter offers people first.
        let (first, last) = if query == "all" {
            (everyone, None)
        } else {
            (None, everyone)
        };
        matches.extend(first);
        // Names that start with what was typed come first: "@an" is far more
        // often Ana than Johanna.
        let mut people: Vec<_> = self
            .members
            .iter()
            .filter(|m| !m.is_self)
            .filter_map(|member| {
                let name = member_label(member);
                let lower = name.to_lowercase();
                let rank = if lower.starts_with(&query) {
                    0
                } else if lower.split_whitespace().any(|w| w.starts_with(&query)) {
                    1
                } else if lower.contains(&query)
                    || (!compact.is_empty()
                        && velo_core::is_phone_label(&name)
                        && name.contains(&compact))
                {
                    2
                } else {
                    return None;
                };
                Some((rank, lower, member.jid.clone(), name))
            })
            .collect();
        people.sort();
        matches.extend(
            people
                .into_iter()
                .take(MAX_MATCHES)
                .map(|(_, _, jid, name)| InlineToken::new(jid, format!("@{name}"))),
        );
        matches.extend(last);
        matches
    }

    /// The message as its own bubble shows it until the store answers: the
    /// names as they will read then, and where they are.
    fn shown(&self, content: &InputContent, text: &str) -> MentionedText {
        let mut shown = String::with_capacity(text.len());
        let mut mentions = Vec::new();
        let mut rest = 0;
        // A quick reply went out in place of what was typed.
        let typed = text == content.text().as_str();
        for span in content.tokens().iter().filter(|_| typed) {
            if !self.allows(span.token().id().as_str()) {
                continue;
            }
            let range = span.range();
            shown.push_str(&text[rest..range.start]);
            let start = shown.len();
            shown.push_str(&literal_name(&text[range.start..range.end]));
            mentions.push(start..shown.len());
            rest = range.end;
        }
        shown.push_str(&text[rest..]);
        MentionedText {
            text: shown,
            mentions: Some(mentions),
        }
    }

    fn encode(&self, content: &InputContent, text: &mut String) -> OutgoingMentions {
        let mut targets = OutgoingMentions::default();
        if text.as_str() != content.text().as_str() {
            return targets;
        }
        for span in content.tokens().iter().rev() {
            let id = span.token().id().as_str();
            if !self.allows(id) {
                continue;
            }
            if id == "@all" {
                targets.everyone = true;
            } else {
                text.replace_range(span.range(), &format!("@{}", jid_user(id)));
                if !targets.members.iter().any(|jid| jid == id) {
                    targets.members.push(id.to_owned());
                }
            }
        }
        targets
    }
}

/// The part of a name that was typed, which is where [`Picker::search`] found
/// it: at the start of the name or of a word before anywhere else.
fn typed_part(name: &str, query: &str) -> Option<Range<usize>> {
    let query: Vec<char> = query.to_lowercase().chars().collect();
    if query.is_empty() {
        return None;
    }
    let found = |start: usize| {
        let mut wanted = query.iter().peekable();
        for (at, c) in name[start..].char_indices() {
            if wanted.peek().is_none() {
                return Some(start..start + at);
            }
            for lower in c.to_lowercase() {
                if wanted.next().is_some_and(|wanted| *wanted != lower) {
                    return None;
                }
            }
        }
        wanted.peek().is_none().then_some(start..name.len())
    };
    let starts = |words: bool| {
        name.char_indices()
            .map(|(at, _)| at)
            .filter(move |&at| !words || at == 0 || name[..at].ends_with(char::is_whitespace))
    };
    starts(true)
        .find_map(found)
        .or_else(|| starts(false).find_map(found))
}

fn trigger(text: &str, cursor: usize) -> Option<Range<usize>> {
    let prefix = text.get(..cursor)?;
    let start = prefix.rfind('@')?;
    if prefix[..start].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '@'))
        // Spaces stay part of the query, so a full name can be typed out.
        // Nobody being called that is what closes the picker.
        || prefix[start + 1..].contains('\n')
        || prefix[start + 1..].starts_with(' ')
    {
        return None;
    }
    Some(start..cursor)
}

impl InputAreaView {
    pub(crate) fn set_mention_group(
        &mut self,
        group: Option<&str>,
        roster: Option<&GroupRoster>,
        cx: &mut Context<Self>,
    ) {
        let members = group
            .and(roster)
            .map_or(&[][..], |roster| roster.members.as_slice());
        if self.mentions.group.as_deref() != group || self.mentions.members != members {
            self.dismiss_mentions(cx);
            self.mentions.group = group.map(str::to_owned);
            self.mentions.members = members.to_vec();
        }
    }

    /// Whose pictures the open list needs.
    pub(crate) fn mentions_in_sight(&self) -> &[String] {
        &self.mentions.in_sight
    }

    pub(crate) fn set_mention_pictures(
        &mut self,
        pictures: HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        if self.mentions.pictures != pictures {
            self.mentions.pictures = pictures;
            cx.notify();
        }
    }

    pub(super) fn dismiss_mentions(&mut self, cx: &mut Context<Self>) {
        if self.mentions.visible() {
            self.mentions.matches.clear();
            self.mentions.in_sight.clear();
            cx.notify();
        }
    }

    fn mention_range(&self, cx: &App) -> Option<Range<usize>> {
        let field = self.input.read(cx);
        if self.editing || self.mentions.group.is_none() || !field.selected_range().is_empty() {
            return None;
        }
        let range = trigger(&field.text().to_string(), field.cursor())?;
        if field
            .tokens()
            .iter()
            .any(|s| s.range().contains(&range.start))
        {
            return None;
        }
        Some(range)
    }

    pub(super) fn refresh_mentions(&mut self, cx: &mut Context<Self>) {
        let Some(range) = self.mention_range(cx) else {
            self.dismiss_mentions(cx);
            return;
        };
        let text = self.input.read(cx).text().to_string();
        let query = &text[range.start + 1..range.end];
        self.mentions.matches = self.mentions.search(query);
        self.mentions.query = query.to_owned();
        self.mentions.start = range.start;
        self.mentions.selected = 0;
        self.mentions.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn move_mention(&mut self, forward: bool, cx: &mut Context<Self>) {
        let picker = &mut self.mentions;
        let len = picker.matches.len();
        if len == 0 {
            return;
        }
        let step = if forward { 1 } else { len - 1 };
        picker.selected = (picker.selected + step) % len;
        picker.scroll.scroll_to_item(picker.selected);
        cx.notify();
    }

    pub(super) fn accept_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_mention(self.mentions.selected, window, cx);
    }

    fn pick_mention(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.mentions.matches.get(index).cloned();
        self.dismiss_mentions(cx);
        let (Some(token), Some(range)) = (token, self.mention_range(cx)) else {
            return;
        };
        self.input.update(cx, |field, cx| {
            if field
                .replace_range_with_token(range, token, window, cx)
                .is_ok()
            {
                field.replace_text_in_range(None, " ", window, cx);
            }
        });
        window.focus(&self.focus_handle(cx), cx);
    }

    pub(super) fn shown_mentions(&self, text: &str, cx: &App) -> MentionedText {
        self.mentions.shown(&self.input.read(cx).content(), text)
    }

    pub(super) fn encode_mentions(&self, text: &mut String, cx: &App) -> OutgoingMentions {
        self.mentions.encode(&self.input.read(cx).content(), text)
    }

    pub(super) fn with_mention_picker(
        &self,
        el: gpui::Div,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let in_sight = self.mentions.people_in_sight();
        if in_sight != self.mentions.in_sight {
            let entity = cx.entity();
            cx.defer(move |cx| {
                entity.update(cx, |view, cx| {
                    view.mentions.in_sight = in_sight;
                    cx.emit(InputAreaEvent::MentionsInSight);
                });
            });
        }
        let hover = cx.theme().secondary;
        let primary = cx.theme().primary;
        let face = metrics.dense(34.);
        let rows = self.mentions.matches.iter().enumerate().map(|(i, token)| {
            let entity = cx.entity();
            let everyone = token.id().as_str() == "@all";
            let chosen = i == self.mentions.selected;
            let (picture, name) = if everyone {
                let picture = div()
                    .size(face)
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(primary.opacity(0.18))
                    .text_color(primary)
                    .child(
                        gpui_component::Icon::new(crate::components::ProductIcon::Users)
                            .size(metrics.icon_small()),
                    );
                let name = div().child(crate::tr!(MentionEveryone));
                (picture.into_any_element(), name)
            } else {
                let picture =
                    crate::components::Avatar::new(token.id().clone(), token.label(), face)
                        .picture(
                            self.mentions.pictures.get(token.id().as_str()).cloned(),
                            None,
                        )
                        .on(cx.theme().popover);
                let label = token.label().as_str();
                let name = label.strip_prefix('@').unwrap_or(label).to_owned();
                let typed = typed_part(&name, &self.mentions.query).map(|part| {
                    let colour = gpui::HighlightStyle {
                        color: Some(primary),
                        ..Default::default()
                    };
                    (part, colour)
                });
                let name = div().child(gpui::StyledText::new(name).with_highlights(typed));
                (picture.into_any_element(), name)
            };
            div()
                .id(("mention", i))
                .flex()
                .items_center()
                .gap(metrics.space_lg())
                .flex_shrink_0()
                .h(metrics.avatar_row())
                .pl(metrics.space_sm())
                .pr(metrics.space_md())
                .rounded(metrics.scaled(18.))
                .cursor_pointer()
                .when(chosen, |row| row.bg(hover))
                .hover(move |row| row.bg(hover))
                .child(picture)
                .child(
                    name.flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::MEDIUM),
                )
                .children(chosen.then(|| Self::tab_key(metrics, cx)))
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    entity.update(cx, |view, cx| view.pick_mention(i, window, cx));
                })
        });
        let list = div()
            .w(metrics.scaled(240.))
            .max_w_full()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(metrics.scaled(24.))
            .shadow_lg()
            .p(metrics.space_sm())
            .occlude()
            .child(
                div()
                    .id("group-mentions")
                    .flex()
                    .flex_col()
                    // Five and a part of the next, which says there are more.
                    .max_h(metrics.avatar_row() * 5.45)
                    .track_scroll(&self.mentions.scroll)
                    .overflow_y_scroll()
                    .children(rows),
            );
        let popup = self.above_typed(self.mentions.start, metrics.space_xxl(), list, metrics, cx);
        let entity = cx.entity();
        el.relative()
            .child(popup)
            .on_action(cx.listener(|view, _: &NextMention, _, cx| {
                view.move_mention(true, cx);
            }))
            .on_action(cx.listener(|view, _: &PreviousMention, _, cx| {
                view.move_mention(false, cx);
            }))
            .on_action(cx.listener(|view, _: &AcceptMention, window, cx| {
                view.accept_mention(window, cx);
            }))
            .capture_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                if event.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                entity.update(cx, |view, cx| {
                    if !view.mentions.visible() {
                        return;
                    }
                    match key {
                        "escape" => view.dismiss_mentions(cx),
                        "left" | "right" | "home" | "end" => {
                            view.dismiss_mentions(cx);
                            return;
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(size: usize) -> Picker {
        Picker {
            group: Some("123@g.us".into()),
            members: (0..size)
                .map(|i| GroupMember {
                    jid: format!("{i}@lid"),
                    name: Some(format!("Yug {i}")),
                    phone: None,
                    is_self: i == 0,
                    is_admin: false,
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn trigger_uses_the_cursor_and_ignores_email() {
        assert_eq!(trigger("hi @yu later", 6), Some(3..6));
        assert_eq!(trigger("🙂 @", 6), Some(5..6));
        assert_eq!(trigger("a@b", 3), None);
        assert_eq!(trigger("@yu ", 4), Some(0..4));
        assert_eq!(trigger("@ yu", 4), None);
        assert_eq!(trigger("@yu\nhi", 6), None);
    }

    #[test]
    fn filters_members_and_checks_the_admin_boundary() {
        let mut picker = group(32);
        assert_eq!(picker.search("yU").len(), 31);
        assert!(picker.search("yug ").len() == 31);
        assert!(picker.search("hello ").is_empty());
        assert_eq!(picker.search("all").len(), 1);
        picker = group(33);
        assert!(picker.search("all").is_empty());
        assert!(!picker.allows("@all"));
        picker.members[0].is_admin = true;
        assert!(picker.allows("@all"));
        assert_eq!(picker.search("all").len(), 1);
    }

    #[test]
    fn everybody_comes_last_until_asked_for() {
        let picker = group(3);
        let ids = |query| -> Vec<String> {
            let found = picker.search(query);
            found.iter().map(|t| t.id().as_str().to_owned()).collect()
        };
        assert_eq!(ids(""), ["1@lid", "2@lid", "@all"]);
        assert_eq!(ids("all"), ["@all"]);
        assert_eq!(ids("every"), ["@all"]);
    }

    #[test]
    fn the_typed_part_of_a_name_is_marked() {
        assert_eq!(typed_part("Mira", "mi"), Some(0..2));
        assert_eq!(typed_part("Ana Silva", "si"), Some(4..6));
        assert_eq!(typed_part("Johanna Ana", "ana"), Some(8..11));
        assert_eq!(typed_part("Johanna", "an"), Some(3..5));
        assert_eq!(typed_part("Élise", "él"), Some(0..3));
        assert_eq!(typed_part("Mira", ""), None);
        assert_eq!(typed_part("Mira", "mirabel"), None);
    }

    #[test]
    fn the_sent_bubble_knows_where_its_tags_are() {
        let picker = group(3);
        let text = "🙂 @Ana _Lima_ and @Ana, @noon @all";
        let at = |tag: &str| {
            let start = text.find(tag).unwrap();
            start..start + tag.len()
        };
        let content = InputContent::new(text)
            .with_token(at("@Ana _Lima_"), InlineToken::new("1@lid", "@Ana _Lima_"))
            .unwrap()
            .with_token(at("@all"), InlineToken::new("@all", "@all"))
            .unwrap();
        let shown = picker.shown(&content, text);
        assert_eq!(shown.text, "🙂 @Ana ＿Lima＿ and @Ana, @noon @all");
        let tags: Vec<_> = shown
            .mentions
            .iter()
            .flatten()
            .map(|span| &shown.text[span.clone()])
            .collect();
        assert_eq!(tags, ["@Ana ＿Lima＿", "@all"]);

        let replaced = picker.shown(&content, "On my way @noon");
        assert_eq!(replaced.text, "On my way @noon");
        assert_eq!(replaced.mentions, Some(Vec::new()));
    }

    #[test]
    fn only_selected_tokens_notify_even_with_identical_display_names() {
        let mut picker = group(3);
        let mut text = String::from("@Yu @Yu @Yu @all");
        let content = InputContent::new(text.clone())
            .with_token(0..3, InlineToken::new("1@lid", "@Yu"))
            .unwrap()
            .with_token(4..7, InlineToken::new("2@lid", "@Yu"))
            .unwrap()
            .with_token(12..16, InlineToken::new("@all", "@all"))
            .unwrap();
        let targets = picker.encode(&content, &mut text);
        assert_eq!(text, "@1 @2 @Yu @all");
        assert!(targets.everyone);
        assert_eq!(targets.members.len(), 2);
        picker.members.pop();
        let mut text = content.text().to_string();
        assert_eq!(picker.encode(&content, &mut text).members, ["1@lid"]);
        assert_eq!(text, "@1 @Yu @Yu @all");
    }
}
