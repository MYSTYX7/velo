//! Who voted for what: the stored ballots of a poll as the votes a front end
//! draws.
//!
//! The store keeps one ballot per address and names options by hash. Here the
//! two addresses of one person become one voter, the hashes become option
//! indexes, and the voters get their names.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use log::{debug, warn};
use tokio::sync::Mutex;
use velo_chat_store::{ChatStore, PollVoteEntry};
use velo_core::{ChatMessage, PollVote, UiEvent};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore::poll::compute_option_hash;
use whatsapp_rust::wacore::types::events::{Event, EventKind};
use whatsapp_rust::wacore_binary::jid::{Jid, JidExt as _, observe_str};
use whatsapp_rust::waproto::whatsapp as wa;

use super::WhatsAppClient;
use super::convert::poll_creation_of;
use super::history::own_jids;
use super::ui_queue::Sender as UiEventSender;
use crate::exec::Task;
use crate::names::NameBook;

/// One stored ballot under the identity it counts for.
struct Ballot {
    /// The canonical address; empty for this account.
    voter: String,
    entry: PollVoteEntry,
}

/// The current vote of each person, newest first.
///
/// Of two ballots by one person the newer stands, also when it is an empty
/// one: that is a vote taken back, and it leaves nothing to draw. A hash that
/// names no option is skipped rather than guessed at.
fn tally(options: &[String], ballots: Vec<Ballot>) -> Vec<PollVote> {
    let mut newest: HashMap<String, PollVoteEntry> = HashMap::new();
    for Ballot { voter, entry } in ballots {
        match newest.entry(voter) {
            std::collections::hash_map::Entry::Occupied(mut held) => {
                if held.get().timestamp <= entry.timestamp {
                    held.insert(entry);
                }
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(entry);
            }
        }
    }
    let hashes: Vec<[u8; 32]> = options
        .iter()
        .map(|option| compute_option_hash(option))
        .collect();
    let mut votes: Vec<PollVote> = newest
        .into_iter()
        .filter_map(|(voter, entry)| {
            let mut chosen: Vec<u32> = entry
                .selected
                .iter()
                .filter_map(|hash| hashes.iter().position(|option| option == hash))
                .map(|index| index as u32)
                .collect();
            chosen.sort_unstable();
            chosen.dedup();
            (!chosen.is_empty()).then_some(PollVote {
                from_me: voter.is_empty(),
                voter,
                name: None,
                options: chosen,
                at: Some(entry.timestamp),
            })
        })
        .collect();
    // By voter too, so that two votes in the same instant keep their order
    // from one read to the next.
    votes.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.voter.cmp(&b.voter)));
    votes
}

/// The votes a poll's stored ballots add up to, with names.
async fn votes_of(
    client: &Arc<Client>,
    names: &NameBook,
    mine: &[String],
    options: &[String],
    entries: Vec<PollVoteEntry>,
) -> Vec<PollVote> {
    let mut ballots = Vec::with_capacity(entries.len());
    for entry in entries {
        let voter = if entry.voter_jid == Jid::default() {
            String::new()
        } else {
            let who = names.identity(client, &entry.voter_jid).await;
            if mine.contains(&who.canonical_jid)
                || mine.contains(&entry.voter_jid.to_non_ad_string())
            {
                String::new()
            } else {
                who.canonical_jid.clone()
            }
        };
        ballots.push(Ballot { voter, entry });
    }
    let mut votes = tally(options, ballots);
    for vote in votes.iter_mut().filter(|vote| !vote.from_me) {
        if let Ok(jid) = vote.voter.parse::<Jid>() {
            vote.name = names.labelled(client, &jid, None).await;
        }
    }
    votes
}

/// The poll a message votes in, if it is a vote.
pub(super) fn voted_poll(message: &wa::Message) -> Option<String> {
    velo_chat_store::normalized_message(message)
        .poll_update_message
        .as_option()?
        .poll_creation_message_key
        .as_option()?
        .id
        .clone()
}

/// The votes in one stored poll, or `None` when it is not one this client
/// draws.
async fn stored_votes(
    chat_store: &ChatStore,
    client: &Arc<Client>,
    names: &NameBook,
    chat: &Jid,
    poll_id: &str,
) -> Result<Option<Vec<PollVote>>, String> {
    let stored = chat_store
        .message(chat, poll_id)
        .await
        .map_err(|e| format!("database query failed: {e}"))?;
    let Some(options) = stored
        .as_ref()
        .and_then(|row| row.message.as_deref())
        .and_then(option_names)
    else {
        return Ok(None);
    };
    votes_in(chat_store, client, names, chat, poll_id, &options)
        .await
        .map(Some)
}

/// The votes stored for a poll whose options are at hand.
pub(super) async fn votes_in(
    chat_store: &ChatStore,
    client: &Arc<Client>,
    names: &NameBook,
    chat: &Jid,
    poll_id: &str,
    options: &[String],
) -> Result<Vec<PollVote>, String> {
    let entries = chat_store
        .poll_votes_for(chat, vec![poll_id.to_owned()])
        .await
        .map_err(|e| format!("database query failed: {e}"))?
        .remove(poll_id)
        .unwrap_or_default();
    Ok(votes_of(client, names, &own_jids(client), options, entries).await)
}

/// The options of a poll creation, in raw order.
fn option_names(message: &wa::Message) -> Option<Vec<String>> {
    Some(
        poll_creation_of(message)?
            .options
            .iter()
            .map(|option| option.option_name.clone().unwrap_or_default())
            .collect(),
    )
}

/// Tell the front ends where a poll stands now.
///
/// A store invalidation reloads the newest page of a chat only, and a poll
/// people still answer is often further up than that.
pub(super) async fn publish_votes(
    chat_store: &ChatStore,
    client: &Arc<Client>,
    names: &NameBook,
    ui: &UiEventSender,
    chat: &Jid,
    poll_id: String,
) {
    match stored_votes(chat_store, client, names, chat, &poll_id).await {
        Ok(Some(votes)) => {
            let Some(chat_jid) = names.chat_key(client, chat).await else {
                return;
            };
            let _ = ui.send(UiEvent::PollVotesChanged {
                chat_jid,
                message_id: poll_id,
                votes,
            });
        }
        Ok(None) => {}
        Err(error) => warn!(
            "could not read the votes of a poll in {}: {error}",
            observe_str(&chat.to_string())
        ),
    }
}

impl WhatsAppClient {
    /// Fold the stored votes into a page's polls. A page without one costs
    /// nothing. Best-effort, like the reactions beside it.
    pub(super) async fn hydrate_poll_votes(
        chat_store: &Arc<ChatStore>,
        client: &Arc<Client>,
        names: &NameBook,
        chat_jid: &Jid,
        msgs: &mut [ChatMessage],
    ) {
        let ids: Vec<String> = msgs
            .iter()
            .filter(|msg| msg.poll.is_some())
            .map(|msg| msg.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let mut by_poll = match chat_store.poll_votes_for(chat_jid, ids).await {
            Ok(found) => found,
            Err(e) => {
                warn!(
                    "failed to hydrate poll votes for {}: {e}",
                    observe_str(&chat_jid.to_string())
                );
                return;
            }
        };
        let mine = own_jids(client);
        for msg in msgs.iter_mut() {
            if let Some(poll) = &mut msg.poll
                && let Some(entries) = by_poll.remove(&msg.id)
            {
                poll.votes = votes_of(client, names, &mine, &poll.options, entries).await;
            }
        }
    }
}

/// How long one poll's question to the phone may take. It answers within
/// seconds or not at all: it is switched off, or WhatsApp is not running.
const PHONE_ANSWER: Duration = Duration::from_secs(15);

/// How many messages are asked for. The poll is the last of them, unless the
/// phone holds a few after it that never reached this device.
const PHONE_MESSAGES: i32 = 10;

/// Polls whose earlier votes have been fetched, by chat and message. Held
/// while the phone is asked, so it hears one question at a time.
pub(super) type CompletePolls = Arc<Mutex<HashSet<(String, String)>>>;

/// From when on this device is sure to have seen every vote in a new poll:
/// it was linked, and it kept votes. A poll older than that may have votes
/// nobody here has seen; one whose start is unknown may too.
fn votes_whole_since(
    kept: Option<DateTime<Utc>>,
    linked: Option<DateTime<Utc>>,
) -> Option<DateTime<Utc>> {
    Some(kept?.max(linked?))
}

/// When the phone linked this device, as it signed it then.
fn linked_at(client: &Client) -> Option<DateTime<Utc>> {
    let device = client.persistence_manager().get_device_snapshot();
    let details = device.account.as_ref()?.details.as_deref()?;
    let identity = whatsapp_rust::waproto::codec::adv_device_identity_decode(details).ok()?;
    DateTime::from_timestamp(i64::try_from(identity.timestamp?).ok()?, 0)
}

/// How many votes the phone's answer holds for this poll, or `None` when the
/// poll is not in it. None at all is an answer too: nobody had voted. Only an
/// answer without the poll leaves its votes unknown.
fn votes_in_answer(answer: &wa::HistorySync, poll_id: &str) -> Option<usize> {
    answer
        .conversations
        .iter()
        .flat_map(|chat| &chat.messages)
        .filter_map(|held| held.message.as_option())
        .find(|held| {
            held.key
                .as_option()
                .is_some_and(|key| key.id.as_deref() == Some(poll_id))
        })
        .map(|poll| poll.poll_updates.len())
}

impl WhatsAppClient {
    /// Make sure of a poll's earlier votes, asking the user's phone for them
    /// if this device may have missed some.
    ///
    /// A vote is only delivered once, to the devices linked at the time. The
    /// phone keeps them all, and hands them over folded onto the poll when it
    /// is asked for the messages around it. They are recorded like any other
    /// history, where an older ballot never replaces a newer one.
    ///
    /// `Ok(true)` when nothing is missing, also when the phone says that
    /// nobody voted. `Ok(false)` when votes may be: the phone could not be
    /// asked, did not answer, or answered without this poll.
    pub fn complete_poll_votes(
        &self,
        chat_jid: String,
        poll_id: String,
    ) -> Task<Result<bool, String>> {
        let session = self.session.clone();
        let ui = self.ui_sender.clone();
        let complete = self.complete_polls.clone();
        self.exec.spawn(async move {
            let chat: Jid = chat_jid
                .parse()
                .map_err(|_| "not a chat address".to_string())?;
            let Some(live) = session.lock().await.clone() else {
                return Err("no session yet".to_string());
            };
            let store = &live.chat_store;
            let failed = |e| format!("database query failed: {e}");
            let Some(poll) = store.message(&chat, &poll_id).await.map_err(failed)? else {
                return Err("poll message not found".to_string());
            };
            let kept = store.poll_votes_kept_since().await.map_err(failed)?;
            // The phone cannot be asked about a channel's polls, whose votes
            // are counts and not ballots.
            if chat.is_newsletter()
                || votes_whole_since(kept, linked_at(&live.client))
                    .is_some_and(|since| poll.timestamp >= since)
            {
                return Ok(true);
            }
            let key = (chat_jid, poll_id);
            let mut complete = complete.lock().await;
            if complete.contains(&key) {
                return Ok(true);
            }
            let poll_id = &key.1;

            // The request pages backwards: it names the oldest message a
            // device holds, and the answer is what came before that one. So
            // the message after the poll is named, and the poll is in the
            // answer. Naming the poll itself would leave it out, and an empty
            // id names nothing the phone could look up. A poll that nothing
            // follows is therefore not asked about, and its votes stay
            // unknown until something does.
            let Some(next) = store
                .first_message_after(&chat, poll.timestamp)
                .await
                .map_err(failed)?
            else {
                debug!("no message follows the poll, so the phone cannot be asked about it");
                return Ok(false);
            };
            // Listening before asking, so that no answer is too quick. The
            // store has subscribed long before, so it has the answer first.
            let (listener, answers, _) = super::interested_channel(&[EventKind::HistorySync], 16);
            let _listening = live.client.subscribe_handler(listener);
            let asked = crate::exec::with_timeout(
                async {
                    let request = live
                        .client
                        .fetch_message_history(
                            &chat,
                            &next.id,
                            next.from_me,
                            next.timestamp.timestamp_millis(),
                            PHONE_MESSAGES,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    loop {
                        let event = answers.recv().await.map_err(|e| e.to_string())?;
                        if let Event::HistorySync(history) = &*event
                            && history.peer_data_request_session_id() == Some(request.as_str())
                        {
                            return Ok::<_, String>(
                                history
                                    .get()
                                    .and_then(|answer| votes_in_answer(answer, poll_id)),
                            );
                        }
                    }
                },
                PHONE_ANSWER,
            )
            .await;
            let votes = match asked {
                Some(Ok(votes)) => votes,
                Some(Err(error)) => {
                    debug!("the phone could not be asked for a poll's votes: {error}");
                    return Ok(false);
                }
                None => {
                    debug!("the phone did not answer about a poll's votes");
                    return Ok(false);
                }
            };
            let Some(count) = votes else {
                debug!("the phone answered without the poll it was asked about");
                return Ok(false);
            };
            debug!("the phone answered with {count} votes for a poll");
            store.flush().await.map_err(failed)?;
            publish_votes(store, &live.client, &live.names, &ui, &chat, key.1.clone()).await;
            complete.insert(key);
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIRA: &str = "111000011112222@lid";

    fn options() -> Vec<String> {
        ["Centro", "Praia", "Serra"].map(str::to_owned).to_vec()
    }

    fn ballot(voter: &str, chosen: &[&str], secs: i64) -> Ballot {
        Ballot {
            voter: voter.to_owned(),
            entry: PollVoteEntry {
                voter_jid: Jid::default(),
                selected: chosen
                    .iter()
                    .map(|name| compute_option_hash(name))
                    .collect(),
                timestamp: chrono::DateTime::from_timestamp(secs, 0).unwrap(),
            },
        }
    }

    #[test]
    fn every_choice_is_counted_for_its_option_newest_voter_first() {
        let votes = tally(
            &options(),
            vec![
                ballot(MIRA, &["Praia"], 10),
                ballot("", &["Serra", "Centro"], 20),
            ],
        );
        assert_eq!(votes.len(), 2);
        assert!(votes[0].from_me);
        assert_eq!(votes[0].options, [0, 2]);
        assert!(!votes[1].from_me);
        assert_eq!(votes[1].voter, MIRA);
        assert_eq!(votes[1].options, [1]);
    }

    /// A phone number and a privacy ID reach here under one address, and an
    /// account's own devices under none.
    #[test]
    fn one_person_counts_once_with_their_newest_vote() {
        let votes = tally(
            &options(),
            vec![ballot(MIRA, &["Praia"], 30), ballot(MIRA, &["Centro"], 10)],
        );
        assert_eq!(votes.len(), 1);
        assert_eq!(votes[0].options, [1]);
    }

    #[test]
    fn a_vote_taken_back_under_either_address_is_gone() {
        let votes = tally(
            &options(),
            vec![ballot(MIRA, &["Praia"], 10), ballot(MIRA, &[], 20)],
        );
        assert!(votes.is_empty());
    }

    #[test]
    fn a_choice_that_names_no_option_is_left_out() {
        let votes = tally(&options(), vec![ballot(MIRA, &["Lua", "Serra"], 10)]);
        assert_eq!(votes[0].options, [2]);
        assert!(tally(&options(), vec![ballot(MIRA, &["Lua"], 10)]).is_empty());
    }

    #[test]
    fn a_poll_is_whole_once_the_device_was_linked_and_kept_votes() {
        let at = |secs| DateTime::from_timestamp(secs, 0);
        assert_eq!(votes_whole_since(at(50), at(10)), at(50), "an upgrade");
        assert_eq!(votes_whole_since(at(50), at(90)), at(90), "linked again");
        assert_eq!(votes_whole_since(at(50), None), None);
        assert_eq!(votes_whole_since(None, at(10)), None);
    }

    #[test]
    fn the_answer_is_searched_for_the_poll_that_was_asked_about() {
        let held = |id: &str, votes: usize| {
            let mut key = wa::MessageKey::default();
            key.id = Some(id.to_owned());
            let mut message = wa::WebMessageInfo::default();
            *message.key.get_or_insert_default() = key;
            message.poll_updates = vec![Default::default(); votes];
            let mut held = wa::HistorySyncMsg::default();
            *held.message.get_or_insert_default() = message;
            held
        };
        let mut chat = wa::Conversation::default();
        chat.messages = vec![held("BEFORE", 0), held("POLL", 3)];
        let mut answer = wa::HistorySync::default();
        answer.conversations = vec![chat];
        assert_eq!(votes_in_answer(&answer, "POLL"), Some(3));
        assert_eq!(votes_in_answer(&answer, "ELSEWHERE"), None);
    }

    /// Nobody voted in the poll, and the phone says so. That is known, so
    /// nothing may say that votes are missing.
    #[test]
    fn an_answer_with_no_votes_is_still_an_answer() {
        let mut held = wa::HistorySyncMsg::default();
        held.message
            .get_or_insert_default()
            .key
            .get_or_insert_default()
            .id = Some("POLL".to_owned());
        let mut chat = wa::Conversation::default();
        chat.messages = vec![held];
        let mut answer = wa::HistorySync::default();
        answer.conversations = vec![chat];
        assert_eq!(votes_in_answer(&answer, "POLL"), Some(0));
        let empty = wa::HistorySync::default();
        assert_eq!(votes_in_answer(&empty, "POLL"), None);
    }
}
