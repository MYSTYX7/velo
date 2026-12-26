//! This account's own reactions, on their way out.
//!
//! A message holds one reaction per person and the last one sent is the one
//! that stands, so two quick changes to the same message must leave in the
//! order they were asked for. Each send is a task of its own; what keeps them
//! in order is here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use whatsapp_rust::client::Client;
use whatsapp_rust::wacore_binary::jid::Jid;

use super::history::own_jids;
use crate::names::NameBook;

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

#[cfg(test)]
mod tests {
    use super::*;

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
