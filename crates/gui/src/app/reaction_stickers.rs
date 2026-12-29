//! The pictures of the stickers people reacted with.
//!
//! A message names them and carries none. Each is fetched once, when a
//! message that has it is on screen, and drawn everywhere from here.

use super::*;
use velo_core::{ChatMessage, MediaType};

/// Pictures kept. The oldest goes first.
const HELD: usize = 256;
/// Fetched at once.
const AT_ONCE: usize = 3;
/// WhatsApp's own animated stickers stop at half of this.
const MOST_BYTES: u64 = 1024 * 1024;

/// By the key of their reaction, which is the picture's own hash.
#[derive(Default)]
pub(super) struct ReactionStickers {
    held: IndexMap<String, MediaContent>,
    asked: HashSet<String>,
    waiting: VecDeque<String>,
    running: usize,
}

impl ReactionStickers {
    /// Keep what there is of a picture, and never less than was there.
    pub(super) fn remember(&mut self, key: &str, picture: &MediaContent) {
        if let Some(held) = self.held.get_mut(key) {
            if held.data.is_empty() && !picture.data.is_empty() {
                *held = picture.clone();
            }
            return;
        }
        if self.held.len() >= HELD {
            self.held.shift_remove_index(0);
        }
        self.held.insert(key.to_owned(), picture.clone());
    }

    /// The picture as a message holds it: what it is, without its bytes.
    pub(super) fn named(&self, key: &str) -> Option<MediaContent> {
        let mut picture = self.held.get(key)?.clone();
        picture.data = Arc::default();
        Some(picture)
    }

    /// Ask again for the ones that did not arrive.
    pub(super) fn retry(&mut self) {
        let held = &self.held;
        let waiting = &self.waiting;
        self.asked.retain(|key| {
            waiting.contains(key) || held.get(key).is_some_and(|held| !held.data.is_empty())
        });
    }
}

impl WhatsAppApp {
    /// One sticker reaction's picture, once it is here.
    pub(crate) fn reaction_sticker(&self, key: &str, cx: &App) -> Option<RetainedImage> {
        let picture = self
            .reaction_stickers
            .held
            .get(key)
            .filter(|picture| !picture.data.is_empty())?;
        self.get_decoded_image(key, picture, cx)
    }

    /// The pictures of a message's sticker reactions that are here.
    pub(crate) fn reaction_sticker_images(
        &self,
        message: &ChatMessage,
        cx: &App,
    ) -> HashMap<String, RetainedImage> {
        message
            .reactions
            .keys()
            .filter(|key| velo_core::is_sticker_reaction(key))
            .filter_map(|key| Some((key.clone(), self.reaction_sticker(key, cx)?)))
            .collect()
    }

    /// The ones the timeline has not asked for yet. None while photos and
    /// stickers are not to be downloaded by themselves.
    pub(crate) fn unasked_reaction_stickers(
        &self,
        message: &ChatMessage,
    ) -> Vec<(String, MediaContent)> {
        if message.reaction_stickers.is_empty()
            || !crate::labs::current()
                .auto_download
                .includes(&MediaType::Sticker)
        {
            return Vec::new();
        }
        message
            .reaction_stickers
            .iter()
            .filter(|(key, _)| !self.reaction_stickers.asked.contains(*key))
            .map(|(key, picture)| (key.clone(), picture.clone()))
            .collect()
    }

    pub(crate) fn want_reaction_stickers(
        &mut self,
        stickers: Vec<(String, MediaContent)>,
        cx: &mut Context<Self>,
    ) {
        let known = &mut self.reaction_stickers;
        for (key, picture) in stickers {
            if !known.asked.insert(key.clone()) {
                continue;
            }
            known.remember(&key, &picture);
            if known
                .held
                .get(&key)
                .is_some_and(|held| held.data.is_empty())
            {
                known.waiting.push_back(key);
            }
        }
        self.fetch_reaction_stickers(cx);
    }

    fn fetch_reaction_stickers(&mut self, cx: &mut Context<Self>) {
        while self.reaction_stickers.running < AT_ONCE {
            let Some(key) = self.reaction_stickers.waiting.pop_front() else {
                return;
            };
            let Some(picture) = self.reaction_stickers.held.get(&key) else {
                continue;
            };
            let downloadable = picture
                .downloadable
                .clone()
                .filter(|file| file.file_length <= MOST_BYTES);
            let cached = self.media_cache().zip(picture.cache_key.clone());
            self.reaction_stickers.running += 1;
            cx.spawn(async move |entity: WeakEntity<Self>, cx| {
                let mut bytes = None;
                if let Some((cache, name)) = cached {
                    bytes = cx
                        .background_spawn(async move {
                            if cache.defers_message_media() {
                                cache.read_deferred(&name, MOST_BYTES as usize)
                            } else {
                                cache.read(&name)
                            }
                        })
                        .await
                        .ok();
                }
                if bytes.is_none()
                    && let Some(file) = downloadable
                    && let Ok(Some(answer)) = entity.update(cx, |app, _| {
                        let client = app.client.as_ref()?;
                        Some(client.download_downloadable_media(file))
                    })
                {
                    bytes = download_with_timeout(answer).await.ok();
                }
                let _ = entity.update(cx, |app, cx| {
                    let stickers = &mut app.reaction_stickers;
                    stickers.running = stickers.running.saturating_sub(1);
                    if let Some(bytes) = bytes
                        && let Some(held) = stickers.held.get_mut(&key)
                    {
                        held.data = bytes;
                        held.data_is_preview = false;
                        cx.notify();
                    }
                    app.fetch_reaction_stickers(cx);
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(bytes: &[u8]) -> MediaContent {
        MediaContent::sticker(Arc::new(bytes.to_vec()), "image/webp".into(), false, false)
    }

    #[test]
    fn a_picture_that_is_here_is_not_lost_to_one_without_bytes() {
        let mut stickers = ReactionStickers::default();
        stickers.remember("a", &picture(b""));
        stickers.remember("a", &picture(b"webp"));
        stickers.remember("a", &picture(b""));
        assert_eq!(stickers.held["a"].data.as_slice(), b"webp");
        assert!(stickers.named("a").unwrap().data.is_empty());
        assert!(stickers.named("b").is_none());
    }

    #[test]
    fn only_the_ones_that_did_not_arrive_are_asked_for_again() {
        let mut stickers = ReactionStickers::default();
        for (key, bytes) in [("here", b"webp".as_slice()), ("lost", b"")] {
            stickers.remember(key, &picture(bytes));
            stickers.asked.insert(key.to_owned());
        }
        stickers.retry();
        assert!(stickers.asked.contains("here"));
        assert!(!stickers.asked.contains("lost"));
    }

    #[test]
    fn the_pictures_held_are_bounded() {
        let mut stickers = ReactionStickers::default();
        for n in 0..HELD + 5 {
            stickers.remember(&n.to_string(), &picture(b"webp"));
        }
        assert_eq!(stickers.held.len(), HELD);
        assert!(!stickers.held.contains_key("0"));
    }
}
