//! The round picture that stands for one of your own accounts.
//!
//! Its photo, or its initial until there is one: two people-shaped
//! placeholders side by side would not say which account is which.

use gpui::prelude::*;
use gpui::{App, Entity, IntoElement, Pixels, RenderOnce, SharedString, Window, div};
use gpui_component::ActiveTheme as _;
use gpui_component::button::Button;

use crate::app::{AccountRow, WhatsAppApp};
use crate::theme::{ActiveProductTheme as _, Metrics};

#[derive(IntoElement)]
pub struct AccountFace {
    name: SharedString,
    initial: SharedString,
    picture: Option<String>,
    size: Pixels,
    ground: gpui::Hsla,
}

impl AccountFace {
    pub fn new(row: &AccountRow, size: Pixels, cx: &App) -> Self {
        Self {
            name: row.name.clone().into(),
            initial: initial(&row.name, row.paired),
            picture: row.avatar_key.clone(),
            size,
            ground: cx.theme().secondary,
        }
    }
}

/// The first letter of the name, or a plus for an account not paired yet. A
/// number opens with its own plus, so its last digit is what tells it apart.
fn initial(name: &str, paired: bool) -> SharedString {
    if !paired {
        return "+".into();
    }
    if name.starts_with('+') {
        return name
            .chars()
            .last()
            .map(String::from)
            .unwrap_or_default()
            .into();
    }
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".into())
        .into()
}

impl RenderOnce for AccountFace {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.picture.is_some() {
            return super::Avatar::new(self.name.clone(), &self.name, self.size)
                .picture(self.picture, None)
                .on(self.ground)
                .into_any_element();
        }
        div()
            .size(self.size)
            .flex_shrink_0()
            .rounded_full()
            .bg(cx.theme().primary.opacity(0.18))
            .flex()
            .items_center()
            .justify_center()
            .line_height(gpui::relative(1.))
            .text_size(self.size * 0.42)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(cx.theme().primary)
            .child(self.initial)
            .into_any_element()
    }
}

/// The other accounts, offered from a screen that has no side rail: pairing a
/// new account, or one that has been logged out or cannot be reached. Without
/// it such an account would be a room with no door.
pub fn render_other_accounts(
    rows: Vec<AccountRow>,
    entity: Entity<WhatsAppApp>,
    cx: &App,
) -> impl IntoElement + use<> {
    let metrics: Metrics = cx.product().metrics;
    div()
        .id("other-accounts")
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(metrics.space_md())
        .p(metrics.space_xl())
        .child(
            div()
                .text_size(metrics.text_small())
                .text_color(cx.theme().muted_foreground)
                .child(crate::tr!(BackToAccount)),
        )
        .children(rows.into_iter().filter(|row| !row.shown).map(|row| {
            let id = row.id;
            let entity = entity.clone();
            Button::new(("other-account", id.get() as usize))
                .outline()
                .h(metrics.icon_button())
                .accessibility_label(crate::tr!(switch_account_title, row.name))
                .child(AccountFace::new(&row, metrics.space_xxl(), cx))
                .child(row.name)
                .on_click(move |_, window, cx| {
                    entity.update(cx, |app, cx| app.show_account(id, window, cx));
                })
        }))
}

#[cfg(test)]
mod tests {
    use super::initial;

    #[test]
    fn an_initial_tells_accounts_apart() {
        assert_eq!(initial("noor", true), "N");
        assert_eq!(initial("  « Work »", true), "W");
        assert_eq!(initial("+999000", true), "0");
        assert_eq!(initial("🙂", true), "?");
        assert_eq!(initial("New account", false), "+");
    }
}
