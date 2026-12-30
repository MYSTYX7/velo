//! What the notification stack holds, apart from how it is drawn.
//!
//! Times are milliseconds on any steady clock. Nothing here reads a clock,
//! a window or a setting, so every rule below is a plain test.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::retained_image::RetainedImage;

/// How long a card stays when nobody touches it.
pub const LIFE: u64 = 6_000;
/// More than this many messages of one chat within [`BUSY_WINDOW`] is busy.
pub const BUSY_AFTER: usize = 5;
pub const BUSY_WINDOW: u64 = 20_000;
/// A busy card changes its words at most this often.
pub const CALM_STEP: u64 = 1_000;
/// A busy card goes after this long even if the chat never stops, and the
/// chat stays silent until it is no longer busy or somebody asks for you.
pub const CALM_LIFE: u64 = 20_000;
/// How many messages of one chat are written out.
pub const BUBBLES: usize = 3;
/// How many chats are shown one by one.
pub const CHATS: usize = 3;
/// How long your own answer stays before the card goes.
pub const ANSWERED: u64 = 3_000;

/// Somebody who wrote: their address, and the name to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

/// What came with a message to look at. Equal only to itself.
#[derive(Clone)]
pub struct Photo(pub RetainedImage);

impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::tr!(ImageTapToDownload))
    }
}

impl PartialEq for Photo {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0.bytes.as_ptr(), other.0.bytes.as_ptr())
    }
}

impl Eq for Photo {}

/// What one message says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words {
    /// The message, for a reaction to name.
    pub message: String,
    pub sender: Person,
    /// Everything in one line, "📷 Photo" included.
    pub line: String,
    /// What is written beside `picture`, or all of it without one.
    pub text: String,
    /// The names tagged in `text`.
    pub tags: Vec<std::ops::Range<usize>>,
    pub picture: Option<Photo>,
    /// Mentions you, or answers something you wrote.
    pub for_me: bool,
    /// It is an answer to you.
    pub reply: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The address of the chat, after the account's number and a slash for
    /// an account the window is not showing. Empty for the test from
    /// Settings, which belongs to none.
    pub chat: String,
    pub title: String,
    pub group: bool,
    pub words: Words,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bubble {
    pub id: u64,
    pub at: u64,
    pub words: Words,
    pub reaction: Option<String>,
}

/// What a busy card says. It follows the chat in steps, not live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calm {
    pub since: u64,
    pub shown_at: u64,
    pub count: usize,
    pub newest: Bubble,
    /// The last three others who wrote, without the one of `newest`.
    pub faces: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Sent { text: String, at: u64 },
    Failed { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub chat: String,
    pub title: String,
    pub group: bool,
    pub born: u64,
    pub total: usize,
    pub bubbles: Vec<Bubble>,
    pub newest: Bubble,
    pub calm: Option<Calm>,
    pub answer: Option<Answer>,
    pub leaving: Option<u64>,
    writers: Vec<Person>,
}

impl Card {
    /// Messages that are neither written out nor counted by a busy card.
    pub fn older(&self) -> usize {
        self.total.saturating_sub(self.bubbles.len())
    }

    fn calm_now(&self, since: u64, now: u64) -> Calm {
        let mut faces: Vec<Person> = self
            .writers
            .iter()
            .rev()
            .filter(|who| who.id != self.newest.words.sender.id)
            .take(3)
            .cloned()
            .collect();
        faces.reverse();
        Calm {
            since,
            shown_at: now,
            count: self.total,
            faces,
            newest: self.newest.clone(),
        }
    }
}

/// Where the mouse and the keyboard are, in terms of the stack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attention {
    /// The card under the mouse, and whether it is on the row of controls at
    /// the card's lower edge, which stays put when bubbles are added.
    pub pointer: Option<(String, bool)>,
    /// The mouse is somewhere in the stack, gaps included.
    pub inside: bool,
    /// The chat whose field has the keyboard or unsent words.
    pub typing: Option<String>,
}

/// Counts for the pile, which like a busy card changes in steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pile {
    pub messages: usize,
    pub chats: usize,
    pub shown_at: u64,
}

#[derive(Default)]
pub struct Stack {
    /// Oldest first. The oldest is drawn lowest, so a new chat never moves
    /// the ones that are there.
    cards: Vec<Card>,
    held: Vec<Message>,
    arrivals: HashMap<String, VecDeque<u64>>,
    silenced: HashSet<String>,
    until: u64,
    pile: Option<Pile>,
    next_id: u64,
    /// How long a card takes to fade; zero with reduced motion.
    pub fade: u64,
}

impl Stack {
    pub fn cards(&self) -> &[Card] {
        &self.cards
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn pile(&self) -> Option<&Pile> {
        self.pile.as_ref()
    }

    /// Messages waiting for the mouse to leave.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Take a message in. Answers whether it may make a sound.
    pub fn push(&mut self, message: Message, now: u64, attention: &Attention) -> bool {
        let recent = self.arrivals.entry(message.chat.clone()).or_default();
        recent.push_back(now);
        while recent
            .front()
            .is_some_and(|at| now.saturating_sub(*at) > BUSY_WINDOW)
        {
            recent.pop_front();
        }
        let busy = recent.len() > BUSY_AFTER;
        if self.silenced.contains(&message.chat) {
            if busy && !message.words.for_me {
                return false;
            }
            self.silenced.remove(&message.chat);
        }
        let sound = !busy || message.words.for_me;
        if self.would_move_something(&message, busy, attention) {
            self.held.push(message);
        } else {
            self.place(message, busy, now);
        }
        sound
    }

    /// Whether showing `message` now would move or change what the mouse is
    /// on, or the field somebody is writing in.
    fn would_move_something(&self, message: &Message, busy: bool, on: &Attention) -> bool {
        let count = self.cards.len();
        if count == 0 {
            return false;
        }
        let index = self.cards.iter().position(|card| card.chat == message.chat);
        if let Some(index) = index {
            let card = &self.cards[index];
            // A card on its way out, or one that shows your answer, finishes
            // first. The message then opens a fresh one.
            if card.leaving.is_some() || matches!(card.answer, Some(Answer::Sent { .. })) {
                return true;
            }
        }
        if count > CHATS {
            return false;
        }
        let Some(index) = index else {
            return match count {
                CHATS => on.inside || on.typing.is_some(),
                1 => on.inside,
                _ => false,
            };
        };
        let card = &self.cards[index];
        let written_out = count == 1 || on.typing.as_deref() == Some(card.chat.as_str());
        if !written_out || (card.calm.is_some() && !message.words.for_me) {
            return false;
        }
        if !on.inside {
            return false;
        }
        let turns_calm = busy && card.calm.is_none();
        match &on.pointer {
            None => true,
            Some((chat, controls)) => {
                let under = self.cards.iter().position(|card| card.chat == *chat);
                match under {
                    Some(at) if at < index => false,
                    Some(at) if at == index => turns_calm || !controls,
                    _ => true,
                }
            }
        }
    }

    fn place(&mut self, message: Message, busy: bool, now: u64) {
        self.next_id += 1;
        let bubble = Bubble {
            id: self.next_id,
            at: now,
            words: message.words,
            reaction: None,
        };
        let index = match self.cards.iter().position(|card| card.chat == message.chat) {
            Some(index) => index,
            None => {
                self.cards.push(Card {
                    chat: message.chat,
                    title: message.title,
                    group: message.group,
                    born: now,
                    total: 0,
                    bubbles: Vec::new(),
                    newest: bubble.clone(),
                    calm: None,
                    answer: None,
                    leaving: None,
                    writers: Vec::new(),
                });
                self.cards.len() - 1
            }
        };
        let card = &mut self.cards[index];
        card.total += 1;
        card.writers.retain(|who| who.id != bubble.words.sender.id);
        card.writers.push(bubble.words.sender.clone());
        card.newest = bubble.clone();
        if card.calm.is_none() || bubble.words.for_me {
            card.bubbles.push(bubble);
        }
        if busy && card.calm.is_none() {
            card.calm = Some(card.calm_now(now, now));
            card.bubbles.retain(|bubble| bubble.words.for_me);
        }
        while card.bubbles.len() > BUBBLES {
            // Words meant for you outlast the others.
            let gone = card
                .bubbles
                .iter()
                .position(|b| !b.words.for_me)
                .unwrap_or(0);
            card.bubbles.remove(gone);
        }
        self.until = now + LIFE;
        self.count_pile(now, false);
    }

    fn count_pile(&mut self, now: u64, at_once: bool) {
        if self.cards.len() <= CHATS {
            self.pile = None;
            return;
        }
        let due = self
            .pile
            .as_ref()
            .is_none_or(|pile| at_once || now.saturating_sub(pile.shown_at) >= CALM_STEP);
        if due {
            let messages = self.cards.iter().map(|card| card.total).sum();
            let chats = self.cards.len();
            let same = self
                .pile
                .as_ref()
                .is_some_and(|pile| pile.messages == messages && pile.chats == chats);
            if !same {
                self.pile = Some(Pile {
                    messages,
                    chats,
                    shown_at: now,
                });
            }
        }
    }

    /// Let time pass. Answers whether there is something new to draw.
    pub fn tick(&mut self, now: u64, on: &Attention) -> bool {
        let before = (self.cards.clone(), self.pile.clone(), self.held.len());

        let fade = self.fade;
        self.cards
            .retain(|card| card.leaving.is_none_or(|at| now < at + fade));

        for message in std::mem::take(&mut self.held) {
            let busy = self
                .arrivals
                .get(&message.chat)
                .is_some_and(|recent| recent.len() > BUSY_AFTER);
            // In order: one that has to wait makes the later ones of its
            // chat wait with it.
            let behind = self.held.iter().any(|held| held.chat == message.chat);
            if behind || self.would_move_something(&message, busy, on) {
                self.held.push(message);
            } else {
                self.place(message, busy, now);
            }
        }

        for card in &mut self.cards {
            if let Some(calm) = &card.calm
                && calm.count != card.total
                && now.saturating_sub(calm.shown_at) >= CALM_STEP
            {
                card.calm = Some(card.calm_now(calm.since, now));
            }
        }
        self.count_pile(now, false);

        // An answered card is done, and goes also from under the mouse that
        // has just sent the answer. Only somebody busy with another chat
        // keeps it, because what they are looking at would move.
        for card in &mut self.cards {
            let elsewhere = on
                .pointer
                .as_ref()
                .is_some_and(|(chat, _)| *chat != card.chat)
                || on.typing.as_ref().is_some_and(|chat| *chat != card.chat);
            if let Some(Answer::Sent { at, .. }) = &card.answer
                && now >= at + ANSWERED
                && !elsewhere
            {
                card.leaving.get_or_insert(now);
            }
        }

        let attended = on.inside || on.typing.is_some();
        if attended {
            self.until = self.until.max(now + LIFE);
        } else {
            let mut silence = Vec::new();
            let piled = self.pile.is_some();
            let over = now >= self.until;
            for card in self.cards.iter_mut().filter(|card| card.leaving.is_none()) {
                let gone = match (&card.answer, &card.calm) {
                    // Words that did not get out are not thrown away.
                    (Some(Answer::Failed { .. }), _) => false,
                    // Seen to above.
                    (Some(Answer::Sent { .. }), _) => false,
                    (None, Some(calm)) if !piled && now >= calm.since + CALM_LIFE => {
                        silence.push(card.chat.clone());
                        true
                    }
                    (None, _) => over,
                };
                if gone {
                    card.leaving = Some(now);
                }
            }
            self.silenced.extend(silence);
        }
        if fade == 0 {
            self.cards.retain(|card| card.leaving.is_none());
        }
        self.count_pile(now, true);
        before != (self.cards.clone(), self.pile.clone(), self.held.len())
    }

    /// Close one card. Closing a busy one also silences the chat for as long
    /// as it stays busy: it was closed because it was too much.
    pub fn close(&mut self, chat: &str, now: u64) {
        self.held.retain(|message| message.chat != chat);
        if let Some(card) = self.cards.iter_mut().find(|card| card.chat == chat) {
            card.leaving.get_or_insert(now);
            if card.calm.is_some() {
                self.silenced.insert(chat.to_owned());
            }
        }
    }

    pub fn close_all(&mut self, now: u64) {
        let chats: Vec<_> = self.cards.iter().map(|card| card.chat.clone()).collect();
        for chat in chats {
            self.close(&chat, now);
        }
        self.held.clear();
    }

    pub fn answered(&mut self, chat: &str, text: String, sent: bool, now: u64) {
        if let Some(card) = self.cards.iter_mut().find(|card| card.chat == chat) {
            card.answer = Some(if sent {
                Answer::Sent { text, at: now }
            } else {
                Answer::Failed { text }
            });
            self.until = self.until.max(now + LIFE);
        }
    }

    /// Your reaction to the newest message, as Velo has it now. Answers
    /// whether that is new.
    pub fn show_reaction(&mut self, chat: &str, emoji: Option<String>) -> bool {
        let Some(card) = self.cards.iter_mut().find(|card| card.chat == chat) else {
            return false;
        };
        if card.newest.reaction == emoji {
            return false;
        }
        let id = card.newest.id;
        for bubble in card.bubbles.iter_mut().filter(|bubble| bubble.id == id) {
            bubble.reaction.clone_from(&emoji);
        }
        card.newest.reaction = emoji;
        true
    }

    /// Somebody just used a card, so it stays the full time again.
    pub fn touched(&mut self, now: u64) {
        self.until = self.until.max(now + LIFE);
    }

    /// The person has read the chat, here or on the phone.
    pub fn read(&mut self, chat: &str, now: u64) {
        self.held.retain(|message| message.chat != chat);
        if let Some(card) = self.cards.iter_mut().find(|card| card.chat == chat) {
            card.leaving.get_or_insert(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(chat: &str, sender: &str, text: &str) -> Message {
        Message {
            chat: chat.into(),
            title: chat.into(),
            group: chat != sender,
            words: Words {
                sender: Person {
                    id: sender.into(),
                    name: sender.into(),
                },
                text: text.into(),
                ..Words::default()
            },
        }
    }

    fn names(people: &[Person]) -> Vec<&str> {
        people.iter().map(|who| who.name.as_str()).collect()
    }

    fn away() -> Attention {
        Attention::default()
    }

    fn mouse_on(chat: &str, controls: bool) -> Attention {
        Attention {
            pointer: Some((chat.into(), controls)),
            inside: true,
            typing: None,
        }
    }

    fn typing_in(chat: &str) -> Attention {
        Attention {
            typing: Some(chat.into()),
            ..Attention::default()
        }
    }

    fn texts(card: &Card) -> Vec<&str> {
        card.bubbles.iter().map(|b| b.words.text.as_str()).collect()
    }

    #[test]
    fn messages_of_one_chat_join_one_card_and_the_oldest_become_a_number() {
        let mut stack = Stack::default();
        for (at, text) in ["1", "2", "3", "4", "5"].into_iter().enumerate() {
            assert!(stack.push(message("Kai", "Kai", text), at as u64 * 1000, &away()));
        }
        assert_eq!(stack.cards().len(), 1);
        assert_eq!(texts(&stack.cards()[0]), ["3", "4", "5"]);
        assert_eq!(stack.cards()[0].older(), 2);
        assert!(stack.cards()[0].calm.is_none());
    }

    #[test]
    fn the_sixth_message_in_twenty_seconds_calms_the_card_without_a_sound() {
        let mut stack = Stack::default();
        let who = ["Lea", "Kai", "Mira", "Lea", "Kai", "Theo"];
        for (at, who) in who.into_iter().enumerate() {
            let sound = stack.push(message("Hikes", who, "x"), at as u64 * 1000, &away());
            assert_eq!(sound, at < 5);
        }
        let card = &stack.cards()[0];
        let calm = card.calm.as_ref().unwrap();
        assert_eq!(
            (calm.count, calm.newest.words.sender.name.as_str()),
            (6, "Theo")
        );
        assert_eq!(names(&calm.faces), ["Mira", "Lea", "Kai"]);
        assert!(card.bubbles.is_empty());
    }

    #[test]
    fn six_messages_spread_over_more_than_twenty_seconds_are_not_busy() {
        let mut stack = Stack::default();
        for n in 0..12 {
            stack.push(message("Kai", "Kai", "x"), n * 4_500, &away());
        }
        assert!(stack.cards()[0].calm.is_none());
    }

    #[test]
    fn a_calm_card_follows_once_a_second() {
        let mut stack = Stack::default();
        for n in 0..6 {
            stack.push(message("Hikes", "Lea", "x"), n * 10, &away());
        }
        let shown = |stack: &Stack| stack.cards()[0].calm.as_ref().unwrap().count;
        for n in 0..4 {
            stack.push(message("Hikes", "Lea", "y"), 100 + n * 200, &away());
            stack.tick(100 + n * 200, &away());
            assert_eq!(shown(&stack), 6);
        }
        stack.tick(1_049, &away());
        assert_eq!(shown(&stack), 6);
        assert!(stack.tick(1_050, &away()));
        assert_eq!(shown(&stack), 10);
        assert!(!stack.tick(1_100, &away()));
    }

    #[test]
    fn somebody_asking_for_you_gets_a_bubble_and_a_sound_in_a_busy_chat() {
        let mut stack = Stack::default();
        for n in 0..8 {
            stack.push(message("Hikes", "Lea", "x"), n * 10, &away());
        }
        let mut ask = message("Hikes", "Mira", "can you drive?");
        ask.words.for_me = true;
        assert!(stack.push(ask, 100, &away()));
        assert!(!stack.push(message("Hikes", "Lea", "later"), 110, &away()));
        assert_eq!(texts(&stack.cards()[0]), ["can you drive?"]);
    }

    #[test]
    fn words_for_you_are_the_last_to_be_counted_away() {
        let mut stack = Stack::default();
        let mut ask = message("Hikes", "Mira", "you?");
        ask.words.for_me = true;
        stack.push(ask, 0, &away());
        for (n, text) in ["a", "b", "c"].into_iter().enumerate() {
            stack.push(message("Hikes", "Lea", text), n as u64 + 1, &away());
        }
        assert_eq!(texts(&stack.cards()[0]), ["you?", "b", "c"]);
    }

    #[test]
    fn the_fourth_chat_makes_one_pile() {
        let mut stack = Stack::default();
        for (n, chat) in ["a", "b", "c"].into_iter().enumerate() {
            stack.push(message(chat, chat, "x"), n as u64, &away());
        }
        assert!(stack.pile().is_none());
        for (n, chat) in ["d", "e", "e"].into_iter().enumerate() {
            stack.push(message(chat, chat, "x"), 2_000 * n as u64 + 2_000, &away());
        }
        let pile = stack.pile().unwrap();
        assert_eq!((pile.messages, pile.chats), (6, 5));
    }

    #[test]
    fn cards_go_after_six_seconds_and_fade_first() {
        let mut stack = Stack {
            fade: 120,
            ..Stack::default()
        };
        stack.push(message("Kai", "Kai", "x"), 0, &away());
        assert!(!stack.tick(LIFE - 1, &away()));
        assert!(stack.tick(LIFE, &away()));
        assert_eq!(stack.cards()[0].leaving, Some(LIFE));
        stack.tick(LIFE + 119, &away());
        assert_eq!(stack.cards().len(), 1);
        stack.tick(LIFE + 120, &away());
        assert!(stack.is_empty());
    }

    #[test]
    fn cards_stay_under_the_mouse_and_while_typing() {
        for on in [mouse_on("Kai", false), typing_in("Kai")] {
            let mut stack = Stack::default();
            stack.push(message("Kai", "Kai", "x"), 0, &away());
            for at in (0..60_000).step_by(1_000) {
                stack.tick(at, &on);
            }
            assert_eq!(stack.cards().len(), 1);
            stack.tick(59_000 + LIFE - 1, &away());
            assert_eq!(stack.cards().len(), 1);
            stack.tick(59_000 + LIFE, &away());
            assert!(stack.is_empty());
        }
    }

    #[test]
    fn nothing_moves_under_the_mouse() {
        let mut stack = Stack::default();
        stack.push(message("Kai", "Kai", "1"), 0, &away());
        let on_words = mouse_on("Kai", false);
        assert!(stack.push(message("Kai", "Kai", "2"), 10, &on_words));
        assert_eq!((texts(&stack.cards()[0]), stack.held()), (vec!["1"], 1));
        // Order holds: 3 may not overtake 2.
        stack.push(message("Kai", "Kai", "3"), 20, &on_words);
        stack.tick(30, &on_words);
        assert_eq!(stack.held(), 2);
        assert!(stack.tick(40, &away()));
        assert_eq!(texts(&stack.cards()[0]), ["1", "2", "3"]);
        // The controls are at the lower edge, which never moves.
        stack.push(message("Kai", "Kai", "4"), 50, &mouse_on("Kai", true));
        assert_eq!(stack.held(), 0);
    }

    #[test]
    fn a_new_chat_does_not_disturb_somebody_typing_but_a_pile_would() {
        let mut stack = Stack::default();
        stack.push(message("a", "a", "x"), 0, &away());
        for chat in ["b", "c", "d"] {
            stack.push(message(chat, chat, "x"), 10, &typing_in("a"));
        }
        assert_eq!((stack.cards().len(), stack.held()), (3, 1));
        stack.tick(20, &away());
        assert_eq!((stack.cards().len(), stack.held()), (4, 0));
        assert!(stack.pile().is_some());
    }

    #[test]
    fn an_answer_stays_three_seconds_and_the_next_message_waits_for_it() {
        let mut stack = Stack::default();
        stack.push(message("Kai", "Kai", "x"), 0, &away());
        stack.answered("Kai", "tea".into(), true, 1_000);
        stack.push(message("Kai", "Kai", "thanks"), 2_000, &away());
        stack.tick(3_999, &away());
        assert_eq!(texts(&stack.cards()[0]), ["x"]);
        stack.tick(4_000, &away());
        stack.tick(4_050, &away());
        assert_eq!(texts(&stack.cards()[0]), ["thanks"]);
        assert!(stack.cards()[0].answer.is_none());
    }

    #[test]
    fn an_answer_that_did_not_get_out_stays_until_it_is_dealt_with() {
        let mut stack = Stack::default();
        stack.push(message("Kai", "Kai", "x"), 0, &away());
        stack.answered("Kai", "tea".into(), false, 1_000);
        stack.tick(600_000, &away());
        assert_eq!(stack.cards().len(), 1);
        stack.answered("Kai", "tea".into(), true, 600_000);
        stack.tick(603_000, &away());
        assert!(stack.is_empty());
    }

    #[test]
    fn a_reaction_sits_on_the_newest_message_and_can_be_taken_back() {
        let mut stack = Stack::default();
        stack.push(message("Kai", "Kai", "1"), 0, &away());
        stack.push(message("Kai", "Kai", "2"), 1, &away());
        let on = |stack: &Stack| {
            let card = &stack.cards()[0];
            let all = card.bubbles.iter().map(|b| b.reaction.clone());
            all.collect::<Vec<_>>()
        };
        assert!(stack.show_reaction("Kai", Some("😂".into())));
        assert!(!stack.show_reaction("Kai", Some("😂".into())));
        assert_eq!(on(&stack), [None, Some("😂".to_owned())]);
        assert!(stack.show_reaction("Kai", None));
        assert_eq!(on(&stack), [None, None]);
    }

    #[test]
    fn a_chat_read_elsewhere_takes_its_card_and_what_waits_for_it() {
        let mut stack = Stack::default();
        stack.push(message("Kai", "Kai", "1"), 0, &away());
        stack.push(message("Lea", "Lea", "1"), 0, &away());
        stack.push(message("Kai", "Kai", "2"), 10, &mouse_on("Kai", false));
        stack.read("Kai", 20);
        stack.tick(21, &mouse_on("Lea", false));
        assert_eq!(stack.cards().len(), 1);
        assert_eq!((stack.cards()[0].chat.as_str(), stack.held()), ("Lea", 0));
    }

    #[test]
    fn an_answered_card_goes_also_from_under_the_mouse() {
        let mut stack = Stack::default();
        let away = Attention::default();
        stack.push(message("Kai", "Kai", "one"), 0, &away);
        stack.answered("Kai", "yes".into(), true, 1_000);
        let own = mouse_on("Kai", true);
        stack.tick(1_000 + ANSWERED - 1, &own);
        assert!(stack.cards()[0].leaving.is_none());
        stack.tick(1_000 + ANSWERED, &mouse_on("Lea", false));
        assert!(stack.cards()[0].leaving.is_none());
        stack.tick(1_000 + ANSWERED, &own);
        assert!(
            stack
                .cards()
                .first()
                .is_none_or(|card| card.leaving.is_some())
        );
    }

    #[test]
    fn a_chat_that_never_stops_goes_quiet_until_it_calms_or_asks_for_you() {
        let mut stack = Stack::default();
        let mut now = 0;
        while now < 40_000 {
            stack.push(message("Hikes", "Lea", "x"), now, &away());
            stack.tick(now, &away());
            now += 500;
        }
        assert!(stack.is_empty(), "gone after {CALM_LIFE} ms, not flashing");
        let mut ask = message("Hikes", "Mira", "you?");
        ask.words.for_me = true;
        assert!(stack.push(ask, now, &away()));
        assert_eq!(stack.cards().len(), 1);
        // Closed while busy: silent again.
        stack.close("Hikes", now);
        stack.tick(now + 1, &away());
        assert!(!stack.push(message("Hikes", "Lea", "x"), now + 2, &away()));
        assert!(stack.is_empty());
        assert!(stack.push(message("Hikes", "Lea", "x"), now + 30_000, &away()));
        assert_eq!(stack.cards().len(), 1);
    }
}
