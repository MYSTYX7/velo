//! The Sticker Hub: adding sticker packs from outside Velo and removing them.
//!
//! A pack comes from a file (`.wastickers`, `.zip`, or pictures) or from a
//! link to one, the way sticker sites hand them out. The work — reading,
//! fetching, converting each sticker — happens off the UI thread; the
//! panel's shelves pick the new pack up as soon as it lands.

use super::*;
use crate::components::parts;
use crate::components::sticker_import;
use crate::theme::Metrics;
use gpui_component::ActiveTheme as _;
use gpui_component::Disableable as _;
use gpui_component::FocusTrapElement as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::InputState;

pub(super) struct StickerHub {
    link: Entity<InputState>,
    busy: bool,
}

impl WhatsAppApp {
    pub(super) fn open_sticker_hub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::tr!(StickerLinkHint)));
        self.sticker_hub = Some(StickerHub { link, busy: false });
        cx.notify();
    }

    pub(super) fn close_sticker_hub(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sticker_hub.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn set_hub_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if let Some(hub) = self.sticker_hub.as_mut() {
            hub.busy = busy;
        }
        cx.notify();
    }

    /// Choose pack files or pictures and add them.
    fn import_sticker_files(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let _ = entity.update(cx, |app, cx| app.set_hub_busy(true, cx));
            let results = cx
                .background_spawn(async move {
                    let root = sticker_import::packs_dir()
                        .ok_or_else(|| crate::tr!(StickerNotKept).to_owned())?;
                    Ok::<_, String>(
                        paths
                            .iter()
                            .map(|path| {
                                let name = path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                let bytes =
                                    std::fs::read(path).map_err(|error| error.to_string())?;
                                sticker_import::import(&root, &name, &bytes)
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .await;
            let _ = entity.update(cx, |app, cx| app.finish_sticker_import(results, cx));
        })
        .detach();
    }

    /// Fetch the pack the link points at and add it.
    fn import_sticker_link(&mut self, cx: &mut Context<Self>) {
        let Some(hub) = self.sticker_hub.as_ref() else {
            return;
        };
        let url = hub.link.read(cx).value().trim().to_string();
        if !url.starts_with("https://") {
            self.notify_user(crate::tr!(StickerLinkHttps), notices::Tone::Problem, cx);
            return;
        }
        self.set_hub_busy(true, cx);
        cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let results = cx
                .background_spawn(async move {
                    let root = sticker_import::packs_dir()
                        .ok_or_else(|| crate::tr!(StickerNotKept).to_owned())?;
                    let (name, bytes) = imp::fetch(&url)?;
                    Ok::<_, String>(vec![sticker_import::import(&root, &name, &bytes)])
                })
                .await;
            let _ = entity.update(cx, |app, cx| app.finish_sticker_import(results, cx));
        })
        .detach();
    }

    fn finish_sticker_import(
        &mut self,
        results: Result<Vec<Result<sticker_import::Imported, String>>, String>,
        cx: &mut Context<Self>,
    ) {
        self.set_hub_busy(false, cx);
        crate::components::sticker_packs::invalidate_user_shelves();
        match results {
            Err(error) => self.notify_user(error, notices::Tone::Problem, cx),
            Ok(results) => {
                for result in results {
                    match result {
                        Ok(imported) => {
                            let (added, skipped) = (imported.added, imported.skipped);
                            let title = imported.title;
                            self.notify_user(
                                if skipped > 0 {
                                    crate::tr!(stickers_added_some, added, title, skipped)
                                } else {
                                    crate::tr!(stickers_added, added, title)
                                },
                                notices::Tone::Info,
                                cx,
                            );
                        }
                        Err(error) => self.notify_user(error, notices::Tone::Problem, cx),
                    }
                }
                if let Some(hub) = self.sticker_hub.as_ref() {
                    let link = hub.link.clone();
                    if let Some(window) = self.modal_window {
                        let _ = window.update(cx, |_, window, cx| {
                            link.update(cx, |input, cx| input.set_value("", window, cx));
                        });
                    }
                }
            }
        }
        cx.notify();
    }

    /// Put a sticker of the panel among the favourites, or take it out.
    pub(super) fn favourite_sticker(
        &mut self,
        which: &crate::components::input_area_view::PickerSticker,
        cx: &mut Context<Self>,
    ) {
        use crate::components::input_area_view::PickerSticker;
        match which {
            PickerSticker::Pack(name) => {
                let kept = crate::labs::update(|labs| {
                    let liked = &mut labs.favourite_stickers;
                    if let Some(at) = liked.iter().position(|liked| liked == name) {
                        liked.remove(at);
                    } else {
                        liked.insert(0, name.clone());
                    }
                });
                if let Err(error) = kept {
                    warn!("The favourite stickers were not saved: {error}");
                }
            }
            PickerSticker::Message {
                chat_jid,
                message_id,
            } => self.toggle_starred(chat_jid, message_id, cx),
        }
        self.refresh_picker(cx);
    }

    fn refresh_picker(&mut self, cx: &mut Context<Self>) {
        let media = self.picker_media();
        if let Some(input) = self.input_area.clone() {
            input.update(cx, |view, cx| view.set_recent_media(media, cx));
        }
    }

    pub(super) fn remove_sticker(&mut self, name: &str, cx: &mut Context<Self>) {
        let removed = sticker_import::packs_dir()
            .ok_or_else(|| "no data folder".to_owned())
            .and_then(|root| sticker_import::remove_one(&root, name));
        if let Err(error) = removed {
            warn!("A sticker was not removed: {error}");
        }
        let _ = crate::labs::update(|labs| labs.favourite_stickers.retain(|liked| liked != name));
        crate::components::sticker_packs::invalidate_user_shelves();
        self.refresh_picker(cx);
    }

    fn remove_sticker_pack(&mut self, id: String, cx: &mut Context<Self>) {
        let result = sticker_import::packs_dir()
            .ok_or_else(|| crate::tr!(StickerNotKept).to_owned())
            .and_then(|root| sticker_import::remove(&root, &id));
        crate::components::sticker_packs::invalidate_user_shelves();
        if let Err(error) = result {
            self.notify_user(error, notices::Tone::Problem, cx);
        }
        cx.notify();
    }
}

/// Fetching a pack from a link: native only, a page has its own downloads.
#[cfg(not(target_family = "wasm"))]
mod imp {
    use std::io::Read as _;

    pub(super) fn fetch(url: &str) -> Result<(String, Vec<u8>), String> {
        let response = ureq::get(url)
            .header("User-Agent", concat!("Velo/", env!("CARGO_PKG_VERSION")))
            .call()
            .map_err(|error| crate::tr!(sticker_link_failed, error))?;
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(super::sticker_import::MAX_IMPORT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| crate::tr!(sticker_link_failed, error))?;
        let name = url
            .split(['?', '#'])
            .next()
            .and_then(|path| path.rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or("stickers.wastickers")
            .to_string();
        Ok((name, bytes))
    }
}

#[cfg(target_family = "wasm")]
mod imp {
    pub(super) fn fetch(_: &str) -> Result<(String, Vec<u8>), String> {
        Err(crate::tr!(StickerPackChoose).to_owned())
    }
}

pub(super) fn render_sticker_hub(
    hub: &StickerHub,
    app: Entity<WhatsAppApp>,
    focus: &FocusHandle,
    cx: &App,
) -> impl IntoElement + use<> {
    let metrics: Metrics = cx.product().metrics;
    let muted = cx.theme().muted_foreground;
    let busy = hub.busy;
    let shelves = crate::components::sticker_packs::user_shelves();
    let close = app.clone();
    let files = app.clone();
    let link = app.clone();
    let remove = app;
    parts::dialog_cover("sticker-hub-modal", focus, cx)
        .debug_selector(|| "sticker-hub".into())
        .child(crate::motion::rise_in(
            parts::dialog_card(cx)
                .id("sticker-hub-card")
                .max_h_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(metrics.space_md())
                        .child(
                            gpui_component::Icon::new(
                                crate::components::ProductIcon::AttachSticker,
                            )
                            .size(metrics.scaled(22.))
                            .text_color(cx.theme().green),
                        )
                        .child(parts::dialog_title(crate::tr!(StickerPacks), cx)),
                )
                .child(
                    div()
                        .text_size(metrics.text_small())
                        .text_color(muted)
                        .child(crate::tr!(StickerPacksHint)),
                )
                .child(
                    Button::new("sticker-hub-file")
                        .label(if busy {
                            crate::tr!(StickerPackAdding)
                        } else {
                            crate::tr!(StickerPackPick)
                        })
                        .primary()
                        .disabled(busy)
                        .when(!busy, |button| button.cursor_pointer())
                        .on_click(move |_, _, cx| {
                            files.update(cx, |app, cx| app.import_sticker_files(cx));
                        }),
                )
                .child(
                    div()
                        .flex()
                        .gap(metrics.space_md())
                        .child(
                            div()
                                .flex_1()
                                .child(crate::components::text_field(&hub.link)),
                        )
                        .child(
                            Button::new("sticker-hub-link")
                                .label(crate::tr!(StickerPackLink))
                                .outline()
                                .disabled(busy)
                                .when(!busy, |button| button.cursor_pointer())
                                .on_click(move |_, _, cx| {
                                    link.update(cx, |app, cx| app.import_sticker_link(cx));
                                }),
                        ),
                )
                .child(
                    div()
                        .pt(metrics.space_md())
                        .text_size(metrics.text_small())
                        .text_color(muted)
                        .child(if shelves.is_empty() {
                            crate::tr!(StickerPacksNone)
                        } else {
                            crate::tr!(StickerPacksYours)
                        }),
                )
                .children(shelves.into_iter().map(|shelf| {
                    let remove = remove.clone();
                    let id = shelf.id.to_string();
                    let count = shelf.tiles.len();
                    let cover = shelf.tiles.first().map(|tile| tile.image.clone());
                    div()
                        .flex()
                        .items_center()
                        .gap(metrics.space_lg())
                        .child(
                            div()
                                .size(metrics.avatar_inline())
                                .flex_shrink_0()
                                .children(cover.map(|image| {
                                    gpui::img(gpui::ImageSource::Image(image))
                                        .size_full()
                                        .object_fit(gpui::ObjectFit::Contain)
                                })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(metrics.text_body())
                                        .child(shelf.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(metrics.text_small())
                                        .text_color(muted)
                                        .child(crate::tr!(sticker_count, count)),
                                ),
                        )
                        .child(
                            Button::new(gpui::SharedString::from(format!("remove-pack-{id}")))
                                .label(crate::tr!(Remove))
                                .ghost()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    let id = id.clone();
                                    remove.update(cx, |app, cx| app.remove_sticker_pack(id, cx));
                                }),
                        )
                }))
                .child(
                    parts::dialog_actions(cx).child(
                        Button::new("sticker-hub-done")
                            .label(crate::tr!(CropDone))
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                close.update(cx, |app, cx| {
                                    app.close_sticker_hub(cx);
                                });
                            }),
                    ),
                ),
            "sticker-hub-rise",
            metrics.scaled(12.),
        ))
        .focus_trap("sticker-hub-trap", focus)
}
