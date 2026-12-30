//! The words of a voice message, under its player.

use gpui::{
    AnyElement, App, Entity, FontWeight, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, Styled as _, div, prelude::FluentBuilder as _, relative,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Sizable as _};

use crate::app::WhatsAppApp;
use crate::app::transcripts::Transcript;
use crate::components::input_area_view::megabytes;
use crate::theme::ActiveProductTheme as _;

pub(super) fn render(
    transcript: &Transcript,
    jid: SharedString,
    id: String,
    app: Entity<WhatsAppApp>,
    cx: &App,
) -> AnyElement {
    let metrics = cx.product().metrics;
    let muted = cx.theme().muted_foreground;
    let total = megabytes(velo_speech::DOWNLOAD_BYTES);
    let action =
        |name: &str,
         label: &'static str,
         run: fn(&mut WhatsAppApp, &str, &str, &mut gpui::Context<WhatsAppApp>)| {
            let (app, jid, id) = (app.clone(), jid.clone(), id.clone());
            Button::new(SharedString::from(format!("transcript-{name}-{id}")))
                .label(label)
                .xsmall()
                .ghost()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    app.update(cx, |app, cx| run(app, &jid, &id, cx));
                })
        };
    let hide = |label| action("hide", label, WhatsAppApp::hide_transcript);
    let (words, note): (Option<SharedString>, Option<SharedString>) = match transcript {
        Transcript::NeedsModel => (None, Some(crate::tr!(transcript_needs_model, total).into())),
        Transcript::Fetching(done) => (
            None,
            Some(crate::tr!(voice_typing_progress, done, total).into()),
        ),
        Transcript::Waiting => (None, Some(crate::tr!(TranscriptWaiting).into())),
        Transcript::Writing(text) => (
            (!text.is_empty()).then(|| text.clone()),
            Some(crate::tr!(TranscriptWriting).into()),
        ),
        Transcript::Done(text) => (Some(text.clone()), None),
        Transcript::Silent => (None, Some(crate::tr!(TranscriptSilent).into())),
        Transcript::Failed => (None, Some(crate::tr!(TranscriptFailed).into())),
    };
    let copy = match transcript {
        Transcript::Done(text) => Some(text.clone()),
        _ => None,
    };
    div()
        .debug_selector(|| "transcript".into())
        .mt(metrics.space_sm())
        .pt(metrics.space_sm())
        .border_t_1()
        .border_color(cx.theme().foreground.opacity(0.1))
        .flex()
        .flex_col()
        .gap(metrics.space_xs())
        .max_w(metrics.scaled(300.))
        // A double click on the words is for the words, not for a reply.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(words.map(|words| {
            div()
                .text_size(metrics.text_body())
                .line_height(relative(1.4))
                .child(words)
        }))
        .children(note.map(|note| {
            div()
                .text_size(metrics.text_small())
                .text_color(muted)
                .child(note)
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(metrics.space_xs())
                .font_weight(FontWeight::MEDIUM)
                .when(matches!(transcript, Transcript::NeedsModel), |el| {
                    el.child(
                        action("fetch", crate::tr!(Download), WhatsAppApp::fetch_voice_for)
                            .primary(),
                    )
                })
                .when(matches!(transcript, Transcript::Failed), |el| {
                    el.child(action(
                        "again",
                        crate::tr!(TryAgain),
                        WhatsAppApp::transcribe,
                    ))
                })
                .children(copy.map(|text| {
                    Button::new(SharedString::from(format!("transcript-copy-{id}")))
                        .label(crate::tr!(Copy))
                        .xsmall()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                text.to_string(),
                            ));
                        })
                }))
                .child(hide(if transcript.working() {
                    crate::tr!(Cancel)
                } else {
                    crate::tr!(Hide)
                })),
        )
        .into_any_element()
}
