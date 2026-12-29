//! The replies under a community announcement: a panel over the conversation
//! with everybody's, oldest first, and a box to add one.
//!
//! WhatsApp keeps these out of the conversation, so an announcement only
//! says how many it has. They are read from the daemon when the panel opens
//! and again whenever their number changes while it is up.

use super::*;
use crate::components::{Avatar, BubbleText, parts, render_rich_text};
use crate::theme::Metrics;
use gpui::SharedString;
use gpui_component::ActiveTheme as _;
use gpui_component::Disableable as _;
use gpui_component::FocusTrapElement as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, Textarea, TextareaState};

/// How many people's pictures are asked for when the replies arrive.
const PICTURES: usize = 60;

pub(super) struct RepliesPanel {
    jid: String,
    message_id: String,
    author: String,
    preview: String,
    input: Entity<TextareaState>,
    scroll: gpui::ScrollHandle,
    sending: bool,
    answer: Option<Result<Vec<Row>, String>>,
}

/// One reply, with what drawing it needs worked out once.
struct Row {
    ids: BubbleIds,
    text: BubbleText,
    message: ChatMessage,
}

impl Row {
    fn of(message: ChatMessage) -> Self {
        Self {
            ids: BubbleIds::of(&message),
            text: BubbleText::of_message(&message),
            message,
        }
    }
}

/// Whether a reply may be written here: on trial in Velo Labs.
pub(crate) fn may_reply() -> bool {
    crate::labs::tries(crate::labs::Trial::AnnouncementReplies)
}

/// Whether this is a community's announcement group.
pub(crate) fn is_announcements(chat: &Chat) -> bool {
    matches!(
        chat.group_hierarchy,
        Some(velo_core::GroupHierarchy::Subgroup {
            kind: velo_core::SubgroupKind::Announcement,
            ..
        })
    )
}

/// The number a message's reply button shows, or `None` for no button.
///
/// Every announcement has one while a reply may be written there. A
/// message anywhere else has one only if it was replied to.
pub(crate) fn button_count(
    announcements: bool,
    may_reply: bool,
    message: &ChatMessage,
) -> Option<u32> {
    let unsent = message.is_from_me
        && matches!(
            message.status,
            MessageStatus::Pending | MessageStatus::Failed
        );
    let repliable =
        announcements && may_reply && !message.revoked && message.system.is_none() && !unsent;
    (message.replies > 0 || repliable).then_some(message.replies)
}

/// What the button says.
pub(crate) fn button_label(count: u32) -> SharedString {
    match count {
        0 => crate::tr!(Reply).into(),
        1 => crate::tr!(OneReply).into(),
        count => crate::tr!(replies_count, count).into(),
    }
}

impl WhatsAppApp {
    pub(crate) fn open_thread_replies(
        &mut self,
        jid: &str,
        message_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.delete_confirmation.is_some()
            || self.chat_confirmation.is_some()
            || self.forward_picker.is_some()
        {
            return;
        }
        let Some(message) = self
            .find_chat(jid)
            .and_then(|chat| chat.messages.iter().find(|m| m.id == message_id))
        else {
            return;
        };
        let author = if message.is_from_me {
            crate::tr!(You).to_string()
        } else {
            message.author_label().into_owned()
        };
        let preview = message.preview_text().chars().take(400).collect();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 5)
                .submit_on_enter(true)
                .placeholder(crate::tr!(WriteAReply))
        });
        cx.subscribe_in(
            &input,
            window,
            |app, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => app.send_thread_reply(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )
        .detach();
        self.message_info = None;
        self.poll_votes = None;
        self.reactors = None;
        self.thread_replies = Some(RepliesPanel {
            jid: jid.to_owned(),
            message_id: message_id.to_owned(),
            author,
            preview,
            input,
            scroll: gpui::ScrollHandle::new(),
            sending: false,
            answer: None,
        });
        self.ask_thread_replies(cx);
        cx.notify();
    }

    pub(super) fn thread_reply_input(&self) -> Option<Entity<TextareaState>> {
        self.thread_replies
            .as_ref()
            .map(|panel| panel.input.clone())
    }

    fn ask_thread_replies(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.thread_replies.as_mut() else {
            return;
        };
        let (jid, id) = (panel.jid.clone(), panel.message_id.clone());
        let Some(client) = self.client.as_ref() else {
            panel
                .answer
                .get_or_insert_with(|| Err("not connected to Velo's background service".into()));
            return;
        };
        let answer = client.thread_replies(jid.clone(), id.clone());
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let result = answer
                .await
                .unwrap_or_else(|_| Err("the answer never arrived".to_string()));
            let _ = entity.update(cx, |app, cx| {
                app.show_thread_replies(&jid, &id, result, cx);
            });
        })
        .detach();
    }

    pub(super) fn show_thread_replies(
        &mut self,
        jid: &str,
        message_id: &str,
        result: Result<Vec<ChatMessage>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self
            .thread_replies
            .as_mut()
            .filter(|panel| panel.jid == jid && panel.message_id == message_id)
        else {
            return;
        };
        let held = match &panel.answer {
            Some(Ok(rows)) => Some(rows.len()),
            _ => None,
        };
        // A refresh that failed leaves the replies already on show.
        if result.is_err() && held.is_some() {
            return;
        }
        let mut people = Vec::new();
        if let Ok(replies) = &result {
            people = replies
                .iter()
                .rev()
                .filter(|reply| !reply.is_from_me)
                .take(PICTURES)
                .map(|reply| reply.sender.clone())
                .collect();
            // The newest is at the end, which is where a new one is read.
            if held.is_none_or(|held| replies.len() > held) {
                panel.scroll.scroll_to_bottom();
            }
        }
        panel.answer = Some(result.map(|replies| replies.into_iter().map(Row::of).collect()));
        people.extend(self.own_addresses());
        self.demand_people(people);
        cx.notify();
    }

    /// The number of replies under a message changed.
    pub(super) fn handle_replies_changed(
        &mut self,
        chat_jid: &str,
        message_id: &str,
        count: u32,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = self
            .find_chat_mut(chat_jid)
            .and_then(|chat| chat.messages.iter_mut().find(|m| m.id == message_id))
        {
            message.replies = count;
            self.invalidate_message_cache(chat_jid, cx);
        }
        if self
            .thread_replies
            .as_ref()
            .is_some_and(|panel| panel.jid == chat_jid && panel.message_id == message_id)
        {
            self.ask_thread_replies(cx);
        }
    }

    fn send_thread_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.thread_replies.as_mut().filter(|panel| !panel.sending) else {
            return;
        };
        let input = panel.input.clone();
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(client) = self.client.as_ref() else {
            return;
        };
        panel.sending = true;
        let (jid, id) = (panel.jid.clone(), panel.message_id.clone());
        let sent = client.send_thread_reply(jid.clone(), id.clone(), text);
        cx.spawn_in(window, async move |entity: WeakEntity<Self>, cx| {
            let result = sent.await;
            let _ = entity.update_in(cx, |app, window, cx| {
                let failed = match result {
                    Ok(Ok(())) => None,
                    Ok(Err(failure)) => Some(failure.to_string()),
                    Err(_) => Some("the answer never arrived".to_string()),
                };
                // The words stay in the box until they are out.
                if let Some(panel) = app
                    .thread_replies
                    .as_mut()
                    .filter(|panel| panel.input == input)
                {
                    panel.sending = false;
                    if failed.is_none() {
                        input.update(cx, |input, cx| input.set_value("", window, cx));
                        app.ask_thread_replies(cx);
                    }
                }
                if let Some(detail) = failed {
                    log::warn!("a reply could not be sent: {detail}");
                    app.notify_user(crate::tr!(ReplyNotSent), notices::Tone::Problem, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Close the panel, if it is up. For Escape and the close button.
    pub(super) fn close_thread_replies(&mut self, cx: &mut Context<Self>) -> bool {
        if self.thread_replies.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn replier(&self, message: &ChatMessage) -> (String, Option<String>) {
        if message.is_from_me {
            let picture = self
                .own_addresses()
                .iter()
                .find_map(|own| self.person_picture(own));
            return (crate::tr!(You).to_string(), picture);
        }
        let name = message
            .sender_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| self.reaction_sender_label(&message.sender))
            .unwrap_or_else(|| message.author_label().into_owned());
        (name, self.person_picture(&message.sender))
    }
}

fn render_reply(
    row: &Row,
    place: usize,
    state: &WhatsAppApp,
    metrics: Metrics,
    cx: &App,
) -> gpui::Div {
    let muted = cx.theme().muted_foreground;
    let (name, picture) = state.replier(&row.message);
    let body = if row.text.is_empty() {
        div().text_color(muted).child(row.message.preview_text())
    } else {
        div().child(render_rich_text(
            &row.text,
            row.ids.selection_key.clone(),
            place as u64,
            cx.theme().link,
            cx,
        ))
    };
    div()
        .flex()
        .items_start()
        .gap(metrics.space_lg())
        .w_full()
        .child(
            Avatar::new(row.message.sender.clone(), &name, metrics.avatar_header())
                .picture(picture, None)
                .on(cx.theme().background),
        )
        .child(
            parts::detail_stack()
                .gap(metrics.space_xxs())
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(metrics.space_md())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(metrics.text_small())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(name),
                        )
                        .child(
                            parts::meta()
                                .flex_shrink_0()
                                .text_size(metrics.text_micro())
                                .text_color(muted)
                                .child(crate::utils::format_status_time(&row.message.timestamp)),
                        ),
                )
                .child(
                    body.min_w_0()
                        .overflow_hidden()
                        .text_size(metrics.text_message()),
                ),
        )
}

pub(super) fn render_thread_replies(
    panel: &RepliesPanel,
    state: &WhatsAppApp,
    app: Entity<WhatsAppApp>,
    focus: &FocusHandle,
    cx: &App,
) -> impl IntoElement + use<> {
    let metrics = cx.product().metrics;
    let muted = cx.theme().muted_foreground;
    let note = |text: SharedString| {
        div()
            .py(metrics.space_xl())
            .text_size(metrics.text_small())
            .text_color(muted)
            .child(text)
            .into_any_element()
    };
    let rows: Vec<gpui::AnyElement> = match &panel.answer {
        None => vec![note(crate::tr!(Loading).into())],
        Some(Err(_)) => vec![note(crate::tr!(RepliesUnavailable).into())],
        Some(Ok(rows)) if rows.is_empty() => vec![note(crate::tr!(NoRepliesYet).into())],
        Some(Ok(rows)) => rows
            .iter()
            .enumerate()
            .map(|(place, row)| render_reply(row, place, state, metrics, cx).into_any_element())
            .collect(),
    };
    let empty = panel.input.read(cx).value().trim().is_empty();
    let send = app.clone();
    let close = app.clone();
    let dismiss = app;
    let width = metrics.details_width() * 1.25;
    let drawer = div()
        .id("thread-replies-drawer")
        .debug_selector(|| "thread-replies-drawer".into())
        .w(width)
        .max_w_full()
        .h_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_l_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
        .shadow_lg()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .h(metrics.header_height())
                .px(metrics.space_xl())
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_size(metrics.text_heading())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(crate::tr!(RepliesTitle)),
                )
                .child(
                    Button::new("thread-replies-close")
                        .ghost()
                        .icon(gpui_component::IconName::Close)
                        .tooltip(crate::tr!(Close))
                        .accessibility_label(crate::tr!(Close))
                        .tab_stop(true)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            close.update(cx, |app, cx| {
                                app.close_thread_replies(cx);
                            });
                        }),
                ),
        )
        // What they are replies to stays in sight while they scroll.
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(metrics.space_xs())
                .px(metrics.space_xl())
                .py(metrics.space_lg())
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .truncate()
                        .text_size(metrics.text_small())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(panel.author.clone()),
                )
                .child(
                    div()
                        .overflow_hidden()
                        .line_clamp(4)
                        .text_size(metrics.text_body())
                        .text_color(muted)
                        .child(panel.preview.clone()),
                ),
        )
        .child(
            div()
                .id("thread-replies-list")
                .track_scroll(&panel.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(metrics.space_xl())
                .px(metrics.space_xl())
                .py(metrics.space_xl())
                .children(rows),
        )
        .when(may_reply(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_end()
                    .gap(metrics.space_md())
                    .px(metrics.space_xl())
                    .py(metrics.space_lg())
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Textarea::new(&panel.input).disabled(panel.sending).w_full()),
                    )
                    .child(
                        Button::new("thread-replies-send")
                            .primary()
                            .label(crate::tr!(Send))
                            .loading(panel.sending)
                            .disabled(empty || panel.sending)
                            .tab_stop(true)
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                send.update(cx, |app, cx| app.send_thread_reply(window, cx));
                            }),
                    ),
            )
        });
    div()
        .id("thread-replies-modal")
        .track_focus(focus)
        .absolute()
        .inset_0()
        .flex()
        .justify_end()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            dismiss.update(cx, |app, cx| {
                app.close_thread_replies(cx);
            });
        })
        .child(crate::motion::fade_in(
            div()
                .absolute()
                .inset_0()
                .bg(parts::scrim(cx).opacity(0.55)),
            "thread-replies-scrim",
        ))
        .child(crate::motion::slide_in_right(
            drawer,
            "thread-replies-in",
            width * 0.5,
        ))
        .focus_trap("thread-replies-trap", focus)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "120363000000000001@g.us";

    fn announcements() -> Chat {
        let mut chat = Chat::new(GROUP.into());
        chat.is_group = true;
        chat.group_hierarchy = Some(velo_core::GroupHierarchy::Subgroup {
            parent_jid: "120363000000000002@g.us".into(),
            kind: velo_core::SubgroupKind::Announcement,
        });
        chat.messages.push(ChatMessage::new_incoming(
            "post".into(),
            "a@lid".into(),
            "The hall opens at nine".into(),
        ));
        chat
    }

    #[test]
    fn only_an_announcement_offers_a_first_reply() {
        let mut message = ChatMessage::new_incoming("m".into(), "a@lid".into(), "hi".into());
        assert_eq!(button_count(true, true, &message), Some(0));
        assert_eq!(button_count(false, true, &message), None);
        assert_eq!(button_count(true, false, &message), None);
        message.replies = 3;
        assert_eq!(button_count(false, true, &message), Some(3));
        assert_eq!(button_count(true, false, &message), Some(3));
        message.replies = 0;
        message.revoked = true;
        assert_eq!(button_count(true, true, &message), None);
        let unsent = ChatMessage::new_outgoing("o".into(), "hi".into());
        assert_eq!(button_count(true, true, &unsent), None);
    }

    /// The button under a post opens its replies, a new count asks for them
    /// again, and closing the panel gives the conversation back.
    #[gpui::test]
    fn the_panel_opens_lists_and_closes(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
        });
        let mut held = None;
        let window = cx.open_window(gpui::size(gpui::px(1000.), gpui::px(800.)), |window, cx| {
            let app = cx.new(|cx| {
                let mut app = WhatsAppApp::new(cx);
                app.app_state = AppState::Connected;
                app.destination = Destination::Chats;
                // Writing the first reply is a Labs switch, and off here.
                let mut chat = announcements();
                chat.messages[0].replies = 1;
                app.chats.push(Arc::new(chat));
                app
            });
            held = Some(app.clone());
            gpui_component::Root::new(app, window, cx)
        });
        let app = held.unwrap();
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.select_chat(GROUP.into(), ChatOpen::ToCompose, window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let button = cx
            .debug_bounds("thread-replies-post")
            .expect("a post has its reply button");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                let reply = ChatMessage::new_incoming("r".into(), "b@lid".into(), "Great".into());
                app.show_thread_replies(GROUP, "post", Ok(vec![reply]), cx);
                app.handle_event(
                    velo_core::UiEvent::RepliesChanged {
                        chat_jid: GROUP.into(),
                        message_id: "post".into(),
                        count: 2,
                    },
                    cx,
                );
                assert_eq!(app.find_chat(GROUP).unwrap().messages[0].replies, 2);
                let panel = app.thread_replies.as_ref().unwrap();
                assert!(matches!(&panel.answer, Some(Ok(rows)) if rows.len() == 1));
            });
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("thread-replies-drawer").is_some());
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                assert!(app.close_thread_replies(cx));
                assert!(!app.close_thread_replies(cx));
            });
        });
    }
}
