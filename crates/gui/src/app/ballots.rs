//! What a tap on a poll does before WhatsApp has answered it.
//!
//! A vote is a whole ballot that replaces the one before it, so taps add up
//! here: each one changes the ballot on show, which is drawn at once and is
//! what gets sent. One ballot per poll is on its way at a time. Taps made
//! meanwhile wait and leave together as one, so the last ballot sent is always
//! the last one asked for, whatever order the network keeps.
//!
//! Also here is the question for the votes a poll had before this device could
//! see them. It goes to the user's phone, so it is asked for one poll at a
//! time and once per connection, and again when somebody opens the votes of a
//! poll whose question had no answer.

use super::*;
use crate::components::message_bubble::{POLL_FACES, PollFace, PollMarks};

/// A poll by chat and message.
type PollKey = (String, String);

/// The ballot after a tap on `option`, or `None` when the ballot is full.
///
/// A tap takes a chosen option off and adds any other. A poll that allows one
/// choice moves the vote instead.
fn toggled(shown: &[u32], option: u32, limit: usize) -> Option<Vec<u32>> {
    let mut ballot = shown.to_vec();
    if ballot.contains(&option) {
        ballot.retain(|held| *held != option);
    } else if limit == 1 {
        ballot = vec![option];
    } else if ballot.len() < limit {
        ballot.push(option);
        ballot.sort_unstable();
    } else {
        return None;
    }
    Some(ballot)
}

struct Ballot {
    /// What the taps add up to, and what is drawn.
    wanted: Vec<u32>,
    /// What is on its way.
    sent: Vec<u32>,
}

/// What an answer to a ballot leaves to be done.
#[derive(Debug, PartialEq, Eq)]
struct Answered {
    /// The ballot that is now our vote.
    cast: Option<Vec<u32>>,
    /// The ballot to send next, tapped together while this one was out.
    next: Option<Vec<u32>>,
}

/// The ballots asked for in this window that have no answer yet.
#[derive(Default)]
pub(super) struct Ballots(HashMap<PollKey, Ballot>);

impl Ballots {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    fn shown(&self, key: &PollKey) -> Option<&[u32]> {
        self.0.get(key).map(|ballot| ballot.wanted.as_slice())
    }

    /// Show this ballot, and say whether it can leave now.
    fn want(&mut self, key: PollKey, wanted: Vec<u32>) -> bool {
        match self.0.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut held) => {
                held.get_mut().wanted = wanted;
                false
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Ballot {
                    sent: wanted.clone(),
                    wanted,
                });
                true
            }
        }
    }

    /// The ballot on its way was cast, or was not. With nothing newer to send
    /// it is let go of, and the poll's own votes are what is drawn again.
    fn answered(&mut self, key: &PollKey, cast: bool) -> Option<Answered> {
        let ballot = self.0.get_mut(key)?;
        let sent = ballot.sent.clone();
        let next = (ballot.wanted != sent).then(|| ballot.wanted.clone());
        match &next {
            Some(next) => ballot.sent.clone_from(next),
            None => {
                self.0.remove(key);
            }
        }
        Some(Answered {
            cast: cast.then_some(sent),
            next,
        })
    }
}

/// How many polls wait to be asked about. Scrolling through a long group
/// passes more than anybody stays to read.
const MAX_WAITING: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Earlier {
    Waiting,
    Asking,
    /// Every vote is here.
    Complete,
    /// The phone did not say, so some may not be.
    Missing,
}

/// What is known of the votes polls had before this device could see them.
#[derive(Default)]
pub(super) struct EarlierVotes {
    polls: HashMap<PollKey, Earlier>,
    /// The one to ask about next is the last.
    waiting: Vec<PollKey>,
    asking: bool,
}

impl EarlierVotes {
    /// Forget the answers of the last connection. A question still out keeps
    /// its place, so there is never a second beside it.
    pub(super) fn new_connection(&mut self) {
        self.polls.clear();
        self.waiting.clear();
    }

    fn want(&mut self, key: PollKey) {
        if self.polls.contains_key(&key) {
            return;
        }
        if self.waiting.len() >= MAX_WAITING {
            let dropped = self.waiting.remove(0);
            self.polls.remove(&dropped);
        }
        self.polls.insert(key.clone(), Earlier::Waiting);
        self.waiting.push(key);
    }

    /// Somebody wants to see this poll's votes. A question that had no answer
    /// is asked again; one that is waiting or out is not asked twice.
    fn want_again(&mut self, key: PollKey) {
        if self.polls.get(&key) == Some(&Earlier::Missing) {
            self.polls.remove(&key);
        }
        self.want(key);
    }

    /// The poll to ask about now, if none is being asked about.
    fn next(&mut self) -> Option<PollKey> {
        if self.asking {
            return None;
        }
        let key = self.waiting.pop()?;
        self.asking = true;
        self.polls.insert(key.clone(), Earlier::Asking);
        Some(key)
    }

    fn answered(&mut self, key: &PollKey, complete: bool) {
        self.asking = false;
        // An answer to a question from before a reconnect finds the poll
        // unknown, or waiting to be asked about again.
        if let Some(state) = self.polls.get_mut(key)
            && *state == Earlier::Asking
        {
            *state = if complete {
                Earlier::Complete
            } else {
                Earlier::Missing
            };
        }
    }
}

impl WhatsAppApp {
    /// Tap one option of a poll.
    ///
    /// The tap works from the ballot on show: what earlier taps asked for, or
    /// else our vote as the poll holds it, whichever device cast it.
    pub fn vote_poll(
        &mut self,
        chat_jid: &str,
        message_id: &str,
        option_index: u32,
        cx: &mut Context<Self>,
    ) {
        if !self.can_send() {
            self.notify_user(crate::tr!(VoteNotSent), notices::Tone::Problem, cx);
            return;
        }
        let key = (chat_jid.to_string(), message_id.to_string());
        let Some(ballot) = self.poll_of(chat_jid, message_id).and_then(|poll| {
            let shown = self
                .ballots
                .shown(&key)
                .unwrap_or_else(|| poll.own_choices());
            toggled(shown, option_index, poll.choice_limit())
        }) else {
            return;
        };
        if self.ballots.want(key.clone(), ballot.clone()) {
            self.send_ballot(key, ballot, cx);
        }
        self.invalidate_message_cache(chat_jid, cx);
        cx.notify();
    }

    fn send_ballot(&mut self, key: PollKey, ballot: Vec<u32>, cx: &mut Context<Self>) {
        let Some(client) = self.client.as_ref() else {
            self.ballot_answered(&key, false, cx);
            return;
        };
        let answer = client.vote_poll(&key.0, &key.1, ballot);
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let cast = matches!(answer.await, Ok(Ok(())));
            let _ = entity.update(cx, |app, cx| app.ballot_answered(&key, cast, cx));
        })
        .detach();
    }

    /// A ballot was cast, or it was not and the poll shows the vote before it
    /// again. Only the last of several taps says that it failed.
    fn ballot_answered(&mut self, key: &PollKey, cast: bool, cx: &mut Context<Self>) {
        let Some(answered) = self.ballots.answered(key, cast) else {
            return;
        };
        if let Some(ballot) = answered.cast
            && let Some(poll) = self.poll_of_mut(&key.0, &key.1)
            && poll.own_choices() != ballot
        {
            // The poll's votes say the same in a moment. Until then the vote
            // must not blink out.
            poll.set_own_vote(ballot, velo_core::clock::now_utc());
        }
        match answered.next {
            Some(next) => self.send_ballot(key.clone(), next, cx),
            None if !cast => {
                self.notify_user(crate::tr!(VoteNotSent), notices::Tone::Problem, cx);
            }
            None => {}
        }
        self.invalidate_message_cache(&key.0, cx);
        cx.notify();
    }

    /// What a poll's bubble draws beyond the poll itself: the poll as it will
    /// be with the ballot tapped here, and the faces on each option.
    pub(crate) fn poll_marks(&self, chat_jid: &str, message: &ChatMessage) -> PollMarks {
        let Some(poll) = &message.poll else {
            return PollMarks::default();
        };
        let drawn = self
            .ballots
            .shown(&(chat_jid.to_string(), message.id.clone()))
            .map(|ballot| {
                let mut poll = poll.clone();
                poll.set_own_vote(ballot.to_vec(), velo_core::clock::now_utc());
                poll
            });
        let poll = drawn.as_ref().unwrap_or(poll);
        PollMarks {
            faces: (0..poll.options.len() as u32)
                .map(|option| {
                    poll.voters(option)
                        .take(POLL_FACES)
                        .map(|vote| self.poll_face(vote))
                        .collect()
                })
                .collect(),
            drawn,
        }
    }

    /// Whose picture stands for a vote. Ours is found under whichever of the
    /// account's two addresses has one.
    pub(crate) fn poll_face(&self, vote: &velo_core::PollVote) -> PollFace {
        let jid = if vote.from_me {
            let own = self.own_addresses();
            own.iter()
                .find(|jid| self.person_picture(jid).is_some())
                .or(own.first())
                .cloned()
                .unwrap_or_default()
        } else {
            vote.voter.clone()
        };
        PollFace {
            picture: self.person_picture(&jid),
            jid: jid.into(),
        }
    }

    /// Whether a message on screen is a poll whose earlier votes nobody has
    /// asked about in this connection.
    pub(crate) fn poll_unasked(&self, chat_jid: &str, message: &ChatMessage) -> bool {
        message.poll.is_some()
            && crate::labs::tries(crate::labs::Trial::EarlierVotes)
            && self.client.is_some()
            && !self
                .earlier_votes
                .polls
                .contains_key(&(chat_jid.to_string(), message.id.clone()))
    }

    /// Have a poll's earlier votes fetched, if any are missing. What arrives
    /// comes the way every vote does.
    pub(crate) fn ask_earlier_votes(
        &mut self,
        chat_jid: &str,
        message_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.client.is_none() {
            return;
        }
        self.earlier_votes
            .want((chat_jid.to_string(), message_id.to_string()));
        self.ask_next_poll(cx);
    }

    /// [`Self::ask_earlier_votes`] for a poll whose votes are being opened,
    /// which asks again where the phone did not answer before.
    pub(super) fn ask_earlier_votes_again(
        &mut self,
        chat_jid: &str,
        message_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.client.is_none() || !crate::labs::tries(crate::labs::Trial::EarlierVotes) {
            return;
        }
        self.earlier_votes
            .want_again((chat_jid.to_string(), message_id.to_string()));
        self.ask_next_poll(cx);
    }

    fn ask_next_poll(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let Some(key) = self.earlier_votes.next() else {
            return;
        };
        let answer = client.complete_poll_votes(&key.0, &key.1);
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let complete = matches!(answer.await, Ok(Ok(())));
            let _ = entity.update(cx, |app, cx| {
                app.earlier_votes.answered(&key, complete);
                app.ask_next_poll(cx);
                if app.poll_votes.is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether this poll may have votes nobody here has seen.
    pub(super) fn earlier_votes_missing(&self, chat_jid: &str, message_id: &str) -> bool {
        self.earlier_votes
            .polls
            .get(&(chat_jid.to_string(), message_id.to_string()))
            == Some(&Earlier::Missing)
    }

    /// Stand in for a phone that did not answer.
    #[cfg(test)]
    pub(super) fn earlier_votes_unanswered(&mut self, chat_jid: &str, message_id: &str) {
        self.earlier_votes.polls.insert(
            (chat_jid.to_string(), message_id.to_string()),
            Earlier::Missing,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> PollKey {
        ("1@g.us".into(), id.into())
    }

    #[test]
    fn one_choice_moves_and_comes_off() {
        assert_eq!(toggled(&[], 1, 1), Some(vec![1]));
        assert_eq!(toggled(&[1], 2, 1), Some(vec![2]));
        assert_eq!(toggled(&[1], 1, 1), Some(vec![]));
    }

    #[test]
    fn several_choices_add_up_to_the_limit() {
        assert_eq!(toggled(&[2], 0, 3), Some(vec![0, 2]));
        assert_eq!(toggled(&[0, 2], 1, 2), None);
        assert_eq!(toggled(&[0, 2], 0, 2), Some(vec![2]));
    }

    /// Quick taps show at once and leave one after the other: the first alone,
    /// then all the others as one ballot.
    #[test]
    fn taps_while_a_ballot_is_out_leave_together_after_it() {
        let mut ballots = Ballots::default();
        assert!(ballots.want(key("m"), vec![0]));
        assert!(!ballots.want(key("m"), vec![0, 1]));
        assert!(!ballots.want(key("m"), vec![0, 1, 2]));
        // Off again while the ballot that put it on is still out.
        assert!(!ballots.want(key("m"), vec![1, 2]));
        assert_eq!(ballots.shown(&key("m")), Some(&[1, 2][..]));

        let first = ballots.answered(&key("m"), true).unwrap();
        assert_eq!(first.cast, Some(vec![0]));
        assert_eq!(first.next, Some(vec![1, 2]));
        assert_eq!(ballots.shown(&key("m")), Some(&[1, 2][..]));

        let last = ballots.answered(&key("m"), true).unwrap();
        assert_eq!(last.cast, Some(vec![1, 2]));
        assert_eq!(last.next, None);
        assert_eq!(ballots.shown(&key("m")), None);
        assert_eq!(ballots.answered(&key("m"), true), None);
    }

    #[test]
    fn a_failed_ballot_is_let_go_of_unless_a_newer_one_waits() {
        let mut ballots = Ballots::default();
        ballots.want(key("m"), vec![0]);
        ballots.want(key("m"), vec![1]);
        let first = ballots.answered(&key("m"), false).unwrap();
        assert_eq!((first.cast, first.next), (None, Some(vec![1])));
        let last = ballots.answered(&key("m"), false).unwrap();
        assert_eq!((last.cast, last.next), (None, None));
        assert_eq!(ballots.shown(&key("m")), None);
    }

    #[test]
    fn earlier_votes_are_asked_for_one_poll_at_a_time_and_once() {
        let mut earlier = EarlierVotes::default();
        earlier.want(key("old"));
        earlier.want(key("new"));
        assert_eq!(earlier.next(), Some(key("new")));
        assert_eq!(earlier.next(), None, "one at a time");
        earlier.answered(&key("new"), true);
        assert_eq!(earlier.next(), Some(key("old")));
        earlier.answered(&key("old"), false);
        assert_eq!(earlier.polls[&key("old")], Earlier::Missing);
        earlier.want(key("old"));
        assert_eq!(earlier.next(), None, "once per connection");
    }

    #[test]
    fn opening_the_votes_asks_again_only_where_there_was_no_answer() {
        let mut earlier = EarlierVotes::default();
        earlier.want_again(key("m"));
        earlier.want_again(key("m"));
        assert_eq!(earlier.next(), Some(key("m")));
        earlier.want_again(key("m"));
        earlier.answered(&key("m"), false);
        assert_eq!(earlier.next(), None, "one question while it was out");

        earlier.want_again(key("m"));
        assert_eq!(earlier.next(), Some(key("m")), "no answer, so again");
        earlier.answered(&key("m"), true);
        earlier.want_again(key("m"));
        assert_eq!(earlier.next(), None, "every vote is here");
    }

    #[test]
    fn a_new_connection_asks_again_and_ignores_the_old_answer() {
        let mut earlier = EarlierVotes::default();
        earlier.want(key("m"));
        earlier.next();
        earlier.new_connection();
        earlier.want(key("m"));
        assert_eq!(earlier.next(), None, "the old question is still out");
        earlier.answered(&key("m"), false);
        assert_eq!(earlier.polls[&key("m")], Earlier::Waiting);
        assert_eq!(earlier.next(), Some(key("m")));
    }

    fn app_with_poll(cx: &mut gpui::TestAppContext) -> Entity<WhatsAppApp> {
        let app = cx.new(WhatsAppApp::new);
        app.update(cx, |app, _| {
            let mut chat = Chat::new("1@g.us".into());
            chat.is_group = true;
            let mut message = ChatMessage::new_incoming("m".into(), "a@lid".into(), String::new());
            message.poll = Some(velo_core::PollContent {
                question: "Where?".into(),
                options: vec!["Beach".into(), "Forest".into()],
                selectable_count: 0,
                votes: Vec::new(),
            });
            chat.messages.push(message);
            app.chats.push(Arc::new(chat));
        });
        app
    }

    /// A ballot is drawn while it is out, stays when it is cast although the
    /// poll's votes have not come back yet, and goes when it failed.
    #[gpui::test]
    fn the_poll_shows_the_ballot_and_takes_a_failed_one_back(cx: &mut gpui::TestAppContext) {
        let app = app_with_poll(cx);
        app.update(cx, |app, cx| {
            let drawn = |app: &WhatsAppApp| {
                let chat = app.find_chat("1@g.us").unwrap();
                let marks = app.poll_marks("1@g.us", &chat.messages[0]);
                (
                    marks.drawn.map(|poll| poll.own_choices().to_vec()),
                    marks.faces[1].len(),
                )
            };
            app.ballots.want(key("m"), vec![1]);
            assert_eq!(drawn(app), (Some(vec![1]), 1));
            app.ballot_answered(&key("m"), true, cx);
            assert_eq!(drawn(app), (None, 1));
            assert_eq!(app.poll_of("1@g.us", "m").unwrap().own_choices(), [1]);

            app.ballots.want(key("m"), vec![]);
            assert_eq!(drawn(app), (Some(vec![]), 0));
            app.ballot_answered(&key("m"), false, cx);
            assert_eq!(drawn(app), (None, 1), "the vote before it stands");
        });
    }

    #[gpui::test]
    fn our_own_vote_has_our_own_picture(cx: &mut gpui::TestAppContext) {
        let app = app_with_poll(cx);
        app.update(cx, |app, cx| {
            app.account_lid = Some("111000099990000:5@lid".into());
            app.account_jid = Some("15550000009:5@s.whatsapp.net".into());
            let vote = velo_core::PollVote {
                voter: String::new(),
                name: None,
                from_me: true,
                options: vec![0],
                at: None,
            };
            assert_eq!(app.poll_face(&vote).picture, None);
            app.avatar_ready("15550000009@s.whatsapp.net", "a-own".into(), cx);
            assert_eq!(app.poll_face(&vote).picture.as_deref(), Some("a-own"));
        });
    }
}
