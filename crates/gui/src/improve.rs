//! What went wrong lately, for somebody who chose to help improve Velo.
//!
//! Off until it is switched on in Settings. What it keeps is a count of each
//! kind of trouble a day, from the short list below, and where in Velo's own
//! code it stopped if it did. There is no field a message, a name, a number, a
//! file or an address could end up in: [`note`] takes a [`Trouble`] and
//! nothing else.
//!
//! It stays on this computer. Nothing here sends anything; Settings shows the
//! whole report, and copying or saving it is up to the person. Switching it
//! off deletes it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

/// The kinds of trouble that are counted. All of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Trouble {
    ConnectionLost,
    ServiceLost,
    MessageNotSent,
    CallFailed,
    CallLostVideo,
    UpdateFailed,
    Stopped,
}

impl Trouble {
    /// In English whatever the window speaks, because who reads the report
    /// is whoever fixes it.
    const fn words(self) -> &'static str {
        match self {
            Self::ConnectionLost => "lost the connection to WhatsApp",
            Self::ServiceLost => "lost the background service",
            Self::MessageNotSent => "message not sent",
            Self::CallFailed => "call failed",
            Self::CallLostVideo => "call went on without video",
            Self::UpdateFailed => "update check failed",
            Self::Stopped => "Velo stopped by itself",
        }
    }
}

/// How many days are kept.
const DAYS: usize = 14;
/// Past this a day's count says no more, only that it went on and on.
const MOST: u32 = 999;
/// How many places Velo stopped at are kept.
const PLACES: usize = 5;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    days: BTreeMap<String, BTreeMap<Trouble, u32>>,
    /// Files and lines of Velo's own code, newest last.
    stopped_at: Vec<String>,
}

impl Kept {
    /// Whether there was still something to count.
    fn count(&mut self, day: String, trouble: Trouble) -> bool {
        let seen = self
            .days
            .entry(day)
            .or_default()
            .entry(trouble)
            .or_default();
        if *seen >= MOST {
            return false;
        }
        *seen += 1;
        while self.days.len() > DAYS {
            self.days.pop_first();
        }
        true
    }

    fn stopped(&mut self, place: String) {
        self.stopped_at.retain(|held| *held != place);
        self.stopped_at.push(place);
        while self.stopped_at.len() > PLACES {
            self.stopped_at.remove(0);
        }
    }

    fn report(&self) -> String {
        let mut out = format!(
            "Velo {}\n{} {}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        if self.days.is_empty() {
            out.push_str("\nNothing has gone wrong since this was switched on.\n");
        }
        for (day, troubles) in self.days.iter().rev() {
            let _ = write!(out, "\n{day}\n");
            for (trouble, count) in troubles {
                let _ = writeln!(out, "  {count} × {}", trouble.words());
            }
        }
        if !self.stopped_at.is_empty() {
            out.push_str("\nStopped at\n");
            for place in self.stopped_at.iter().rev() {
                let _ = writeln!(out, "  {place}");
            }
        }
        out
    }
}

pub use imp::{on, report, start, switch};

/// Count one `trouble`, if the person asked for that.
pub fn note(trouble: Trouble) {
    imp::note(trouble);
}

#[cfg(not(target_family = "wasm"))]
mod imp {
    use super::{Kept, Trouble};
    use portable_atomic::AtomicI64;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, PoisonError};

    static ON: AtomicBool = AtomicBool::new(false);
    static WRITTEN: AtomicI64 = AtomicI64::new(0);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    /// The file is written this often at the most. What comes between is kept
    /// in memory, and goes out with the next one.
    const EVERY_MS: i64 = 10_000;

    /// The file is the switch: it is there while this is on.
    fn file() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        velo_ipc::data_dir().map(|dir| dir.join("improve.json"))
    }

    fn today() -> String {
        velo_core::clock::now_utc().format("%Y-%m-%d").to_string()
    }

    /// Look once, when Velo starts, whether this is on.
    pub fn start() {
        let Some(bytes) = file().and_then(|path| std::fs::read(path).ok()) else {
            return;
        };
        hold(Some(serde_json::from_slice(&bytes).unwrap_or_default()));
        watch_for_a_stop();
    }

    fn hold(kept: Option<Kept>) {
        ON.store(kept.is_some(), Ordering::Release);
        *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = kept;
    }

    #[must_use]
    pub fn on() -> bool {
        ON.load(Ordering::Acquire)
    }

    pub fn switch(turn_on: bool) -> Result<(), String> {
        if turn_on {
            write(&Kept::default())?;
            hold(Some(Kept::default()));
            watch_for_a_stop();
            return Ok(());
        }
        hold(None);
        match file().map(std::fs::remove_file) {
            Some(Err(error)) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error.to_string())
            }
            _ => Ok(()),
        }
    }

    #[must_use]
    pub fn report() -> String {
        KEPT.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_default()
            .report()
    }

    pub(super) fn note(trouble: Trouble) {
        if !on() {
            return;
        }
        let mut held = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(kept) = held.as_mut() else { return };
        if !kept.count(today(), trouble) {
            return;
        }
        let now = wacore::time::now_millis();
        if now - WRITTEN.load(Ordering::Relaxed) < EVERY_MS {
            return;
        }
        WRITTEN.store(now, Ordering::Relaxed);
        let copy = kept.clone();
        drop(held);
        let _ = std::thread::Builder::new()
            .name("improve".into())
            .spawn(move || {
                // Switched off meanwhile: the file is gone and stays gone.
                if on() {
                    let _ = write(&copy);
                }
            });
    }

    fn write(kept: &Kept) -> Result<(), String> {
        let Some(path) = file() else { return Ok(()) };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec(kept).map_err(|error| error.to_string())?;
        std::fs::write(path, bytes).map_err(|error| error.to_string())
    }

    /// Remember where Velo stopped, by the file and the line. What it said as
    /// it stopped is left out: that can quote what it was working on.
    fn watch_for_a_stop() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |stop| {
                // Never wait here: the thread that stopped may hold this.
                if on()
                    && let Ok(mut held) = KEPT.try_lock()
                    && let Some(kept) = held.as_mut()
                {
                    kept.count(today(), Trouble::Stopped);
                    if let Some(at) = stop.location() {
                        kept.stopped(super::place(at.file(), at.line()));
                    }
                    let _ = write(kept);
                }
                before(stop);
            }));
        });
    }
}

/// A page keeps no files, so there is nothing to switch on there.
#[cfg(target_family = "wasm")]
mod imp {
    pub fn start() {}
    #[must_use]
    pub fn on() -> bool {
        false
    }
    pub fn switch(_: bool) -> Result<(), String> {
        Err("Not available in a browser.".into())
    }
    #[must_use]
    pub fn report() -> String {
        super::Kept::default().report()
    }
    pub(super) fn note(_: super::Trouble) {}
}

/// Where in the code, without the folder it was built in, which can carry the
/// name of whoever built it.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
fn place(file: &str, line: u32) -> String {
    let file = file.replace('\\', "/");
    let short = ["/crates/", "/registry/src/", "/git/checkouts/"]
        .iter()
        .find_map(|mark| file.rsplit_once(mark).map(|(_, rest)| rest))
        .or_else(|| file.strip_prefix("crates/"))
        .unwrap_or_else(|| file.rsplit('/').next().unwrap_or_default());
    format!("{short}:{line}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_counts_stay_within_bounds() {
        let mut kept = Kept::default();
        for day in 10..40 {
            assert!(kept.count(format!("2027-01-{day}"), Trouble::CallFailed));
        }
        assert_eq!(kept.days.len(), DAYS);
        assert!(!kept.days.contains_key("2027-01-10"));
        for _ in 0..2000 {
            kept.count("2027-02-01".into(), Trouble::ConnectionLost);
        }
        assert_eq!(kept.days["2027-02-01"][&Trouble::ConnectionLost], MOST);
        for line in 0..20 {
            kept.stopped(place("crates/gui/src/main.rs", line));
        }
        assert_eq!(kept.stopped_at.len(), PLACES);
    }

    #[test]
    fn the_report_says_what_was_counted_and_nothing_else() {
        let mut kept = Kept::default();
        assert!(kept.report().contains("Nothing has gone wrong"));
        kept.count("2027-01-02".into(), Trouble::MessageNotSent);
        kept.count("2027-01-02".into(), Trouble::MessageNotSent);
        kept.stopped(place("/home/somebody/velo/crates/gui/src/app/mod.rs", 12));
        let report = kept.report();
        assert!(report.contains("2027-01-02\n  2 × message not sent"));
        assert!(report.contains("gui/src/app/mod.rs:12"));
        assert!(!report.contains("somebody"));
        let back: Kept = serde_json::from_slice(&serde_json::to_vec(&kept).unwrap()).unwrap();
        assert_eq!(back, kept);
    }

    #[test]
    fn a_place_never_carries_a_folder_of_the_person_who_built_it() {
        assert_eq!(
            place(r"C:\Users\somebody\velo\crates\gui\src\main.rs", 3),
            "gui/src/main.rs:3"
        );
        assert_eq!(place("/home/somebody/odd/thing.rs", 4), "thing.rs:4");
        assert_eq!(place("crates/gui/src/main.rs", 5), "gui/src/main.rs:5");
    }

    #[test]
    fn nothing_is_counted_until_it_is_switched_on() {
        assert!(!on());
        note(Trouble::CallFailed);
        assert!(report().contains("Nothing has gone wrong"));
    }
}
