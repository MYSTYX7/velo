//! What a background banner says about a message that is for this account.
//!
//! The window has a catalog for all of its text. A banner raised while no
//! window is open has only these two sentences to translate, so they are kept
//! here, and match the window's word for word.

use std::path::PathBuf;

use velo_core::{ChatMessage, ForMe};

/// The body of the banner for `message`.
///
/// Reads the language only for a message that needs a sentence of its own.
pub(crate) fn body(message: &ChatMessage, sender_name: Option<&str>) -> String {
    let text = message.preview_text();
    let Some(kind) = message.for_me else {
        return text;
    };
    let label = message.author_label();
    let name = sender_name.unwrap_or(&label);
    sentence(kind, &language().unwrap_or_default(), name, &text)
}

fn sentence(kind: ForMe, language: &str, name: &str, text: &str) -> String {
    match (kind, language) {
        (ForMe::Mention, "pt") => format!("{name} mencionou você: {text}"),
        (ForMe::Mention, "hi") => format!("{name} ने आपका ज़िक्र किया: {text}"),
        (ForMe::Mention, _) => format!("{name} mentioned you: {text}"),
        (ForMe::Reply, "pt") => format!("{name} respondeu a você: {text}"),
        (ForMe::Reply, "hi") => format!("{name} ने आपको जवाब दिया: {text}"),
        (ForMe::Reply, _) => format!("{name} replied to you: {text}"),
    }
}

/// The language chosen in the window, from the settings file it keeps.
fn language() -> Option<String> {
    let text = std::fs::read_to_string(settings_dir()?.join("theme.json")).ok()?;
    language_in(&text)
}

fn language_in(settings: &str) -> Option<String> {
    let settings: serde_json::Value = serde_json::from_str(settings).ok()?;
    settings.get("language")?.as_str().map(str::to_owned)
}

/// Where the window keeps its appearance settings.
fn settings_dir() -> Option<PathBuf> {
    let folder = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        folder("LOCALAPPDATA")?
    } else {
        folder("XDG_CONFIG_HOME").or_else(|| folder("HOME").map(|home| home.join(".config")))?
    };
    Some(base.join("velo"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_says_who_tagged_or_answered() {
        for (language, mention, reply) in [
            ("en", "Mira mentioned you: hi", "Mira replied to you: hi"),
            ("pt", "Mira mencionou você: hi", "Mira respondeu a você: hi"),
            (
                "hi",
                "Mira ने आपका ज़िक्र किया: hi",
                "Mira ने आपको जवाब दिया: hi",
            ),
            ("", "Mira mentioned you: hi", "Mira replied to you: hi"),
        ] {
            assert_eq!(sentence(ForMe::Mention, language, "Mira", "hi"), mention);
            assert_eq!(sentence(ForMe::Reply, language, "Mira", "hi"), reply);
        }
    }

    #[test]
    fn an_ordinary_message_keeps_its_plain_text() {
        let message = ChatMessage::new_incoming(
            "PLAIN".into(),
            "559900000002@s.whatsapp.net".into(),
            "hi".into(),
        );
        assert_eq!(body(&message, Some("Mira")), "hi");
    }

    #[test]
    fn the_language_comes_from_the_windows_settings() {
        assert_eq!(
            language_in(r#"{"preset":"x","language":"pt"}"#).as_deref(),
            Some("pt")
        );
        assert_eq!(language_in("{}"), None);
        assert_eq!(language_in("not json"), None);
    }
}
