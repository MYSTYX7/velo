//! Mutations a front end asks the account to perform.
//!
//! Reactions, edits, revokes, forwards and chat-state changes (pin, mute,
//! archive, unread). Reads live in [`super::paging`]; sends live beside
//! [`WhatsAppClient::send_message`]. What is here follows the same shape: a
//! synchronous constructor returning a [`Task`] that resolves once the network
//! answered, with failures as strings a front end can display.

use std::sync::Arc;

use velo_chat_store::{ChatStore, MessageKind, MessageStatus};

use whatsapp_rust::wacore::types::events::{ArchiveUpdate, Event, UserStatusMuteUpdate};
use whatsapp_rust::wacore_binary::jid::{Jid, JidExt as _, observe_str};
use whatsapp_rust::waproto::{protobuf::MessageField, whatsapp as wa};

use super::WhatsAppClient;
use super::reactions::{Given, ReactionSticker};
use crate::exec::{MaybeSend, Task};

/// What a send-like mutation produced: the server-assigned message id.
pub type SendId = String;

/// A message as WhatsApp sent it, for a holder that only passes it on.
pub type MessageProto = Box<wa::Message>;

/// Once the remote delete succeeds, a local writer failure must not invite a
/// retry of a mutation that already happened. Keep the local update ordered
/// after the remote answer, and report its failures through diagnostics.
pub(super) async fn delete_and_record<T, E: std::fmt::Display>(
    delete: impl std::future::Future<Output = Result<T, E>>,
    record: impl FnOnce() -> velo_chat_store::Result<()>,
    flush: impl std::future::Future<Output = velo_chat_store::Result<()>>,
) -> Result<(), String> {
    delete.await.map_err(|e| e.to_string())?;
    if let Err(e) = record() {
        log::warn!("delete succeeded remotely but could not be queued locally: {e}");
        return Ok(());
    }
    if let Err(e) = flush.await {
        log::warn!("delete succeeded remotely but could not be saved locally: {e}");
    }
    Ok(())
}

/// When an archiving made on this device counts as decided.
///
/// Not by this computer's clock: a fast one would put the decision ahead of
/// the messages that come next, and hold the chat in the archive until the
/// server's time caught up. The library measures the offset between the two
/// but keeps it to itself, so the time follows from the chat instead. Only a
/// chat without any incoming message or earlier decision takes the clock.
pub(super) async fn own_archive_time(
    store: &ChatStore,
    chat: &Jid,
) -> chrono::DateTime<chrono::Utc> {
    match store.next_archive_time(chat).await {
        Ok(Some(at)) => return at,
        Ok(None) => {}
        Err(e) => log::warn!("could not read what the archiving follows: {e}"),
    }
    velo_core::clock::now_utc()
}

/// Tell the store what this device just did to the archive, and when.
///
/// The server does not echo our own patch back, so without this the store
/// would keep the old answer, and would not know that messages from before
/// this moment are older than it.
pub(super) fn record_own_archive(
    store: &ChatStore,
    chat: Jid,
    archived: bool,
    at: chrono::DateTime<chrono::Utc>,
) {
    let mut action = wa::sync_action_value::ArchiveChatAction::default();
    action.archived = Some(archived);
    store.handler().handle_event(Arc::new(Event::ArchiveUpdate(
        ArchiveUpdate::builder()
            .jid(chat)
            .timestamp(velo_core::clock::library(at))
            .maybe_action_timestamp(Some(velo_core::clock::library(at)))
            .action(Box::new(action))
            .from_full_sync(false)
            .build(),
    )));
}

/// `named` is what the front end calls the people the original tags.
fn edit_text_content(
    original: Option<&wa::Message>,
    text: String,
    named: &[(String, String)],
) -> wa::Message {
    let extended = original
        .map(velo_chat_store::normalized_message)
        .and_then(|message| message.extended_text_message.as_option());
    let context = extended.and_then(|extended| extended.context_info.as_option());
    if let Some(context) = context {
        let mut context = context.clone();
        let before = extended
            .and_then(|extended| extended.text.as_deref())
            .unwrap_or_default();
        let text = crate::mentions::address_edit(named, &mut context, before, &text);
        {
            let mut constructed: wa::Message = Default::default();
            constructed.extended_text_message = MessageField::some({
                let mut constructed: wa::message::ExtendedTextMessage = Default::default();
                constructed.text = Some(text);
                constructed.context_info = MessageField::some(context);
                constructed
            });
            constructed
        }
    } else {
        {
            let mut constructed: wa::Message = Default::default();
            constructed.conversation = Some(text);
            constructed
        }
    }
}

fn sent_edit_content(sent: &wa::Message) -> Option<(&wa::Message, i64)> {
    let protocol = velo_chat_store::normalized_message(sent)
        .protocol_message
        .as_option()?;
    Some((protocol.edited_message.as_option()?, protocol.timestamp_ms?))
}

impl WhatsAppClient {
    /// React to a message with an emoji (empty string removes the reaction).
    ///
    /// The key's authorship comes from the store rather than the caller: a
    /// reaction names the message it targets, and who sent that message is a
    /// fact this side already holds. A message this side has never seen is
    /// refused instead of guessed at, because a key with the wrong `from_me`
    /// is a reaction the server drops silently.
    ///
    /// Two changes to one message leave in the order they were asked for, and
    /// one overtaken before it left is not sent at all. What was sent is kept
    /// and published here: the server does not send a device its own
    /// reactions back.
    pub fn send_reaction(
        &self,
        chat_jid: String,
        message_id: String,
        emoji: String,
    ) -> Task<Result<SendId, String>> {
        self.give_reaction(chat_jid, message_id, Given::Emoji(emoji))
    }

    /// React to a message with a sticker, in place of whatever reaction of
    /// ours it had. Taken back by [`send_reaction`](Self::send_reaction) with
    /// nothing, as an emoji is.
    pub fn send_sticker_reaction(
        &self,
        chat_jid: String,
        message_id: String,
        sticker: ReactionSticker,
    ) -> Task<Result<SendId, String>> {
        self.give_reaction(chat_jid, message_id, Given::Sticker(sticker))
    }

    fn give_reaction(
        &self,
        chat_jid: String,
        message_id: String,
        given: Given,
    ) -> Task<Result<SendId, String>> {
        let session = self.session.clone();
        let ui = self.ui_sender.clone();
        let turn = self.reaction_turns.take(&chat_jid, &message_id);
        self.exec.spawn(async move {
            // A sticker is not spelled out: it has its own request.
            if let Given::Emoji(emoji) = &given
                && velo_core::is_sticker_reaction(emoji)
            {
                return Err("not an emoji".to_string());
            }
            let lane = Arc::clone(&turn.lane);
            let _sending = lane.lock().await;
            if !turn.is_latest() {
                return Err("a newer reaction took its place".to_string());
            }
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            super::reactions::react(&live, &ui, &chat_jid, message_id, given).await
        })
    }

    /// Star or unstar one stored message. The target's authorship comes
    /// from the store, as a reaction's key does: a star names the message
    /// and who sent it, and neither is the caller's to guess.
    pub fn star_message(
        &self,
        chat_jid: String,
        message_id: String,
        starred: bool,
    ) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let stored = live
                .chat_store
                .message(&chat, &message_id)
                .await
                .map_err(|e| format!("database query failed: {e}"))?
                .ok_or_else(|| "message not found".to_string())?;
            let participant = (!stored.from_me && super::participant_keyed_chat(&chat))
                .then_some(stored.sender_jid.clone());
            let target = whatsapp_rust::MessageRef::new(
                &chat,
                whatsapp_rust::MessageId::new(&message_id).map_err(|e| e.to_string())?,
                participant.as_ref(),
                stored.from_me,
            )
            .map_err(|e| e.to_string())?;
            let actions = live.client.chat_actions();
            if starred {
                actions
                    .star_message(&target)
                    .await
                    .map_err(|e| e.to_string())
            } else {
                actions
                    .unstar_message(&target)
                    .await
                    .map_err(|e| e.to_string())
            }
        })
    }

    pub fn set_message_pin(
        &self,
        jid: String,
        id: String,
        period: Option<velo_core::MessagePinPeriod>,
    ) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = jid
                .parse()
                .map_err(|_| "Invalid conversation".to_string())?;
            if !(chat.is_pn() || chat.is_lid() || chat.is_group()) {
                return Err("This conversation does not support message pins.".into());
            }
            let live = session
                .lock()
                .await
                .clone()
                .ok_or("The session is disconnected.")?;
            let row = live
                .chat_store
                .message(&chat, &id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("This message is unavailable.")?;
            if row.revoked || matches!(row.status, MessageStatus::Pending | MessageStatus::Error) {
                return Err("This message is unavailable.".into());
            }
            let participant = (chat.is_group() && !row.from_me).then_some(&row.sender_jid);
            let target = whatsapp_rust::MessageRef::new(
                &chat,
                whatsapp_rust::MessageId::new(&id).map_err(|e| e.to_string())?,
                participant,
                row.from_me,
            )
            .map_err(|e| e.to_string())?;
            use velo_core::MessagePinPeriod as Period;
            use whatsapp_rust::send::PinDuration;
            // Install the bounded subscription before sending. An ACK may
            // arrive before the send future returns the new stanza id.
            use wacore::types::events::{Event, EventKind};
            let (handler, acknowledgements, _) =
                super::interested_channel(&[EventKind::ServerAck], 64);
            let _subscription = live.client.subscribe_handler(handler);
            let sent = match period {
                Some(p) => {
                    live.client
                        .pin_message(
                            &target,
                            match p {
                                Period::Hours24 => PinDuration::Hours24,
                                Period::Days7 => PinDuration::Days7,
                                Period::Days30 => PinDuration::Days30,
                            },
                        )
                        .await
                }
                None => live.client.unpin_message(&target).await,
            }
            .map_err(|e| e.to_string())?;
            live.chat_store
                .record_operation(&chat, sent.message_id.as_str())
                .map_err(|e| e.to_string())?;
            let accepted = crate::exec::with_timeout(
                async {
                    while let Ok(event) = acknowledgements.recv().await {
                        if let Event::ServerAck(ack) = &*event
                            && ack.class.as_deref() == Some("message")
                            && ack.id == sent.message_id.as_str()
                        {
                            return Some(ack.error.is_none());
                        }
                    }
                    None
                },
                std::time::Duration::from_secs(12),
            )
            .await
            .flatten();
            match accepted {
                Some(true) => {}
                Some(false) => {
                    return Err(
                        "WhatsApp rejected the pin change. Check the conversation permissions."
                            .into(),
                    );
                }
                None => return Err("WhatsApp did not confirm the pin change.".into()),
            }
            live.chat_store
                .record_message_pin(chat, (*sent.message).clone(), String::new())
                .map_err(|e| e.to_string())?;
            live.chat_store.flush().await.map_err(|e| e.to_string())
        })
    }

    /// Edit one of our own recent text messages.
    pub fn edit_message(
        &self,
        chat_jid: String,
        message_id: String,
        new_text: String,
    ) -> Task<Result<SendId, String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            if new_text.trim().is_empty() {
                return Err("new text must not be empty".to_string());
            }
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let stored = live
                .chat_store
                .own_message(&chat, &message_id)
                .await
                .map_err(|e| format!("database query failed: {e}"))?
                .ok_or_else(|| "message not found".to_string())?;
            if !stored.from_me || stored.revoked || stored.kind != MessageKind::Text {
                return Err("only our own non-deleted text messages can be edited".to_string());
            }
            if matches!(stored.status, MessageStatus::Pending | MessageStatus::Error) {
                return Err("message has not been sent".to_string());
            }
            if wacore::time::now_millis().saturating_sub(stored.timestamp.timestamp_millis())
                >= 15 * 60 * 1_000
            {
                return Err("messages can be edited for 15 minutes after sending".to_string());
            }
            let named = crate::mentions::resolve_for(
                &live.client,
                &live.names,
                stored.message.as_deref(),
                None,
            )
            .await;
            let content = edit_text_content(stored.message.as_deref(), new_text, &named);
            let result = live
                .client
                .edit_message_raw(
                    chat.clone(),
                    message_id.clone(),
                    content.clone(),
                    Default::default(),
                )
                .await
                .map_err(|e| e.to_string())?;
            if let Err(error) = live
                .chat_store
                .record_operation(&chat, result.message_id.as_str())
            {
                log::warn!("edit was sent but its acknowledgement could not be tracked: {error}");
            }
            let (sent_content, timestamp_ms) =
                sent_edit_content(&result.message).ok_or_else(|| {
                    "edit was sent but its protocol content or timestamp is missing".to_string()
                })?;
            let timestamp = velo_core::clock::from_millis(timestamp_ms)
                .ok_or_else(|| "edit was sent with an invalid timestamp".to_string())?;
            live.chat_store
                .record_edit(&chat, &message_id, sent_content, timestamp)
                .map_err(|e| format!("edit was sent but could not be saved locally: {e}"))?;
            live.chat_store
                .flush()
                .await
                .map_err(|e| format!("edit was sent but could not be saved locally: {e}"))?;
            let current = live
                .chat_store
                .own_message(&chat, &message_id)
                .await
                .map_err(|e| format!("edit was sent but its stored result could not be read: {e}"))?
                .ok_or_else(|| "the edited message is no longer available".to_string())?;
            if current.revoked
                || current
                    .edited_at
                    .is_none_or(|at| at.timestamp_millis() != timestamp_ms)
            {
                return Err(
                    "the message changed again before this edit was confirmed; reload it and retry"
                        .to_string(),
                );
            }
            Ok(result.message_id.into_string())
        })
    }

    /// Delete a message: locally, or for everyone when asked.
    ///
    /// Revoking for everyone uses the sender path, so it only covers our own
    /// messages; anyone else's is refused with the reason rather than sent as
    /// a revoke the server would reject.
    pub fn revoke_message(
        &self,
        chat_jid: String,
        message_id: String,
        for_everyone: bool,
    ) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            // A sender revoke names our row even if another group author
            // reused its id. Local deletes can still target an incoming row.
            let stored = if for_everyone {
                live.chat_store.own_message(&chat, &message_id).await
            } else {
                live.chat_store.message(&chat, &message_id).await
            }
            .map_err(|e| format!("database query failed: {e}"))?;
            if for_everyone {
                let stored = stored.ok_or_else(|| "message not found".to_string())?;
                if !stored.from_me {
                    return Err("only our own messages can be revoked for everyone".to_string());
                }
                if stored.revoked {
                    return Err("message was already deleted for everyone".to_string());
                }
                if matches!(stored.status, MessageStatus::Pending | MessageStatus::Error) {
                    return Err("message has not been sent".to_string());
                }
                if wacore::time::now_millis().saturating_sub(stored.timestamp.timestamp_millis())
                    > 2 * 24 * 60 * 60 * 1_000
                {
                    return Err(
                        "messages can be deleted for everyone for two days after sending"
                            .to_string(),
                    );
                }
                delete_and_record(
                    async {
                        let result = live.client.revoke_message_raw(
                            chat.clone(),
                            message_id.clone(),
                            whatsapp_rust::send::RevokeType::Sender,
                        ).await?;
                        if let Err(error) = live.chat_store.record_operation(&chat, result.message_id.as_str()) {
                            log::warn!("revoke was sent but its acknowledgement could not be tracked: {error}");
                        }
                        Ok::<_, whatsapp_rust::send::SendError>(result)
                    },
                    || {
                        live.chat_store
                            .record_revoke(&chat, &message_id, velo_core::clock::now_utc())
                    },
                    live.chat_store.flush(),
                )
                .await
            } else {
                // Local delete rides the app-state path, so linked devices
                // converge on it; the store catches up through the event
                // stream. What the store holds decides the key: a group
                // message from someone else names its sender.
                let (from_me, participant, timestamp) = match stored {
                    Some(stored) => (
                        stored.from_me,
                        (!stored.from_me && super::participant_keyed_chat(&chat)).then_some(stored.sender_jid),
                        stored.timestamp.timestamp_millis(),
                    ),
                    None => return Err("message not found".to_string()),
                };
                let target = whatsapp_rust::MessageRef::new(
                    &chat,
                    whatsapp_rust::MessageId::new(&message_id).map_err(|e| e.to_string())?,
                    participant.as_ref(),
                    from_me,
                ).map_err(|e| e.to_string())?;
                delete_and_record(
                    live.client.chat_actions().delete_message_for_me(
                        &target,
                        false,
                        Some(timestamp),
                    ),
                    || {
                        live.chat_store.record_delete_for_me(
                            &chat,
                            &message_id,
                            from_me,
                            participant.clone(),
                            timestamp,
                            velo_core::clock::now_utc(),
                        )
                    },
                    live.chat_store.flush(),
                )
                .await
            }
        })
    }

    /// A stored message as WhatsApp sent it, for another account to forward.
    pub fn stored_message(
        &self,
        chat_jid: String,
        message_id: String,
    ) -> Task<Result<MessageProto, String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            live.chat_store
                .message(&chat, &message_id)
                .await
                .map_err(|e| format!("database query failed: {e}"))?
                .ok_or_else(|| "message not found".to_string())?
                .message
                .ok_or_else(|| "that message has no forwardable content".to_string())
        })
    }

    /// Forward a stored message to another chat.
    ///
    /// The stored proto is forwarded, not rebuilt: media already on the CDN
    /// is relayed from the same blob rather than re-uploaded, which is what
    /// makes forwarding a photo cheap.
    pub fn forward_message(
        &self,
        source_chat_jid: String,
        message_id: String,
        target_chat_jid: String,
    ) -> Task<Result<SendId, String>> {
        let stored = self.stored_message(source_chat_jid, message_id);
        self.forward_from(
            async move { stored.await.map_err(|error| error.to_string())? },
            target_chat_jid,
        )
    }

    /// Forward the message `source` answers with, which another account may
    /// be the one to hold.
    pub fn forward_from(
        &self,
        source: impl Future<Output = Result<MessageProto, String>> + MaybeSend + 'static,
        target_chat_jid: String,
    ) -> Task<Result<SendId, String>> {
        let session = self.session.clone();
        let reload = self.reload.clone();
        self.exec.spawn(async move {
            let target: Jid = target_chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let proto = source.await?;
            let result = live
                .client
                .forward_message(target.clone(), &proto)
                .await
                .map_err(|e| e.to_string())?;
            // The forwarded copy owns this id. Registering it as an operation
            // too would make the store ignore its delivery acknowledgement.
            if let Err(error) = super::record_outgoing(
                &live.chat_store,
                &target,
                result.message_id.as_str(),
                &result.message,
                &live.resolve_chat_names,
            ) {
                log::warn!("a forwarded message could not be recorded: {error}");
            }
            reload.notify_one();
            Ok(result.message_id.into_string())
        })
    }

    /// Answer an interactive list message by selecting one of its rows.
    ///
    /// The row id is the caller's, taken from the list message the sender
    /// wrote. The library has no named helper for this, so the response proto
    /// is composed here and sent through the generic send, which is what
    /// `send select` in the CLI needs and what a script automating a bot
    /// menu is for.
    pub fn send_list_response(
        &self,
        to: String,
        title: String,
        row_id: String,
        reply_to: Option<String>,
    ) -> Task<Result<SendId, String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = to.parse().map_err(|_| "not a chat address".to_string())?;
            if row_id.is_empty() {
                return Err("a list selection needs a row id".to_string());
            }
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let context = match reply_to {
                Some(id) => Some(super::convert::quote_context(
                    &super::sends::quoted_for_reply(&live.chat_store, &chat, &id).await?,
                )),
                None => None,
            };
            let message = {
                let mut constructed: wa::Message = Default::default();
                constructed.list_response_message = whatsapp_rust::waproto::protobuf::MessageField::some({
                    let mut constructed: wa::message::ListResponseMessage = Default::default();
                    constructed.title = Some(title);
                    constructed.list_type =
                        Some(wa::message::list_response_message::ListType::SingleSelect);
                    constructed.single_select_reply = whatsapp_rust::waproto::protobuf::MessageField::some({
                        let mut constructed: wa::message::list_response_message::SingleSelectReply =
                            Default::default();
                        constructed.selected_row_id = Some(row_id);
                        constructed
                    });
                    constructed.context_info = context
                        .map(whatsapp_rust::waproto::protobuf::MessageField::some)
                        .unwrap_or_default();
                    constructed
                });
                constructed
            };
            let msg_id = live.client.generate_message_id();
            live.chat_store
                .record_operation(&chat, msg_id.as_str())
                .map_err(|error| format!("list response was not sent: {error}"))?;
            let options = whatsapp_rust::SendOptions::default().with_message_id(msg_id.clone());
            live.client
                .send(whatsapp_rust::SendRequest::new(&chat, message).with_options(options))
                .await
                .map(|result| result.message_id.to_string())
                .map_err(|e| e.to_string())
        })
    }

    /// Pin or unpin a conversation.
    pub fn pin_chat(&self, chat_jid: String, pin: bool) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let actions = live.client.chat_actions();
            if pin {
                actions.pin_chat(&chat).await.map_err(|e| e.to_string())
            } else {
                actions.unpin_chat(&chat).await.map_err(|e| e.to_string())
            }
        })
    }

    /// Mute a conversation, optionally for a bounded duration.
    ///
    /// `None` mutes indefinitely; `Some(0)` unmutes, which is how the CLI
    /// spells it.
    pub fn mute_chat(
        &self,
        chat_jid: String,
        duration_secs: Option<u64>,
    ) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            if chat.is_newsletter() {
                if duration_secs.is_some_and(|seconds| seconds != 0) {
                    return Err("channels support indefinite mute or unmute".to_string());
                }
                let muted = duration_secs != Some(0);
                live.client
                    .newsletter()
                    .set_admin_mute(&chat, muted)
                    .await
                    .map_err(|e| e.to_string())?;
                live.chat_store
                    .apply_channel_mutes(vec![(chat.to_string(), muted)])
                    .map_err(|e| e.to_string())?;
                return live.chat_store.flush().await.map_err(|e| e.to_string());
            }
            let actions = live.client.chat_actions();
            match duration_secs {
                Some(0) => actions.unmute_chat(&chat).await.map_err(|e| e.to_string()),
                Some(secs) => {
                    let until = mute_deadline_ms(whatsapp_rust::wacore::time::now_millis(), secs)
                        .ok_or_else(|| "mute duration is out of range".to_string())?;
                    actions
                        .mute_chat_until(&chat, until)
                        .await
                        .map_err(|e| e.to_string())
                }
                None => actions.mute_chat(&chat).await.map_err(|e| e.to_string()),
            }
        })
    }

    /// Block a person on this account, or unblock them.
    pub fn set_blocked(&self, jid: String, block: bool) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let person: Jid = jid
                .parse()
                .map_err(|_| "not a contact address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let blocking = live.client.blocking();
            let done = if block {
                blocking.block(&person).await
            } else {
                blocking.unblock(&person).await
            };
            done.map_err(|e| e.to_string())
        })
    }

    /// `jid` if this account has blocked it, as WhatsApp says now.
    pub fn find_blocked(&self, jid: String) -> Task<Result<Option<String>, String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let person: Jid = jid
                .parse()
                .map_err(|_| "not a contact address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let blocked = live
                .client
                .blocking()
                .is_blocked(&person)
                .await
                .map_err(|e| e.to_string())?;
            Ok(blocked.then_some(jid))
        })
    }

    /// Unmute one contact's status updates, on every device.
    ///
    /// A status mute is app state the account holds on the server, not a
    /// preference of this window: the phone reads the same record, so a
    /// contact it no longer shows as muted stays muted here until a mutation
    /// takes the record away. This is that mutation.
    ///
    /// The store is told the same thing the mutation says, because the server
    /// does not echo this device's own patch back: without it the muted list
    /// would keep the contact until the next sync from somewhere else.
    pub fn unmute_status_author(&self, jid: String) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let author: Jid = jid
                .parse()
                .map_err(|_| "not a contact address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            // A status mute is indexed by one wire spelling of a person, and
            // the server may hold it under either half of a PN/LID pair: the
            // mutes in one store were split between the two for the same
            // contacts. Write the unmute under every proven identity, or the
            // half left behind is replayed on the next sync and the contact
            // comes back.
            let identities = live
                .chat_store
                .chat_identities(&author.to_string())
                .await
                .map_err(|e| e.to_string())?;
            for identity in identities {
                let Ok(identity) = identity.parse::<Jid>() else {
                    continue;
                };
                live.client
                    .chat_actions()
                    .set_user_status_mute(&identity, false)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let now = velo_core::clock::now_utc();
            let mut action = wa::sync_action_value::UserStatusMuteAction::default();
            action.muted = Some(false);
            live.chat_store
                .handler()
                .handle_event(Arc::new(Event::UserStatusMuteUpdate(
                    UserStatusMuteUpdate::builder()
                        .jid(author)
                        .muted(false)
                        .timestamp(velo_core::clock::library(now))
                        .maybe_action_timestamp(Some(velo_core::clock::library(now)))
                        .action(Box::new(action))
                        .from_full_sync(false)
                        .build(),
                )));
            live.chat_store.flush().await.map_err(|e| e.to_string())
        })
    }

    /// Archive or unarchive a conversation.
    pub fn archive_chat(&self, chat_jid: String, archive: bool) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let actions = live.client.chat_actions();
            // Taken before the request: a message that arrives while it is on
            // its way is newer than the decision.
            let at = own_archive_time(&live.chat_store, &chat).await;
            let accepted = if archive {
                actions.archive_chat(&chat, None).await
            } else {
                actions.unarchive_chat(&chat, None).await
            };
            accepted.map_err(|e| e.to_string())?;
            // WhatsApp has accepted it, so a local failure must not read as a
            // refusal.
            record_own_archive(&live.chat_store, chat, archive, at);
            if let Err(e) = live.chat_store.flush().await {
                log::warn!("the archive change was accepted but not saved locally: {e}");
            }
            Ok(())
        })
    }

    /// Delete a conversation and its media, on every linked device and the
    /// phone. Irreversible: the caller confirms first.
    pub fn delete_chat(&self, chat_jid: String) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            if chat.is_newsletter() {
                // Deleting a channel has to unfollow it as well: the app-state
                // delete alone hides the chat while the server keeps the
                // subscription, so the channel sync would recreate the row.
                // If leaving fails, only continue when the server already says
                // this account is not subscribed.
                if let Err(leave_error) = live.client.newsletter().leave(&chat).await {
                    let still_subscribed = match live.client.newsletter().get_metadata(&chat).await
                    {
                        Ok(meta) => super::ops::channel_is_subscribed(meta.role.as_ref()),
                        Err(_) => true,
                    };
                    if still_subscribed {
                        return Err(leave_error.to_string());
                    }
                }
            }
            if chat.is_group() {
                // Bound the phone patch and our local copy to the same
                // snapshot. Locally generated notices have no wire key.
                let now = velo_core::clock::now_utc();
                let recent = live
                    .chat_store
                    .messages(&chat, None, 32)
                    .await
                    .map_err(|e| e.to_string())?;
                let boundary = recent
                    .iter()
                    .find(|m| m.group_membership.is_none())
                    .map_or(now.timestamp(), |m| m.timestamp.timestamp());
                let keys = recent
                    .into_iter()
                    .filter(|m| m.timestamp.timestamp() == boundary && m.group_membership.is_none())
                    .map(|m| (m.id, m.from_me, Some(m.sender_jid.to_string())))
                    .collect();
                let range = super::read_message_range(&chat, (boundary, keys));
                live.client
                    .chat_actions()
                    .delete_chat(&chat, true, Some(range.clone()))
                    .await
                    .map_err(|e| e.to_string())?;
                let mut action = wa::sync_action_value::DeleteChatAction::default();
                action.message_range = MessageField::some(range);
                let update = wacore::types::events::DeleteChatUpdate::builder()
                    .jid(chat)
                    .delete_media(true)
                    .timestamp(velo_core::clock::library(now))
                    .action(Box::new(action))
                    .from_full_sync(false)
                    .build();
                live.chat_store
                    .handler()
                    .handle_event(Arc::new(Event::DeleteChatUpdate(update)));
                return live.chat_store.flush().await.map_err(|e| e.to_string());
            }
            live.client
                .chat_actions()
                .delete_chat(&chat, true, None)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Clear a conversation's messages, keeping the chat in the list and
    /// starred messages in it.
    pub fn clear_chat(&self, chat_jid: String) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            live.client
                .chat_actions()
                .clear_chat_with_options(&chat, whatsapp_rust::ClearChatOptions::default(), None)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Save a contact to the phone's address book, the way WhatsApp's own
    /// "New contact" does. The number must be a phone-number address.
    pub fn save_contact(&self, jid: String, full_name: String) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let contact: Jid = jid
                .parse()
                .map_err(|_| "not a phone number address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let full_name = full_name.trim().to_owned();
            let first_name = full_name.split_whitespace().next().map(str::to_owned);
            live.client
                .chat_actions()
                .save_contact(&contact, Some(full_name), first_name, true)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Mark a conversation unread, keeping whatever is behind it unread too.
    pub fn mark_chat_unread(&self, chat_jid: String) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            live.client
                .chat_actions()
                .mark_chat_as_read(&chat, false, None)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Appear online to everyone. Awaited, unlike the chat states: there is
    /// no bubble to rename on failure, so the answer is the only signal.
    pub fn set_available(&self) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            live.client
                .presence()
                .set_available()
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Appear offline to everyone. Awaited, like [`Self::set_available`].
    pub fn set_unavailable(&self) -> Task<Result<(), String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            live.client
                .presence()
                .set_unavailable()
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Send the "recording audio" chat state. Fire and forget, like the
    /// composing and paused indicators it joins.
    pub fn send_recording(&self, jid_str: &str) {
        let session = self.session.clone();
        let jid_str = jid_str.to_string();

        self.exec.spawn(async move {
            let jid: Jid = match jid_str.parse() {
                Ok(j) => j,
                Err(e) => {
                    log::error!("Invalid JID {}: {}", observe_str(&jid_str), e);
                    return;
                }
            };

            let client = session
                .lock()
                .await
                .as_ref()
                .map(|live| live.client.clone());
            if let Some(client) = client
                && let Err(e) = client.chatstate().send_recording(&jid).await
            {
                log::warn!("Failed to send recording state: {}", e);
            }
        });
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;
    #[test]
    fn edited_reply_retains_context_and_uses_the_sent_protocol_clock() {
        let context = {
            let mut constructed: wa::ContextInfo = Default::default();
            constructed.stanza_id = Some("QUOTED".into());
            constructed.participant = Some("peer@example.invalid".into());
            constructed.quoted_message = MessageField::some({
                let mut constructed: wa::Message = Default::default();
                constructed.conversation = Some("quoted".into());
                constructed
            });
            constructed
        };
        let original = {
            let mut constructed: wa::Message = Default::default();
            constructed.extended_text_message = MessageField::some({
                let mut constructed: wa::message::ExtendedTextMessage = Default::default();
                constructed.text = Some("original".into());
                constructed.context_info = MessageField::some(context.clone());
                constructed
            });
            constructed
        };
        let edited = edit_text_content(Some(&original), "replacement".into(), &[]);
        let sent = {
            let mut constructed: wa::Message = Default::default();
            constructed.protocol_message = MessageField::some({
                let mut constructed: wa::message::ProtocolMessage = Default::default();
                constructed.timestamp_ms = Some(1_700_000_050_123);
                constructed.edited_message = MessageField::some(edited);
                constructed
            });
            constructed
        };
        let (body, timestamp) = sent_edit_content(&sent).unwrap();
        let extended = body.extended_text_message.as_option().unwrap();
        assert_eq!(extended.text.as_deref(), Some("replacement"));
        assert_eq!(extended.context_info.as_option().unwrap(), &context);
        assert_eq!(timestamp, 1_700_000_050_123);
    }
}

fn mute_deadline_ms(now_ms: i64, seconds: u64) -> Option<i64> {
    i64::try_from(seconds)
        .ok()?
        .checked_mul(1_000)?
        .checked_add(now_ms)
}

#[cfg(test)]
mod mute_deadline_tests {
    #[test]
    fn duration_uses_milliseconds_and_rejects_overflow() {
        assert_eq!(super::mute_deadline_ms(1000, 60), Some(61000));
        assert_eq!(super::mute_deadline_ms(1000, u64::MAX), None);
        assert_eq!(super::mute_deadline_ms(i64::MAX, 1), None);
    }
}
