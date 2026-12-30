//! Which group messages are addressed to this account.
//!
//! A message in a group is for the account when it tags it, by phone number
//! or by LID, when it tags everyone, or when it answers a message the account
//! sent. The live path, the reloaded bubble and the chat list all ask here,
//! so a notification, a bubble and the mark in the list cannot disagree.

use std::collections::HashSet;

use velo_chat_store::{ChatEntry, ChatStore, StoredMessage};
use velo_core::{ChatMessage, ForMe};
use whatsapp_rust::wacore::proto_helpers::MessageExt as _;
use whatsapp_rust::wacore_binary::jid::{Jid, JidExt as _};
use whatsapp_rust::waproto::whatsapp as wa;

/// Why `message` is for the account that answers to `own_jids`, if it is.
///
/// Read off the wire's own lists and never off the text: a literal `@` may be
/// prose, a price, or a mention of somebody else. The caller vouches that the
/// message is from a group and from somebody else.
pub(crate) fn for_me(message: &wa::Message, own_jids: &[String]) -> Option<ForMe> {
    let base = velo_chat_store::normalized_message(message);
    let contexts: Vec<&wa::ContextInfo> = base
        .context_info()
        .into_iter()
        .chain(velo_chat_store::business_contexts(base))
        .collect();
    let is_own = |raw: &str| {
        // A device suffix names one phone or computer of the same person.
        raw.parse::<Jid>().is_ok_and(|jid| {
            let jid = jid.to_non_ad_string();
            own_jids.contains(&jid)
        })
    };
    let tagged = contexts.iter().any(|context| {
        // Everyone in the group: no address is listed for it.
        context.non_jid_mentions.is_some_and(|count| count > 0)
            || context.mentioned_jid.iter().any(|jid| is_own(jid))
    });
    if tagged {
        return Some(ForMe::Mention);
    }
    contexts
        .iter()
        .any(|context| {
            context.stanza_id.is_some() && context.participant.as_deref().is_some_and(is_own)
        })
        .then_some(ForMe::Reply)
}

/// The same answer for stored rows, in order.
///
/// Read before the rows become messages, because the conversion consumes the
/// proto it is read from.
pub(crate) fn for_me_of(rows: &[StoredMessage], own_jids: &[String]) -> Vec<Option<ForMe>> {
    rows.iter()
        .map(|row| {
            if row.from_me || row.revoked || !row.chat_jid.is_group() {
                return None;
            }
            for_me(row.message.as_deref()?, own_jids)
        })
        .collect()
}

/// Put the answers of [`for_me_of`] on the messages made from the same rows.
pub(crate) fn mark(messages: &mut [ChatMessage], marks: Vec<Option<ForMe>>) {
    for (message, mark) in messages.iter_mut().zip(marks) {
        message.for_me = mark;
    }
}

/// The groups among `entries` with an unread message for this account.
///
/// Asked of the store rather than of the loaded rows: a list row carries one
/// message, and the tag may be fifty messages up. A read that fails costs the
/// marks and not the list.
pub(crate) async fn groups_waiting(
    store: &ChatStore,
    entries: &[ChatEntry],
    own_jids: &[String],
) -> HashSet<String> {
    let groups: Vec<(Jid, i32)> = entries
        .iter()
        .filter(|entry| entry.unread_count > 0 && entry.jid.is_group())
        .map(|entry| (entry.jid.clone(), entry.unread_count))
        .collect();
    let users: Vec<String> = own_jids
        .iter()
        .filter_map(|jid| jid.split('@').next())
        .map(str::to_owned)
        .collect();
    match store.unread_naming(groups, &users).await {
        Ok(found) => found
            .into_iter()
            .filter(|(_, messages)| {
                messages
                    .iter()
                    .any(|message| for_me(message, own_jids).is_some())
            })
            .map(|(chat, _)| chat)
            .collect(),
        Err(error) => {
            log::warn!("could not look for unread mentions: {error}");
            HashSet::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::waproto;
    use whatsapp_rust::waproto::whatsapp::message;

    const OWN_PN: &str = "559900000001@s.whatsapp.net";
    const OWN_LID: &str = "123456789@lid";
    const OTHER: &str = "559900000002@s.whatsapp.net";

    fn own() -> Vec<String> {
        vec![OWN_PN.to_string(), OWN_LID.to_string()]
    }

    fn context(mentioned: &[&str], replies_to: Option<&str>) -> wa::ContextInfo {
        let mut context = wa::ContextInfo::default();
        context.mentioned_jid = mentioned.iter().map(ToString::to_string).collect();
        if let Some(author) = replies_to {
            context.stanza_id = Some("ORIGINAL".to_string());
            context.participant = Some(author.to_string());
        }
        context
    }

    fn text(context: wa::ContextInfo) -> wa::Message {
        let mut body = message::ExtendedTextMessage::default();
        body.text = Some("hello @559900000001".to_string());
        body.context_info = waproto::protobuf::MessageField::some(context);
        let mut message = wa::Message::default();
        message.extended_text_message = waproto::protobuf::MessageField::some(body);
        message
    }

    #[test]
    fn a_tag_counts_under_the_number_the_lid_and_any_device() {
        for own_address in [
            OWN_PN,
            OWN_LID,
            "559900000001:12@s.whatsapp.net",
            "123456789:12@lid",
        ] {
            assert_eq!(
                for_me(&text(context(&[OTHER, own_address], None)), &own()),
                Some(ForMe::Mention),
                "{own_address}"
            );
        }
    }

    #[test]
    fn a_tag_for_somebody_else_or_only_typed_does_not_count() {
        for mentioned in [vec![], vec![OTHER], vec!["not-a-jid"]] {
            assert_eq!(for_me(&text(context(&mentioned, None)), &own()), None);
        }
        assert_eq!(for_me(&text(context(&[OWN_PN], None)), &[]), None);
    }

    #[test]
    fn a_tag_for_everyone_counts() {
        let mut everyone = context(&[], None);
        everyone.non_jid_mentions = Some(1);
        assert_eq!(for_me(&text(everyone), &own()), Some(ForMe::Mention));
        let mut nobody = context(&[], None);
        nobody.non_jid_mentions = Some(0);
        assert_eq!(for_me(&text(nobody), &own()), None);
    }

    #[test]
    fn a_reply_counts_only_when_it_answers_this_account() {
        for author in [OWN_PN, OWN_LID, "559900000001:3@s.whatsapp.net"] {
            assert_eq!(
                for_me(&text(context(&[], Some(author))), &own()),
                Some(ForMe::Reply),
                "{author}"
            );
        }
        assert_eq!(for_me(&text(context(&[], Some(OTHER))), &own()), None);
    }

    #[test]
    fn a_tag_wins_over_a_reply() {
        assert_eq!(
            for_me(&text(context(&[OWN_LID], Some(OWN_PN))), &own()),
            Some(ForMe::Mention)
        );
    }

    #[test]
    fn a_caption_and_a_disappearing_message_count_like_plain_text() {
        let mut image = message::ImageMessage::default();
        image.caption = Some("look @123456789".to_string());
        image.context_info = waproto::protobuf::MessageField::some(context(&[OWN_LID], None));
        let mut photo = wa::Message::default();
        photo.image_message = waproto::protobuf::MessageField::some(image);
        assert_eq!(for_me(&photo, &own()), Some(ForMe::Mention));

        let mut wrapper = message::FutureProofMessage::default();
        wrapper.message = waproto::protobuf::MessageField::some(text(context(&[], Some(OWN_PN))));
        let mut wrapped = wa::Message::default();
        wrapped.ephemeral_message = waproto::protobuf::MessageField::some(wrapper);
        assert_eq!(for_me(&wrapped, &own()), Some(ForMe::Reply));
    }
}
