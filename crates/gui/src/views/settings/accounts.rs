//! Settings → Account: every account on this computer, and what can be done
//! with each.

use gpui::prelude::*;
use gpui::{AnyElement, App, Entity, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, IconName, Sizable as _};

use crate::app::{AccountRow, WhatsAppApp};
use crate::components::{AccountFace, parts};
use crate::theme::Metrics;

/// Whether the account can be used now, in a word.
fn state_of(row: &AccountRow) -> &'static str {
    if !row.paired {
        crate::tr!(AccountNotLinked)
    } else if row.connected {
        crate::tr!(AccountOnline)
    } else {
        crate::tr!(AccountOffline)
    }
}

pub fn render(
    app: &WhatsAppApp,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> AnyElement {
    let rows = app.account_rows();
    let several = rows.len() > 1;
    let cards = rows
        .into_iter()
        .map(|row| {
            match app
                .renaming_account()
                .filter(|(renaming, _)| *renaming == row.id)
            {
                Some((_, input)) => rename_row(row, input, entity.clone(), metrics, cx),
                None => account_row(row, several, entity.clone(), metrics, cx),
            }
        })
        .collect();
    let add = entity.clone();
    div()
        .flex()
        .flex_col()
        .gap(metrics.space_lg())
        .child(super::panes::setting_card(cards, metrics, cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(metrics.space_lg())
                // A page's own daemon keeps the one account it started with.
                .when(!cfg!(target_family = "wasm"), |el| {
                    el.child(
                        Button::new("account-add")
                            .icon(IconName::Plus)
                            .label(crate::tr!(AddAccount))
                            .loading(app.adding_account())
                            .on_click(move |_, window, cx| {
                                add.update(cx, |app, cx| app.request_new_account(window, cx));
                            }),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(metrics.scaled(220.))
                        .text_size(metrics.text_small())
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::tr!(AccountsStayConnected)),
                ),
        )
        .into_any_element()
}

fn row_frame(row: &AccountRow, metrics: Metrics, cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(metrics.space_lg())
        .px(metrics.space_xl())
        .py(metrics.space_lg())
        .child(AccountFace::new(row, metrics.avatar_row(), cx))
}

fn account_row(
    row: AccountRow,
    several: bool,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> AnyElement {
    let id = row.id;
    let key = id.get() as usize;
    let mut detail: Vec<String> = row.phone.iter().cloned().collect();
    detail.push(state_of(&row).to_string());
    if row.unread > 0 && !row.shown {
        detail.push(crate::tr!(unread_messages, row.unread));
    }
    let (open, rename, remove) = (entity.clone(), entity.clone(), entity);
    row_frame(&row, metrics, cx)
        .child(
            parts::detail_stack()
                .min_w(metrics.scaled(140.))
                .gap(metrics.space_xxs())
                .child(
                    parts::one_line()
                        .text_size(metrics.text_body())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(cx.theme().foreground)
                        .child(row.name.clone()),
                )
                .child(
                    div()
                        .text_size(metrics.text_small())
                        .text_color(cx.theme().muted_foreground)
                        .child(detail.join(" · ")),
                ),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(metrics.space_sm())
                .when(row.shown && several, |el| {
                    el.child(
                        div()
                            .px(metrics.space_md())
                            .text_size(metrics.text_small())
                            .text_color(cx.theme().primary)
                            .child(crate::tr!(AccountShown)),
                    )
                })
                .when(!row.shown, |el| {
                    el.child(
                        Button::new(("account-switch", key))
                            .small()
                            .primary()
                            .label(crate::tr!(SwitchAccount))
                            .on_click(move |_, window, cx| {
                                open.update(cx, |app, cx| app.show_account(id, window, cx));
                            }),
                    )
                })
                .when(row.paired, |el| {
                    el.child(
                        Button::new(("account-rename", key))
                            .small()
                            .ghost()
                            .label(crate::tr!(RenameAccount))
                            .on_click(move |_, window, cx| {
                                rename
                                    .update(cx, |app, cx| app.begin_account_rename(id, window, cx));
                            }),
                    )
                })
                .when(several, |el| {
                    el.child(
                        Button::new(("account-remove", key))
                            .small()
                            .ghost()
                            .label(crate::tr!(RemoveAccountShort))
                            .on_click(move |_, window, cx| {
                                remove.update(cx, |app, cx| {
                                    app.request_account_removal(id, window, cx);
                                });
                            }),
                    )
                }),
        )
        .into_any_element()
}

fn rename_row(
    row: AccountRow,
    input: &Entity<gpui_component::input::InputState>,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> AnyElement {
    let cancel = entity.clone();
    row_frame(&row, metrics, cx)
        .child(
            div()
                .flex_1()
                .min_w(metrics.scaled(140.))
                .rounded(metrics.radius_md())
                .border_1()
                .border_color(cx.theme().primary.opacity(0.6))
                .child(Input::new(input)),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .gap(metrics.space_sm())
                .child(
                    Button::new("account-rename-cancel")
                        .small()
                        .ghost()
                        .label(crate::tr!(Cancel))
                        .on_click(move |_, _, cx| {
                            cancel.update(cx, |app, cx| {
                                app.cancel_account_rename(cx);
                            });
                        }),
                )
                .child(
                    Button::new("account-rename-save")
                        .small()
                        .primary()
                        .label(crate::tr!(Save))
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |app, cx| app.finish_account_rename(cx));
                        }),
                ),
        )
        .into_any_element()
}
