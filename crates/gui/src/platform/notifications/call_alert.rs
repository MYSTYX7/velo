use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use velo_core::{AccountId, CallDevicePreferences};

pub fn supported() -> bool {
    cfg!(all(not(target_family = "wasm"), not(test)))
}

pub struct IncomingCallAlert {
    ownership: imp::Owner,
    cancelled: Arc<AtomicBool>,
    // Audio startup errors cancel this token, not notification ownership.
    ringtone_cancelled: Arc<AtomicBool>,
    retired: Arc<AtomicBool>,
    ringtone: Option<velo_audio::RingtonePlayback>,
}

impl IncomingCallAlert {
    pub fn claim(
        account: AccountId,
        tag: String,
        cancelled: Arc<AtomicBool>,
        ringtone_cancelled: Arc<AtomicBool>,
        retired: Arc<AtomicBool>,
    ) -> std::io::Result<Option<Self>> {
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        Ok(imp::claim(account, tag)?.map(|owner| Self {
            ownership: owner,
            cancelled,
            ringtone_cancelled,
            retired,
            ringtone: None,
        }))
    }

    pub fn play(&mut self, preferences: CallDevicePreferences) -> anyhow::Result<()> {
        self.play_with(preferences, velo_audio::start_ringtone_cancellable)
    }

    fn play_with(
        &mut self,
        preferences: CallDevicePreferences,
        start: impl FnOnce(
            Option<String>,
            velo_core::Ringtone,
            Arc<AtomicBool>,
        ) -> anyhow::Result<velo_audio::RingtonePlayback>,
    ) -> anyhow::Result<()> {
        if !self.cancelled.load(Ordering::Acquire) {
            self.ringtone = Some(start(
                preferences.ringtone_output,
                preferences.ringtone,
                self.ringtone_cancelled.clone(),
            )?);
        }
        Ok(())
    }
}

impl Drop for IncomingCallAlert {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.ringtone_cancelled.store(true, Ordering::Release);
        self.ringtone = None;
        if self.retired.load(Ordering::Acquire) {
            self.ownership.retire();
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read as _, Seek as _, Write as _};
    use std::path::Path;
    use velo_core::AccountId;

    pub struct Owner {
        file: File,
        tag: String,
    }

    pub fn claim(account: AccountId, tag: String) -> io::Result<Option<Owner>> {
        let directory = velo_ipc::state_dir()
            .ok_or_else(|| io::Error::other("call alert directory is unavailable"))?;
        claim_at(&directory.join(format!("call-alert-{account}.lock")), tag)
    }

    fn claim_at(path: &Path, tag: String) -> io::Result<Option<Owner>> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => {
                // A local answer can precede the other frontend's state frame.
                // Retain that decision on the locked inode to suppress a late ring.
                let mut retired = String::new();
                std::io::Read::by_ref(&mut file)
                    .take(128)
                    .read_to_string(&mut retired)?;
                Ok((retired != tag).then_some(Owner { file, tag }))
            }
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
        }
    }

    impl Owner {
        pub fn retire(&mut self) {
            let written = (|| -> io::Result<()> {
                self.file.rewind()?;
                self.file.set_len(0)?;
                self.file.write_all(self.tag.as_bytes())
            })();
            if let Err(error) = written {
                log::warn!("cannot retire incoming call alert: {error}");
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        #[test]
        fn call_alert_ringtone_failure_keeps_the_notification_owner() {
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };
            let path = std::env::temp_dir().join(format!(
                "velo-call-alert-failure-{}-{}",
                std::process::id(),
                velo_core::clock::now_utc().timestamp_nanos_opt().unwrap()
            ));
            let cancelled = Arc::new(AtomicBool::new(false));
            let ringtone_cancelled = Arc::new(AtomicBool::new(false));
            let mut alert = super::super::IncomingCallAlert {
                ownership: claim_at(&path, "ring".into()).unwrap().unwrap(),
                cancelled: cancelled.clone(),
                ringtone_cancelled: ringtone_cancelled.clone(),
                retired: Arc::new(AtomicBool::new(false)),
                ringtone: None,
            };
            let error = alert
                .play_with(Default::default(), |_, _, stop| {
                    // A failed audio opener drops its playback guard, cancelling
                    // startup. This must not cancel the surrounding notification.
                    stop.store(true, Ordering::Release);
                    anyhow::bail!("fixture output unavailable")
                })
                .unwrap_err();
            assert_eq!(error.to_string(), "fixture output unavailable");
            assert!(ringtone_cancelled.load(Ordering::Acquire));
            assert!(!cancelled.load(Ordering::Acquire));
            assert!(claim_at(&path, "ring".into()).unwrap().is_none());
            drop(alert);
            assert!(cancelled.load(Ordering::Acquire));
            assert!(claim_at(&path, "ring".into()).unwrap().is_some());
            std::fs::remove_file(path).unwrap();
        }

        #[test]
        fn call_alert_has_one_owner_and_releases_on_close() {
            let path = std::env::temp_dir().join(format!(
                "velo-call-alert-test-{}-{}",
                std::process::id(),
                velo_core::clock::now_utc().timestamp_nanos_opt().unwrap()
            ));
            let owner = claim_at(&path, "call-one".into()).unwrap().unwrap();
            assert!(claim_at(&path, "call-one".into()).unwrap().is_none());
            drop(owner);
            assert!(claim_at(&path, "call-one".into()).unwrap().is_some());
            let owner = claim_at(&path, "call-one".into()).unwrap().unwrap();
            let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let guard = super::super::IncomingCallAlert {
                ownership: owner,
                cancelled: cancelled.clone(),
                ringtone_cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                retired: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
                ringtone: None,
            };
            drop(guard);
            assert!(cancelled.load(std::sync::atomic::Ordering::Acquire));
            assert!(claim_at(&path, "call-one".into()).unwrap().is_none());
            assert!(claim_at(&path, "call-two".into()).unwrap().is_some());
            std::fs::remove_file(path).unwrap();
        }

        /// The ringtone has its own stop token, and ending the call stops it.
        ///
        /// This is the half of #41 that outlived the alert: when a group call
        /// ended with no `<terminate>`, the incoming-call card was dismissed
        /// but the audio kept playing. The two tokens are separate on purpose
        /// -- an audio start that fails cancels only the ringtone, because the
        /// notification still has to be owned and closed -- so a test that only
        /// watched `cancelled` would have passed while the ring played on.
        #[test]
        fn closing_the_alert_stops_the_ringtone_as_well_as_the_notification() {
            let path = std::env::temp_dir().join(format!(
                "velo-call-alert-ringtone-{}-{}",
                std::process::id(),
                velo_core::clock::now_utc().timestamp_nanos_opt().unwrap()
            ));
            let cancelled = Arc::new(AtomicBool::new(false));
            let ringtone_cancelled = Arc::new(AtomicBool::new(false));
            let alert = super::super::IncomingCallAlert {
                ownership: claim_at(&path, "ring".into()).unwrap().unwrap(),
                cancelled: cancelled.clone(),
                ringtone_cancelled: ringtone_cancelled.clone(),
                retired: Arc::new(AtomicBool::new(false)),
                ringtone: None,
            };

            // Still ringing: neither token is set, and the card is owned.
            assert!(!cancelled.load(Ordering::Acquire));
            assert!(!ringtone_cancelled.load(Ordering::Acquire));

            // The call ends, which drops the alert.
            drop(alert);

            assert!(
                ringtone_cancelled.load(Ordering::Acquire),
                "the ringtone token must be set, or the audio keeps playing after the card is gone"
            );
            assert!(
                cancelled.load(Ordering::Acquire),
                "the notification token must be set too: the alert itself is over"
            );
            assert!(
                claim_at(&path, "ring".into()).unwrap().is_some(),
                "a dropped, non-retired alert releases the card so the next call can ring"
            );
            std::fs::remove_file(path).unwrap();
        }

        /// A ringtone that never started does not cancel the notification.
        ///
        /// The converse of the test above, and the reason the tokens are
        /// separate: a device with no audio output still has to show, own and
        /// close the incoming-call card.
        #[test]
        fn a_failed_ringtone_start_leaves_the_notification_alive() {
            let path = std::env::temp_dir().join(format!(
                "velo-call-alert-failed-start-{}-{}",
                std::process::id(),
                velo_core::clock::now_utc().timestamp_nanos_opt().unwrap()
            ));
            let cancelled = Arc::new(AtomicBool::new(false));
            let ringtone_cancelled = Arc::new(AtomicBool::new(false));
            let mut alert = super::super::IncomingCallAlert {
                ownership: claim_at(&path, "ring".into()).unwrap().unwrap(),
                cancelled: cancelled.clone(),
                ringtone_cancelled: ringtone_cancelled.clone(),
                retired: Arc::new(AtomicBool::new(false)),
                ringtone: None,
            };

            let error = alert
                .play_with(Default::default(), |_, _, stop| {
                    stop.store(true, Ordering::Release);
                    anyhow::bail!("no output device")
                })
                .unwrap_err();

            assert_eq!(error.to_string(), "no output device");
            assert!(
                ringtone_cancelled.load(Ordering::Acquire),
                "the failed start cancels its own ringtone token"
            );
            assert!(
                !cancelled.load(Ordering::Acquire),
                "a silent device must not cancel the card: the call is still ringing"
            );
            assert!(
                claim_at(&path, "ring".into()).unwrap().is_none(),
                "the alert still owns its card and has to be closed by its owner"
            );

            drop(alert);
            assert!(cancelled.load(Ordering::Acquire));
            assert!(claim_at(&path, "ring".into()).unwrap().is_some());
            std::fs::remove_file(path).unwrap();
        }
    }
}

#[cfg(target_family = "wasm")]
mod imp {
    pub struct Owner;
    pub fn claim(_: velo_core::AccountId, _: String) -> std::io::Result<Option<Owner>> {
        Ok(None)
    }
    impl Owner {
        pub fn retire(&mut self) {}
    }
}
