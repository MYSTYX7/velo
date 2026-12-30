//! Voice messages as text, written down on this computer.
//!
//! Nothing is sent anywhere: the note is decoded here and handed to the same
//! engine voice typing uses. It happens only when somebody asks, one note at
//! a time, because the engine takes a gigabyte while it works. The text is
//! kept until Velo closes and is never written to disk.

use super::*;
use crate::components::input_area_view::voice;
use std::time::Duration;
use velo_core::MediaType;

/// Texts kept. The oldest goes first.
const HELD: usize = 200;
/// How often a download's progress is drawn.
const TICK: Duration = Duration::from_millis(250);

/// What is under a voice message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transcript {
    /// The voice model is not on this computer, and the offer to fetch it is.
    NeedsModel,
    /// Megabytes of the voice model here so far.
    Fetching(u64),
    /// Another one is being written down first, or the sound is on its way.
    Waiting,
    /// What was heard so far.
    Writing(gpui::SharedString),
    Done(gpui::SharedString),
    /// It was heard to the end and nobody spoke.
    Silent,
    Failed,
}

impl Transcript {
    /// Whether there is something to stop.
    #[must_use]
    pub fn working(&self) -> bool {
        matches!(self, Self::Fetching(_) | Self::Waiting | Self::Writing(_))
    }
}

/// Write one voice message down, or stop and hide its text.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = message, no_json)]
pub struct Transcribe {
    pub jid: gpui::SharedString,
    pub id: gpui::SharedString,
    pub hide: bool,
}

type Note = (String, String);

#[derive(Default)]
pub(super) struct Transcripts {
    held: IndexMap<Note, Transcript>,
    queue: VecDeque<Note>,
    /// Dropped to stop it, and the engine with it.
    running: Option<(Note, Task<()>)>,
    fetching: Option<Task<()>>,
}

/// Whether this message is one whose words can be written down here.
#[must_use]
pub(crate) fn can_transcribe(message: &velo_core::ChatMessage) -> bool {
    velo_speech::supported()
        && !message.revoked
        && message
            .media
            .as_ref()
            .is_some_and(|media| media.media_type == MediaType::Audio)
}

impl WhatsAppApp {
    #[must_use]
    pub fn transcript(&self, jid: &str, id: &str) -> Option<&Transcript> {
        if self.transcripts.held.is_empty() {
            return None;
        }
        self.transcripts.held.get(&(jid.to_owned(), id.to_owned()))
    }

    /// Everything that was written down, forgotten with the account it is of.
    pub(super) fn forget_transcripts(&mut self) {
        self.transcripts = Transcripts::default();
    }

    pub(crate) fn transcribe(&mut self, jid: &str, id: &str, cx: &mut Context<Self>) {
        let note = (jid.to_owned(), id.to_owned());
        if self
            .transcripts
            .held
            .get(&note)
            .is_some_and(Transcript::working)
        {
            return;
        }
        let installed = voice().is_some_and(|voice| voice.installed());
        self.set_transcript(
            note.clone(),
            if installed {
                Transcript::Waiting
            } else {
                Transcript::NeedsModel
            },
            cx,
        );
        if installed {
            self.transcripts.queue.push_back(note);
            self.next_transcript(cx);
        }
    }

    /// Stop writing one down, or put its text away.
    pub(crate) fn hide_transcript(&mut self, jid: &str, id: &str, cx: &mut Context<Self>) {
        let note = (jid.to_owned(), id.to_owned());
        self.transcripts.queue.retain(|queued| *queued != note);
        let held = self.transcripts.held.shift_remove(&note);
        if matches!(held, Some(Transcript::Fetching(_))) {
            // Every note that waits for the download, since there is one.
            self.transcripts.fetching = None;
            self.transcripts
                .held
                .retain(|_, held| !matches!(held, Transcript::Fetching(_)));
        }
        if self
            .transcripts
            .running
            .as_ref()
            .is_some_and(|(running, _)| *running == note)
        {
            self.transcripts.running = None;
            self.next_transcript(cx);
        }
        self.message_list.remeasure();
        cx.notify();
    }

    /// Something under every voice message, for a look at it.
    #[cfg(all(test, any(target_os = "windows", target_os = "linux")))]
    pub(super) fn review_transcripts(&mut self, which: &str, cx: &mut Context<Self>) {
        let now = match which {
            "needs" => Transcript::NeedsModel,
            "writing" => Transcript::Writing("I will be there around".into()),
            _ => Transcript::Done(
                "I will be there around seven, so start without me if the food is ready.".into(),
            ),
        };
        let notes: Vec<Note> = self
            .chats
            .iter()
            .flat_map(|chat| {
                chat.messages
                    .iter()
                    .filter(|message| can_transcribe(message))
                    .map(|message| (chat.jid.clone(), message.id.clone()))
            })
            .collect();
        for note in notes {
            self.set_transcript(note, now.clone(), cx);
        }
    }

    fn set_transcript(&mut self, note: Note, now: Transcript, cx: &mut Context<Self>) {
        let held = &mut self.transcripts.held;
        held.insert(note, now);
        while held.len() > HELD {
            let Some(oldest) = held.values().position(|held| !held.working()) else {
                break;
            };
            held.shift_remove_index(oldest);
        }
        self.message_list.remeasure();
        cx.notify();
    }

    /// Fetch the voice model for this note, and then write it down.
    pub(crate) fn fetch_voice_for(&mut self, jid: &str, id: &str, cx: &mut Context<Self>) {
        let note = (jid.to_owned(), id.to_owned());
        self.set_transcript(note, Transcript::Fetching(0), cx);
        if self.transcripts.fetching.is_some() {
            return;
        }
        let Some(voice) = voice() else { return };
        let download = voice.download();
        let finished = download.finished();
        self.transcripts.fetching = Some(cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let result = loop {
                if let Ok(result) = finished.try_recv() {
                    break result;
                }
                crate::platform::sleep(TICK).await;
                let here = crate::components::input_area_view::megabytes(download.fetched());
                let drawn = entity.update(cx, |app, cx| {
                    for held in app.transcripts.held.values_mut() {
                        if let Transcript::Fetching(shown) = held {
                            *shown = here;
                        }
                    }
                    cx.notify();
                });
                if drawn.is_err() {
                    return;
                }
            };
            let _ = entity.update(cx, |app, cx| {
                app.transcripts.fetching = None;
                let waited: Vec<Note> = app
                    .transcripts
                    .held
                    .iter()
                    .filter(|(_, held)| matches!(held, Transcript::Fetching(_)))
                    .map(|(note, _)| note.clone())
                    .collect();
                for note in waited {
                    if result.is_ok() {
                        app.set_transcript(note.clone(), Transcript::Waiting, cx);
                        app.transcripts.queue.push_back(note);
                    } else {
                        app.set_transcript(note, Transcript::NeedsModel, cx);
                    }
                }
                if result.is_err() {
                    app.notify_user(
                        crate::tr!(VoiceTypingDownloadFailed),
                        notices::Tone::Problem,
                        cx,
                    );
                }
                app.next_transcript(cx);
            });
        }));
    }

    fn next_transcript(&mut self, cx: &mut Context<Self>) {
        if self.transcripts.running.is_some() {
            return;
        }
        let Some(note) = self.transcripts.queue.pop_front() else {
            return;
        };
        let sound = self.media_bytes(&note.0, &note.1);
        let running = note.clone();
        let task = cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let outcome = Self::write_down(&entity, &note, sound, cx).await;
            let _ = entity.update(cx, |app, cx| {
                app.transcripts.running = None;
                app.set_transcript(note, outcome, cx);
                app.next_transcript(cx);
            });
        });
        self.transcripts.running = Some((running, task));
    }

    async fn write_down(
        entity: &WeakEntity<Self>,
        note: &Note,
        sound: Option<MediaBytes>,
        cx: &mut gpui::AsyncApp,
    ) -> Transcript {
        let failed = |why: String| {
            warn!("A voice message was not written down: {why}");
            Transcript::Failed
        };
        let Some(sound) = sound else {
            return failed("its sound is not here".to_owned());
        };
        let sound = match sound.fetch().await {
            Ok(sound) => sound,
            Err(failure) => return failed(failure.to_string()),
        };
        let language = crate::labs::current()
            .dictation_language()
            .map(|(code, _)| code);
        let started = cx
            .background_spawn(async move {
                let samples = velo_audio::speech_samples(sound.to_vec())
                    .map_err(|error| error.to_string())?;
                let voice = voice().ok_or_else(|| "no data folder".to_owned())?;
                velo_speech::transcribe(voice.path(), language, samples)
            })
            .await;
        let engine = match started {
            Ok(engine) => engine,
            Err(error) => return failed(error),
        };
        let events = engine.events();
        while let Ok(event) = events.recv().await {
            match event {
                velo_speech::Event::Ready => {}
                velo_speech::Event::Text(text) => {
                    let shown = entity.update(cx, |app, cx| {
                        app.set_transcript(note.clone(), Transcript::Writing(text.into()), cx);
                    });
                    if shown.is_err() {
                        break;
                    }
                }
                velo_speech::Event::Done(text) if text.is_empty() => return Transcript::Silent,
                velo_speech::Event::Done(text) => return Transcript::Done(text.into()),
                velo_speech::Event::Failed(error) => return failed(error),
            }
        }
        failed("the engine stopped".to_owned())
    }
}

/// The whole file of a message: already here, or asked for.
pub(super) enum MediaBytes {
    Here(Arc<Vec<u8>>),
    Asked(tokio::sync::oneshot::Receiver<Result<Arc<Vec<u8>>, Failure>>),
}

impl MediaBytes {
    pub(super) async fn fetch(self) -> Result<Arc<Vec<u8>>, Failure> {
        match self {
            Self::Here(bytes) => Ok(bytes),
            Self::Asked(answer) => download_with_timeout(answer).await,
        }
    }
}

impl WhatsAppApp {
    pub(super) fn media_bytes(&self, jid: &str, id: &str) -> Option<MediaBytes> {
        let media = self
            .find_chat(jid)?
            .messages
            .iter()
            .find(|message| message.id == id)
            .filter(|message| !message.revoked && !crate::labs::hidden_by_delete(message))?
            .media
            .as_ref()?;
        if !media.data_is_preview && !media.data.is_empty() {
            return Some(MediaBytes::Here(Arc::clone(&media.data)));
        }
        let downloadable = media.downloadable.clone()?;
        Some(MediaBytes::Asked(
            self.client
                .as_ref()?
                .download_downloadable_media(downloadable),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(cx: &mut gpui::TestAppContext) -> Entity<WhatsAppApp> {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            cx.new(WhatsAppApp::new)
        })
    }

    #[gpui::test]
    fn a_note_without_the_model_offers_it_and_can_be_put_away(cx: &mut gpui::TestAppContext) {
        let app = fixture(cx);
        app.update(cx, |app, cx| {
            app.set_transcript(
                ("a@chat.invalid".into(), "one".into()),
                Transcript::NeedsModel,
                cx,
            );
            assert_eq!(
                app.transcript("a@chat.invalid", "one"),
                Some(&Transcript::NeedsModel)
            );
            assert_eq!(app.transcript("b@chat.invalid", "one"), None);
            app.hide_transcript("a@chat.invalid", "one", cx);
            assert_eq!(app.transcript("a@chat.invalid", "one"), None);
        });
    }

    #[gpui::test]
    fn old_texts_go_and_one_being_written_stays(cx: &mut gpui::TestAppContext) {
        let app = fixture(cx);
        app.update(cx, |app, cx| {
            let note = |n: usize| ("a@chat.invalid".to_owned(), n.to_string());
            app.set_transcript(note(0), Transcript::Writing("so far".into()), cx);
            for n in 1..=HELD {
                app.set_transcript(note(n), Transcript::Done("text".into()), cx);
            }
            assert_eq!(app.transcripts.held.len(), HELD);
            assert!(app.transcript("a@chat.invalid", "0").is_some());
            assert!(app.transcript("a@chat.invalid", "1").is_none());
            app.forget_transcripts();
            assert!(app.transcripts.held.is_empty());
        });
    }
}
