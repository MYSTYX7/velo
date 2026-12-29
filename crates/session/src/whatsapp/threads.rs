//! Replies under a community announcement: listing them, sending one, and
//! saying how many there are.
//!
//! They are no part of the conversation, so none of this draws a bubble. An
//! announcement carries only its count, and the replies themselves are read
//! when somebody opens them.

use std::collections::HashSet;
use std::sync::Arc;

use log::warn;
use velo_chat_store::ChatStore;
use velo_core::{ChatMessage, UiEvent};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore;
use whatsapp_rust::wacore::types::events::InboundMessage;
use whatsapp_rust::wacore_binary::jid::{Jid, JidExt as _};
use whatsapp_rust::waproto::whatsapp as wa;

use super::WhatsAppClient;
use super::ui_queue::Sender as UiEventSender;
use crate::exec::Task;
use crate::names::NameBook;

/// How many replies one opening brings: the newest.
const REPLIES: i64 = 300;

/// The announcement an incoming message answers, if it is a reply to one.
///
/// The library opens a sealed reply and hands over its plain content, with
/// what it answers beside it. One it could not open is still a reply.
pub(super) fn answered(inbound: &InboundMessage) -> Option<String> {
    inbound
        .comment_target
        .as_ref()
        .and_then(|key| key.id.clone())
        .or_else(|| velo_chat_store::thread_reply_parent(&inbound.message).map(str::to_owned))
        .filter(|id| inbound.info.source.chat.is_group() && !id.is_empty())
}

/// Tell the front ends how many replies these announcements have now. Once
/// for each, however many replies a batch brought.
pub(super) async fn publish_counts(
    chat_store: &ChatStore,
    client: &Arc<Client>,
    names: &NameBook,
    ui: &UiEventSender,
    answered: Vec<(Jid, String)>,
) {
    let mut told = HashSet::new();
    for (chat, message_id) in answered {
        if !told.insert((chat.to_non_ad_string(), message_id.clone())) {
            continue;
        }
        let count = match chat_store
            .thread_reply_counts(&chat, vec![message_id.clone()])
            .await
        {
            Ok(mut counts) => counts.remove(&message_id).unwrap_or(0),
            Err(error) => {
                warn!(
                    "could not count the replies under a message in {}: {error}",
                    chat.observe()
                );
                continue;
            }
        };
        let Some(chat_jid) = names.chat_key(client, &chat).await else {
            continue;
        };
        let _ = ui.send(UiEvent::RepliesChanged {
            chat_jid,
            message_id,
            count,
        });
    }
}

impl WhatsAppClient {
    /// Fold the reply counts into a page. Best-effort, like the reactions.
    pub(super) async fn hydrate_reply_counts(
        chat_store: &Arc<ChatStore>,
        chat_jid: &Jid,
        msgs: &mut [ChatMessage],
    ) {
        if !chat_jid.is_group() || msgs.is_empty() {
            return;
        }
        let ids = msgs.iter().map(|msg| msg.id.clone()).collect();
        match chat_store.thread_reply_counts(chat_jid, ids).await {
            Ok(counts) => {
                for msg in msgs {
                    msg.replies = counts.get(&msg.id).copied().unwrap_or(0);
                }
            }
            Err(e) => warn!("failed to count replies in {}: {e}", chat_jid.observe()),
        }
    }

    /// The replies under one announcement, oldest first.
    pub fn thread_replies(
        &self,
        chat_jid: String,
        message_id: String,
    ) -> Task<Result<Vec<ChatMessage>, String>> {
        let session = self.session.clone();
        self.exec.spawn(async move {
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let chat = chat_jid
                .parse::<Jid>()
                .map_err(|_| "invalid chat jid".to_string())?;
            let rows = live
                .chat_store
                .thread_replies(&chat, &message_id, REPLIES)
                .await
                .map_err(|e| format!("the replies could not be read: {e}"))?;
            Ok(Self::hydrate_message_page(
                &live.chat_store,
                &live.client,
                &live.names,
                &chat,
                rows,
                0,
            )
            .await)
        })
    }

    /// Reply under an announcement. Done once the server has it and it is
    /// kept here, since nothing echoes it back.
    pub fn send_thread_reply(
        &self,
        chat_jid: String,
        message_id: String,
        text: String,
    ) -> Task<Result<(), String>> {
        let session = self.session.clone();
        let ui = self.ui_sender.clone();
        self.exec.spawn(async move {
            let text = text.trim();
            if text.is_empty() {
                return Err("a reply needs some text".to_string());
            }
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let store = &live.chat_store;
            let parent = store
                .message(&chat, &message_id)
                .await
                .map_err(|e| format!("database query failed: {e}"))?
                .filter(|parent| !parent.revoked)
                .ok_or_else(|| "the message is no longer available".to_string())?;
            let author = (!parent.from_me).then_some(parent.sender_jid);
            let target = whatsapp_rust::MessageRef::new(
                &chat,
                whatsapp_rust::MessageId::new(&message_id).map_err(|e| e.to_string())?,
                author.as_ref(),
                parent.from_me,
            )
            .map_err(|e| e.to_string())?;
            let sent = live
                .client
                .comments()
                .send_text(&target, text)
                .await
                .map_err(|e| e.to_string())?;
            let mut body = wa::Message::default();
            body.extended_text_message.get_or_insert_default().text = Some(text.to_owned());
            // It is out: a failure to keep it is not a failure to send it, and
            // saying so would have the person send it twice.
            let kept = store.record_thread_reply(
                chat.clone(),
                message_id.clone(),
                sent.message_id.to_string(),
                body,
                velo_core::clock::now_utc(),
            );
            let kept = match kept {
                Ok(()) => store.flush().await,
                Err(error) => Err(error),
            };
            if let Err(error) = kept {
                warn!("a reply was sent but could not be saved here: {error}");
            }
            publish_counts(
                store,
                &live.client,
                &live.names,
                &ui,
                vec![(chat, message_id)],
            )
            .await;
            Ok(())
        })
    }
}
