//! Whether the system asks for less movement.
//!
//! GPUI has a switch for it but nobody sets it on Windows, so scrolling asks
//! here. The other platforms go by GPUI's switch alone.

/// Whether animations are off in the system's settings.
pub fn wanted() -> bool {
    imp::wanted()
}

#[cfg(windows)]
mod imp {
    use windows::UI::ViewManagement::UISettings;

    pub(super) fn wanted() -> bool {
        thread_local! {
            static SETTINGS: Option<UISettings> = UISettings::new()
                .inspect_err(|err| log::debug!("no system motion setting: {err}"))
                .ok();
        }
        SETTINGS.with(|settings| {
            settings
                .as_ref()
                .and_then(|settings| settings.AnimationsEnabled().ok())
                .is_some_and(|on| !on)
        })
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn wanted() -> bool {
        false
    }
}
