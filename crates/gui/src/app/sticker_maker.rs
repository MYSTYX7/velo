//! Making a sticker out of a picture: what of it is kept, its outline, and
//! the pack it goes to.
//!
//! The preview is the sticker itself, cut by the code that writes it, so what
//! is seen here is what arrives. Nothing is kept or sent before a button says
//! so.

use super::*;
use crate::components::{ProductIcon, parts, sticker_import};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::InputState;
use gpui_component::{ActiveTheme as _, Disableable as _, FocusTrapElement as _, Sizable as _};
use velo_core::MediaType;
use velo_sticker::{Cut, Outline};

/// The long edge a picture is held at. Four times what the finest cut needs.
const HELD_EDGE: u32 = 2048;
/// What one step of the zoom buttons and the wheel does.
const STEP: f32 = 1.2;

/// Make a sticker of a photo, or keep a sticker somebody sent.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = message, no_json)]
pub struct MakeSticker {
    pub jid: gpui::SharedString,
    pub id: gpui::SharedString,
}

/// Whether a sticker can come of this message.
#[must_use]
pub(crate) fn can_make(message: &velo_core::ChatMessage) -> bool {
    crate::platform::download::SUPPORTS_SAVED_FILE_ACTIONS
        && !message.revoked
        && message
            .media
            .as_ref()
            .is_some_and(|media| match media.media_type {
                MediaType::Image => true,
                // An animation in WhatsApp's own format is not a picture.
                MediaType::Sticker => media.mime_type.starts_with("image/webp"),
                _ => false,
            })
}

pub(super) struct StickerMaker {
    picture: Arc<image::DynamicImage>,
    /// A sticker already, which there is nothing to cut of.
    ready: Option<Arc<Vec<u8>>>,
    /// `None` keeps the whole picture, with clear bars beside it.
    cut: Option<Cut>,
    pack: Entity<InputState>,
    preview: Option<Arc<gpui::RenderImage>>,
    /// Counts the changes, so that the last one is the one drawn.
    asked: u64,
    drawing: bool,
    drag: Option<gpui::Point<gpui::Pixels>>,
    busy: bool,
}

impl StickerMaker {
    fn move_by(&mut self, x: f32, y: f32) {
        let Some(cut) = self.cut.as_mut() else { return };
        let (width, height) = (self.picture.width(), self.picture.height());
        // From where it is, not from where it was pushed to beyond the edge.
        let (left, top, side) = cut.square(width, height);
        let at = |from: u32, by: f32, whole: u32| {
            let half = side as f32 / 2.0;
            let middle = from as f32 + half + by * side as f32;
            middle.clamp(half, whole as f32 - half) / whole as f32
        };
        cut.centre = (at(left, x, width), at(top, y, height));
    }

    fn zoom_by(&mut self, factor: f32) {
        if let Some(cut) = self.cut.as_mut() {
            cut.zoom = (cut.zoom * factor).clamp(1.0, Cut::MOST_ZOOM);
        }
    }

    fn square(picture: &image::DynamicImage, cut: Option<Cut>) -> image::RgbaImage {
        match cut {
            Some(cut) => cut.apply(picture),
            None => velo_sticker::whole(picture),
        }
    }
}

fn drawn(mut square: image::RgbaImage) -> Arc<gpui::RenderImage> {
    for pixel in square.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(gpui::RenderImage::new(vec![image::Frame::new(square)]))
}

type Opened = (image::DynamicImage, Option<Arc<Vec<u8>>>);

fn open(bytes: Arc<Vec<u8>>) -> Result<Opened, velo_sticker::Refusal> {
    let picture = velo_sticker::read(&bytes)?;
    let ready = velo_sticker::ready(&bytes).then(|| Arc::clone(&bytes));
    if ready.is_none() && velo_sticker::animated(&bytes) {
        return Err(velo_sticker::Refusal::AnimatedTooLarge);
    }
    let picture = if picture.width().max(picture.height()) > HELD_EDGE {
        picture.resize(HELD_EDGE, HELD_EDGE, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    Ok((picture, ready))
}

fn refused(refusal: velo_sticker::Refusal) -> &'static str {
    match refusal {
        velo_sticker::Refusal::Unreadable => crate::tr!(StickerUnreadable),
        velo_sticker::Refusal::AnimatedTooLarge => crate::tr!(StickerAnimatedTooLarge),
        velo_sticker::Refusal::TooDetailed => crate::tr!(StickerTooDetailed),
    }
}

impl WhatsAppApp {
    /// Choose a picture on this computer and open it here.
    pub(super) fn choose_sticker_picture(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_spawn(async move {
                    let size = std::fs::metadata(&path).ok()?.len();
                    (size <= sticker_import::MAX_IMPORT as u64)
                        .then(|| std::fs::read(&path).ok())
                        .flatten()
                })
                .await;
            let _ = entity.update(cx, |app, cx| match read {
                Some(bytes) => app.open_sticker_maker(Arc::new(bytes), cx),
                None => app.notify_user(crate::tr!(StickerUnreadable), notices::Tone::Problem, cx),
            });
        })
        .detach();
    }

    /// The menu's command: a photo opens here, a sticker goes straight to the
    /// person's own pack.
    pub(super) fn make_sticker_of(
        &mut self,
        jid: &str,
        id: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sticker = self
            .find_chat(jid)
            .and_then(|chat| chat.messages.iter().find(|message| message.id == id))
            .and_then(|message| message.media.as_ref())
            .is_some_and(|media| media.media_type == MediaType::Sticker);
        let Some(bytes) = self.media_bytes(jid, id) else {
            self.notify_user(
                crate::tr!(AttachmentUnavailable),
                notices::Tone::Problem,
                cx,
            );
            return;
        };
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let fetched = bytes.fetch().await;
            let _ = entity.update(cx, |app, cx| match fetched {
                Ok(bytes) if sticker => {
                    app.keep_sticker(bytes, crate::tr!(MyStickers).to_owned(), cx);
                }
                Ok(bytes) => app.open_sticker_maker(bytes, cx),
                Err(_) => app.notify_user(
                    crate::tr!(AttachmentUnavailable),
                    notices::Tone::Problem,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn open_sticker_maker(&mut self, bytes: Arc<Vec<u8>>, cx: &mut Context<Self>) {
        let opened = cx.background_spawn(async move { open(bytes) });
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let opened = opened.await;
            let _ = entity.update(cx, |app, cx| match opened {
                Ok((picture, ready)) => app.show_sticker_maker(picture, ready, cx),
                Err(refusal) => app.notify_user(refused(refusal), notices::Tone::Problem, cx),
            });
        })
        .detach();
    }

    fn show_sticker_maker(
        &mut self,
        picture: image::DynamicImage,
        ready: Option<Arc<Vec<u8>>>,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = self.modal_window else {
            return;
        };
        let pack = window.update(cx, |_, window, cx| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(crate::tr!(MyStickers))
                    .default_value(crate::tr!(MyStickers))
            })
        });
        let Ok(pack) = pack else { return };
        // A picture with clear parts was cut out already: keep all of it.
        let cut_out = picture.color().has_alpha()
            && picture.to_rgba8().pixels().any(|pixel| pixel.0[3] < 250);
        self.sticker_maker = Some(StickerMaker {
            picture: Arc::new(picture),
            cut: (ready.is_none() && !cut_out).then(Cut::default),
            ready,
            pack,
            preview: None,
            asked: 0,
            drawing: false,
            drag: None,
            busy: false,
        });
        self.sticker_hub = None;
        self.draw_sticker(cx);
    }

    pub(super) fn close_sticker_maker(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sticker_maker.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn change_sticker(&mut self, change: impl FnOnce(&mut StickerMaker), cx: &mut Context<Self>) {
        if let Some(maker) = self.sticker_maker.as_mut().filter(|maker| !maker.busy) {
            let before = maker.cut;
            change(maker);
            if maker.cut != before {
                self.draw_sticker(cx);
            }
            cx.notify();
        }
    }

    /// Cut the preview off the UI thread. While one is being cut the changes
    /// only count, and the last of them is cut next.
    fn draw_sticker(&mut self, cx: &mut Context<Self>) {
        let Some(maker) = self.sticker_maker.as_mut() else {
            return;
        };
        maker.asked += 1;
        if maker.drawing {
            return;
        }
        maker.drawing = true;
        let (asked, cut, picture) = (maker.asked, maker.cut, Arc::clone(&maker.picture));
        let of = Arc::downgrade(&picture);
        let cutting =
            cx.background_spawn(async move { drawn(StickerMaker::square(&picture, cut)) });
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let preview = cutting.await;
            let _ = entity.update(cx, |app, cx| {
                let Some(maker) = app
                    .sticker_maker
                    .as_mut()
                    .filter(|maker| std::ptr::eq(Arc::as_ptr(&maker.picture), of.as_ptr()))
                else {
                    return;
                };
                maker.drawing = false;
                let last = maker.preview.replace(preview);
                let changed = maker.asked != asked;
                if let Some(last) = last {
                    cx.drop_image(last, None);
                }
                if changed {
                    app.draw_sticker(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Write the sticker, keep it in its pack, and send it when asked to.
    fn finish_sticker(&mut self, send: bool, cx: &mut Context<Self>) {
        let Some(maker) = self.sticker_maker.as_mut().filter(|maker| !maker.busy) else {
            return;
        };
        maker.busy = true;
        let pack = maker.pack.read(cx).value().trim().to_owned();
        let pack = if pack.is_empty() {
            crate::tr!(MyStickers).to_owned()
        } else {
            pack
        };
        let (cut, picture, ready) = (maker.cut, Arc::clone(&maker.picture), maker.ready.clone());
        let writing = cx.background_spawn(async move {
            let sticker = match ready {
                Some(ready) => ready.to_vec(),
                None => velo_sticker::encode(&StickerMaker::square(&picture, cut))
                    .map_err(|refusal| refused(refusal).to_owned())?,
            };
            let root =
                sticker_import::packs_dir().ok_or_else(|| crate::tr!(StickerNotKept).to_owned())?;
            sticker_import::keep(&root, &pack, sticker)
                .map(|kept| (kept, pack))
                .map_err(|error| {
                    warn!("A sticker was not kept: {error}");
                    crate::tr!(StickerNotKept).to_owned()
                })
        });
        let chat = self.selected_chat.clone();
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let written = writing.await;
            let _ = entity.update(cx, |app, cx| {
                match written {
                    Ok((kept, pack)) => {
                        app.close_sticker_maker(cx);
                        crate::components::sticker_packs::invalidate_user_shelves();
                        // Only to the chat it was made in front of.
                        if send && chat.is_some() && app.selected_chat == chat {
                            app.send_builtin_sticker(&kept.name, cx);
                        } else {
                            app.notify_user(
                                crate::tr!(sticker_kept, pack),
                                notices::Tone::Info,
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        if let Some(maker) = app.sticker_maker.as_mut() {
                            maker.busy = false;
                        }
                        app.notify_user(error, notices::Tone::Problem, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Put a sticker somebody sent into one of the person's own packs.
    fn keep_sticker(&mut self, bytes: Arc<Vec<u8>>, pack: String, cx: &mut Context<Self>) {
        let title = pack.clone();
        let keeping = cx.background_spawn(async move {
            let sticker = velo_sticker::make(&bytes).map_err(|error| error.to_string())?;
            let root = sticker_import::packs_dir().ok_or("no data folder")?;
            sticker_import::keep(&root, &pack, sticker)
        });
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let kept = keeping.await;
            let _ = entity.update(cx, |app, cx| {
                crate::components::sticker_packs::invalidate_user_shelves();
                match kept {
                    Ok(kept) if kept.new => {
                        app.notify_user(crate::tr!(sticker_kept, title), notices::Tone::Info, cx)
                    }
                    Ok(_) => app.notify_user(
                        crate::tr!(sticker_already_kept, title),
                        notices::Tone::Info,
                        cx,
                    ),
                    Err(error) => {
                        warn!("A sticker was not kept: {error}");
                        app.notify_user(crate::tr!(StickerNotKept), notices::Tone::Problem, cx);
                    }
                }
            });
        })
        .detach();
    }
}

pub(super) fn render_sticker_maker(
    maker: &StickerMaker,
    can_send: bool,
    app: Entity<WhatsAppApp>,
    focus: &FocusHandle,
    cx: &App,
) -> impl IntoElement + use<> {
    let metrics = cx.product().metrics;
    let muted = cx.theme().muted_foreground;
    let side = metrics.scaled(256.);
    let act = |run: fn(&mut WhatsAppApp, &mut Context<WhatsAppApp>)| {
        let app = app.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            app.update(cx, |app, cx| run(app, cx));
        }
    };
    let choice = |id: &'static str, label: &'static str, cut: Option<Outline>| {
        let chosen = maker.cut.map(|cut| cut.outline) == cut;
        let app = app.clone();
        Button::new(id)
            .label(label)
            .small()
            .rounded(metrics.radius_md())
            .toggled(chosen)
            .map(|button| {
                if chosen {
                    button.primary()
                } else {
                    parts::quiet_choice(button, cx)
                }
            })
            .on_click(move |_, _, cx| {
                app.update(cx, |app, cx| {
                    app.change_sticker(
                        |maker| {
                            maker.cut = cut.map(|outline| Cut {
                                outline,
                                ..maker.cut.unwrap_or_default()
                            });
                        },
                        cx,
                    );
                });
            })
    };
    let zoom = |id: &'static str, label: &'static str, icon, factor: f32, end: bool| {
        let app = app.clone();
        parts::icon_button(
            id,
            gpui_component::Icon::new(icon),
            label,
            metrics.icon_button(),
        )
        .disabled(end)
        .on_click(move |_, _, cx| {
            app.update(cx, |app, cx| {
                app.change_sticker(|maker| maker.zoom_by(factor), cx);
            });
        })
    };
    let movable = maker.cut.is_some();
    let (press, drag, release, wheel, keys) = (
        app.clone(),
        app.clone(),
        app.clone(),
        app.clone(),
        app.clone(),
    );
    let preview = div()
        .id("sticker-preview")
        .debug_selector(|| "sticker-preview".into())
        .role(gpui::Role::Image)
        .aria_label(crate::tr!(StickerPreview))
        .size(side)
        .relative()
        .rounded(metrics.radius_lg())
        .overflow_hidden()
        .child(checks(cx))
        .children(maker.preview.clone().map(|preview| {
            gpui::img(gpui::ImageSource::Render(preview))
                .absolute()
                .inset_0()
                .size_full()
        }))
        .when(movable, |el| {
            el.focusable()
                .tab_index(0)
                .focus_visible(|style| style.border_2().border_color(cx.theme().ring))
                .cursor(if maker.drag.is_some() {
                    gpui::CursorStyle::ClosedHand
                } else {
                    gpui::CursorStyle::OpenHand
                })
                .on_mouse_down(gpui::MouseButton::Left, move |event, _, cx| {
                    press.update(cx, |app, _| {
                        if let Some(maker) = app.sticker_maker.as_mut() {
                            maker.drag = Some(event.position);
                        }
                    });
                })
                .on_mouse_move(move |event, _, cx| {
                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                        return;
                    }
                    drag.update(cx, |app, cx| {
                        app.change_sticker(
                            |maker| {
                                if let Some(from) = maker.drag.replace(event.position) {
                                    // The picture follows the hand, so what is
                                    // kept goes the other way.
                                    let by = from - event.position;
                                    maker.move_by(by.x / side, by.y / side);
                                }
                            },
                            cx,
                        );
                    });
                })
                .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| {
                    release.update(cx, |app, cx| {
                        app.change_sticker(|maker| maker.drag = None, cx);
                    });
                })
                .on_scroll(move |event, _, cx| {
                    cx.stop_propagation();
                    let by = f32::from(event.delta.pixel_delta(gpui::px(16.)).y);
                    wheel.update(cx, |app, cx| {
                        app.change_sticker(|maker| maker.zoom_by(STEP.powf(by / 48.)), cx);
                    });
                })
                .on_key_down(move |event, _, cx| {
                    let step = 0.05;
                    let change: Box<dyn FnOnce(&mut StickerMaker)> =
                        match event.keystroke.key.as_str() {
                            "left" => Box::new(move |maker| maker.move_by(-step, 0.)),
                            "right" => Box::new(move |maker| maker.move_by(step, 0.)),
                            "up" => Box::new(move |maker| maker.move_by(0., -step)),
                            "down" => Box::new(move |maker| maker.move_by(0., step)),
                            "+" | "=" => Box::new(|maker| maker.zoom_by(STEP)),
                            "-" => Box::new(|maker| maker.zoom_by(1. / STEP)),
                            _ => return,
                        };
                    cx.stop_propagation();
                    keys.update(cx, |app, cx| app.change_sticker(change, cx));
                })
        });
    let closeness = maker.cut.map_or(1.0, |cut| cut.zoom);
    parts::dialog_cover("sticker-maker", focus, cx)
        .debug_selector(|| "sticker-maker".into())
        .child(crate::motion::rise_in(
            parts::dialog_card(cx)
                .id("sticker-maker-card")
                .max_h_full()
                .overflow_y_scroll()
                .items_center()
                .child(
                    div()
                        .w_full()
                        .child(parts::dialog_title(crate::tr!(CreateSticker), cx)),
                )
                .child(preview)
                .when(maker.ready.is_none(), |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(metrics.space_sm())
                            .child(choice("sticker-whole", crate::tr!(StickerWhole), None))
                            .child(choice(
                                "sticker-rounded",
                                crate::tr!(StickerRounded),
                                Some(Outline::Rounded),
                            ))
                            .child(choice(
                                "sticker-square",
                                crate::tr!(AttachSquare),
                                Some(Outline::Square),
                            ))
                            .child(choice(
                                "sticker-circle",
                                crate::tr!(StickerCircle),
                                Some(Outline::Circle),
                            )),
                    )
                })
                .when(movable, |card| {
                    card.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(metrics.space_md())
                            .child(zoom(
                                "sticker-smaller",
                                crate::tr!(ZoomOut),
                                gpui_component::IconName::Minus,
                                1. / STEP,
                                closeness <= 1.0,
                            ))
                            .child(
                                div()
                                    .text_size(metrics.text_small())
                                    .text_color(muted)
                                    .child(crate::tr!(StickerMoveHint)),
                            )
                            .child(zoom(
                                "sticker-larger",
                                crate::tr!(ZoomIn),
                                gpui_component::IconName::Plus,
                                STEP,
                                closeness >= Cut::MOST_ZOOM,
                            )),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(metrics.space_xs())
                        .child(
                            div()
                                .text_size(metrics.text_small())
                                .text_color(muted)
                                .child(crate::tr!(StickerPack)),
                        )
                        .child(crate::components::text_field(&maker.pack)),
                )
                .child(
                    parts::dialog_actions(cx)
                        .w_full()
                        .child(
                            Button::new("sticker-cancel")
                                .label(crate::tr!(Cancel))
                                .ghost()
                                .on_click(act(|app, cx| {
                                    app.close_sticker_maker(cx);
                                })),
                        )
                        .child(
                            Button::new("sticker-keep")
                                .label(crate::tr!(Save))
                                .icon(ProductIcon::Sticker)
                                .loading(maker.busy)
                                .map(|button| {
                                    if can_send {
                                        parts::quiet_choice(button, cx)
                                    } else {
                                        button.primary()
                                    }
                                })
                                .on_click(act(|app, cx| app.finish_sticker(false, cx))),
                        )
                        .when(can_send, |row| {
                            row.child(
                                Button::new("sticker-send")
                                    .label(crate::tr!(SaveAndSend))
                                    .primary()
                                    .disabled(maker.busy)
                                    .on_click(act(|app, cx| app.finish_sticker(true, cx))),
                            )
                        }),
                ),
            "sticker-maker-in",
            metrics.scaled(12.),
        ))
        .focus_trap("sticker-maker-trap", focus)
}

/// The squares that say a part is clear.
fn checks(cx: &App) -> impl IntoElement + use<> {
    let (light, dark) = (
        cx.theme().foreground.opacity(0.04),
        cx.theme().foreground.opacity(0.11),
    );
    gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            const ACROSS: usize = 16;
            let side = bounds.size.width / ACROSS as f32;
            window.paint_quad(gpui::fill(bounds, light));
            for row in 0..ACROSS {
                for column in (row % 2..ACROSS).step_by(2) {
                    let at = bounds.origin + gpui::point(side * column as f32, side * row as f32);
                    window.paint_quad(gpui::fill(
                        gpui::Bounds::new(at, gpui::size(side, side)),
                        dark,
                    ));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}
