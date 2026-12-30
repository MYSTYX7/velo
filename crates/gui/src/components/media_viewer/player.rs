//! The video in the viewer, and the controls over it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::accesskit::Role;
use gpui::{
    AnyElement, App, Bounds, Entity, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Point,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Window, canvas, div, img, prelude::FluentBuilder as _, px, relative, size,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::spinner::Spinner;
use gpui_component::{Icon, IconName, Sizable as _};

use crate::app::{PlayerBar, ViewerVideoProps, WhatsAppApp};
use crate::components::{ProductIcon, parts};
use crate::theme::{ActiveProductTheme as _, Metrics};

/// Minutes and seconds, with hours where there are any.
fn clock(at: Duration) -> String {
    let seconds = at.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Where a picture of `size` lies once fitted into `pane`. All of the pane
/// while its shape is unknown.
fn fitted(pane: Bounds<Pixels>, shape: Option<(f32, f32)>) -> Bounds<Pixels> {
    let Some((width, height)) = shape.filter(|(width, height)| *width > 0. && *height > 0.) else {
        return pane;
    };
    let scale = (f32::from(pane.size.width) / width).min(f32::from(pane.size.height) / height);
    Bounds::centered_at(pane.center(), size(px(width * scale), px(height * scale)))
}

/// Everything in the viewer's pane while it shows a video.
#[derive(IntoElement)]
pub(super) struct Player {
    pub video: ViewerVideoProps,
    /// The shape the message says the video has, for before there is a frame.
    pub shape: Option<(f32, f32)>,
    pub immersive: bool,
    pub entity: Entity<WhatsAppApp>,
}

impl RenderOnce for Player {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            video,
            shape,
            immersive,
            entity,
        } = self;
        let metrics = cx.product().metrics;
        // The picture's place follows from the pane's, which only layout
        // knows. Kept from the last frame, and drawn again when it changes.
        let pane = window.use_keyed_state("viewer-video-pane", cx, |_, _| Bounds::default());
        let bounds = *pane.read(cx);
        let shape = video.frame.as_ref().map_or(shape, |frame| {
            let size = frame.size(0);
            Some((size.width.0 as f32, size.height.0 as f32))
        });
        let place = fitted(bounds, shape);
        // No wider than the picture, where that leaves room to use them.
        let width = metrics
            .reading_width()
            .min(place.size.width - metrics.space_md() * 2.)
            .max(metrics.scaled(300.));
        let compact = width < metrics.scaled(480.);
        let picture = match (&video.frame, &video.poster) {
            (Some(frame), _) => Some(img(crate::video::video_image(frame.clone()))),
            (None, Some(poster)) => Some(img(poster.preview_source(true)).opacity(0.85)),
            (None, None) => None,
        };
        let looping = video.looping;
        let click = entity.clone();
        div()
            .id("viewer-video")
            .debug_selector(|| "viewer-video".into())
            .relative()
            .size_full()
            .child(
                canvas(
                    move |now, window, cx| {
                        if now != bounds {
                            window.defer(cx, move |_, cx| {
                                pane.update(cx, |pane, cx| {
                                    *pane = now;
                                    cx.notify();
                                })
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .on_click(move |event, window, cx| {
                // Beside the picture is the empty space that closes the viewer.
                if !place.contains(&event.position()) {
                    return;
                }
                cx.stop_propagation();
                if looping {
                    return;
                }
                click.update(cx, |app, cx| app.toggle_viewer_video(cx));
                // The second press has undone the first by now.
                if event.click_count() == 2 {
                    super::fullscreen(&click, window, cx);
                }
            })
            .children(picture.map(|picture| {
                // Out of the flow, or an upright picture's own shape makes
                // it taller than the pane.
                picture
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .when(!immersive, |picture| picture.rounded(metrics.radius_md()))
            }))
            .child(
                div()
                    .absolute()
                    .bottom((bounds.bottom() - place.bottom()).max(px(0.)) + metrics.space_md())
                    .left_0()
                    .right_0()
                    .px(metrics.space_md())
                    .flex()
                    .justify_center()
                    .children(overlay(
                        video, immersive, width, compact, entity, metrics, cx,
                    )),
            )
    }
}

/// The rounded dark strip everything over a picture sits on.
fn pill(metrics: Metrics, cx: &App) -> gpui::Stateful<gpui::Div> {
    div()
        .id("viewer-video-pill")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .rounded_full()
        .bg(parts::scrim(cx).opacity(0.82))
        .shadow_md()
        .flex()
        .items_center()
        .gap(metrics.space_sm())
        .text_size(metrics.text_small())
        .text_color(parts::on_scrim(cx))
}

/// What is over the picture: progress, what went wrong, or the controls.
fn overlay(
    video: ViewerVideoProps,
    immersive: bool,
    width: Pixels,
    // No bar for the volume, only the button.
    compact: bool,
    entity: Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> Option<AnyElement> {
    let ink = parts::on_scrim(cx);
    if video.state.is_loading() {
        return Some(
            pill(metrics, cx)
                .debug_selector(|| "viewer-video-loading".into())
                .px(metrics.space_lg())
                .py(metrics.space_sm())
                .map(|pill| match video.progress {
                    Some(progress) => pill.child(progress),
                    None => pill.child(Spinner::new().small().color(ink)),
                })
                .child(crate::tr!(LoadingVideo))
                .into_any_element(),
        );
    }
    if video.state.is_error() {
        return Some(
            pill(metrics, cx)
                .debug_selector(|| "viewer-video-error".into())
                .pl(metrics.space_lg())
                .pr(metrics.space_xs())
                .py(metrics.space_xs())
                .child(crate::tr!(CouldNotPlayThatVideo))
                .child(
                    Button::new("viewer-video-retry")
                        .rounded_full()
                        .small()
                        .primary()
                        .icon(IconName::Redo)
                        .label(crate::tr!(TryAgain))
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |app, cx| app.toggle_viewer_video(cx))
                        }),
                )
                .into_any_element(),
        );
    }
    // Idle is the moment between the click and the first progress.
    let total = video.duration.filter(|_| !video.looping)?;

    let playing = video.state.is_playing();
    let part = video.position.as_secs_f32() / total.as_secs_f32().max(0.001);
    let button = |id, icon: ProductIcon, label: &'static str| {
        Button::new(id)
            .ghost()
            .rounded_full()
            .small()
            .icon(
                Icon::new(icon)
                    .size(metrics.icon_small())
                    .text_color(parts::on_scrim(cx)),
            )
            .accessibility_label(label)
            .tooltip(label)
            .cursor_pointer()
    };
    let time = |at| {
        div()
            .flex_shrink_0()
            .font_features(parts::tabular())
            .child(clock(at))
    };
    let (play, mute, full) = (entity.clone(), entity.clone(), entity.clone());
    let hover = entity.clone();
    let controls = pill(metrics, cx)
        .debug_selector(|| "viewer-video-controls".into())
        .w_full()
        .max_w(width)
        .px(metrics.space_xs())
        .py(metrics.space_xs())
        .on_hover(move |over, _, cx| {
            hover.update(cx, |app, cx| app.viewer_controls_hovered(*over, cx))
        })
        .child(
            button(
                "viewer-video-play",
                if playing {
                    ProductIcon::Pause
                } else {
                    ProductIcon::Play
                },
                if playing {
                    crate::tr!(Pause)
                } else {
                    crate::tr!(Play)
                },
            )
            .on_click(move |_, _, cx| play.update(cx, |app, cx| app.toggle_viewer_video(cx))),
        )
        .child(time(video.position.min(total)))
        // The start of a video is on the left in every language.
        .child(gpui::left_to_right(
            Bar {
                which: PlayerBar::Position,
                label: crate::tr!(VideoPosition),
                part,
                value: (video.position.as_secs_f64(), total.as_secs_f64()),
                text: format!("{} / {}", clock(video.position), clock(total)),
            }
            .render(entity.clone(), metrics, cx)
            .flex_1(),
        ))
        .child(time(total))
        .child(
            button(
                "viewer-video-mute",
                if video.muted {
                    ProductIcon::VolumeOff
                } else {
                    ProductIcon::Volume
                },
                if video.muted {
                    crate::tr!(SoundOn)
                } else {
                    crate::tr!(SoundOff)
                },
            )
            .on_click(move |_, _, cx| mute.update(cx, |app, cx| app.toggle_viewer_mute(cx))),
        )
        .when(!compact, |pill| {
            let volume = if video.muted { 0. } else { video.volume };
            pill.child(gpui::left_to_right(
                Bar {
                    which: PlayerBar::Volume,
                    label: crate::tr!(VideoVolume),
                    part: volume,
                    value: (f64::from(volume) * 100., 100.),
                    text: format!("{:.0}%", volume * 100.),
                }
                .render(entity, metrics, cx)
                .flex_shrink_0()
                .w(metrics.scaled(72.)),
            ))
        })
        .child(
            button(
                "viewer-video-fullscreen",
                if immersive {
                    ProductIcon::Minimize
                } else {
                    ProductIcon::Maximize
                },
                if immersive {
                    crate::tr!(LeaveFullScreen)
                } else {
                    crate::tr!(FullScreen)
                },
            )
            .on_click(move |_, window, cx| super::fullscreen(&full, window, cx)),
        );
    Some(crate::motion::transition(
        controls,
        "viewer-video-awake",
        video.controls,
        |controls, shown| controls.opacity(shown),
    ))
}

/// One bar to drag along: where the video is, or how loud.
struct Bar {
    which: PlayerBar,
    label: &'static str,
    part: f32,
    value: (f64, f64),
    text: String,
}

impl Bar {
    fn render(
        self,
        entity: Entity<WhatsAppApp>,
        metrics: Metrics,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let Self {
            which,
            label,
            value: (value, most),
            text,
            ..
        } = self;
        let part = if self.part.is_finite() {
            self.part.clamp(0., 1.)
        } else {
            0.
        };
        let ink = parts::on_scrim(cx);
        let knob = metrics.space_md();
        let line = metrics.bar_thin();
        let strip: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let measured = strip.clone();
        // Where along the bar the pointer is. The knob stays inside the bar,
        // so its middle travels a knob less than the bar is wide.
        let along = move |at: Point<Pixels>, strip: Bounds<Pixels>| {
            let way = f32::from(strip.size.width - knob).max(1.);
            (f32::from(at.x - strip.left() - knob / 2.) / way).clamp(0., 1.)
        };
        let drag = entity.clone();
        div()
            .id(match which {
                PlayerBar::Position => "viewer-video-position",
                PlayerBar::Volume => "viewer-video-volume",
            })
            .debug_selector(move || format!("viewer-bar-{which:?}"))
            .role(Role::Slider)
            .aria_label(SharedString::from(label))
            .aria_numeric_value(value)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(most)
            .aria_value(text)
            .relative()
            .min_w_0()
            // Taller than it looks: a line this thin is no target.
            .h(metrics.icon())
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, {
                let strip = strip.clone();
                move |event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let part = along(event.position, strip.get());
                    entity.update(cx, |app, cx| app.hold_player_bar(which, part, cx));
                }
            })
            .child(
                canvas(
                    move |bounds, _, _| measured.set(bounds),
                    move |bounds, _, window, cx| {
                        if !drag.read(cx).holds_player_bar(which) {
                            return;
                        }
                        // For the whole window, so a drag may leave the bar.
                        let up = drag.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if !phase.capture() {
                                return;
                            }
                            drag.update(cx, |app, cx| {
                                if event.pressed_button == Some(MouseButton::Left) {
                                    app.move_player_bar(along(event.position, bounds), cx);
                                } else {
                                    app.release_player_bar(cx);
                                }
                            });
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase.capture() {
                                up.update(cx, |app, cx| app.release_player_bar(cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .w_full()
                    .h(line)
                    .rounded_full()
                    .overflow_hidden()
                    .bg(ink.opacity(0.28))
                    .child(div().h_full().w(relative(part)).rounded_full().bg(ink)),
            )
            .child(
                // A track a knob shorter than the bar, for the knob's middle.
                div()
                    .absolute()
                    .left_0()
                    .right(knob)
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .absolute()
                            .left(relative(part))
                            .size(knob)
                            .rounded_full()
                            .bg(ink),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn times_read_as_a_player_shows_them() {
        assert_eq!(clock(Duration::ZERO), "0:00");
        assert_eq!(clock(Duration::from_millis(65_900)), "1:05");
        assert_eq!(clock(Duration::from_secs(3661)), "1:01:01");
    }

    #[test]
    fn a_picture_is_fitted_into_the_middle() {
        let pane = Bounds::new(point(px(100.), px(0.)), size(px(800.), px(400.)));
        let tall = fitted(pane, Some((1080., 1920.)));
        assert_eq!(tall.size, size(px(225.), px(400.)));
        assert!(tall.contains(&point(px(390.), px(200.))));
        assert!(!tall.contains(&point(px(380.), px(200.))));
        assert_eq!(fitted(pane, Some((800., 200.))).bottom(), px(300.));
        assert_eq!(fitted(pane, None), pane);
    }
}
