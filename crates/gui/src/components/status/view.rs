//! One person's updates, played back in the pane a conversation would use.
//!
//! No timer. WhatsApp advances on its own because it is competing for a
//! phone's attention; on a desktop an update that vanishes while it is being
//! read is a bug wearing a feature's clothes, so this steps when the reader
//! says so.

use crate::retained_image::RetainedImage;
use std::sync::Arc;

use gpui::StyledImage as _;
use gpui::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, div, img, prelude::FluentBuilder as _,
};
use gpui_component::ActiveTheme as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{Disableable as _, Icon, IconName, Sizable as _};

use crate::app::WhatsAppApp;
use crate::components::media_viewer::CAPTION_LINES;
use crate::components::parts;
use crate::components::{Avatar, EmptyState, ProductIcon};
use crate::responsive::ResponsiveLayout;
use crate::theme::{Metrics, material};
use crate::utils::format_status_time;

use velo_core::ChatMessage;

/// Everything the pane needs, resolved by the caller: the decoded picture is
/// the app's to hand over, and this is drawn where the app is already
/// borrowed.
pub struct StatusViewProps {
    pub focus: gpui::FocusHandle,
    pub author_jid: String,
    pub author_name: SharedString,
    pub message: ChatMessage,
    pub image: Option<RetainedImage>,
    /// A video update's current decoded frame, when one has been produced.
    pub frame: Option<Arc<gpui::RenderImage>>,
    /// Which of the run is on screen, and how many there are.
    pub index: usize,
    pub count: usize,
    /// Whether the bytes for this update are on their way.
    pub is_loading: bool,
    /// Where an answer to the author is written. None under our own updates.
    pub reply: Option<Entity<TextareaState>>,
    /// Whether we reacted to this update.
    pub liked: bool,
}

pub fn render_status_view(
    props: Option<StatusViewProps>,
    entity: Entity<WhatsAppApp>,
    layout: ResponsiveLayout,
    cx: &App,
) -> impl IntoElement + use<> {
    let metrics = *layout.metrics();
    let base = if layout.is_mobile() {
        div().w_full()
    } else {
        div().flex_1().min_w_0()
    };

    let base = base
        .flex()
        .flex_col()
        .h_full()
        .bg(material::ground(
            material::Area::Page,
            cx,
            cx.theme().background,
        ))
        .overflow_hidden();

    let Some(props) = props else {
        return base
            .justify_center()
            .items_center()
            .p(metrics.space_xxxl())
            .child(
                EmptyState::new(crate::tr!(Status))
                    .icon(ProductIcon::CircleDashed)
                    .description(crate::tr!(PickSomeoneOnTheLeftToSeeWhatTheyPosted)),
            );
    };

    let can_prev = props.index > 0;
    let can_next = props.index + 1 < props.count;
    let prev_entity = entity.clone();
    let next_entity = entity.clone();
    let keys = entity.clone();
    let close_entity = entity.clone();
    let focus = props.focus.clone();
    let answer = props
        .reply
        .clone()
        .filter(|_| crate::labs::tries(crate::labs::Trial::StatusReplies))
        .map(|input| render_answer(&input, props.liked, entity, metrics, cx));

    base.track_focus(&props.focus)
        .on_key_down(move |event, window, cx| {
            // In the box under the update an arrow moves the caret.
            if !focus.is_focused(window) {
                return;
            }
            let Some(forward) =
                status_direction(&event.keystroke.key, event.keystroke.modifiers.modified())
            else {
                return;
            };
            // A held arrow must not mark the whole run as seen.
            cx.stop_propagation();
            if !event.is_held {
                keys.update(cx, |app, cx| app.step_status(forward, cx));
            }
        })
        .child(render_segments(props.index, props.count, metrics, cx))
        .child(render_header(
            &props,
            close_entity,
            layout.avatar_size(),
            metrics,
            cx,
        ))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(metrics.space_lg())
                .px(metrics.space_xl())
                .pb(metrics.space_xxl())
                .child(step_button(
                    "status-prev",
                    IconName::ChevronLeft,
                    crate::tr!(PreviousUpdate),
                    can_prev,
                    move |cx| {
                        prev_entity.update(cx, |app, cx| app.step_status(false, cx));
                    },
                ))
                .child(render_update(&props, metrics, cx))
                .child(step_button(
                    "status-next",
                    IconName::ChevronRight,
                    crate::tr!(NextUpdate),
                    can_next,
                    move |cx| {
                        next_entity.update(cx, |app, cx| app.step_status(true, cx));
                    },
                )),
        )
        .children(answer)
}

/// The box and the heart under somebody else's update.
fn render_answer(
    input: &Entity<TextareaState>,
    liked: bool,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> impl IntoElement + use<> {
    let empty = input.read(cx).value().trim().is_empty();
    let like = entity.clone();
    let label = if liked {
        crate::tr!(RemoveLike)
    } else {
        crate::tr!(LikeStatus)
    };
    div()
        .debug_selector(|| "status-answer".into())
        .flex_shrink_0()
        .flex()
        .justify_center()
        .px(metrics.space_xl())
        .pb(metrics.space_xl())
        .child(
            div()
                .flex()
                .items_end()
                .gap(metrics.space_md())
                .w_full()
                .max_w(metrics.reading_width())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Textarea::new(input).w_full()),
                )
                .when(!empty, |el| {
                    el.child(
                        Button::new("status-send")
                            .primary()
                            .label(crate::tr!(Send))
                            .cursor_pointer()
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |app, cx| app.send_status_reply(window, cx));
                            }),
                    )
                })
                .child(
                    Button::new("status-like")
                        .icon(
                            Icon::new(IconName::Heart)
                                .when(liked, |icon| icon.text_color(cx.theme().primary)),
                        )
                        .ghost()
                        .tooltip(label)
                        .accessibility_label(label)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            like.update(cx, |app, cx| app.like_shown_status(cx));
                        }),
                ),
        )
}

fn status_direction(key: &str, modified: bool) -> Option<bool> {
    match (key, modified) {
        ("left" | "up", false) => Some(false),
        ("right" | "down", false) => Some(true),
        _ => None,
    }
}

/// Keep the progress strip legible even for long runs. The header gives the exact position.
fn render_segments(
    index: usize,
    count: usize,
    metrics: Metrics,
    cx: &App,
) -> impl IntoElement + use<> {
    let bars = count.min(24);
    let active = index.saturating_mul(bars) / count.max(1);
    let remaining = parts::faint(cx);
    let watched = cx.theme().primary;

    div()
        .flex_shrink_0()
        .flex()
        .gap(metrics.space_xs())
        .px(metrics.space_xl())
        .pt(metrics.space_lg())
        .children((0..bars).map(|at| {
            div()
                .flex_1()
                .h(metrics.selection_bar_width())
                .rounded_full()
                .bg(if at <= active { watched } else { remaining })
        }))
}

fn render_header(
    props: &StatusViewProps,
    close_entity: Entity<WhatsAppApp>,
    avatar: gpui::Pixels,
    metrics: Metrics,
    cx: &App,
) -> impl IntoElement + use<> {
    let mut when = format_status_time(&props.message.timestamp);
    if props.count > 1 {
        when = format!("{} / {}  ·  {when}", props.index + 1, props.count);
    }

    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(metrics.space_lg())
        .px(metrics.space_xl())
        .py(metrics.space_lg())
        .child(
            Avatar::new(
                props.author_jid.clone(),
                &props.author_name,
                avatar - metrics.space_sm(),
            )
            .on(cx.theme().background),
        )
        .child(
            parts::detail_stack()
                .child(
                    parts::one_line()
                        .text_size(metrics.text_body())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .child(props.author_name.clone()),
                )
                .child(
                    div()
                        .font_features(crate::components::parts::tabular())
                        .text_size(metrics.text_meta())
                        .text_color(parts::subtle(cx))
                        .child(when),
                ),
        )
        .when(props.message.media.is_some(), |el| {
            let save = close_entity.clone();
            el.child(
                Button::new("status-save")
                    .icon(Icon::new(IconName::ArrowDown))
                    .ghost()
                    .tooltip(crate::tr!(DownloadToFolder))
                    .accessibility_label(crate::tr!(DownloadToFolder))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        save.update(cx, |app, cx| app.save_shown_status(cx));
                    }),
            )
        })
        .child(
            Button::new("status-close")
                .icon(Icon::new(IconName::Close))
                .ghost()
                .tooltip(crate::tr!(Close))
                .cursor_pointer()
                .on_click(move |_, _window, cx| {
                    close_entity.update(cx, |app, cx| app.close_status(cx));
                }),
        )
}

/// The update itself: a picture, a caption, or a line of text on its own.
fn render_update(props: &StatusViewProps, metrics: Metrics, cx: &App) -> impl IntoElement + use<> {
    let caption = props
        .message
        .media
        .as_ref()
        .and_then(|media| media.caption.clone())
        .filter(|caption| !caption.is_empty())
        .or_else(|| Some(props.message.content.clone()).filter(|text| !text.is_empty()));

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(metrics.space_lg())
        // The frame first, the way the timeline does it. A video update keeps
        // its poster frame in `media.data` for as long as it exists, so
        // drawing the picture before the frame left every video status
        // showing a still of itself while the decoder ran behind it.
        .child(match (props.frame.clone(), props.image.clone()) {
            // A video update, decoding. The same frames the timeline draws.
            (Some(frame), _) => img(crate::video::video_image(frame))
                .max_w_full()
                .max_h_full()
                .object_fit(gpui::ObjectFit::Contain)
                .rounded(metrics.radius_lg())
                .into_any_element(),
            (None, Some(image)) => img(image.source(false))
                .max_w_full()
                .max_h_full()
                .object_fit(gpui::ObjectFit::Contain)
                .rounded(metrics.radius_lg())
                .into_any_element(),
            // A text status, or media whose bytes are not here yet. Both are
            // the caption drawn large rather than an empty frame.
            (None, None) => div()
                .id("status-text")
                .max_w(metrics.reading_width())
                // A text update is its caption, which the sender wrote and
                // nothing bounds: past this it scrolls rather than filling
                // the pane and being cut off at the bottom.
                .max_h(metrics.text_heading() * CAPTION_LINES)
                .overflow_y_scroll()
                .px(metrics.space_xxl())
                .py(metrics.space_xxxl())
                .rounded(metrics.radius_lg())
                .bg(cx.theme().secondary)
                .text_size(metrics.text_heading())
                .text_color(cx.theme().foreground)
                .child(caption.clone().unwrap_or_else(|| {
                    if props.is_loading {
                        crate::tr!(LoadingThisUpdate).to_string()
                    } else {
                        // Video, or bytes that would not come. Text updates
                        // land here too, and they *are* their caption.
                        crate::tr!(ThisUpdateCannotBeShownHere).to_string()
                    }
                }))
                .into_any_element(),
        })
        .children(
            (props.image.is_some() || props.frame.is_some())
                .then_some(caption)
                .flatten()
                .map(|caption| {
                    div()
                        .id("status-caption")
                        .max_w(metrics.reading_width())
                        .flex_shrink_0()
                        .max_h(metrics.text_secondary() * CAPTION_LINES)
                        .overflow_y_scroll()
                        .text_size(metrics.text_secondary())
                        .text_color(cx.theme().foreground)
                        .child(caption)
                }),
        )
}

fn step_button<F: Fn(&mut App) + 'static>(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    enabled: bool,
    on_click: F,
) -> impl IntoElement + use<F> {
    Button::new(id)
        .icon(Icon::new(icon))
        .ghost()
        .large()
        .tooltip(tooltip)
        .disabled(!enabled)
        .when(enabled, |button| button.cursor_pointer())
        .on_click(move |_, _window, cx| on_click(cx))
}

#[cfg(test)]
mod tests {
    use super::status_direction;

    #[test]
    fn only_plain_arrow_keys_step_through_status() {
        for (key, forward) in [
            ("left", false),
            ("up", false),
            ("right", true),
            ("down", true),
        ] {
            assert_eq!(status_direction(key, false), Some(forward));
            assert_eq!(status_direction(key, true), None);
        }
        assert_eq!(status_direction("escape", false), None);
    }
}
