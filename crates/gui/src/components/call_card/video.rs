//! The video and group layouts.
//!
//! The video one is what a call with a camera on either side is drawn as; the
//! group grid is still a placeholder, because the card is one object across
//! every kind of call and the shape a group call takes is a decision worth
//! making before the week the library gains it.
//!
//! A pane draws the newest frame it has. No last frame is kept after a camera
//! goes off: the call state says which cameras are running. A picture that
//! stops coming while its camera is on stays, with a line saying that it has
//! stopped.

use std::sync::Arc;

use gpui::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement, RenderImage,
    StatefulInteractiveElement as _, Styled, StyledImage as _, div, img,
    prelude::FluentBuilder as _,
};
use gpui_component::{ActiveTheme as _, Icon};

use crate::app::WhatsAppApp;
use crate::components::parts;
use crate::components::{Avatar, ProductIcon};
use crate::theme::Metrics;
use velo_core::{ActiveCall, VideoStream};

use super::active::live_header;

/// A 1:1 video call: the peer fills the frame, we sit in the corner.
pub fn active_video(
    call: &ActiveCall,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    picture_height: gpui::Pixels,
    app: &WhatsAppApp,
    cx: &App,
) -> impl IntoElement + use<> {
    let fills = app.call_maximized(cx);
    div()
        .flex()
        .flex_col()
        .when(fills, |el| el.flex_1().min_h_0())
        .child(live_header(
            format!("{} · {}", call.peer_name, call.elapsed_label()),
            entity.clone(),
            metrics,
            app.call_maximized(cx),
            cx,
        ))
        .child(
            div()
                .relative()
                .when(fills, |el| el.flex_1().min_h_0())
                .child(panes(
                    call,
                    entity.clone(),
                    app,
                    metrics,
                    picture_height,
                    cx,
                ))
                // Over the pictures rather than between them and the dock:
                // the dock must not move under the pointer.
                .children(
                    super::dock::sound_notice(call, entity.clone(), app, metrics, cx).map(
                        |notice| {
                            div()
                                .absolute()
                                .top(metrics.space_xl())
                                .left(metrics.space_xl())
                                .right(metrics.space_xl())
                                .rounded(metrics.radius_lg())
                                .bg(cx.theme().popover)
                                .child(notice)
                        },
                    ),
                ),
        )
        .child(video_controls(call, entity, metrics, app, cx))
}

pub(super) fn picture_height(
    available: gpui::Pixels,
    controls: gpui::Pixels,
    normal: gpui::Pixels,
    maximized: bool,
) -> gpui::Pixels {
    let remaining = (available - controls).max(gpui::px(0.0));
    if maximized {
        remaining
    } else {
        normal.min(remaining)
    }
}

/// The peer's picture with ours inset in the corner, which is how every
/// video client lays a 1:1 call out. Pressing the small one swaps them.
///
/// Shared with the phone layout rather than rebuilt there: the panes *are*
/// the call, and a second copy of them would be a second set of decisions
/// about what an absent frame says.
pub(super) fn panes(
    call: &ActiveCall,
    entity: Entity<WhatsAppApp>,
    app: &WhatsAppApp,
    metrics: Metrics,
    height: gpui::Pixels,
    cx: &App,
) -> impl IntoElement + use<> {
    let remote = app.call_picture(VideoStream::Remote, cx).cloned();
    let local = app.call_picture(VideoStream::Local, cx).cloned();
    // Only two pictures can change places: a swap that left a sentence in the
    // middle and a face in the corner would be a worse view of the same call.
    let swapped = app.call_card(cx).swapped && remote.is_some() && local.is_some();
    let still = app.call_picture_is_still(cx);
    let (large, small) = if swapped {
        (local, remote)
    } else {
        (remote, local)
    };
    // A camera that is on without a picture yet is a second worth holding the
    // place for. One that is off has nothing to show, and the dock says so.
    let small_expected = small.is_some() || call.video.is_on(VideoStream::Local);
    let maximize = entity.clone();
    div()
        .id("call-video-panes")
        .relative()
        .debug_selector(|| "call-video-panes".into())
        .w_full()
        // The height is what there is about room for. A call that fills the
        // window takes what is left between its header and its dock.
        .map(|el| {
            if app.call_maximized(cx) {
                el.h_full()
            } else {
                el.h(height)
            }
        })
        // Dark behind a picture in every theme, as white beside a face glares.
        .bg(if large.is_some() {
            parts::scrim(cx)
        } else {
            cx.theme().background
        })
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |event, _, cx| {
            if event.click_count() == 2 {
                maximize.update(cx, |app, cx| app.toggle_call_maximized(cx));
            }
        })
        .child(match large {
            // `object_fit` is deliberately not `cover`: a call is faces, and
            // cropping one to fill a pane is how you cut somebody's head off.
            // The letterbox is the theme's deepest surface, so the picture
            // reads as the lit thing.
            Some(picture) => img(crate::video::video_image(picture))
                .size_full()
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element(),
            None => waiting_for_them(call, height, metrics, cx).into_any_element(),
        })
        .when(still, |el| el.child(stopped(metrics, cx)))
        .when(small_expected, |el| {
            el.child(corner(small, entity, height, metrics, cx))
        })
}

/// The small picture over the corner of the large one.
fn corner(
    picture: Option<Arc<RenderImage>>,
    entity: Entity<WhatsAppApp>,
    pane: gpui::Pixels,
    metrics: Metrics,
    cx: &App,
) -> impl IntoElement + use<> {
    // A share of the pane rather than one size, so it stays a face when the
    // call fills the window and leaves room for theirs when it does not.
    let height = (pane * 0.28).clamp(
        metrics.avatar_call() * 1.2,
        (metrics.call_card_width() * 0.5).max(metrics.avatar_call() * 1.2),
    );
    // As wide as the picture itself: no bars beside it, and nothing cut off.
    let shape = picture.as_ref().map_or(4.0 / 3.0, |picture| {
        let size = picture.size(0);
        (i32::from(size.width) as f32 / i32::from(size.height).max(1) as f32).clamp(0.5, 1.8)
    });
    let ready = picture.is_some();
    div()
        .id("call-picture-corner")
        .debug_selector(|| "call-picture-corner".into())
        .absolute()
        .bottom(metrics.space_md())
        .right(metrics.space_md())
        .w(height * shape)
        .h(height)
        .rounded(metrics.radius_md())
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(match picture {
            Some(picture) => img(crate::video::video_image(picture))
                .size_full()
                .rounded(metrics.radius_md())
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element(),
            None => sentence(crate::tr!(ConnectingText), metrics, cx).into_any_element(),
        })
        .when(ready, |el| {
            el.cursor_pointer()
                .hover(|el| el.border_color(cx.theme().primary))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(crate::tr!(SwapCallPictures))
                        .build(window, cx)
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |app, cx| app.swap_call_pictures(cx));
                })
        })
}

/// Said over a picture that no longer moves, which otherwise passes for
/// somebody sitting very still.
fn stopped(metrics: Metrics, cx: &App) -> impl IntoElement + use<> {
    div()
        .debug_selector(|| "call-picture-still".into())
        .absolute()
        .bottom(metrics.space_md())
        .left(metrics.space_md())
        .flex()
        .items_center()
        .gap(metrics.space_sm())
        .px(metrics.space_md())
        .py(metrics.space_xs())
        .rounded_full()
        .bg(parts::scrim(cx).opacity(0.72))
        .text_size(metrics.text_meta())
        .text_color(parts::on_scrim(cx))
        .child(Icon::new(ProductIcon::WifiOff).size(metrics.icon_small()))
        .child(crate::tr!(TheirVideoStopped))
}

/// Who the call is with, where their picture will be.
///
/// A camera that is off is a decision somebody made, and one that is on with
/// no frame yet is a moment. The two are different sentences.
fn waiting_for_them(
    call: &ActiveCall,
    pane: gpui::Pixels,
    metrics: Metrics,
    cx: &App,
) -> impl IntoElement + use<> {
    let label = if call.video.is_on(VideoStream::Remote) {
        crate::tr!(ConnectingText)
    } else {
        crate::tr!(TheirCameraIsOff)
    };
    let avatar = (pane * 0.3).clamp(metrics.avatar_call(), metrics.avatar_call() * 2.0);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(metrics.space_md())
        .child(
            Avatar::new(call.peer_jid.clone(), &call.peer_name, avatar).on(cx.theme().background),
        )
        .child(sentence(label, metrics, cx))
}

/// A group call: a grid of participants, the speaker ringed.
///
/// Unreachable today, and kept because the grid is the decision — where the
/// controls live, how a speaker is marked, where "add" goes — and it is
/// cheaper to make now than to retrofit around a shipped audio card.
#[allow(dead_code)]
pub fn active_group(
    call: &ActiveCall,
    participants: &[(String, String)],
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    app: &WhatsAppApp,
    cx: &App,
) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .child(live_header(
            format!(
                "{} · {} · {}",
                call.peer_name,
                participants.len(),
                call.elapsed_label()
            ),
            entity.clone(),
            metrics,
            app.call_maximized(cx),
            cx,
        ))
        .child(
            div()
                .m(metrics.space_lg())
                .flex()
                .flex_wrap()
                .gap(metrics.space_md())
                .children(
                    participants
                        .iter()
                        .map(|(jid, name)| participant_tile(jid, name, metrics, cx)),
                ),
        )
        .child(video_controls(call, entity, metrics, app, cx))
}

fn participant_tile(jid: &str, name: &str, metrics: Metrics, cx: &App) -> impl IntoElement + use<> {
    div()
        .w(metrics.call_card_width() * 0.45)
        .h(metrics.call_card_width() * 0.32)
        .rounded(metrics.radius_lg())
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(metrics.space_md())
        .child(
            Avatar::new(jid.to_string(), name, metrics.avatar_inline()).on(cx.theme().background),
        )
        .child(
            div()
                .text_size(metrics.text_micro())
                .text_color(cx.theme().muted_foreground)
                .child(name.to_string()),
        )
}

fn sentence(label: &'static str, metrics: Metrics, cx: &App) -> impl IntoElement + use<> {
    div()
        .text_size(metrics.text_meta())
        .text_color(parts::subtle(cx))
        .child(label)
}

/// The dock under the pictures.
fn video_controls(
    call: &ActiveCall,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    app: &WhatsAppApp,
    cx: &App,
) -> impl IntoElement + use<> {
    div()
        .w_full()
        .debug_selector(|| "call-video-controls".into())
        .flex()
        .flex_shrink_0()
        .justify_center()
        .py(metrics.space_lg())
        .child(super::dock::dock(call, entity, app, metrics, cx))
}
