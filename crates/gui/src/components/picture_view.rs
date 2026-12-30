//! A waiting picture at the size of the conversation, and the crop frame.
//!
//! Drawn in place of the conversation only: the chat list beside it stays
//! as it is.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, CursorStyle, Entity, FocusHandle, FontWeight, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Point, RenderImage,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, canvas,
    div, fill, img, outline, point, prelude::FluentBuilder as _, px, size,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Icon, IconName};

use super::photo_edit::{CropArea, CropHandle, CropShape, PhotoEdit};
use super::waiting_files::{WaitingFile, WaitingFiles, act, offline_note, photo_tools, pill, tool};
use crate::app::WhatsAppApp;
use crate::components::{InputAreaView, ProductIcon, parts};
use crate::responsive::ResponsiveLayout;
use crate::theme::Metrics;

/// The waiting picture that is open.
pub struct PictureView {
    pub jid: String,
    pub file: u64,
    /// The edited picture, large. Only the open one is held.
    pub picture: Option<Arc<RenderImage>>,
    pub crop: Option<CropDraft>,
    /// Cropping began beside the message box, and ends there too.
    pub crop_only: bool,
}

/// A crop that is being made. Nothing changes before Done.
pub struct CropDraft {
    pub edit: PhotoEdit,
    /// The whole picture, turned as `edit` says.
    pub picture: Option<Arc<RenderImage>>,
    /// Where the picture was last drawn.
    pub frame: Rc<Cell<Bounds<Pixels>>>,
    pub grab: Option<Grab>,
}

/// What the pointer holds: a side or corner, or with none the whole frame.
#[derive(Clone, Copy)]
pub struct Grab {
    pub handle: Option<CropHandle>,
    pub from: Point<Pixels>,
    pub area: CropArea,
}

impl CropDraft {
    pub fn new(edit: PhotoEdit, picture: Option<Arc<RenderImage>>) -> Self {
        Self {
            edit: PhotoEdit {
                area: Some(edit.area.unwrap_or(CropArea::FULL)),
                ..edit
            },
            picture,
            frame: Rc::default(),
            grab: None,
        }
    }

    pub fn area(&self) -> CropArea {
        self.edit.area.unwrap_or(CropArea::FULL)
    }

    fn ratio(&self) -> f32 {
        self.picture.as_ref().map_or(1.0, |picture| {
            let size = picture.size(0);
            u32::from(size.width) as f32 / u32::from(size.height).max(1) as f32
        })
    }

    fn lock(&self) -> Option<f32> {
        self.edit.shape.lock(self.ratio())
    }

    /// Choose a shape: the largest frame of it, or for Free the one there is.
    pub fn choose(&mut self, shape: CropShape) {
        if self.picture.is_none() {
            return;
        }
        self.edit.shape = shape;
        if let Some(lock) = self.lock() {
            self.edit.area = Some(CropArea::largest(Some(lock)));
        }
    }

    pub fn turn(&mut self) {
        self.edit = self.edit.rotated();
        self.picture = self
            .picture
            .as_ref()
            .map(|picture| super::waiting_files::turned(picture, 1));
    }

    /// Take hold of what is under the pointer.
    pub fn grab(&mut self, at: Point<Pixels>, reach: Pixels) -> bool {
        let area = self.area();
        let frame = frame_bounds(area, self.frame.get());
        let handle = CropHandle::ALL
            .into_iter()
            .find(|handle| handle_bounds(frame, *handle, reach).contains(&at));
        if self.picture.is_none() || (handle.is_none() && !frame.contains(&at)) {
            return false;
        }
        self.grab = Some(Grab {
            handle,
            from: at,
            area,
        });
        true
    }

    /// Follow the pointer.
    pub fn drag(&mut self, at: Point<Pixels>, smallest: Pixels) {
        let Some(grab) = self.grab else {
            return;
        };
        let by = at - grab.from;
        self.apply(grab.handle, grab.area, by, smallest);
    }

    /// Move or resize the frame by a distance on screen.
    pub fn nudge(&mut self, handle: Option<CropHandle>, by: Point<Pixels>, smallest: Pixels) {
        self.apply(handle, self.area(), by, smallest);
    }

    fn apply(
        &mut self,
        handle: Option<CropHandle>,
        from: CropArea,
        by: Point<Pixels>,
        smallest: Pixels,
    ) {
        let picture = self.frame.get().size;
        if picture.width <= px(0.) || picture.height <= px(0.) {
            return;
        }
        let by = (by.x / picture.width, by.y / picture.height);
        self.edit.area = Some(match handle {
            None => from.moved(by.0, by.1),
            Some(handle) => from.dragged(
                handle,
                by,
                self.lock(),
                (
                    (smallest / picture.width).min(1.0),
                    (smallest / picture.height).min(1.0),
                ),
            ),
        });
    }
}

/// Where a part of the picture is on screen.
fn frame_bounds(area: CropArea, picture: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(
            picture.left() + picture.size.width * area.x,
            picture.top() + picture.size.height * area.y,
        ),
        size(picture.size.width * area.w, picture.size.height * area.h),
    )
}

/// The spot that drags one side or corner: a square around a corner, the
/// strip between two corners for a side.
fn handle_bounds(frame: Bounds<Pixels>, handle: CropHandle, reach: Pixels) -> Bounds<Pixels> {
    let span = |side: i8, start: Pixels, end: Pixels| match side {
        -1 => (start - reach, start + reach),
        1 => (end - reach, end + reach),
        _ => (start + reach, (end - reach).max(start + reach)),
    };
    let (left, right) = span(handle.x, frame.left(), frame.right());
    let (top, bottom) = span(handle.y, frame.top(), frame.bottom());
    Bounds::from_corners(point(left, top), point(right, bottom))
}

fn handle_cursor(handle: CropHandle) -> CursorStyle {
    match (handle.x, handle.y) {
        (0, _) => CursorStyle::ResizeUpDown,
        (_, 0) => CursorStyle::ResizeLeftRight,
        (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
        _ => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// How far from a side it can still be taken hold of.
pub fn crop_reach(metrics: Metrics) -> Pixels {
    metrics.scaled(14.)
}

/// The smallest frame, on screen.
pub fn crop_smallest(metrics: Metrics) -> Pixels {
    metrics.scaled(56.)
}

pub struct PictureViewProps<'a> {
    pub view: &'a PictureView,
    pub waiting: &'a WaitingFiles,
    /// Who the picture goes to.
    pub name: SharedString,
    pub can_send: bool,
    /// The message box, where the caption is typed.
    pub caption: Option<Entity<InputAreaView>>,
    pub crop_focus: &'a FocusHandle,
}

pub fn render_picture_view(
    props: PictureViewProps<'_>,
    app: &Entity<WhatsAppApp>,
    layout: ResponsiveLayout,
    cx: &App,
) -> AnyElement {
    let metrics = *layout.metrics();
    let PictureViewProps {
        view,
        waiting,
        name,
        can_send,
        caption,
        crop_focus,
    } = props;
    let title: SharedString = if view.crop.is_some() {
        crate::tr!(CropPhoto).into()
    } else {
        crate::tr!(to_chat, &name).into()
    };
    let drop = app.clone();
    let page = div()
        .debug_selector(|| "picture-view".into())
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .bg(cx.theme().background)
        .occlude()
        .on_drop(move |paths: &gpui::ExternalPaths, _, cx| {
            drop.update(cx, |app, cx| app.drop_paths(paths.paths().to_vec(), cx));
        })
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(metrics.space_lg())
                .h(layout.header_height())
                .pl(metrics.space_xl())
                .pr(metrics.space_lg())
                .child(
                    parts::one_line()
                        .flex_1()
                        .min_w_0()
                        .text_size(metrics.scaled(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    pill(px(0.), cx).child(
                        tool("picture-close", IconName::Close, crate::tr!(Close), metrics)
                            .size(metrics.scaled(40.))
                            .on_click(act(app, |app, cx| {
                                app.close_picture(cx);
                            })),
                    ),
                ),
        );
    match &view.crop {
        Some(crop) => page
            .child(gpui::left_to_right(render_crop_area(
                crop, app, crop_focus, metrics, cx,
            )))
            .child(render_crop_tools(crop, app, metrics, cx))
            .into_any_element(),
        None => {
            let file = waiting.files.iter().find(|file| file.id == view.file);
            page.children(file.map(|file| render_large(view, file, metrics, cx)))
                .children(render_strip(view, waiting, app, metrics, cx))
                .children(file.map(|file| {
                    render_send_bar(file, waiting, can_send, caption, app, metrics, cx)
                }))
                .into_any_element()
        }
    }
}

fn render_large(view: &PictureView, file: &WaitingFile, metrics: Metrics, cx: &App) -> AnyElement {
    // The small copy holds the place until the large one is drawn.
    let picture = view.picture.clone().or_else(|| file.image.clone());
    // A picture smaller than the page is not blown up to fill it.
    let small = file.size.is_some_and(|size| {
        let (width, height) = file.edit.size(size);
        width.max(height) < 640
    });
    div()
        .debug_selector(|| "picture-large".into())
        .flex_1()
        .min_h_0()
        .relative()
        .mx(metrics.space_xxl())
        .my(metrics.space_md())
        .child(match picture {
            Some(picture) => img(crate::video::video_image(picture))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(if small {
                    ObjectFit::ScaleDown
                } else {
                    ObjectFit::Contain
                })
                .rounded(metrics.scaled(18.))
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(if file.length.is_some() {
                        ProductIcon::Film
                    } else {
                        ProductIcon::Image
                    })
                    .size(metrics.icon_media_large())
                    .text_color(parts::subtle(cx)),
                )
                .into_any_element(),
        })
        .children(file.length_label().map(|length| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .pb(metrics.space_md())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(metrics.space_xs())
                        .px(metrics.space_md())
                        .py(metrics.space_xxs())
                        .rounded_full()
                        .bg(parts::picture_backing(cx))
                        .text_color(parts::on_scrim(cx))
                        .text_size(metrics.text_small())
                        .font_features(parts::tabular())
                        .child(Icon::new(ProductIcon::Play).size(metrics.scaled(10.)))
                        .child(length),
                )
        }))
        .into_any_element()
}

/// The other pictures, to switch between.
fn render_strip(
    view: &PictureView,
    waiting: &WaitingFiles,
    app: &Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> Option<AnyElement> {
    let pictures = waiting
        .files
        .iter()
        .filter(|file| file.drawable)
        .collect::<Vec<_>>();
    if pictures.len() < 2 {
        return None;
    }
    let side = metrics.scaled(54.);
    let ring = metrics.scaled(4.);
    Some(
        div()
            .id("picture-strip")
            .debug_selector(|| "picture-strip".into())
            .flex_shrink_0()
            .overflow_x_scroll()
            .px(metrics.space_xl())
            .py(metrics.space_xs())
            .flex()
            .child(
                // Centred while it fits, scrolled once it does not.
                div()
                    .mx_auto()
                    .flex()
                    .flex_shrink_0()
                    .gap(metrics.space_xxs())
                    .children(pictures.into_iter().map(|file| {
                        let id = file.id;
                        let shown = id == view.file;
                        let label = crate::tr!(open_target, file.label());
                        Button::new(("picture-thumb", id))
                            .debug_selector(move || format!("picture-thumb-{id}"))
                            .ghost()
                            .size(side + ring * 2.)
                            .p(ring - metrics.bar_thin())
                            .rounded(metrics.scaled(16.))
                            .border_2()
                            .border_color(if shown {
                                cx.theme().primary
                            } else {
                                gpui::transparent_black()
                            })
                            .cursor_pointer()
                            .toggled(shown)
                            .accessibility_label(label)
                            .child(
                                div()
                                    .size(side)
                                    .rounded(metrics.scaled(13.))
                                    .bg(cx.theme().secondary)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!shown, |thumb| thumb.opacity(0.6))
                                    .child(match file.image.clone() {
                                        Some(image) => img(crate::video::video_image(image))
                                            .size(side)
                                            .object_fit(ObjectFit::Cover)
                                            .rounded(metrics.scaled(13.))
                                            .into_any_element(),
                                        None => Icon::new(ProductIcon::Film)
                                            .size(metrics.icon())
                                            .into_any_element(),
                                    }),
                            )
                            .on_click(act(app, move |app, cx| app.open_picture(id, cx)))
                    })),
            )
            .into_any_element(),
    )
}

fn render_send_bar(
    file: &WaitingFile,
    waiting: &WaitingFiles,
    can_send: bool,
    caption: Option<Entity<InputAreaView>>,
    app: &Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .flex_wrap()
        .items_end()
        .justify_center()
        .gap(metrics.scaled(10.))
        .px(metrics.space_xl())
        .pt(metrics.space_md())
        .pb(metrics.scaled(18.))
        .when(file.editable(), |bar| {
            bar.child(pill(metrics.scaled(5.), cx).children(photo_tools(
                file,
                waiting.quality,
                app,
                metrics,
                cx,
            )))
        })
        .when(!can_send, |bar| bar.child(offline_note(metrics, cx)))
        .children(caption.map(|caption| {
            div()
                .debug_selector(|| "picture-caption".into())
                .flex_1()
                .min_w(metrics.scaled(240.))
                .max_w(metrics.scaled(400.))
                .child(caption)
        }))
        .into_any_element()
}

fn render_crop_area(
    crop: &CropDraft,
    app: &Entity<WhatsAppApp>,
    focus: &FocusHandle,
    metrics: Metrics,
    cx: &App,
) -> AnyElement {
    let area = crop.area();
    let picture = crop.picture.clone();
    let drawn = crop.frame.clone();
    let reach = crop_reach(metrics);
    let held = crop.grab.map(|grab| grab.handle);
    let ink = parts::on_scrim(cx);
    let dim = parts::scrim(cx).opacity(0.69);
    let press = app.clone();
    let keys = app.clone();
    let follow = app.clone();
    div()
        .id("crop-area")
        .debug_selector(|| "crop-area".into())
        .track_focus(focus)
        .role(gpui::Role::Group)
        .aria_label(crate::tr!(CropFrame))
        .flex_1()
        .min_h_0()
        .relative()
        .mx(metrics.space_xxl())
        .my(metrics.space_lg())
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
            press.update(cx, |app, cx| app.grab_crop(event.position, reach, cx));
        })
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let step = metrics.scaled(8.);
            let by = match event.keystroke.key.as_str() {
                "left" => point(-step, px(0.)),
                "right" => point(step, px(0.)),
                "up" => point(px(0.), -step),
                "down" => point(px(0.), step),
                "enter" => {
                    cx.stop_propagation();
                    keys.update(cx, |app, cx| app.finish_crop(cx));
                    return;
                }
                _ => return,
            };
            let modifiers = event.keystroke.modifiers;
            if modifiers.control || modifiers.alt || modifiers.platform {
                return;
            }
            cx.stop_propagation();
            keys.update(cx, |app, cx| {
                app.nudge_crop(by, modifiers.shift, crop_smallest(metrics), cx);
            });
        })
        .children(picture.clone().map(|picture| {
            img(crate::video::video_image(picture))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Contain)
        }))
        .children(picture.map(|picture| {
            canvas(
                move |bounds, window, _| {
                    let shown = ObjectFit::Contain.get_bounds(bounds, picture.size(0));
                    drawn.set(shown);
                    let frame = frame_bounds(area, shown);
                    let inside = window.insert_hitbox(frame, HitboxBehavior::Normal);
                    let handles = CropHandle::ALL.map(|handle| {
                        let spot = handle_bounds(frame, handle, reach);
                        (handle, window.insert_hitbox(spot, HitboxBehavior::Normal))
                    });
                    (shown, frame, inside, handles)
                },
                move |_, (shown, frame, inside, handles), window, _| {
                    for part in around(shown, frame) {
                        window.paint_quad(fill(part, dim));
                    }
                    paint_frame(frame, ink, metrics, window);
                    match held {
                        // The pointer keeps its shape while it runs ahead.
                        Some(handle) => window.set_window_cursor_style(
                            handle.map_or(CursorStyle::ClosedHand, handle_cursor),
                        ),
                        None => {
                            window.set_cursor_style(CursorStyle::OpenHand, &inside);
                            for (handle, spot) in handles.iter().rev() {
                                window.set_cursor_style(handle_cursor(*handle), spot);
                            }
                        }
                    }
                    if held.is_none() {
                        return;
                    }
                    // On the window, so a drag goes on outside the picture.
                    let moving = follow.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            moving.update(cx, |app, cx| {
                                if event.pressed_button == Some(MouseButton::Left) {
                                    app.drag_crop(event.position, crop_smallest(metrics), cx);
                                } else {
                                    app.release_crop(cx);
                                }
                            });
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase.capture() && event.button == MouseButton::Left {
                            follow.update(cx, |app, cx| app.release_crop(cx));
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .size_full()
        }))
        .into_any_element()
}

/// What is left of the picture around the frame.
fn around(picture: Bounds<Pixels>, frame: Bounds<Pixels>) -> [Bounds<Pixels>; 4] {
    let part =
        |left, top, right, bottom| Bounds::from_corners(point(left, top), point(right, bottom));
    [
        part(picture.left(), picture.top(), picture.right(), frame.top()),
        part(
            picture.left(),
            frame.bottom(),
            picture.right(),
            picture.bottom(),
        ),
        part(picture.left(), frame.top(), frame.left(), frame.bottom()),
        part(frame.right(), frame.top(), picture.right(), frame.bottom()),
    ]
}

/// The outline, the lines at the thirds and the corner marks.
fn paint_frame(frame: Bounds<Pixels>, ink: gpui::Hsla, metrics: Metrics, window: &mut Window) {
    let hairline = metrics.hairline();
    for third in [1. / 3., 2. / 3.] {
        window.paint_quad(fill(
            Bounds::new(
                point(frame.left() + frame.size.width * third, frame.top()),
                size(hairline, frame.size.height),
            ),
            ink.opacity(0.35),
        ));
        window.paint_quad(fill(
            Bounds::new(
                point(frame.left(), frame.top() + frame.size.height * third),
                size(frame.size.width, hairline),
            ),
            ink.opacity(0.35),
        ));
    }
    window.paint_quad(outline(frame, ink, gpui::BorderStyle::default()));
    let thick = metrics.scaled(4.);
    let long = metrics
        .scaled(24.)
        .min(frame.size.width / 2.)
        .min(frame.size.height / 2.);
    let outer = frame.dilate(thick / 2.);
    for handle in CropHandle::ALL.into_iter().take(4) {
        let mark = |width: Pixels, height: Pixels| {
            Bounds::new(
                point(
                    if handle.x < 0 {
                        outer.left()
                    } else {
                        outer.right() - width
                    },
                    if handle.y < 0 {
                        outer.top()
                    } else {
                        outer.bottom() - height
                    },
                ),
                size(width, height),
            )
        };
        window.paint_quad(fill(mark(long, thick), ink));
        window.paint_quad(fill(mark(thick, long), ink));
    }
}

fn render_crop_tools(
    crop: &CropDraft,
    app: &Entity<WhatsAppApp>,
    metrics: Metrics,
    cx: &App,
) -> AnyElement {
    let padding = metrics.scaled(5.);
    let height = super::waiting_files::tool_size(metrics);
    let accent = cx.theme().primary;
    div()
        .flex()
        .flex_shrink_0()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(metrics.scaled(10.))
        .px(metrics.space_xl())
        .pt(metrics.space_md())
        .pb(metrics.scaled(18.))
        .child(
            pill(padding, cx).child(
                tool(
                    "crop-rotate",
                    ProductIcon::RotateCw,
                    crate::tr!(AttachRotate),
                    metrics,
                )
                .on_click(act(app, |app, cx| app.rotate_crop(cx))),
            ),
        )
        .child(pill(padding, cx).children(CropShape::ALL.map(|shape| {
            let on = crop.edit.shape == shape;
            Button::new(SharedString::from(format!("crop-{shape:?}")))
                .debug_selector(move || format!("crop-{shape:?}"))
                .ghost()
                .rounded_full()
                .h(height)
                .px(metrics.scaled(13.))
                .cursor_pointer()
                .toggled(on)
                .accessibility_label(shape.label())
                .when(on, |button| {
                    button.bg(accent.opacity(0.24)).text_color(accent)
                })
                .child(
                    div()
                        .text_size(metrics.scaled(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(shape.label()),
                )
                .on_click(act(app, move |app, cx| app.shape_crop(shape, cx)))
        })))
        .child(
            pill(padding, cx).child(
                Button::new("crop-done")
                    .debug_selector(|| "crop-done".into())
                    .primary()
                    .rounded_full()
                    .h(height)
                    .px(metrics.scaled(13.))
                    .cursor_pointer()
                    .accessibility_label(crate::tr!(CropDone))
                    .child(
                        div()
                            .text_size(metrics.scaled(14.))
                            .font_weight(FontWeight::BOLD)
                            .child(crate::tr!(CropDone)),
                    )
                    .on_click(act(app, |app, cx| app.finish_crop(cx))),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(shape: CropShape) -> CropDraft {
        let picture = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            image::RgbaImage::new(400, 200)
        )]));
        let mut draft = CropDraft::new(PhotoEdit::default(), Some(picture));
        draft.frame.set(Bounds::new(
            point(px(100.), px(50.)),
            size(px(400.), px(200.)),
        ));
        draft.choose(shape);
        draft
    }

    #[test]
    fn a_corner_drag_keeps_the_square_square_on_screen() {
        let mut draft = draft(CropShape::Square);
        assert!(draft.grab(point(px(400.), px(250.)), px(14.)));
        draft.drag(point(px(340.), px(190.)), px(56.));
        let frame = frame_bounds(draft.area(), draft.frame.get());
        assert!((f32::from(frame.size.width - frame.size.height)).abs() < 0.1);
        assert!((f32::from(frame.size.width) - 140.).abs() < 0.1);
        assert_eq!(frame.left(), px(200.));
    }

    #[test]
    fn the_middle_moves_the_frame_and_the_outside_does_nothing() {
        let mut draft = draft(CropShape::Square);
        assert!(!draft.grab(point(px(120.), px(150.)), px(14.)));
        assert!(draft.grab(point(px(300.), px(150.)), px(14.)));
        draft.drag(point(px(900.), px(150.)), px(56.));
        let frame = frame_bounds(draft.area(), draft.frame.get());
        assert!((f32::from(frame.right()) - 500.).abs() < 0.1);
    }

    #[test]
    fn a_turn_takes_the_frame_along() {
        let mut draft = draft(CropShape::Wide);
        let before = draft.area();
        draft.turn();
        assert_eq!(draft.edit.shape, CropShape::Free);
        assert_eq!(draft.picture.as_ref().unwrap().size(0).width, 200.into());
        assert!((draft.area().w - before.h).abs() < 0.001);
    }
}
