//! Messages for other chats, shown inside the window while it is in front.
//!
//! One card for a chat, however much it writes, and one place for all of
//! them: the newest lies in front, and pointing at it lays them out. Nothing
//! changes places while the mouse is on it. A notification of the system is
//! for when Velo is not what somebody is looking at.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, Entity, IntoElement, Render, Task, WeakEntity, Window};
use velo_core::{ChatMessage, MediaType};

use super::WhatsAppApp;
use crate::components::file_badge::extension_label;
use crate::retained_image::RetainedImage;

/// How long a card stays after its last message, in milliseconds.
const LIFE: u64 = 6_000;
/// How long the cards stay once the mouse has left them.
const LEAVE: u64 = 2_500;
/// How long a chat that never stops keeps its card.
const BUSY_LIFE: u64 = 20_000;
/// A chat whose card went while it was busy gets the next one after this long
/// without a message, or when somebody asks for the reader.
const QUIET: u64 = 20_000;
/// How many messages of one card make a sound.
const SOUNDS: usize = 5;
/// How many of a card's messages are written out.
const LINES: usize = 2;
/// How many people a card remembers for their pictures.
const PEOPLE: usize = 3;
const TICK: Duration = Duration::from_millis(250);
/// A picture's longer side, enough for the size it is shown at.
const SMALL: u32 = 168;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Person {
    pub id: String,
    pub name: String,
}

/// What a message brought to look at.
#[derive(Clone)]
pub enum Look {
    Nothing,
    Photo(Option<RetainedImage>),
    Video(Option<RetainedImage>),
    Sticker(Option<RetainedImage>),
    /// With the letters of its type.
    File(Option<String>),
    /// The shape of the sound, and its seconds.
    Voice(Option<Arc<Vec<u8>>>, Option<u32>),
    Poll,
}

/// What one message says on a card.
#[derive(Clone)]
pub struct Said {
    pub message: String,
    pub sender: Person,
    pub text: String,
    pub look: Look,
    /// Tags the reader or answers them.
    pub for_me: bool,
}

pub struct Incoming {
    pub chat: String,
    pub title: String,
    pub group: bool,
    pub said: Said,
}

pub struct Card {
    /// Never reused, so an element keyed by it is never another card's.
    pub serial: u64,
    pub chat: String,
    pub title: String,
    pub group: bool,
    pub count: usize,
    /// The last ones, oldest first. Never empty.
    pub said: VecDeque<Said>,
    /// Who wrote, the last one first.
    pub writers: Vec<Person>,
    /// How many different people wrote.
    pub people: usize,
    everybody: std::collections::HashSet<String>,
    born: u64,
    latest: u64,
    until: u64,
}

impl Card {
    pub fn newest(&self) -> &Said {
        self.said.back().expect("a card starts with a message")
    }

    fn busy(&self) -> bool {
        self.count > SOUNDS
    }
}

/// The cards and their rules, with the clock handed in.
#[derive(Default)]
pub struct Cards {
    /// In front first.
    shown: Vec<Card>,
    quiet: HashMap<String, u64>,
    next: u64,
}

impl Cards {
    /// Take a message in. Answers whether it may make a sound.
    ///
    /// While the cards are `held` by the mouse a new chat goes behind the
    /// others, so that no click lands on another chat than the one meant.
    fn receive(&mut self, incoming: Incoming, held: bool, now: u64) -> bool {
        let Incoming {
            chat,
            title,
            group,
            said,
        } = incoming;
        self.quiet
            .retain(|_, last| now.saturating_sub(*last) < QUIET);
        if let Some(last) = self.quiet.get_mut(&chat) {
            if !said.for_me {
                *last = now;
                return false;
            }
            self.quiet.remove(&chat);
        }
        let for_me = said.for_me;
        let index = match self.shown.iter().position(|card| card.chat == chat) {
            Some(index) => index,
            None => {
                self.next += 1;
                self.shown.push(Card {
                    serial: self.next,
                    chat,
                    title: String::new(),
                    group,
                    count: 0,
                    said: VecDeque::new(),
                    writers: Vec::new(),
                    people: 0,
                    everybody: Default::default(),
                    born: now,
                    latest: now,
                    until: now,
                });
                self.shown.len() - 1
            }
        };
        let card = &mut self.shown[index];
        card.title = title;
        card.count += 1;
        card.latest = now;
        card.until = (now + LIFE).min((card.born + BUSY_LIFE).max(card.until));
        card.writers.retain(|who| who.id != said.sender.id);
        card.writers.insert(0, said.sender.clone());
        card.writers.truncate(PEOPLE);
        if card.everybody.insert(said.sender.id.clone()) {
            card.people += 1;
        }
        card.said.push_back(said);
        while card.said.len() > LINES {
            card.said.pop_front();
        }
        let sound = for_me || !card.busy();
        if !held {
            self.settle();
        }
        sound
    }

    /// The newest to the front.
    fn settle(&mut self) {
        self.shown
            .sort_by_key(|card| std::cmp::Reverse((card.latest, card.serial)));
    }

    /// The mouse has gone: everything stays a moment more.
    fn let_go(&mut self, now: u64) {
        for card in &mut self.shown {
            card.until = card.until.max(now + LEAVE);
        }
        self.settle();
    }

    /// Take down what is due. Answers whether anything went.
    fn expire(&mut self, now: u64) -> bool {
        let before = self.shown.len();
        let quiet = &mut self.quiet;
        self.shown.retain(|card| {
            let stays = card.until > now;
            if !stays && card.busy() {
                quiet.insert(card.chat.clone(), card.latest);
            }
            stays
        });
        self.shown.len() != before
    }

    /// Close one card by hand. A busy chat is closed because it is too much.
    fn close(&mut self, chat: &str) {
        let quiet = &mut self.quiet;
        self.shown.retain(|card| {
            let stays = card.chat != chat;
            if !stays && card.busy() {
                quiet.insert(card.chat.clone(), card.latest);
            }
            stays
        });
    }

    /// The chat has been read, here or on the phone.
    fn read(&mut self, chat: &str) -> bool {
        let before = self.shown.len();
        self.shown.retain(|card| card.chat != chat);
        self.shown.len() != before
    }
}

/// The view over the conversation.
pub struct MessagePile {
    app: WeakEntity<WhatsAppApp>,
    cards: Cards,
    clock: wacore::time::Instant,
    /// The mouse is on them.
    over: bool,
    sweeper: Option<Task<()>>,
}

impl MessagePile {
    pub(super) fn new(app: WeakEntity<WhatsAppApp>) -> Self {
        Self {
            app,
            cards: Cards::default(),
            clock: wacore::time::Instant::now(),
            over: false,
            sweeper: None,
        }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub fn cards(&self) -> &[Card] {
        &self.cards.shown
    }

    /// Whether the cards are laid out one under the other.
    pub fn laid_out(&self) -> bool {
        self.over && self.cards.shown.len() > 1
    }

    pub(crate) fn app(&self) -> &WeakEntity<WhatsAppApp> {
        &self.app
    }

    /// Show a message. Answers whether it may make a sound.
    pub(super) fn receive(&mut self, incoming: Incoming, cx: &mut Context<Self>) -> bool {
        let sound = self.cards.receive(incoming, self.over, self.now());
        self.sweep(cx);
        cx.notify();
        sound
    }

    pub(crate) fn hover(&mut self, over: bool, cx: &mut Context<Self>) {
        if self.over != over {
            self.over = over;
            if !over {
                self.cards.let_go(self.now());
            }
            cx.notify();
        }
    }

    pub(crate) fn close(&mut self, chat: &str, cx: &mut Context<Self>) {
        self.cards.close(chat);
        self.changed(cx);
    }

    pub(crate) fn close_all(&mut self, cx: &mut Context<Self>) {
        let chats: Vec<_> = self.cards().iter().map(|card| card.chat.clone()).collect();
        for chat in chats {
            self.cards.close(&chat);
        }
        self.changed(cx);
    }

    /// Its chat has just been opened, or read elsewhere.
    pub(crate) fn read(&mut self, chat: &str, cx: &mut Context<Self>) {
        if self.cards.read(chat) {
            self.changed(cx);
        }
    }

    /// The account went away, and what it was told with it.
    pub(super) fn forget(&mut self) {
        self.cards = Cards::default();
        self.over = false;
        self.sweeper = None;
    }

    /// Keep everything up, for a picture.
    #[cfg(test)]
    pub(super) fn stay(&mut self) {
        for card in &mut self.cards.shown {
            card.until = u64::MAX;
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // The element that would have said the mouse left is gone.
        if self.cards.shown.is_empty() {
            self.over = false;
        }
        cx.notify();
    }

    /// One timer for all of them, only while there is something to take down.
    fn sweep(&mut self, cx: &mut Context<Self>) {
        if self.sweeper.is_some() {
            return;
        }
        self.sweeper = Some(cx.spawn(async move |pile: WeakEntity<Self>, cx| {
            loop {
                crate::platform::sleep(TICK).await;
                let more = pile.update(cx, |pile, cx| {
                    pile.tick(cx);
                    !pile.cards.shown.is_empty()
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
            let _ = pile.update(cx, |pile, _| pile.sweeper = None);
        }));
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut changed = !self.over && self.cards.expire(self.now());
        if let Some(app) = self.app.upgrade() {
            let app = app.read(cx);
            // Read on the phone meanwhile.
            self.cards.shown.retain(|card| {
                let stays = app
                    .find_chat(&card.chat)
                    .is_none_or(|chat| chat.unread_count > 0 || chat.manually_unread);
                changed |= !stays;
                stays
            });
            // A sticker can arrive after the message that carries it.
            for card in &mut self.cards.shown {
                let Some(said) = card.said.back_mut() else {
                    continue;
                };
                if !matches!(said.look, Look::Sticker(None)) {
                    continue;
                }
                let picture = app
                    .find_chat(&card.chat)
                    .and_then(|chat| chat.messages.iter().rfind(|m| m.id == said.message))
                    .and_then(|message| message.media.as_ref())
                    .and_then(|media| small(&media.data, false));
                if picture.is_some() {
                    said.look = Look::Sticker(picture);
                    changed = true;
                }
            }
        }
        if changed {
            self.changed(cx);
        }
    }
}

impl Render for MessagePile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::components::message_pile::render(self, window, cx)
    }
}

impl WhatsAppApp {
    /// The cards, for the root to hang over the conversation.
    pub(super) fn message_pile(&self) -> &Entity<MessagePile> {
        &self.message_pile
    }

    pub(crate) fn open_message_card(
        &mut self,
        chat: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_system_notification(&super::notification_tag(chat), window, cx);
    }

    /// Whether a message is shown in the window instead of by the system.
    ///
    /// Not during a call: its card has the same corner.
    pub(super) fn shows_messages_itself(&self, cx: &gpui::App) -> bool {
        self.window_focused
            && self.call_state(cx).stage().is_none()
            && crate::platform::application_is_active()
            && crate::labs::tries(crate::labs::Trial::MessageCards)
    }
}

/// What a card says about `message`.
pub(super) fn said(message: &ChatMessage) -> Said {
    let mut text = message.preview_text();
    let mut look = Look::Nothing;
    if let Some(poll) = &message.poll {
        text.clone_from(&poll.question);
        look = Look::Poll;
    } else if let Some(media) = message
        .media
        .as_ref()
        .filter(|_| message.business.is_none())
    {
        let written = media
            .caption
            .as_ref()
            .filter(|caption| !caption.is_empty())
            .unwrap_or(&message.content)
            .clone();
        (text, look) = match media.media_type {
            MediaType::Image => (written, Look::Photo(small(&media.data, true))),
            MediaType::Video => (written, Look::Video(small(&media.data, true))),
            MediaType::Sticker => (String::new(), Look::Sticker(small(&media.data, false))),
            MediaType::Audio => (
                String::new(),
                Look::Voice(media.waveform.clone(), media.duration_secs),
            ),
            MediaType::Document => {
                let name = media.file_name.clone().unwrap_or_default();
                let label = extension_label(&name, &media.mime_type);
                let line = match (name.is_empty(), written.is_empty() || written == name) {
                    (false, false) => format!("{name}\n{written}"),
                    (false, true) => name,
                    (true, false) => written,
                    (true, true) => message.preview_text(),
                };
                (line, Look::File(label))
            }
        };
    }
    Said {
        message: message.id.clone(),
        sender: Person {
            id: message.sender.clone(),
            name: message.author_label().into_owned(),
        },
        text,
        look,
        for_me: message.for_me.is_some(),
    }
}

/// A small copy of a picture that came with a message: a square cut from a
/// photo, or the whole of a sticker.
fn small(bytes: &[u8], cut: bool) -> Option<RetainedImage> {
    // What arrives with the message is small. A whole photo is not for here.
    if bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return None;
    }
    let picture = image::load_from_memory(bytes).ok()?;
    let filter = image::imageops::FilterType::Triangle;
    let picture = if cut {
        let side = picture.width().min(picture.height()).clamp(1, SMALL);
        picture.resize_to_fill(side, side, filter)
    } else {
        picture.resize(SMALL, SMALL, filter)
    };
    let mut png = std::io::Cursor::new(Vec::new());
    picture
        .into_rgba8()
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.into_inner());
    Some(RetainedImage::new(image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_core::MediaContent;

    fn from(chat: &str, who: &str) -> Incoming {
        Incoming {
            chat: chat.into(),
            title: chat.into(),
            group: chat != who,
            said: Said {
                message: String::new(),
                sender: Person {
                    id: who.into(),
                    name: who.into(),
                },
                text: "x".into(),
                look: Look::Nothing,
                for_me: false,
            },
        }
    }

    fn order(cards: &Cards) -> Vec<&str> {
        cards.shown.iter().map(|card| card.chat.as_str()).collect()
    }

    #[test]
    fn a_chat_has_one_card_and_the_newest_is_in_front() {
        let mut cards = Cards::default();
        for (at, chat) in ["Kai", "Mira", "Kai", "Kai"].into_iter().enumerate() {
            assert!(cards.receive(from(chat, chat), false, at as u64));
        }
        assert_eq!(order(&cards), ["Kai", "Mira"]);
        assert_eq!((cards.shown[0].count, cards.shown[0].said.len()), (3, 2));
    }

    #[test]
    fn nothing_changes_places_under_the_mouse() {
        let mut cards = Cards::default();
        cards.receive(from("Kai", "Kai"), false, 0);
        cards.receive(from("Mira", "Mira"), false, 1);
        cards.receive(from("Lea", "Lea"), true, 2);
        cards.receive(from("Kai", "Kai"), true, 3);
        assert_eq!(order(&cards), ["Mira", "Kai", "Lea"]);
        cards.let_go(4);
        assert_eq!(order(&cards), ["Kai", "Lea", "Mira"]);
        assert!(!cards.expire(LEAVE));
    }

    #[test]
    fn a_card_goes_after_its_last_message() {
        let mut cards = Cards::default();
        cards.receive(from("Kai", "Kai"), false, 0);
        cards.receive(from("Mira", "Mira"), false, 1_000);
        assert!(!cards.expire(LIFE - 1));
        assert!(cards.expire(LIFE));
        assert_eq!(order(&cards), ["Mira"]);
    }

    #[test]
    fn a_group_that_never_stops_goes_quiet_until_it_rests_or_asks_for_you() {
        let mut cards = Cards::default();
        let mut sounds = 0;
        let mut now = 0;
        while now < BUSY_LIFE * 2 {
            sounds += usize::from(cards.receive(from("Hikes", "Lea"), false, now));
            cards.expire(now);
            now += 500;
        }
        assert_eq!(sounds, SOUNDS);
        assert!(cards.shown.is_empty());
        let mut ask = from("Hikes", "Mira");
        ask.said.for_me = true;
        assert!(cards.receive(ask, false, now));
        assert_eq!(order(&cards), ["Hikes"]);
        cards.expire(now + LIFE);
        assert!(cards.receive(from("Hikes", "Lea"), false, now + QUIET + LIFE));
    }

    #[test]
    fn closing_a_busy_card_quiets_its_chat_and_reading_does_not() {
        for (closed, sound) in [(true, false), (false, true)] {
            let mut cards = Cards::default();
            for at in 0..=SOUNDS as u64 {
                cards.receive(from("Hikes", "Lea"), false, at);
            }
            if closed {
                cards.close("Hikes");
            } else {
                assert!(cards.read("Hikes"));
            }
            assert_eq!(cards.receive(from("Hikes", "Lea"), false, 100), sound);
        }
    }

    #[test]
    fn a_card_counts_everybody_and_remembers_the_last_ones() {
        let mut cards = Cards::default();
        for (at, who) in ["Lea", "Kai", "Mira", "Theo", "Kai"].iter().enumerate() {
            cards.receive(from("Hikes", who), false, at as u64);
        }
        let card = &cards.shown[0];
        let names: Vec<_> = card.writers.iter().map(|who| who.name.as_str()).collect();
        assert_eq!((card.people, names), (4, vec!["Kai", "Theo", "Mira"]));
    }

    #[gpui::test]
    fn in_front_a_message_becomes_a_card_that_opens_its_chat(cx: &mut gpui::TestAppContext) {
        let (mut cx, app) = crate::app::body::tests::connected_app_fixture(cx);
        app.update_in(&mut cx, |app, _, cx| {
            for (serial, chat) in ["kai@example.invalid", "mira@example.invalid"]
                .into_iter()
                .enumerate()
            {
                let mut open = velo_core::Chat::with_name(chat.into(), chat[..3].into());
                open.unread_count = 1;
                app.chats.push(Arc::new(open));
                let mut incoming = from(chat, chat);
                incoming.said.message = serial.to_string();
                app.message_pile
                    .update(cx, |pile, cx| assert!(pile.receive(incoming, cx)));
            }
            cx.notify();
        });
        cx.run_until_parked();
        let pile = cx.debug_bounds("message-pile").unwrap();
        cx.simulate_mouse_move(pile.center(), None, gpui::Modifiers::default());
        cx.run_until_parked();
        app.read_with(&cx, |app, cx| {
            assert!(app.message_pile.read(cx).laid_out());
        });
        assert!(cx.debug_bounds("message-pile-clear").is_some());
        let front = gpui::point(pile.center().x, pile.origin.y + gpui::px(20.));
        cx.simulate_click(front, gpui::Modifiers::default());
        cx.run_until_parked();
        app.read_with(&cx, |app, cx| {
            assert_eq!(app.selected_chat.as_deref(), Some("mira@example.invalid"));
            let left = app.message_pile.read(cx).cards();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].chat, "kai@example.invalid");
        });
    }

    #[test]
    fn a_picture_stands_for_itself_and_a_file_says_its_name() {
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(300, 900)
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let mut message = ChatMessage::new_incoming("m".into(), "a@b".into(), String::new());
        message.media = Some(MediaContent::image(
            Arc::new(jpeg.into_inner()),
            "image/jpeg".into(),
            true,
        ));
        let photo = said(&message);
        assert!(photo.text.is_empty());
        let Look::Photo(Some(picture)) = photo.look else {
            panic!("the photo is shown");
        };
        let picture = image::load_from_memory(&picture.bytes).unwrap();
        assert_eq!((picture.width(), picture.height()), (SMALL, SMALL));

        let media = message.media.as_mut().unwrap();
        media.media_type = MediaType::Document;
        media.mime_type = "application/pdf".into();
        media.file_name = Some("Tickets.pdf".into());
        let file = said(&message);
        assert_eq!(file.text, "Tickets.pdf");
        assert!(matches!(file.look, Look::File(Some(label)) if label == "PDF"));
    }
}
