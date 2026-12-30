//! The window a message is forwarded in: everybody by their picture, from
//! every account, with the account that would send it on the corner.

use super::*;
use crate::components::{AccountFace, Avatar};
use gpui_component::{Disableable as _, Icon, IconName};

/// How many chats stand in one line.
const COLUMNS: usize = 4;

impl WhatsAppApp {
    /// The chats to choose from, newest first over all accounts.
    fn forward_rows(&self, query: &str) -> Vec<ChatRow> {
        let query = query.trim();
        let labs = crate::labs::current();
        let mut found: Vec<_> = self
            .chats_everywhere()
            .filter(|(_, chat)| !chat.is_status && !labs.is_hidden(&chat.jid))
            .filter(|(account, chat)| {
                let own = self.is_own_number_in(*account, &chat.jid);
                query.is_empty() || chat_row::matches_query(chat, own, query)
            })
            .collect();
        if self.has_other_chats() {
            // Ties by account and address, so equals never trade places.
            found.sort_by(|(a_account, a), (b_account, b)| {
                b.pinned_at
                    .cmp(&a.pinned_at)
                    .then_with(|| b.last_message_time.cmp(&a.last_message_time))
                    .then_with(|| {
                        a_account
                            .map(AccountId::get)
                            .cmp(&b_account.map(AccountId::get))
                    })
                    .then_with(|| b.jid.cmp(&a.jid))
            });
        }
        let accounts = self.account_rows();
        let found = found.into_iter().take(SHOWN);
        found
            .map(|(account, chat)| self.row_in(account, chat, &accounts))
            .collect()
    }

    fn row_in(
        &self,
        account: Option<AccountId>,
        chat: &Chat,
        accounts: &[accounts::AccountRow],
    ) -> ChatRow {
        let own = self.is_own_number_in(account, &chat.jid);
        let mut row = ChatRow::new(chat, None, None, own);
        if self.has_other_chats() {
            let id = account.unwrap_or(self.account_selection.active);
            let whose = accounts.iter().find(|account| account.id == id);
            row.account = whose.cloned().map(Box::new);
        }
        row
    }

    pub(super) fn forward_row(&self, to: &Recipient) -> Option<ChatRow> {
        self.chats_everywhere()
            .find(|(account, chat)| *account == to.account && chat.jid == to.jid)
            .map(|(account, chat)| self.row_in(account, chat, &self.account_rows()))
    }

    /// Fetch the pictures the window draws, wherever the chat list is
    /// scrolled to.
    pub(in crate::app) fn demand_forward_pictures(&mut self, cx: &mut Context<Self>) {
        let query = match &self.forward_picker {
            Some(picker) if matches!(picker.purpose, Purpose::Forward { .. }) => {
                picker.input.read(cx).value().to_string()
            }
            _ => return,
        };
        let rows = self.forward_rows(&query);
        self.demand_other_pictures(&rows, cx);
        for row in rows.iter().filter(|row| !row.is_elsewhere()) {
            if let Some(chat) = self.find_chat(&row.jid).cloned() {
                self.demand_avatar_for_chat(&chat);
            }
        }
    }

    pub(in crate::app) fn render_forward_window(
        &self,
        picker: &ForwardPicker,
        recipients: &[Recipient],
        note: &Entity<InputState>,
        focus: &FocusHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let metrics = cx.product().metrics;
        let entity = cx.entity().clone();
        let query = picker.input.read(cx).value().to_string();
        let rows = self.forward_rows(&query);
        let choices: Vec<Recipient> = rows.iter().map(recipient).collect();
        // Not marked before it is of use, or the first chat looks chosen.
        let marked = (picker.highlight > 0 || !query.is_empty())
            .then(|| picker.highlight.min(rows.len().saturating_sub(1)));
        let tiles: Vec<AnyElement> = rows
            .iter()
            .zip(&choices)
            .enumerate()
            .map(|(index, (row, to))| {
                let chosen = recipients.contains(to);
                self.render_tile(row, to, chosen, marked == Some(index), cx)
            })
            .collect();
        *picker.choices.borrow_mut() = choices.into_iter().map(PickerChoice::Recipient).collect();

        let chosen: Vec<AnyElement> = recipients
            .iter()
            .map(|to| self.render_chosen(to, cx))
            .collect();
        let nobody = chosen.is_empty();
        let empty = tiles.is_empty();
        let keys = entity.clone();
        let close = entity.clone();
        parts::dialog_cover("forward-modal", focus, cx)
            .debug_selector(|| "forward-modal".into())
            .capture_key_down(move |event, window, cx| {
                let line = COLUMNS as isize;
                let step = match event.keystroke.key.as_str() {
                    "down" => line,
                    "up" => -line,
                    "right" => 1,
                    "left" => -1,
                    _ => return,
                };
                keys.update(cx, |app, cx| {
                    let Some(picker) = &app.forward_picker else {
                        return;
                    };
                    // Sideways belongs to the text once there is some.
                    let search = picker.input.read(cx);
                    let searching = search.focus_handle(cx).is_focused(window);
                    if step.abs() == 1 && !(searching && search.value().is_empty()) {
                        return;
                    }
                    cx.stop_propagation();
                    app.move_picker_highlight(step, cx);
                });
            })
            .child(crate::motion::pop_in(
                parts::dialog_card(cx)
                    .p_0()
                    .gap_0()
                    .max_w(metrics.forward_width())
                    .h(metrics.forward_height())
                    .max_h(gpui::relative(0.9))
                    .overflow_hidden()
                    .debug_selector(|| "forward-card".into())
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(metrics.space_lg())
                            .pl(metrics.space_xl())
                            .pr(metrics.space_lg())
                            .py(metrics.space_lg())
                            .child(parts::dialog_title(crate::tr!(ForwardTo), cx).flex_shrink_0())
                            .child(
                                crate::components::text_field(&picker.input)
                                    .flex_1()
                                    .min_w_0()
                                    .rounded_full()
                                    .prefix(
                                        Icon::new(IconName::Search)
                                            .size(metrics.icon_small())
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                parts::icon_button(
                                    "forward-close",
                                    Icon::new(IconName::Close),
                                    crate::tr!(Cancel),
                                    metrics.icon_button(),
                                )
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    close.update(cx, |app, cx| {
                                        app.cancel_forward_picker(cx);
                                    });
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("forward-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&picker.scroll)
                            .px(metrics.space_md())
                            .flex()
                            .flex_wrap()
                            .content_start()
                            .children(tiles)
                            .when(empty, |el| {
                                el.justify_center().p(metrics.space_xxl()).child(
                                    div()
                                        .text_size(metrics.text_secondary())
                                        .text_color(cx.theme().muted_foreground)
                                        .child(crate::tr!(NoChats)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(metrics.space_md())
                            .p(metrics.space_lg())
                            .children(chosen)
                            .child(
                                crate::components::text_field(note)
                                    .flex_1()
                                    .min_w_0()
                                    .rounded_full(),
                            )
                            .child(
                                gpui_component::button::Button::new("forward-send")
                                    .debug_selector(|| "forward-send".into())
                                    .icon(IconName::ArrowRight)
                                    .primary()
                                    .rounded_full()
                                    .accessibility_label(crate::tr!(Send))
                                    .tooltip(crate::tr!(Send))
                                    .w(metrics.avatar_header())
                                    .h(metrics.avatar_header())
                                    .disabled(nobody)
                                    .when(!nobody, |button| button.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |app, cx| app.send_forwards(cx));
                                    }),
                            ),
                    ),
                "forward-card",
            ))
            .focus_trap("forward-trap", focus)
    }

    /// One chat: its picture, a ring once chosen, and its name.
    fn render_tile(
        &self,
        row: &ChatRow,
        to: &Recipient,
        chosen: bool,
        marked: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let metrics = cx.product().metrics;
        let hover = cx.theme().list_hover;
        let ring = if chosen {
            cx.theme().primary
        } else {
            gpui::transparent_black()
        };
        let name = row.name.clone();
        div()
            .id(tile_id("forward", to))
            .debug_selector(move || format!("forward-to-{name}"))
            .w(gpui::relative(1. / COLUMNS as f32))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(metrics.space_xs())
            .py(metrics.space_md())
            .px(metrics.space_xs())
            .rounded(metrics.radius_xl())
            .cursor_pointer()
            .when(marked, |el| el.bg(hover))
            .hover(move |style| style.bg(hover))
            .on_click(toggles(to, cx))
            .tooltip(whose(row))
            .child(
                div()
                    .relative()
                    .p(metrics.space_xs())
                    // Under the picture, so the account stands in front of it.
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .border_2()
                            .border_color(ring),
                    )
                    .child(self.render_face(row, metrics.avatar_tile(), cx)),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .truncate()
                    .text_size(metrics.text_secondary())
                    .text_color(cx.theme().foreground)
                    .child(row.name.clone()),
            )
            .into_any_element()
    }

    /// Somebody chosen, beside the message box. Pressing it lets them go.
    fn render_chosen(&self, to: &Recipient, cx: &Context<Self>) -> AnyElement {
        let row = self
            .forward_row(to)
            .unwrap_or_else(|| ChatRow::new(&Chat::new(to.jid.clone()), None, None, false));
        div()
            .id(tile_id("forward-chosen", to))
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(toggles(to, cx))
            .tooltip(whose(&row))
            .child(self.render_face(&row, cx.product().metrics.avatar_header(), cx))
            .into_any_element()
    }

    /// The chat's picture, with the account it is sent from on the corner
    /// where there is more than one.
    fn render_face(&self, row: &ChatRow, size: gpui::Pixels, cx: &Context<Self>) -> gpui::Div {
        let metrics = cx.product().metrics;
        let ground = cx.theme().popover;
        div()
            .relative()
            .child(
                Avatar::new(row.jid.clone(), &row.name, size)
                    .unmarked_group(row.is_group)
                    .picture(row.avatar_key.clone(), self.media_cache())
                    .on(ground),
            )
            .children(row.account.as_ref().map(|account| {
                div()
                    .absolute()
                    .right(-metrics.space_xs())
                    .bottom(-metrics.space_xs())
                    .rounded_full()
                    .border_2()
                    .border_color(ground)
                    .bg(ground)
                    .child(AccountFace::new(account, size * 0.4, cx))
            }))
    }
}

fn recipient(row: &ChatRow) -> Recipient {
    let elsewhere = row.account.as_ref().filter(|account| !account.shown);
    Recipient {
        account: elsewhere.map(|account| account.id),
        jid: row.jid.clone(),
    }
}

fn tile_id(part: &str, to: &Recipient) -> SharedString {
    let account = to.account.map_or(0, AccountId::get);
    format!("{part}-{account}-{}", to.jid).into()
}

fn toggles(
    to: &Recipient,
    cx: &Context<WhatsAppApp>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let (to, app) = (to.clone(), cx.entity().clone());
    move |_, _, cx| app.update(cx, |app, cx| app.toggle_recipient(to.clone(), cx))
}

/// The whole name, and the account that would send it.
fn whose(row: &ChatRow) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let text: SharedString = match &row.account {
        Some(account) => format!("{} · {}", row.name, account.name).into(),
        None => row.name.clone().into(),
    };
    move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}
