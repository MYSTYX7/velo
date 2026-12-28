//! What the user calls each account on this computer.
//!
//! The daemon's rather than a window's, because the daemon posts the
//! notifications that name an account while no window is open. One small file
//! under the state folder; an account nobody named is not in it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use velo_core::AccountId;

/// Longer than any name a row has room for: a bound on the file.
const MAX_CHARS: usize = 40;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Labels(BTreeMap<i32, String>);

impl Labels {
    pub(super) fn get(&self, id: AccountId) -> Option<String> {
        self.0.get(&id.get()).cloned()
    }

    /// Blank means the same as no name.
    pub(super) fn set(&mut self, id: AccountId, label: Option<String>) {
        let label: String = label
            .unwrap_or_default()
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_CHARS)
            .collect();
        if label.is_empty() {
            self.0.remove(&id.get());
        } else {
            self.0.insert(id.get(), label);
        }
    }

    fn keep(&mut self, known: &[AccountId]) {
        self.0
            .retain(|id, _| known.iter().any(|known| known.get() == *id));
    }
}

fn file() -> Option<PathBuf> {
    // A test must neither read nor replace the names of the person running it.
    if cfg!(test) {
        return None;
    }
    velo_ipc::data_dir().map(|dir| dir.join("account-names.json"))
}

pub(super) fn load(known: &[AccountId]) -> Labels {
    let mut labels: Labels = file()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| match serde_json::from_slice(&bytes) {
            Ok(labels) => Some(Labels(labels)),
            Err(error) => {
                log::warn!("ignoring unreadable account names: {error}");
                None
            }
        })
        .unwrap_or_default();
    labels.keep(known);
    labels
}

pub(super) fn save(labels: &Labels) -> Result<()> {
    let Some(path) = file() else {
        anyhow::ensure!(cfg!(test), "Velo's data folder could not be found");
        return Ok(());
    };
    // Written beside and renamed over, so a crash mid-write leaves the old
    // names rather than half of the new ones.
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(&labels.0)?)
        .context("writing the account names")?;
    std::fs::rename(&temporary, &path).context("replacing the account names")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_bounded_and_forgotten_with_their_account() {
        let (a, b) = (AccountId::new(2).unwrap(), AccountId::new(3).unwrap());
        let mut labels = Labels::default();
        labels.set(a, Some("  Work\n ".into()));
        labels.set(b, Some("x".repeat(200)));
        assert_eq!(labels.get(a).as_deref(), Some("Work"));
        assert_eq!(labels.get(b).unwrap().chars().count(), MAX_CHARS);

        let read = Labels(serde_json::from_slice(&serde_json::to_vec(&labels.0).unwrap()).unwrap());
        assert_eq!(read, labels);

        labels.keep(&[a]);
        assert_eq!(labels.get(b), None);
        labels.set(a, Some("   ".into()));
        assert_eq!(labels.get(a), None);
    }
}
