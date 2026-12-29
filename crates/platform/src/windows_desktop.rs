//! Windows startup and native notifications shared by the window and daemon.

use std::path::Path;
use std::ptr::null_mut;
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{
    NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotificationMode,
    ToastNotifier,
};
use windows::core::{HSTRING, h};
use windows_registry::CURRENT_USER;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
use windows_sys::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};

pub const APP_ID: &str = "io.github.RuchinAudichya.Velo";
const PREFS: &str = r"Software\Velo";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_NAME: &str = "Velo";
const SOUND_NAME: &str = "MessageSound";
const VOLUME_NAME: &str = "ChimeVolume";
const DEFAULT_VOLUME: u32 = 80;
/// Messages closer together than this share one chime.
const BURST_WINDOW: std::time::Duration = std::time::Duration::from_millis(1500);

/// Whether Velo starts at sign-in: it has an entry, and that entry has not
/// been switched off in Task Manager or in Windows Settings.
pub fn start_at_sign_in() -> bool {
    STARTUP.is_on()
}

/// Whether what starts at sign-in is the window, rather than only the
/// background service.
pub fn opens_window_at_sign_in() -> bool {
    STARTUP.is_on() && STARTUP.program() == WINDOW_EXE
}

/// Start the Velo in `dir` at sign-in, or stop doing so. Turning it on also
/// lifts a block set in Task Manager, which would otherwise keep winning while
/// the switch in Velo says on. An entry that opens the window goes on doing so.
pub fn set_start_at_sign_in(enabled: bool, dir: &Path) -> Result<(), String> {
    if enabled {
        STARTUP.turn_on(dir, STARTUP.program())
    } else {
        STARTUP.turn_off()
    }
}

/// Start at sign-in with the window open, or with the background service only.
/// The window starts that service itself, as in any other launch.
pub fn set_window_at_sign_in(open: bool, dir: &Path) -> Result<(), String> {
    STARTUP.turn_on(dir, if open { WINDOW_EXE } else { SERVICE_EXE })
}

/// Point an entry whose program is gone at the Velo in `dir`, for one that was
/// moved to another folder. An entry that still names a program is left alone,
/// so a second copy does not take over from the first.
pub fn repair_start_at_sign_in(dir: &Path) -> Result<(), String> {
    STARTUP.repair(dir)
}

/// Leave nothing behind when the Velo in `dir` is removed. An entry that
/// starts another copy stays.
pub fn forget_start_at_sign_in(dir: &Path) -> Result<(), String> {
    STARTUP.forget(dir)
}

const WINDOW_EXE: &str = "velo.exe";
const SERVICE_EXE: &str = "velod.exe";

/// The two places under the user's key that decide what starts at sign-in.
struct Startup {
    /// What to start: a command line for each name.
    run: &'static str,
    /// Which of those Task Manager and Windows Settings switched on or off.
    approved: &'static str,
}

const STARTUP: Startup = Startup {
    run: RUN,
    approved: r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
};

impl Startup {
    fn command(&self) -> Option<String> {
        CURRENT_USER
            .open(self.run)
            .and_then(|key| key.get_string(STARTUP_NAME))
            .ok()
    }

    fn is_on(&self) -> bool {
        // Windows writes an even first byte for on and an odd one for off. No
        // value at all is on.
        let switched_off = CURRENT_USER
            .open(self.approved)
            .and_then(|key| key.get_value(STARTUP_NAME))
            .is_ok_and(|value| value.first().is_some_and(|state| state % 2 == 1));
        self.command().is_some() && !switched_off
    }

    /// Which of Velo's programs the entry starts: the service, unless it says
    /// the window.
    fn program(&self) -> &'static str {
        let opens_window = self.command().is_some_and(|command| {
            program(&command)
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(WINDOW_EXE))
        });
        if opens_window {
            WINDOW_EXE
        } else {
            SERVICE_EXE
        }
    }

    fn write(&self, dir: &Path, name: &str) -> Result<(), String> {
        let program = dir.join(name);
        if !program.is_file() {
            return Err(format!("{} is missing.", program.display()));
        }
        CURRENT_USER
            .create(self.run)
            .and_then(|key| key.set_string(STARTUP_NAME, format!("\"{}\"", program.display())))
            .map_err(|error| error.to_string())
    }

    fn turn_on(&self, dir: &Path, name: &str) -> Result<(), String> {
        self.write(dir, name)?;
        remove_value(self.approved)
    }

    fn turn_off(&self) -> Result<(), String> {
        remove_value(self.run)?;
        remove_value(self.approved)
    }

    fn repair(&self, dir: &Path) -> Result<(), String> {
        match self.command() {
            Some(command) if !program(&command).is_file() => self.write(dir, self.program()),
            _ => Ok(()),
        }
    }

    fn forget(&self, dir: &Path) -> Result<(), String> {
        let folder = dir.to_string_lossy().to_lowercase();
        if self
            .command()
            .is_some_and(|command| !program(&command.to_lowercase()).starts_with(&folder))
        {
            return Ok(());
        }
        self.turn_off()
    }
}

/// The program a command line starts, which Velo writes in quotes.
fn program(command: &str) -> &Path {
    let command = command.trim();
    Path::new(
        command
            .strip_prefix('"')
            .and_then(|rest| rest.split('"').next())
            .unwrap_or(command),
    )
}

/// Remove Velo's value from a key, where both may be absent.
fn remove_value(path: &str) -> Result<(), String> {
    let Ok(key) = CURRENT_USER.open(path) else {
        return Ok(());
    };
    if key.get_value(STARTUP_NAME).is_err() {
        return Ok(());
    }
    CURRENT_USER
        .create(path)
        .and_then(|key| key.remove_value(STARTUP_NAME))
        .map_err(|error| error.to_string())
}

pub fn sound_enabled() -> bool {
    CURRENT_USER
        .open(PREFS)
        .and_then(|key| key.get_u32(SOUND_NAME))
        .unwrap_or(1)
        != 0
}

pub fn set_sound_enabled(enabled: bool) -> Result<(), String> {
    CURRENT_USER
        .create(PREFS)
        .and_then(|key| key.set_u32(SOUND_NAME, u32::from(enabled)))
        .map_err(|error| error.to_string())
}

/// Which sound to play. A group message is lower and falls, so the two can
/// be told apart without looking. See `packaging/windows/make-chimes.py`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chime {
    Message,
    Group,
}

impl Chime {
    fn wav(self) -> &'static [u8] {
        match self {
            Chime::Message => include_bytes!("../../../packaging/windows/soft-chime.wav"),
            Chime::Group => include_bytes!("../../../packaging/windows/group-chime.wav"),
        }
    }
}

/// Chime volume, 0–100. 80 by default: the chime is mastered quiet already.
pub fn chime_volume() -> u32 {
    CURRENT_USER
        .open(PREFS)
        .and_then(|key| key.get_u32(VOLUME_NAME))
        .unwrap_or(DEFAULT_VOLUME)
        .min(100)
}

pub fn set_chime_volume(volume: u32) -> Result<(), String> {
    CURRENT_USER
        .create(PREFS)
        .and_then(|key| key.set_u32(VOLUME_NAME, volume.min(100)))
        .map_err(|error| error.to_string())
}

/// Play the message chime now, at the saved volume, ignoring the burst
/// limit. What Settings' preview button uses.
pub fn play_chime() -> bool {
    play(Chime::Message, chime_volume())
}

/// Play `chime` at `volume`, on a short-lived thread.
///
/// PlaySound has no volume of its own, so the samples are scaled into an
/// owned copy, and played synchronously on that thread so the copy outlives
/// the playback — an asynchronous play would read a buffer already freed.
pub fn play(chime: Chime, volume: u32) -> bool {
    if volume == 0 {
        return true;
    }
    let wav = scaled(chime.wav(), volume);
    std::thread::Builder::new()
        .name("chime".into())
        .spawn(move || {
            // The buffer is owned by this thread for the whole call.
            unsafe {
                PlaySoundW(
                    wav.as_ptr().cast(),
                    null_mut(),
                    SND_SYNC | SND_MEMORY | SND_NODEFAULT,
                )
            };
        })
        .is_ok()
}

/// A copy of a 16-bit PCM WAV with its samples scaled to `volume` percent.
///
/// Walks the RIFF chunks for `data` rather than assuming the canonical
/// 44-byte header, so a re-rendered file with extra chunks still plays.
fn scaled(wav: &[u8], volume: u32) -> Vec<u8> {
    let mut out = wav.to_vec();
    if volume >= 100 {
        return out;
    }
    let gain = volume as f32 / 100.0;
    let mut at = 12;
    while at + 8 <= out.len() {
        let id = &out[at..at + 4];
        let len = u32::from_le_bytes([out[at + 4], out[at + 5], out[at + 6], out[at + 7]]) as usize;
        let body = at + 8;
        if id == b"data" {
            let end = (body + len).min(out.len());
            let (samples, _) = out[body..end].as_chunks_mut::<2>();
            for sample in samples {
                let value = i16::from_le_bytes(*sample) as f32 * gain;
                *sample = (value as i16).to_le_bytes();
            }
            break;
        }
        at = body + len + (len & 1);
    }
    out
}

/// Whether a chime may sound now, and if so, claim the slot.
///
/// A burst of messages — a busy group, a reconnect catching up — is one
/// sound, not a drum roll. Anything within the window of the last chime is
/// silent; its banner still shows.
fn claim_chime_slot() -> bool {
    use std::sync::Mutex;
    // Windows-only and never compiled for a page, which is the reason the
    // workspace routes clocks through wacore; this crate sits below it.
    #[allow(clippy::disallowed_methods)]
    let now = std::time::Instant::now();
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let Ok(mut last) = LAST.lock() else {
        return true;
    };
    if last.is_some_and(|at| now.duration_since(at) < BURST_WINDOW) {
        return false;
    }
    *last = Some(now);
    true
}

/// The logo a toast shows beside "Velo", and Settings beside the app's
/// notification switch.
const LOGO: &[u8] = include_bytes!("../../../packaging/windows/velo.png");

pub fn notifier() -> windows::core::Result<ToastNotifier> {
    register_identity()?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
}

/// Tell Windows what Velo's notifications are called and what they look
/// like. Done when a notifier is made, and up front by the daemon and the
/// installer, so the very first toast — and Settings' notification list —
/// already carry the name and logo.
pub fn register_identity() -> windows::core::Result<()> {
    let key = CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
    key.set_string("DisplayName", "Velo")?;
    // An unpackaged app has no manifest to carry its logo, so Windows reads
    // it from this file path instead; without one, every toast shows a
    // blank square. A failure to write it costs the picture, not the toast.
    if let Some(logo) = logo_file() {
        key.set_string("IconUri", logo.display().to_string())?;
        // The tile behind the logo; transparent lets the logo's own tile
        // stand on whatever the toast is drawn on.
        key.set_string("IconBackgroundColor", "00000000")?;
    }
    Ok(())
}

/// The logo, written where Windows can read it: beside Velo's data, and
/// rewritten only when this build carries a different one.
fn logo_file() -> Option<std::path::PathBuf> {
    let dir =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(crate::legacy_names::NEW);
    let path = dir.join("notification-logo.png");
    let current = std::fs::metadata(&path).is_ok_and(|meta| meta.len() == LOGO.len() as u64)
        && std::fs::read(&path).is_ok_and(|bytes| bytes == LOGO);
    if !current {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, LOGO).ok()?;
    }
    Some(path)
}

/// Run the local Windows delivery path without fetching or sending a message.
pub fn test_message_alert() -> Result<(), String> {
    let notifier = notifier().map_err(|error| error.to_string())?;
    let setting = notifier.Setting().map_err(|error| error.to_string())?;
    if let Some(reason) = notification_block_reason(setting) {
        return Err(reason.to_owned());
    }

    let notice = toast("Velo", "Your Windows notification test is working.")
        .map_err(|error| error.to_string())?;
    notifier.Show(&notice).map_err(|error| error.to_string())?;
    chime_for(&notifier);
    Ok(())
}

/// Whether Velo may draw a notification itself now: they are on for it, and
/// nothing asks for quiet. Otherwise the message is Windows' to deal with.
///
/// Two questions about quiet, because neither answers for the other: full
/// screen programs and presentations are only in the shell's state, and
/// Windows 11's Do not disturb only in the notification mode.
pub fn may_show_own() -> bool {
    let on = notifier().and_then(|notifier| notifier.Setting());
    if on.ok() != Some(NotificationSetting::Enabled) {
        return false;
    }
    let settings =
        format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{APP_ID}");
    let banner = CURRENT_USER
        .open(settings)
        .and_then(|key| key.get_u32("ShowBanner"));
    if banner.ok() == Some(0) {
        return false;
    }
    let mut state = 0;
    // A valid writable output for the duration of the platform call.
    if unsafe { SHQueryUserNotificationState(&mut state) } >= 0
        && state != QUNS_ACCEPTS_NOTIFICATIONS
    {
        return false;
    }
    // Since Windows 11 22H2; older ones have no such call and say no more.
    let mode =
        ToastNotificationManager::GetDefault().and_then(|manager| manager.NotificationMode());
    !matches!(
        mode,
        Ok(ToastNotificationMode::PriorityOnly | ToastNotificationMode::AlarmsOnly)
    )
}

fn notification_block_reason(setting: NotificationSetting) -> Option<&'static str> {
    match setting {
        NotificationSetting::Enabled => None,
        NotificationSetting::DisabledForUser => {
            Some("Turn on Notifications in Windows Settings → System → Notifications.")
        }
        NotificationSetting::DisabledForApplication => {
            Some("Turn on Velo in Windows Settings → System → Notifications.")
        }
        NotificationSetting::DisabledByGroupPolicy => {
            Some("A Windows administrator policy blocks notifications on this device.")
        }
        _ => Some("Windows is blocking Velo notifications."),
    }
}

pub fn chime_for(notifier: &ToastNotifier) {
    chime_kind_for(notifier, Chime::Message);
}

/// Sound `chime` for an incoming message, if every switch that governs it
/// says yes: the app's own toggle, Windows' notification setting for this
/// app and its sound, Focus / presentation mode, and the burst limit.
pub fn chime_kind_for(notifier: &ToastNotifier, chime: Chime) {
    if !sound_enabled() || notifier.Setting().ok() != Some(NotificationSetting::Enabled) {
        return;
    }
    let settings =
        format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{APP_ID}");
    if CURRENT_USER
        .open(settings)
        .and_then(|key| key.get_u32("AllowSound"))
        .ok()
        == Some(0)
    {
        return;
    }
    let mut state = 0;
    // A valid writable output for the duration of the platform call.
    if unsafe { SHQueryUserNotificationState(&mut state) } >= 0
        && state == QUNS_ACCEPTS_NOTIFICATIONS
        && claim_chime_slot()
    {
        play(chime, chime_volume());
    }
}

pub fn toast(title: &str, body: &str) -> windows::core::Result<ToastNotification> {
    let document = XmlDocument::new()?;
    let toast = document.CreateElement(h!("toast"))?;
    document.AppendChild(&toast)?;
    let visual = document.CreateElement(h!("visual"))?;
    toast.AppendChild(&visual)?;
    let binding = document.CreateElement(h!("binding"))?;
    binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;
    visual.AppendChild(&binding)?;
    for value in [title, body] {
        let text = document.CreateElement(h!("text"))?;
        text.SetInnerText(&HSTRING::from(value))?;
        binding.AppendChild(&text)?;
    }
    let audio = document.CreateElement(h!("audio"))?;
    audio.SetAttribute(h!("silent"), h!("true"))?;
    toast.AppendChild(&audio)?;
    ToastNotification::CreateToastNotification(&document)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_windows_and_app_notification_settings() {
        assert_eq!(
            notification_block_reason(NotificationSetting::Enabled),
            None
        );
        let global = notification_block_reason(NotificationSetting::DisabledForUser).unwrap();
        let individual =
            notification_block_reason(NotificationSetting::DisabledForApplication).unwrap();
        assert!(global.contains("Turn on Notifications"));
        assert!(individual.contains("Turn on Velo"));
        assert!(notification_block_reason(NotificationSetting::DisabledByGroupPolicy).is_some());
        assert!(notification_block_reason(NotificationSetting(i32::MAX)).is_some());
    }

    /// A list of its own under a key of the tests', never the real one.
    struct TestList {
        list: Startup,
        root: String,
        folder: std::path::PathBuf,
    }

    impl TestList {
        fn new(name: &str) -> Self {
            let name = format!("velo-startup-test-{name}-{}", std::process::id());
            let root = format!(r"Software\{name}");
            let folder = std::env::temp_dir().join(&name);
            std::fs::create_dir_all(&folder).unwrap();
            Self {
                list: Startup {
                    run: format!(r"{root}\Run").leak(),
                    approved: format!(r"{root}\Approved").leak(),
                },
                root,
                folder,
            }
        }

        /// A folder with both of Velo's programs in it.
        fn velo(&self, folder: &str) -> std::path::PathBuf {
            let dir = self.folder.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            for name in [WINDOW_EXE, SERVICE_EXE] {
                std::fs::write(dir.join(name), []).unwrap();
            }
            dir
        }

        fn starts(&self) -> std::path::PathBuf {
            program(&self.list.command().unwrap()).to_owned()
        }

        /// What Task Manager writes: the state, then when it was switched off.
        fn task_manager(&self, state: u8) {
            let mut value = [0u8; 12];
            value[0] = state;
            CURRENT_USER
                .create(self.list.approved)
                .and_then(|key| key.set_bytes(STARTUP_NAME, windows_registry::Type::Bytes, &value))
                .unwrap();
        }

        fn is_listed_by_task_manager(&self) -> bool {
            CURRENT_USER
                .open(self.list.approved)
                .and_then(|key| key.get_value(STARTUP_NAME))
                .is_ok()
        }
    }

    impl Drop for TestList {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.root);
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn the_sign_in_switch_turns_on_and_off() {
        let test = TestList::new("switch");
        let dir = test.velo("with a space");
        assert!(!test.list.is_on(), "off until somebody asks for it");
        test.list.turn_off().unwrap();
        test.list.turn_on(&dir, test.list.program()).unwrap();
        assert!(test.list.is_on());
        let service = dir.join(SERVICE_EXE);
        assert_eq!(
            test.list.command(),
            Some(format!("\"{}\"", service.display())),
            "the window stays closed unless it is asked for"
        );
        test.list.turn_off().unwrap();
        assert!(!test.list.is_on());
        assert_eq!(test.list.command(), None);
        let missing = dir.join("missing");
        assert!(test.list.turn_on(&missing, SERVICE_EXE).is_err());
        assert!(!test.list.is_on());
    }

    #[test]
    fn the_window_can_be_what_starts() {
        let test = TestList::new("window");
        let dir = test.velo("velo");
        test.list.turn_on(&dir, WINDOW_EXE).unwrap();
        assert_eq!(test.starts(), dir.join(WINDOW_EXE));
        // Turned on again, as by an update's installer: still the window.
        test.list.turn_on(&dir, test.list.program()).unwrap();
        assert_eq!(test.starts(), dir.join(WINDOW_EXE));
        test.list.turn_on(&dir, SERVICE_EXE).unwrap();
        assert_eq!(test.starts(), dir.join(SERVICE_EXE));
    }

    #[test]
    fn switching_it_off_in_task_manager_counts_until_velo_turns_it_on() {
        let test = TestList::new("task-manager");
        let dir = test.velo("velo");
        test.list.turn_on(&dir, WINDOW_EXE).unwrap();
        for (state, on) in [(2, true), (3, false), (6, true), (7, false)] {
            test.task_manager(state);
            assert_eq!(test.list.is_on(), on, "state {state}");
        }
        test.list.turn_on(&dir, test.list.program()).unwrap();
        assert!(test.list.is_on());
        assert_eq!(test.starts(), dir.join(WINDOW_EXE));
    }

    #[test]
    fn a_moved_velo_repairs_its_entry_and_a_second_copy_does_not_take_it() {
        for kind in [WINDOW_EXE, SERVICE_EXE] {
            let test = TestList::new(&format!("moved-{kind}"));
            let old = test.velo("old");
            let new = test.velo("new");
            test.list.repair(&new).unwrap();
            assert_eq!(test.list.command(), None, "never asked for");
            test.list.turn_on(&old, kind).unwrap();
            test.list.repair(&new).unwrap();
            assert_eq!(test.starts(), old.join(kind));
            std::fs::remove_dir_all(&old).unwrap();
            test.task_manager(3);
            test.list.repair(&new).unwrap();
            assert_eq!(test.starts(), new.join(kind));
            assert!(!test.list.is_on(), "a repair is not a yes");
        }
    }

    #[test]
    fn removing_velo_forgets_its_own_entry_only() {
        let test = TestList::new("removed");
        let dir = test.velo("Velo");
        let beside = test.velo("Velo-portable");
        test.list.turn_on(&beside, SERVICE_EXE).unwrap();
        test.list.forget(&dir).unwrap();
        assert!(test.list.is_on(), "another copy's");
        for kind in [WINDOW_EXE, SERVICE_EXE] {
            test.list.turn_on(&dir, kind).unwrap();
            test.task_manager(3);
            test.list.forget(&dir).unwrap();
            assert_eq!(test.list.command(), None);
            assert!(!test.is_listed_by_task_manager());
        }
    }

    fn data_samples(wav: &[u8]) -> Vec<i16> {
        let at = wav
            .windows(4)
            .position(|w| w == b"data")
            .expect("data chunk")
            + 8;
        wav[at..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| i16::from_le_bytes(*s))
            .collect()
    }

    #[test]
    fn volume_scales_samples_and_leaves_the_header_alone() {
        for chime in [Chime::Message, Chime::Group] {
            let full = chime.wav();
            let half = scaled(full, 50);
            assert_eq!(half.len(), full.len());
            let header = full.windows(4).position(|w| w == b"data").unwrap() + 8;
            assert_eq!(&half[..header], &full[..header], "header untouched");
            let peak = |s: &[i16]| s.iter().map(|v| v.unsigned_abs()).max().unwrap();
            let (full_peak, half_peak) = (peak(&data_samples(full)), peak(&data_samples(&half)));
            assert!(full_peak > 1000, "the chime is not silent");
            assert!(half_peak.abs_diff(full_peak / 2) <= 1);
            assert_eq!(scaled(full, 100), full);
        }
    }

    #[test]
    fn a_burst_of_messages_gets_one_chime() {
        assert!(claim_chime_slot());
        assert!(
            !claim_chime_slot(),
            "a second message right behind is silent"
        );
    }
}
