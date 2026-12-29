//! The message a reply points back at.

use serde::{Deserialize, Serialize};

/// A one-line summary of the message being replied to.
///
/// Deliberately a snapshot rather than a reference: the original may be
/// outside the loaded window, deleted, or in a chat the store has since
/// pruned, and a reply must still render its quote. [`Self::message_id`] is
/// what lets the UI jump to the original *when* it is present, and the
/// snapshot is what it falls back to when it is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotedMessage {
    /// Id of the original, for the jump-to-original gesture.
    pub message_id: String,
    /// JID of whoever wrote it, which is what colours the quote bar — the
    /// same hue that person has everywhere else.
    pub sender: String,
    /// Display name at the time of quoting.
    pub sender_name: String,
    /// One line of the original: its text, or a poll's question. Empty for a
    /// media-only message, where [`Self::kind`] is what there is to say.
    pub preview: String,
    /// What the original was, when it was not text.
    pub kind: Option<QuotedKind>,
    /// Whether the original is a status update rather than a message of the
    /// chat this answers in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_status: bool,
    /// The group the original is in, when this answers it in private.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_chat: Option<String>,
}

/// The non-text shape of a quoted message, so the quote can say `Photo`
/// rather than nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotedKind {
    Image,
    Video,
    Audio,
    Document,
    Sticker,
    Poll,
}

impl QuotedKind {
    /// The kind a quote of this media would carry.
    ///
    /// One mapping, so the reply drawn on this side and the quote sent to the
    /// other are describing the same thing.
    pub fn of(media_type: &crate::MediaType) -> Option<Self> {
        use crate::MediaType;
        match media_type {
            MediaType::Image => Some(Self::Image),
            MediaType::Video => Some(Self::Video),
            MediaType::Audio => Some(Self::Audio),
            MediaType::Document => Some(Self::Document),
            MediaType::Sticker => Some(Self::Sticker),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Photo",
            Self::Video => "Video",
            Self::Audio => "Voice message",
            Self::Document => "Document",
            Self::Sticker => "Sticker",
            Self::Poll => "Poll",
        }
    }
}

impl QuotedMessage {
    /// The line to draw under the sender's name.
    ///
    /// A caption wins over the media label: it is what the person actually
    /// wrote, and repeating `Photo` when there is a caption tells the reader
    /// less than the caption does.
    pub fn summary(&self) -> &str {
        if !self.preview.is_empty() {
            &self.preview
        } else {
            self.kind.map_or("Message", QuotedKind::label)
        }
    }

    /// Whether the envelope left out what the original said, so the original
    /// itself has to be asked. A media kind says enough on its own; a poll
    /// without its question does not.
    pub fn lacks_original(&self) -> bool {
        self.preview.trim().is_empty() && matches!(self.kind, None | Some(QuotedKind::Poll))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(preview: &str, kind: Option<QuotedKind>) -> QuotedMessage {
        QuotedMessage {
            message_id: "ABC".to_string(),
            sender: "a@s.whatsapp.net".to_string(),
            sender_name: "Ana".to_string(),
            preview: preview.to_string(),
            kind,
            from_status: false,
            from_chat: None,
        }
    }

    #[test]
    fn text_is_quoted_verbatim() {
        assert_eq!(
            quoted("e o áudio, tá saindo?", None).summary(),
            "e o áudio, tá saindo?"
        );
    }

    #[test]
    fn media_without_a_caption_names_its_kind() {
        assert_eq!(quoted("", Some(QuotedKind::Image)).summary(), "Photo");
        assert_eq!(
            quoted("", Some(QuotedKind::Audio)).summary(),
            "Voice message"
        );
    }

    #[test]
    fn a_caption_wins_over_the_media_label() {
        assert_eq!(
            quoted("no sítio", Some(QuotedKind::Image)).summary(),
            "no sítio"
        );
    }

    #[test]
    fn an_unknown_original_is_still_called_a_message() {
        assert_eq!(quoted("", None).summary(), "Message");
    }

    #[test]
    fn only_a_quote_that_says_nothing_asks_for_its_original() {
        assert!(quoted("", None).lacks_original());
        assert!(quoted(" ", Some(QuotedKind::Poll)).lacks_original());
        assert!(!quoted("Which day?", Some(QuotedKind::Poll)).lacks_original());
        assert!(!quoted("", Some(QuotedKind::Image)).lacks_original());
    }
}
