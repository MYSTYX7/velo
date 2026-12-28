//! This account's own reactions, on their way out.
//!
//! A message holds one reaction per person and the last one sent is the one
//! that stands, so two quick changes to the same message must leave in the
//! order they were asked for. Each send is a task of its own; what keeps them
//! in order is here.
//!
//! A sticker reaction is a message of its own on the wire, tied to the one it
//! reacts to. It is taken back by deleting that message, so changing away from
//! one is two steps.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use velo_core::{MediaContent, UiEvent};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore_binary::jid::{Jid, JidExt as _};
use whatsapp_rust::waproto::{buffa::MessageField, whatsapp as wa};

use super::history::own_jids;
use super::ui_queue::Sender as UiEventSender;
use super::{Session, media, outgoing};
use crate::names::NameBook;

/// Where the sticker to react with comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReactionSticker {
    /// A file, as bytes.
    Bytes(Vec<u8>),
    /// The one in a message.
    Message {
        chat_jid: String,
        message_id: String,
    },
    /// The one somebody already reacted with to the same message, by its key
    /// in that message's reactions.
    Given(String),
}

/// What to react with. An empty emoji takes the reaction back.
pub(super) enum Given {
    Emoji(String),
    Sticker(ReactionSticker),
}

/// A chat and a message in it.
type Target = (String, String);

/// Which reaction to each message was asked for last, and whose turn it is.
#[derive(Default)]
pub(super) struct ReactionTurns {
    inner: Mutex<Turns>,
}

#[derive(Default)]
struct Turns {
    /// Never reused, so a turn that comes back late cannot be mistaken for a
    /// newer one.
    next: u64,
    waiting: HashMap<Target, Waiting>,
}

struct Waiting {
    latest: u64,
    lane: Arc<tokio::sync::Mutex<()>>,
}

/// One reaction's place among the others to the same message.
pub(super) struct Turn {
    target: Target,
    number: u64,
    turns: Arc<ReactionTurns>,
    /// Held while the reaction is being sent.
    pub(super) lane: Arc<tokio::sync::Mutex<()>>,
}

impl ReactionTurns {
    /// Take the next turn. Called as the reaction is asked for, before any
    /// task runs: the order tasks start in is not the order of the taps.
    pub(super) fn take(self: &Arc<Self>, chat: &str, message: &str) -> Turn {
        let target = (chat.to_owned(), message.to_owned());
        let mut turns = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        turns.next += 1;
        let number = turns.next;
        let waiting = turns
            .waiting
            .entry(target.clone())
            .or_insert_with(|| Waiting {
                latest: number,
                lane: Arc::default(),
            });
        waiting.latest = number;
        let lane = Arc::clone(&waiting.lane);
        drop(turns);
        Turn {
            target,
            number,
            turns: Arc::clone(self),
            lane,
        }
    }
}

impl Turn {
    /// Whether nothing newer was asked for this message meanwhile. A newer
    /// reaction that was already sent leaves no entry behind, and counts.
    pub(super) fn is_latest(&self) -> bool {
        self.turns
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .get(&self.target)
            .is_some_and(|waiting| waiting.latest == self.number)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut turns = self
            .turns
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if turns
            .waiting
            .get(&self.target)
            .is_some_and(|waiting| waiting.latest == self.number)
        {
            turns.waiting.remove(&self.target);
        }
    }
}

/// The address this account's own reactions are published under: the canonical
/// one, as everybody else's are. `None` before the account is known.
pub(super) async fn own_reactor(client: &Arc<Client>, names: &NameBook) -> Option<String> {
    let own: Jid = own_jids(client).into_iter().next()?.parse().ok()?;
    Some(names.identity(client, &own).await.canonical_jid.clone())
}

/// How a sticker reaction is named among a message's reactions: by the
/// picture, so that the same sticker from two people is one chip.
pub(super) fn sticker_key(sticker: &wa::Message, message_id: &str) -> String {
    let hash = media::effective_sticker(sticker)
        .and_then(|sticker| sticker.file_sha256.as_deref())
        .filter(|hash| !hash.is_empty())
        .unwrap_or(message_id.as_bytes());
    velo_core::sticker_reaction(hash)
}

/// The picture behind a sticker reaction, without its bytes: a front end
/// fetches the ones it draws.
pub(super) fn sticker_picture(sticker: &wa::Message) -> Option<MediaContent> {
    let mut picture = media::media_of(sticker, None)?;
    picture.data = Arc::default();
    picture.data_is_preview = false;
    Some(picture)
}

/// Only the sticker of a message, ready to be sent once more.
fn sticker_again(message: &wa::Message) -> Option<wa::Message> {
    let base = velo_chat_store::normalized_message(message);
    let mut again = wa::Message::default();
    if let Some(sticker) = base.sticker_message.as_option() {
        let mut sticker = sticker.clone();
        sticker.context_info = MessageField::none();
        sticker.sticker_sent_ts = Some(whatsapp_rust::wacore::time::now_millis());
        again.sticker_message = MessageField::some(sticker);
    } else if base.lottie_sticker_message.is_set() {
        again.lottie_sticker_message = base.lottie_sticker_message.clone();
    } else {
        return None;
    }
    Some(again)
}

/// Tie a sticker to the message it reacts to.
fn annotate(sticker: &wa::Message, target: wa::MessageKey) -> wa::Message {
    use wa::message_association::AssociationType;
    let mut link = wa::MessageAssociation::default();
    link.association_type = Some(AssociationType::STICKER_ANNOTATION);
    link.parent_message_key = MessageField::some(target);
    let mut context = wa::MessageContextInfo::default();
    context.message_association = MessageField::some(link);
    let mut message = sticker.clone();
    message.message_context_info = MessageField::some(context);
    message
}

/// One message to react to, with what a key naming it needs.
struct Reacted {
    chat: Jid,
    id: String,
    from_me: bool,
    participant: Option<Jid>,
}

impl Reacted {
    fn key(&self) -> wa::MessageKey {
        let mut key = wa::MessageKey::default();
        key.id = Some(self.id.clone());
        key.remote_jid = Some(self.chat.to_string());
        key.from_me = Some(self.from_me);
        key.participant = self.participant.as_ref().map(Jid::to_string);
        key
    }

    fn reference(&self) -> Result<whatsapp_rust::MessageRef<'_>, String> {
        whatsapp_rust::MessageRef::new(
            &self.chat,
            whatsapp_rust::MessageId::new(&self.id).map_err(|e| e.to_string())?,
            self.participant.as_ref(),
            self.from_me,
        )
        .map_err(|e| e.to_string())
    }

    /// The key as others have to read it: in a group our own message is ours
    /// under the address that group knows us by.
    async fn wire_key(&self, client: &Arc<Client>) -> Result<wa::MessageKey, String> {
        let mut key = self.reference()?.to_raw_key();
        if self.from_me && self.chat.is_group() && key.participant.is_none() {
            let by_lid = client
                .groups()
                .routing_info(&self.chat)
                .await
                .map_err(|e| e.to_string())?
                .addressing_mode
                == whatsapp_rust::wacore::types::message::AddressingMode::Lid;
            let own = if by_lid {
                client.lid().or_else(|| client.pn())
            } else {
                client.pn()
            }
            .ok_or_else(|| "account JID unavailable for a reaction".to_string())?;
            key.participant = Some(own.to_non_ad().to_string());
        }
        Ok(key)
    }
}

/// Send one reaction, keep it, and publish what everybody now sees. The lane
/// is the caller's to hold.
pub(super) async fn react(
    live: &Session,
    ui: &UiEventSender,
    chat_jid: &str,
    message_id: String,
    given: Given,
) -> Result<String, String> {
    let chat: Jid = chat_jid
        .parse()
        .map_err(|_| "not a chat address".to_string())?;
    let stored = live
        .chat_store
        .message(&chat, &message_id)
        .await
        .map_err(|e| format!("database query failed: {e}"))?
        .ok_or_else(|| "message not found".to_string())?;
    let target = Reacted {
        participant: (!stored.from_me && super::participant_keyed_chat(&chat))
            .then_some(stored.sender_jid),
        from_me: stored.from_me,
        id: message_id,
        chat,
    };
    // Refuses a chat that takes no reactions before anything is changed.
    target.reference()?;
    let held = live
        .chat_store
        .reactions(&target.chat, &target.id)
        .await
        .map_err(|e| format!("database query failed: {e}"))?;
    // Prepared before the earlier one goes: a file that cannot be sent must
    // not cost the reaction that stands.
    let sticker = match &given {
        Given::Emoji(_) => None,
        Given::Sticker(source) => Some(find_sticker(live, source, &held).await?),
    };
    let earlier = held
        .iter()
        .find(|entry| entry.sender_jid == Jid::default())
        .and_then(|entry| entry.sticker_id());
    let mut sent = None;
    if let Some(earlier) = earlier {
        sent = Some(take_back_sticker(live, &target.chat, earlier).await?);
        publish(live, ui, &target, String::new(), None).await;
    }
    let (reaction, picture) = match (given, sticker) {
        (_, Some(sticker)) => {
            let id = send_sticker(live, &target, &sticker).await?;
            let shown = (sticker_key(&sticker, &id), sticker_picture(&sticker));
            sent = Some(id);
            shown
        }
        // Taking the sticker back was all there was to do.
        (Given::Emoji(emoji), None) if emoji.is_empty() && sent.is_some() => (emoji, None),
        (Given::Emoji(emoji), None) => {
            sent = Some(send_emoji(live, &target, &emoji).await?);
            (emoji, None)
        }
        (Given::Sticker(_), None) => return Err("no sticker to react with".to_string()),
    };
    publish(live, ui, &target, reaction, picture).await;
    Ok(sent.unwrap_or_default())
}

async fn send_emoji(live: &Session, target: &Reacted, emoji: &str) -> Result<String, String> {
    // Not the raw key: in a group ours needs our own address on it, in
    // whichever namespace that group uses.
    let result = live
        .client
        .send_reaction(&target.reference()?, emoji)
        .await
        .map_err(|e| e.to_string())?;
    let id = result.message_id.into_string();
    track(live, &target.chat, &id);
    // Sent is what the caller asked about. One that then cannot be kept is
    // missing after a restart, not a failed reaction.
    let now = whatsapp_rust::wacore::time::now_utc();
    let kept = live
        .chat_store
        .record_reaction(&target.chat, &target.key(), emoji, now);
    settle(live, kept).await;
    Ok(id)
}

async fn send_sticker(
    live: &Session,
    target: &Reacted,
    sticker: &wa::Message,
) -> Result<String, String> {
    let client = &live.client;
    let message = annotate(sticker, target.wire_key(client).await?);
    let id = client.generate_message_id();
    let meta = whatsapp_rust::NodeBuilder::new("meta")
        .attr("message_association_type", "sticker_annotation")
        .build();
    let options = whatsapp_rust::SendOptions::default()
        .with_message_id(id.clone())
        .with_extra_stanza_nodes(vec![meta]);
    client
        .send(whatsapp_rust::SendRequest::new(&target.chat, message).with_options(options))
        .await
        .map_err(|e| e.to_string())?;
    let id = id.into_string();
    track(live, &target.chat, &id);
    let now = whatsapp_rust::wacore::time::now_utc();
    let kept =
        live.chat_store
            .record_sticker_reaction(&target.chat, &target.key(), &id, sticker, now);
    settle(live, kept).await;
    Ok(id)
}

/// Delete the message a sticker reaction of ours was sent as.
async fn take_back_sticker(live: &Session, chat: &Jid, sticker_id: &str) -> Result<String, String> {
    let result = live
        .client
        .revoke_message_raw(
            chat.clone(),
            sticker_id.to_owned(),
            whatsapp_rust::send::RevokeType::Sender,
        )
        .await
        .map_err(|e| e.to_string())?;
    let id = result.message_id.into_string();
    track(live, chat, &id);
    let now = whatsapp_rust::wacore::time::now_utc();
    let kept = live.chat_store.record_revoke(chat, sticker_id, now);
    settle(live, kept).await;
    Ok(id)
}

fn track(live: &Session, chat: &Jid, id: &str) {
    if let Err(error) = live.chat_store.record_operation(chat, id) {
        log::warn!("reaction was sent but its acknowledgement could not be tracked: {error}");
    }
}

async fn settle(live: &Session, queued: velo_chat_store::Result<()>) {
    let kept = match queued {
        Ok(()) => live.chat_store.flush().await,
        Err(error) => Err(error),
    };
    if let Err(error) = kept {
        log::warn!("reaction was sent but could not be stored: {error}");
    }
}

async fn publish(
    live: &Session,
    ui: &UiEventSender,
    target: &Reacted,
    emoji: String,
    sticker: Option<MediaContent>,
) {
    if let Some(sender) = own_reactor(&live.client, &live.names).await
        && let Some(chat_jid) = live.names.chat_key(&live.client, &target.chat).await
    {
        let _ = ui.send(UiEvent::ReactionReceived {
            chat_jid,
            message_id: target.id.clone(),
            sender,
            emoji,
            sticker: sticker.map(Box::new),
        });
    }
}

async fn find_sticker(
    live: &Session,
    source: &ReactionSticker,
    held: &[velo_chat_store::ReactionEntry],
) -> Result<wa::Message, String> {
    match source {
        ReactionSticker::Bytes(data) => {
            let data = data.clone();
            let (shape, file) =
                crate::exec::unblock(move || outgoing::prepare_reaction_sticker(data))
                    .await
                    .map_err(|e| format!("that sticker could not be prepared: {e}"))??;
            let (kind, options) = file.upload_options();
            let uploaded = live
                .client
                .upload(file.data.clone(), kind, options)
                .await
                .map_err(|e| e.to_string())?;
            Ok(outgoing::message(
                &file,
                shape,
                outgoing::Uploaded::from(uploaded),
                None,
            ))
        }
        ReactionSticker::Message {
            chat_jid,
            message_id,
        } => {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            live.chat_store
                .message(&chat, message_id)
                .await
                .map_err(|e| format!("database query failed: {e}"))?
                .and_then(|stored| stored.message)
                .as_deref()
                .and_then(sticker_again)
                .ok_or_else(|| "that message has no sticker".to_string())
        }
        ReactionSticker::Given(key) => held
            .iter()
            .filter_map(|entry| Some((entry.sticker_id()?, entry.sticker.as_deref()?)))
            .find(|(id, sticker)| sticker_key(sticker, id) == *key)
            .and_then(|(_, sticker)| sticker_again(sticker))
            .ok_or_else(|| "nobody reacts with that sticker any more".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sticker(hash: u8) -> wa::Message {
        let mut sticker = wa::message::StickerMessage::default();
        sticker.file_sha256 = Some(vec![hash; 32]);
        sticker.file_enc_sha256 = Some(vec![hash; 32]);
        sticker.media_key = Some(vec![7; 32]);
        sticker.direct_path = Some("/v/sticker".into());
        sticker.file_length = Some(1);
        sticker.png_thumbnail = Some(vec![1, 2, 3]);
        let mut context = wa::ContextInfo::default();
        context.stanza_id = Some("OLD".into());
        sticker.context_info = MessageField::some(context);
        let mut message = wa::Message::default();
        message.sticker_message = MessageField::some(sticker);
        message
    }

    #[test]
    fn a_sticker_goes_out_tied_to_its_target_and_reads_back_as_a_reaction() {
        let again = sticker_again(&sticker(1)).unwrap();
        assert!(
            !again
                .sticker_message
                .as_option()
                .unwrap()
                .context_info
                .is_set(),
            "what it once replied to stays behind"
        );
        let target = Reacted {
            chat: "120363000000000001@g.us".parse().unwrap(),
            id: "TARGET".into(),
            from_me: false,
            participant: Some("999000000000001@lid".parse().unwrap()),
        };
        let sent = annotate(&again, target.key());
        assert_eq!(
            velo_chat_store::sticker_reaction_target(&sent),
            Some("TARGET")
        );
        assert_eq!(velo_chat_store::sticker_reaction_target(&again), None);
        assert!(sticker_again(&wa::Message::default()).is_none());
    }

    #[test]
    fn the_same_picture_is_the_same_reaction() {
        assert_eq!(sticker_key(&sticker(1), "A"), sticker_key(&sticker(1), "B"));
        assert_ne!(sticker_key(&sticker(1), "A"), sticker_key(&sticker(2), "A"));
        let picture = sticker_picture(&sticker(1)).unwrap();
        assert!(picture.data.is_empty() && !picture.data_is_preview);
        assert!(picture.downloadable.is_some());
    }

    #[test]
    fn only_the_last_reaction_asked_for_is_the_latest() {
        let turns = Arc::new(ReactionTurns::default());
        let first = turns.take("559900000001@s.whatsapp.net", "A");
        let other = turns.take("559900000001@s.whatsapp.net", "B");
        assert!(first.is_latest());
        let second = turns.take("559900000001@s.whatsapp.net", "A");
        assert!(!first.is_latest());
        assert!(second.is_latest());
        assert!(other.is_latest(), "another message has its own turns");
        assert!(Arc::ptr_eq(&first.lane, &second.lane));
    }

    /// Tasks start in any order. The newer one may be sent and gone before
    /// the older one is looked at, which must still not go out after it.
    #[test]
    fn a_reaction_overtaken_by_a_finished_one_stays_behind() {
        let turns = Arc::new(ReactionTurns::default());
        let first = turns.take("559900000001@s.whatsapp.net", "A");
        let second = turns.take("559900000001@s.whatsapp.net", "A");
        drop(second);
        assert!(!first.is_latest());
        drop(first);
        assert!(turns.inner.lock().unwrap().waiting.is_empty());
        assert!(turns.take("559900000001@s.whatsapp.net", "A").is_latest());
    }
}
