//! Unsent text, kept while Velo is closed.
//!
//! Closing the window ends its process, and with it went every half-written
//! message. They are kept beside the message history, in a file only this
//! user can read, a moment after they change and again when Velo closes.
//! Nothing about them leaves the computer.

use std::collections::{BTreeMap, HashMap};

use gpui_component::input::{InlineToken, InputContent};
use serde::{Deserialize, Serialize};
use velo_core::AccountId;

use super::*;

/// How long after a change they are written.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Draft {
    text: String,
    /// The people mentioned: where each name starts and ends, and who it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mentions: Vec<(usize, usize, String)>,
}

impl Draft {
    /// `None` for one with nothing written.
    fn of(content: &InputContent) -> Option<Self> {
        (!content.text().trim().is_empty()).then(|| Self {
            text: content.text().to_string(),
            mentions: content
                .tokens()
                .iter()
                .map(|span| {
                    let range = span.range();
                    (range.start, range.end, span.token().id().to_string())
                })
                .collect(),
        })
    }

    fn content(self) -> InputContent {
        let mut content = InputContent::new(self.text.clone());
        for (start, end, who) in self.mentions {
            let Some(name) = self.text.get(start..end) else {
                continue;
            };
            // One that no longer fits its text stays as the words it is.
            if let Ok(with) = content
                .clone()
                .with_token(start..end, InlineToken::new(who, name.to_string()))
            {
                content = with;
            }
        }
        content
    }
}

/// By account, then by chat.
type Kept = BTreeMap<i32, BTreeMap<String, Draft>>;

#[derive(Default)]
pub(super) struct SavedDrafts {
    /// A write is on its way.
    due: bool,
    /// What the file holds, so nothing is written twice.
    written: Kept,
}

fn file() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    velo_ipc::data_dir().map(|dir| dir.join("drafts.json"))
}

fn read(path: &std::path::Path) -> Kept {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(path: &std::path::Path, kept: &Kept) -> std::io::Result<()> {
    use std::io::Write as _;
    if kept.is_empty() {
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let temporary = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(&serde_json::to_vec(kept)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

impl WhatsAppApp {
    /// Bring back what was being written when Velo last closed.
    pub(super) fn restore_drafts(&mut self) {
        if let Some(path) = file() {
            self.adopt_drafts(read(&path));
        }
    }

    fn adopt_drafts(&mut self, kept: Kept) {
        self.saved_drafts.written.clone_from(&kept);
        for (account, drafts) in kept {
            let drafts: HashMap<_, _> = drafts
                .into_iter()
                .map(|(jid, draft)| (jid, draft.content()))
                .collect();
            match AccountId::new(account) {
                Ok(id) if id == self.account_selection.active => self.drafts = drafts,
                Ok(id) => {
                    self.accounts.drafts.insert(id, drafts);
                }
                Err(_) => {}
            }
        }
    }

    /// Everything unsent now, the open chat's included.
    fn unsent(&self, cx: &App) -> Kept {
        let keep = |drafts: &HashMap<String, InputContent>| -> BTreeMap<String, Draft> {
            drafts
                .iter()
                .filter_map(|(jid, content)| Some((jid.clone(), Draft::of(content)?)))
                .collect()
        };
        let mut kept: Kept = self
            .accounts
            .drafts
            .iter()
            .map(|(id, drafts)| (id.get(), keep(drafts)))
            .collect();
        let mut here = keep(&self.drafts);
        if let Some(jid) = &self.selected_chat
            && let Some(input) = &self.input_area
        {
            // While a sent message is being edited the field holds that one,
            // and the draft it replaced waits beside it.
            let open = match &self.edit_draft {
                Some(edit) => Draft::of(&edit.previous_text),
                None => Draft::of(&input.read(cx).content(cx)),
            };
            match open {
                Some(open) => here.insert(jid.clone(), open),
                None => here.remove(jid),
            };
        }
        kept.insert(self.account_selection.active.get(), here);
        kept.retain(|_, drafts| !drafts.is_empty());
        kept
    }

    /// Something unsent may have changed: write it down once it settles.
    pub(super) fn drafts_changed(&mut self, cx: &mut Context<Self>) {
        if self.saved_drafts.due || file().is_none() {
            return;
        }
        self.saved_drafts.due = true;
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            crate::platform::sleep(SETTLE).await;
            let _ = entity.update(cx, |app, cx| app.save_drafts_now(cx));
        })
        .detach();
    }

    /// Write them now, on this thread: what comes next may end the process.
    pub(crate) fn save_drafts_now(&mut self, cx: &App) {
        self.saved_drafts.due = false;
        let Some(path) = file() else { return };
        let kept = self.unsent(cx);
        if kept == self.saved_drafts.written {
            return;
        }
        match write(&path, &kept) {
            Ok(()) => self.saved_drafts.written = kept,
            // Never what was in them.
            Err(error) => log::warn!("Unsent messages could not be kept: {}", error.kind()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_comes_back_with_its_mentions() {
        let content = InputContent::new("Hé @Ana, 你好")
            .with_token(4..8, InlineToken::new("1@lid", "@Ana"))
            .unwrap();
        let draft = Draft::of(&content).unwrap();
        let json = serde_json::to_string(&draft).unwrap();
        let back: Draft = serde_json::from_str(&json).unwrap();
        assert_eq!(back.content(), content);
        assert!(Draft::of(&"  \n".into()).is_none());
        // A range that no longer fits leaves the words.
        let odd = Draft {
            text: "Hé".into(),
            mentions: vec![(0, 2, "1@lid".into()), (0, 90, "1@lid".into())],
        };
        assert_eq!(odd.content(), InputContent::new("Hé"));
    }

    #[test]
    fn the_file_goes_when_nothing_is_unsent() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("drafts.json");
        assert!(read(&path).is_empty());
        let draft = Draft {
            text: "half a thought".into(),
            ..Default::default()
        };
        let kept = Kept::from([(1, BTreeMap::from([("a@lid".to_string(), draft)]))]);
        write(&path, &kept).unwrap();
        assert_eq!(read(&path), kept);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        write(&path, &Kept::new()).unwrap();
        assert!(!path.exists());
        std::fs::write(&path, "not a list of drafts").unwrap();
        assert!(read(&path).is_empty());
    }

    #[gpui::test]
    fn what_is_open_and_what_waits_both_come_back(cx: &mut gpui::TestAppContext) {
        let (mut visual, app) = super::super::body::tests::connected_app_fixture(cx);
        visual.update(|window, cx| {
            app.update(cx, |app, cx| {
                let other = AccountId::new(2).unwrap();
                app.accounts
                    .drafts
                    .insert(other, HashMap::from([("b@lid".into(), "there".into())]));
                app.drafts.insert("a@lid".into(), "waiting".into());
                let open = app.selected_chat.clone().expect("an open chat");
                let input = app.input_area.clone().expect("its composer");
                input.update(cx, |view, cx| {
                    view.swap_content("being written".into(), window, cx);
                });
                let kept = app.unsent(cx);
                let here = &kept[&app.account_selection.active.get()];
                assert_eq!(here["a@lid"].text, "waiting");
                assert_eq!(here[&open].text, "being written");
                assert_eq!(kept[&2]["b@lid"].text, "there");

                app.drafts.clear();
                app.accounts.drafts.clear();
                app.adopt_drafts(kept);
                assert_eq!(app.drafts["a@lid"].text(), "waiting");
                assert_eq!(app.drafts[&open].text(), "being written");
                assert_eq!(app.accounts.drafts[&other]["b@lid"].text(), "there");

                // Sent, or taken back: it is not kept.
                app.drafts.clear();
                input.update(cx, |view, cx| {
                    view.swap_content("".into(), window, cx);
                });
                app.accounts.drafts.clear();
                assert!(app.unsent(cx).is_empty());
            });
        });
    }
}
