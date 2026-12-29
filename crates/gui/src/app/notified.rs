//! What a notification Velo draws itself asks of the app: opening the chat,
//! answering, reacting and muting without the window.

use gpui::{Context, Window};
use velo_core::{ChatMessage, ForMe, MediaType, MessageStatus};
use velo_ipc::ChatAction;

use super::{WhatsAppApp, newest_shared_message, notification_tag};
use crate::own_notification::{PHOTO_SHAPE, Person, Photo, Words};
use crate::retained_image::RetainedImage;

/// Two pixels for each one it is wide, at the usual size.
const PHOTO_WIDTH: u32 = 604;

/// What a card says about `message`.
pub(super) fn words(message: &ChatMessage) -> Words {
    let line = message.preview_text();
    let picture = photo(message);
    let written = message.media.as_ref().map_or(&message.content, |media| {
        media
            .caption
            .as_ref()
            .filter(|caption| !caption.is_empty())
            .unwrap_or(&message.content)
    });
    let text = if picture.is_some() {
        written.clone()
    } else {
        line.clone()
    };
    Words {
        message: message.id.clone(),
        sender: Person {
            id: message.sender.clone(),
            name: message.author_label().into_owned(),
        },
        tags: (text == message.content)
            .then(|| message.mentions.clone())
            .flatten()
            .unwrap_or_default(),
        line,
        text,
        picture,
        for_me: message.for_me.is_some(),
        reply: message.for_me == Some(ForMe::Reply),
    }
}

/// The small picture that came with a photo or a video.
fn photo(message: &ChatMessage) -> Option<Photo> {
    let media = message.media.as_ref()?;
    if !matches!(media.media_type, MediaType::Image | MediaType::Video) {
        return None;
    }
    // What arrives with the message is small. A whole photo is not for here.
    if media.data.is_empty() || media.data.len() > 1024 * 1024 {
        return None;
    }
    let picture = image::load_from_memory(&media.data).ok()?;
    // Cut to the shape it is shown in, and never made larger.
    let wide = picture.width().min(PHOTO_WIDTH);
    let high = (wide as f32 * PHOTO_SHAPE).round().max(1.) as u32;
    let picture = picture.resize_to_fill(wide, high, image::imageops::FilterType::Triangle);
    let mut png = std::io::Cursor::new(Vec::new());
    picture
        .into_rgb8()
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.into_inner());
    Some(Photo(RetainedImage::new(image)))
}

impl WhatsAppApp {
    pub(crate) fn open_notified_chat(
        &mut self,
        chat: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.elsewhere(chat).is_some() {
            self.open_elsewhere(chat, window, cx);
        } else {
            self.open_system_notification(&notification_tag(chat), window, cx);
        }
    }

    pub(crate) fn notified_chat_is_unread(&self, chat: &str) -> bool {
        self.notified_chat(chat)
            .is_some_and(|chat| chat.unread_count > 0 || chat.manually_unread)
    }

    /// The picture of the chat a card is about.
    pub(crate) fn notified_picture(&self, chat: &str) -> Option<String> {
        if self.elsewhere(chat).is_some() {
            return self.notified_chat(chat)?.avatar_cache_key.clone();
        }
        self.person_picture(chat)
    }

    /// Your reaction to `message`, if there is one.
    pub(crate) fn notified_reaction(&self, chat: &str, message: &str) -> Option<String> {
        if self.elsewhere(chat).is_some() {
            return self.reaction_elsewhere(chat, message);
        }
        let chat = self.find_chat(chat)?;
        let message = chat.messages.iter().rev().find(|m| m.id == message)?;
        let own = self.own_addresses();
        message
            .reactions
            .iter()
            .find(|(_, senders)| senders.iter().any(|sender| own.contains(sender)))
            .map(|(emoji, _)| emoji.clone())
    }

    /// How many messages saying `text` did not get out to `chat`.
    pub(crate) fn failed_replies(&self, chat: &str, text: &str) -> usize {
        if self.elsewhere(chat).is_some() {
            return self.failed_replies_elsewhere(chat, text);
        }
        self.find_chat(chat).map_or(0, |chat| {
            let failed = |m: &&ChatMessage| {
                m.is_from_me && m.status == MessageStatus::Failed && m.content == text
            };
            chat.messages.iter().filter(failed).count()
        })
    }

    /// Answer `chat`, which also reads it. `false` when Velo is not connected,
    /// and then nothing was sent.
    pub(crate) fn reply_from_notification(
        &mut self,
        chat: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.elsewhere(chat).is_some() {
            return self.reply_elsewhere(chat, text);
        }
        if !self.can_send() {
            return false;
        }
        let Some(through) = self.find_chat(chat).map(|chat| newest_shared_message(chat)) else {
            return false;
        };
        let Some(client) = &self.client else {
            return false;
        };
        let local_id = Self::next_local_id("local");
        client.send_message(
            chat,
            text,
            local_id.clone(),
            None,
            velo_core::OutgoingMentions::default(),
            None,
        );
        if crate::labs::current().receipts_after_reply() {
            client.mark_chat_read_aloud(chat, through);
        } else {
            client.mark_chat_read(chat, through);
        }
        self.add_message_to_chat(
            chat,
            ChatMessage::new_outgoing(local_id, text.to_owned()),
            cx,
        );
        if let Some(chat) = self.find_chat_mut(chat) {
            chat.mark_as_read();
        }
        self.invalidate_chat_cache();
        self.invalidate_message_cache(chat, cx);
        if self.selected_chat.as_deref() == Some(chat) {
            self.scroll_to_last_message();
        }
        cx.notify();
        true
    }

    /// React to `message`, or take the reaction back if it is there already.
    pub(crate) fn react_from_notification(
        &mut self,
        chat: String,
        message: String,
        emoji: &str,
        cx: &mut Context<Self>,
    ) {
        if self.elsewhere(&chat).is_some() {
            self.react_elsewhere(chat, message, emoji, cx);
            return;
        }
        let own = self.own_addresses();
        let Some(me) = own.first().filter(|_| self.can_send()) else {
            return;
        };
        let given = self.notified_reaction(&chat, &message);
        let send = if given.as_deref() == Some(emoji) {
            ""
        } else {
            emoji
        };
        let Some(client) = &self.client else {
            return;
        };
        client.send_reaction(&chat, &message, send);
        if !send.is_empty() {
            crate::components::emoji_grid::record(send);
        }
        if let Some(open) = self.find_chat_mut(&chat) {
            // One given on the phone can stand under the other address.
            for person in &own {
                open.add_reaction(&message, String::new(), person.clone());
            }
            if !send.is_empty() {
                open.add_reaction(&message, send.to_owned(), me.clone());
            }
        }
        self.invalidate_message_cache(&chat, cx);
        cx.notify();
    }

    /// The bell on a busy group's card.
    pub(crate) fn mute_from_notification(&mut self, chat: String, cx: &mut Context<Self>) {
        let action = ChatAction::Mute(Some(super::chat_actions::MUTE_EIGHT_HOURS));
        if self.elsewhere(&chat).is_some() {
            self.act_elsewhere(&chat, action, cx);
            return;
        }
        self.run_chat_action(chat, action, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use velo_core::{Chat, MediaContent};

    use super::*;

    const PEER: &str = "peer@example.invalid";

    fn photo_message(caption: &str) -> ChatMessage {
        let mut message = ChatMessage::new_incoming("m".into(), PEER.into(), caption.into());
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(100, 200)
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let jpeg = Arc::new(jpeg.into_inner());
        message.media = Some(MediaContent::image(jpeg, "image/jpeg".into(), true));
        message
    }

    #[test]
    fn a_photo_is_shown_with_its_words_and_named_in_one_line() {
        let shown = words(&photo_message("The lake"));
        let picture = shown.picture.unwrap();
        let picture = image::load_from_memory(&picture.0.bytes).unwrap();
        // Cut, not stretched and not enlarged.
        assert_eq!((picture.width(), picture.height()), (100, 56));
        assert_eq!(shown.text, "The lake");
        assert!(shown.line.ends_with("The lake") && shown.line != "The lake");
        assert_eq!(words(&photo_message("")).text, "");
    }

    #[test]
    fn tags_and_answers_to_you_are_kept() {
        let mut message = ChatMessage::new_incoming("m".into(), PEER.into(), "@Noor hi".into());
        message.mentions = Some(std::iter::once(0..5).collect());
        message.for_me = Some(ForMe::Reply);
        let shown = words(&message);
        assert_eq!(shown.tags.first(), Some(&(0..5)));
        assert!(shown.for_me && shown.reply);
    }

    #[gpui::test]
    fn nothing_is_sent_or_read_without_a_connection(cx: &mut gpui::TestAppContext) {
        let (mut cx, app) = crate::app::body::tests::connected_app_fixture(cx);
        app.update_in(&mut cx, |app, _, cx| {
            let mut chat = Chat::with_name(PEER.into(), "Peer".into());
            chat.unread_count = 2;
            app.chats = vec![Arc::new(chat)];
            assert!(app.notified_chat_is_unread(PEER));
            app.app_state = crate::app::AppState::Offline;
            assert!(!app.reply_from_notification(PEER, "tea", cx));
            assert!(app.notified_chat_is_unread(PEER));
            assert_eq!(app.failed_replies(PEER, "tea"), 0);
            let mut failed = ChatMessage::new_outgoing("local_1".into(), "tea".into());
            failed.status = MessageStatus::Failed;
            app.add_message_to_chat(PEER, failed, cx);
            assert_eq!(app.failed_replies(PEER, "tea"), 1);
        });
    }
}
