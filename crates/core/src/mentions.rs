//! Inline `@`-mentions in message text.
//!
//! The wire carries a mention as `@` plus the address's user part, beside the
//! full JID in the message's mention list. A phone draws the contact's name
//! there; the raw digits are an internal address, meaningless for a LID and
//! noise for a phone number. This is the mechanical half of that: replace the
//! tokens, given the names. Who a JID resolves to — address book, push name,
//! or the number — is the session's answer, which is why this takes names
//! rather than JIDs.

use std::ops::Range;

/// Message text as people read it, and where the tags in it are.
///
/// A name can hold spaces, punctuation or an `@` of its own, so where a tag
/// ends cannot be read back off the finished text. It is written down when the
/// name goes in instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionedText {
    pub text: String,
    /// Byte ranges into `text`, each from its `@` to the end of the name, in
    /// order. `None` when nothing says whether the text tags anybody.
    pub mentions: Option<Vec<Range<usize>>>,
}

/// Targets explicitly selected in the group composer.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OutgoingMentions {
    pub members: Vec<String>,
    pub everyone: bool,
}

impl OutgoingMentions {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.members.is_empty() && !self.everyone
    }
}

/// Why a group message is addressed to this account in particular.
///
/// A message can be both; the mention is the one that is kept, because it is
/// the more deliberate of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForMe {
    /// It tags this account by name, or everyone in the group.
    Mention,
    /// It answers a message this account sent.
    Reply,
}

/// Replace `@<user>` tokens in `text` with the display name for that user.
///
/// `mentions` maps a JID user part to the name to draw, e.g. `("559900000002",
/// "Ana")`. A token whose digits name nobody in the map is left as typed: it
/// is either not a mention at all — a price somebody wrote out — or a mention
/// whose JID never arrived, and digits the sender typed are honest while a
/// name guessed from them would not be.
///
/// The scan is one pass over the bytes. Names are pushed literally and never
/// re-scanned, so a name carrying `@` or digits cannot become a second
/// mention.
///
/// A name carrying WhatsApp's markup markers is another matter: the GUI runs
/// the whole content through `parse_rich_text`, so a contact called `_Ana_`
/// would come out italic and could even pair with markers the sender typed
/// around the mention. The markers in a substituted name are redrawn as their
/// fullwidth lookalikes, which no marker scan treats as delimiters — the name
/// stays literal while the sender's own markup around it still parses.
pub fn format_mentions(text: &str, mentions: &[(&str, &str)]) -> String {
    substitute(text, mentions).0
}

/// [`format_mentions`], keeping where each name went.
///
/// `everyone` says the message tags the whole group, which it writes as a
/// word rather than an address. `uncertain` says it may hold tags `mentions`
/// does not list. Only then, or when a listed tag is nowhere in the text, is
/// the rest of it searched for words that look like one.
#[must_use]
pub fn name_mentions(
    text: &str,
    mentions: &[(&str, &str)],
    everyone: bool,
    uncertain: bool,
) -> MentionedText {
    let (text, mut spans, all_found) = substitute(text, mentions);
    let mut others = if everyone {
        everyone_mentions(&text)
    } else {
        Vec::new()
    };
    if uncertain || !all_found || (everyone && others.is_empty()) {
        others = guess_mentions(&text);
    }
    others.retain(|other| {
        let next = spans.partition_point(|span| span.end <= other.start);
        spans.get(next).is_none_or(|span| span.start >= other.end)
    });
    spans.extend(others);
    spans.sort_unstable_by_key(|span| span.start);
    MentionedText {
        text,
        mentions: Some(spans),
    }
}

/// What follows the digits where a message tags another group.
const GROUP_SERVER: &str = "@g.us";

/// `text` with its names in, where they went, and whether every entry of
/// `mentions` was in it.
fn substitute(text: &str, mentions: &[(&str, &str)]) -> (String, Vec<Range<usize>>, bool) {
    if !text.contains('@') || mentions.is_empty() {
        return (text.to_string(), Vec::new(), mentions.is_empty());
    }
    let mut spans = Vec::new();
    let mut found = vec![false; mentions.len()];
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    while rest < bytes.len() {
        let Some(at) = text[rest..].find('@') else {
            out.push_str(&text[rest..]);
            break;
        };
        let token = rest + at;
        let mut digits = token + 1;
        while digits < bytes.len() && bytes[digits].is_ascii_digit() {
            digits += 1;
        }
        if digits == token + 1 {
            out.push_str(&text[rest..digits]);
            rest = digits;
            continue;
        }
        // A group is tagged by its whole address, server and all.
        if text[digits..].starts_with(GROUP_SERVER) {
            digits += GROUP_SERVER.len();
        }
        let user = &text[token + 1..digits];
        out.push_str(&text[rest..token]);
        let start = out.len();
        match mentions.iter().position(|(known, _)| *known == user) {
            Some(index) => {
                let name = mentions[index].1;
                out.push('@');
                out.push_str(&literal_name(if name.is_empty() { user } else { name }));
                spans.push(start..out.len());
                found[index] = true;
            }
            None => out.push_str(&text[token..digits]),
        }
        rest = digits;
    }
    (out, spans, found.into_iter().all(|found| found))
}

/// Every `@word` in `text`, for a message that does not say whom it tags.
///
/// A guess: it stops at the first space, and a word nobody is called looks
/// the same to it.
#[must_use]
pub fn guess_mentions(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find('@').map(|at| from + at) {
        let rest = &text[at + 1..];
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if len == 0 || follows_a_word(text, at) {
            from = at + 1;
            continue;
        }
        from = at + 1 + len;
        spans.push(at..from);
    }
    spans
}

/// Where `text` tags the whole group.
#[must_use]
pub fn everyone_mentions(text: &str) -> Vec<Range<usize>> {
    find_named(&text.to_ascii_lowercase(), &["all", "everyone"])
        .into_iter()
        .map(|(span, _)| span)
        .filter(|span| !follows_a_word(text, span.start))
        .collect()
}

fn follows_a_word(text: &str, at: usize) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
}

/// Every `@name` in `text`, with which of `names` it is.
///
/// The longest name that fits wins, so "Ana Maria" is never read as "Ana".
/// Two people of one name are taken in the order they are listed.
#[must_use]
pub fn find_named(text: &str, names: &[&str]) -> Vec<(Range<usize>, usize)> {
    let mut out = Vec::new();
    let mut used = vec![false; names.len()];
    let mut from = 0;
    while let Some(at) = text[from..].find('@').map(|at| from + at) {
        from = at + 1;
        let rest = &text[from..];
        let best = names
            .iter()
            .enumerate()
            .filter(|(_, name)| {
                !name.is_empty()
                    && rest
                        .strip_prefix(**name)
                        .is_some_and(|after| !after.starts_with(char::is_alphanumeric))
            })
            .max_by_key(|(index, name)| (name.len(), !used[*index], std::cmp::Reverse(*index)));
        if let Some((index, name)) = best {
            used[index] = true;
            from += name.len();
            out.push((at..from, index));
        }
    }
    out
}

/// The way back from [`format_mentions`]: each `@name` becomes `@` plus the
/// user part it stands for, which is how the wire carries it.
#[must_use]
pub fn address_mentions(text: &str, mentions: &[(&str, &str)]) -> String {
    let names: Vec<_> = mentions
        .iter()
        .map(|(_, name)| literal_name(name))
        .collect();
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    for (span, index) in find_named(text, &names) {
        out.push_str(&text[rest..span.start]);
        out.push('@');
        out.push_str(mentions[index].0);
        rest = span.end;
    }
    out.push_str(&text[rest..]);
    out
}

/// A substituted name with its markup markers neutralized.
///
/// Only the four ASCII delimiters `parse_rich_text` acts on are redrawn; a
/// name without them borrows rather than allocates, which is nearly every
/// name drawn.
#[must_use]
pub fn literal_name(name: &str) -> std::borrow::Cow<'_, str> {
    if !name.bytes().any(|b| matches!(b, b'*' | b'_' | b'~' | b'`')) {
        return std::borrow::Cow::Borrowed(name);
    }
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '*' => out.push('＊'),
            '_' => out.push('＿'),
            '~' => out.push('～'),
            '`' => out.push('｀'),
            _ => out.push(ch),
        }
    }
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mentions<'a>(pairs: &'a [(&'a str, &'a str)]) -> &'a [(&'a str, &'a str)] {
        pairs
    }

    #[test]
    fn text_without_mentions_is_returned_unchanged() {
        let text = "bom dia, como vai?";
        assert_eq!(format_mentions(text, mentions(&[("1", "Ana")])), text);
    }

    #[test]
    fn a_mention_draws_the_name_not_the_digits() {
        assert_eq!(
            format_mentions(
                "oi @559900000002, tudo bem?",
                mentions(&[("559900000002", "Ana")])
            ),
            "oi @Ana, tudo bem?"
        );
    }

    #[test]
    fn several_mentions_are_all_renamed() {
        assert_eq!(
            format_mentions(
                "@559900000002 e @559900000003 venham aqui",
                mentions(&[("559900000002", "Ana"), ("559900000003", "Beto")])
            ),
            "@Ana e @Beto venham aqui"
        );
    }

    #[test]
    fn an_unknown_token_is_left_as_typed() {
        // A price somebody wrote out is not a mention, and a mention whose
        // JID never arrived is not a name to guess at.
        let text = "custa @500 reais para @559900000002";
        assert_eq!(
            format_mentions(text, mentions(&[("559900000002", "Ana")])),
            "custa @500 reais para @Ana"
        );
    }

    #[test]
    fn a_bare_at_sign_is_not_a_mention() {
        let text = "me chama @ amanha @!";
        assert_eq!(format_mentions(text, mentions(&[("1", "Ana")])), text);
    }

    #[test]
    fn an_empty_name_leaves_the_token() {
        let text = "oi @559900000002";
        assert_eq!(
            format_mentions(text, mentions(&[("559900000002", "")])),
            text
        );
    }

    #[test]
    fn a_name_is_pushed_literally_never_rescanned() {
        // Were the name re-scanned, `@Ana 123` would match user `123`.
        assert_eq!(
            format_mentions("oi @1", mentions(&[("1", "@Ana 123"), ("123", "Beto")])),
            "oi @@Ana 123"
        );
    }

    #[test]
    fn a_mention_at_either_end_of_the_text() {
        assert_eq!(
            format_mentions(
                "@559900000002 bom dia",
                mentions(&[("559900000002", "Ana")])
            ),
            "@Ana bom dia"
        );
        assert_eq!(
            format_mentions(
                "bom dia @559900000002",
                mentions(&[("559900000002", "Ana")])
            ),
            "bom dia @Ana"
        );
    }

    fn tagged(text: &str, pairs: &[(&str, &str)], everyone: bool) -> Vec<String> {
        let named = name_mentions(text, pairs, everyone, false);
        let spans = named.mentions.expect("a known list is an answer");
        spans
            .into_iter()
            .map(|span| named.text[span].to_owned())
            .collect()
    }

    #[test]
    fn the_whole_name_is_the_tag() {
        for name in [
            "Cardinal Hills",
            "Ana Maria da Silva",
            "Zoë 🌿 Park",
            "مريم أحمد",
            "O'Neil, Jr. (work)",
            "+999 000 0001",
            "me@home now",
            "_Ana_ Lima",
        ] {
            assert_eq!(
                tagged("hi @999, @soon!", &[("999", name)], false),
                [format!("@{}", literal_name(name))]
            );
        }
    }

    #[test]
    fn a_name_that_begins_another_name_stays_apart() {
        let pairs = [("9991", "Ana"), ("9992", "Ana Maria")];
        assert_eq!(
            tagged("@9991 @9992 @9991 Maria", &pairs, false),
            ["@Ana", "@Ana Maria", "@Ana"]
        );
    }

    #[test]
    fn a_word_that_tags_nobody_is_no_tag() {
        assert!(tagged("see you @noon", &[], false).is_empty());
        assert!(tagged("not for @all", &[], false).is_empty());
        assert_eq!(tagged("hi @All, x@all.example", &[], true), ["@All"]);
    }

    #[test]
    fn a_tag_the_text_does_not_show_leaves_the_guess() {
        assert_eq!(tagged("oi @todos", &[], true), ["@todos"]);
        let pairs = [("9991", "Ana Maria"), ("9992", "Beto")];
        assert_eq!(
            tagged("@9991 and @999", &pairs, false),
            ["@Ana Maria", "@999"]
        );
        assert_eq!(guess_mentions("a@b @ @one two @três!"), [6..10, 15..22]);
    }

    #[test]
    fn names_go_back_to_the_addresses_they_stand_for() {
        let pairs = [("9991", "Ana"), ("9992", "Ana Maria"), ("9993", "Ana")];
        assert_eq!(
            address_mentions("@Ana Maria, @Ana and @Ana; @Anabel", &pairs),
            "@9992, @9991 and @9993; @Anabel"
        );
        let pairs = [("9991", "_Ana_ Lima")];
        let shown = format_mentions("oi @9991!", &pairs);
        assert_eq!(address_mentions(&shown, &pairs), "oi @9991!");
    }

    #[test]
    fn a_name_carrying_markup_stays_literal() {
        // The bubble is drawn through `parse_rich_text`, so a contact called
        // `_Ana_` would otherwise come out italic — and could pair with
        // markers the sender typed around the mention.
        let drawn = format_mentions("oi @559900000002!", mentions(&[("559900000002", "_Ana_")]));
        assert_eq!(drawn, "oi @＿Ana＿!");
        let rich = crate::parse_rich_text(&drawn);
        assert!(rich.is_plain(), "{rich:?} must carry no emphasis");
        assert_eq!(rich.text, "oi @＿Ana＿!");
    }

    #[test]
    fn markup_around_a_mention_still_parses() {
        // Only the substituted name is neutralized; the sender's own markup
        // keeps working.
        let drawn = format_mentions("*oi* @559900000002", mentions(&[("559900000002", "_Ana_")]));
        let rich = crate::parse_rich_text(&drawn);
        assert_eq!(rich.text, "oi @＿Ana＿");
        assert!(!rich.is_plain(), "{rich:?} must keep the sender's bold");
    }
}
