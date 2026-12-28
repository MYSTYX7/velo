//! Choosing the quick reactions in Settings.

use gpui::{AppContext as _, Context, Entity, Focusable as _, Window};
use gpui_component::input::{InputEvent, InputState};

use super::{SettingsSection, WhatsAppApp};
use crate::theme::quick_reactions::{USUAL, put};

/// The emoji grid open under the row, and the place it fills.
pub(crate) struct QuickReactionEditor {
    /// One past the last emoji adds another.
    pub(crate) slot: usize,
    pub(crate) search: Entity<InputState>,
    pub(crate) query: String,
    _typed: gpui::Subscription,
}

impl WhatsAppApp {
    pub(crate) fn quick_reaction_editor(&self) -> Option<&QuickReactionEditor> {
        self.quick_reaction_editor.as_ref()
    }

    /// Open the grid for one place in the row, or close it when it is
    /// already open for that one.
    pub(crate) fn edit_quick_reaction(
        &mut self,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .quick_reaction_editor
            .as_ref()
            .is_some_and(|editor| editor.slot == slot)
        {
            self.close_quick_reaction_editor(cx);
            return;
        }
        crate::components::emoji_grid::reset_cursor();
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::components::emoji_grid::placeholder())
        });
        let typed = cx.subscribe(&search, |app, input, event, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(editor) = &mut app.quick_reaction_editor
            {
                editor.query = input.read(cx).value().to_string();
                cx.notify();
            }
        });
        window.focus(&search.read(cx).focus_handle(cx), cx);
        self.quick_reaction_editor = Some(QuickReactionEditor {
            slot,
            search,
            query: String::new(),
            _typed: typed,
        });
        cx.notify();
    }

    /// The Escape path: true when a grid was on screen to close.
    pub(crate) fn close_quick_reaction_editor(&mut self, cx: &mut Context<Self>) -> bool {
        if self.quick_reaction_editor.take().is_none() {
            return false;
        }
        cx.notify();
        self.settings(cx)
            .is_some_and(|settings| settings.section == SettingsSection::Appearance)
    }

    /// Fill the open place with `emoji`.
    pub(crate) fn pick_quick_reaction(
        &mut self,
        emoji: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(editor), Some(emoji)) = (
            &self.quick_reaction_editor,
            crate::components::emoji_grid::known(emoji),
        ) else {
            return;
        };
        let slot = editor.slot;
        self.change_quick_reactions(|row| put(row, slot, emoji), window, cx);
    }

    /// Take the open place out of the row. The last one stays: an empty row
    /// would be the usual six again.
    pub(crate) fn remove_quick_reaction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self
            .quick_reaction_editor
            .as_ref()
            .map(|editor| editor.slot)
        else {
            return;
        };
        self.change_quick_reactions(
            |row| {
                if slot < row.len() && row.len() > 1 {
                    row.remove(slot);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn reset_quick_reactions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_quick_reactions(|row| *row = USUAL.to_vec(), window, cx);
    }

    fn change_quick_reactions(
        &mut self,
        change: impl FnOnce(&mut Vec<&'static str>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_quick_reaction_editor(cx);
        self.settings.update(cx, |settings, cx| {
            settings.change_quick_reactions(change, window, cx);
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::SettingsState;

    fn row(app: &WhatsAppApp, cx: &gpui::App) -> Vec<&'static str> {
        app.settings(cx).unwrap().draft.quick_reactions.clone()
    }

    #[gpui::test]
    fn the_grid_opens_for_one_place_and_escape_closes_it_first(cx: &mut gpui::TestAppContext) {
        let (mut visual, app) = super::super::body::tests::connected_app_fixture(cx);
        visual.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut state = SettingsState::new(crate::theme::ThemeSettings::default());
                state.section = SettingsSection::Appearance;
                app.settings
                    .update(cx, |settings, cx| settings.show(state, cx));
                assert_eq!(row(app, cx), USUAL);
                app.edit_quick_reaction(1, window, cx);
                app.edit_quick_reaction(2, window, cx);
                assert_eq!(app.quick_reaction_editor().unwrap().slot, 2);
                app.close_overlay(window, cx);
                assert!(app.quick_reaction_editor().is_none());
                assert!(app.settings(cx).is_some(), "one layer per press");
                app.edit_quick_reaction(2, window, cx);
                app.edit_quick_reaction(2, window, cx);
                assert!(app.quick_reaction_editor().is_none(), "the same place");
            });
        });
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
    }
}
