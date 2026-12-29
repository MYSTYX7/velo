use super::*;

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = message, no_json)]
pub struct SetPin {
    pub jid: gpui::SharedString,
    pub id: gpui::SharedString,
    pub period: Option<velo_core::MessagePinPeriod>,
}

impl WhatsAppApp {
    pub(crate) fn reveal_pinned_message(&mut self, jid: &str, id: &str, cx: &mut Context<Self>) {
        self.reveal_message(jid, id, "This pinned message is unavailable.", cx);
    }

    /// Show the message a reply answers, in the group it is in if that is
    /// another chat.
    pub(crate) fn reveal_quoted(
        &mut self,
        id: &str,
        from_chat: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = from_chat else {
            self.reveal_quoted_message(id, cx);
            return;
        };
        if self.find_chat(group).is_none() {
            self.notify_user(
                "This message is not on this computer.",
                notices::Tone::Info,
                cx,
            );
            return;
        }
        self.open_search_hit(group.to_owned(), id.to_owned(), window, cx);
    }

    /// Go to the message a reply answers, which can be older than what is
    /// loaded.
    pub(crate) fn reveal_quoted_message(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.selected_chat_data() else {
            return;
        };
        // Its place is still in the chat after it was deleted.
        if chat.messages.iter().any(|message| message.id == id) {
            self.point_out_message(id, cx);
            return;
        }
        let Some(jid) = self.selected_destination_jid() else {
            return;
        };
        self.reveal_message(&jid, id, "This message is not on this computer.", cx);
    }

    /// Scroll to a message, loading it first when it has to be. `missing` is
    /// said when it cannot be found.
    fn reveal_message(
        &mut self,
        jid: &str,
        id: &str,
        missing: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.selected_destination_jid().as_deref() != Some(jid) {
            return;
        }
        if self.selected_chat_data().is_some_and(|chat| {
            chat.messages
                .iter()
                .any(|message| message.id == id && !message.revoked)
        }) {
            self.point_out_message(id, cx);
            return;
        }
        let Some(client) = &self.client else {
            self.notify_user(
                "Connect to Velo to load this message.",
                notices::Tone::Problem,
                cx,
            );
            return;
        };
        let (jid, id) = (jid.to_owned(), id.to_owned());
        let answer = client.load_pinned_message(jid.clone(), id.clone());
        self.global_search.pending_jump = Some((jid.clone(), id.clone()));
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let result = answer.await;
            let _ = entity.update(cx, |app, cx| {
                if app.selected_destination_jid().as_deref() != Some(&jid)
                    || !app
                        .global_search
                        .pending_jump
                        .as_ref()
                        .is_some_and(|(chat, target)| chat == &jid && target == &id)
                {
                    return;
                }
                if let Ok(Ok(messages)) = result
                    && messages
                        .iter()
                        .any(|message| message.id == id && !message.revoked)
                    && let Some(chat) = app.find_chat_mut(&jid)
                {
                    for message in messages {
                        chat.insert_history_message(message);
                    }
                    app.invalidate_message_cache(&jid, cx);
                    cx.notify();
                } else {
                    app.global_search.pending_jump = None;
                    app.notify_user(missing, notices::Tone::Problem, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn set_message_pin(&mut self, action: &SetPin, cx: &mut Context<Self>) {
        if self.selected_destination_jid().as_deref() != Some(action.jid.as_ref()) {
            return;
        }
        let Some(client) = &self.client else {
            self.notify_user("Velo is disconnected.", notices::Tone::Problem, cx);
            return;
        };
        let answer =
            client.set_message_pin(action.jid.to_string(), action.id.to_string(), action.period);
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let result = answer
                .await
                .unwrap_or_else(|_| Err("Connection closed before WhatsApp answered.".into()));
            if let Err(error) = result {
                let _ = entity.update(cx, |app, cx| {
                    app.notify_user(error, notices::Tone::Problem, cx)
                });
            }
        })
        .detach();
    }
}
