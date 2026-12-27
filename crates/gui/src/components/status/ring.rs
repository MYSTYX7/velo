//! The ring around a status avatar.
//!
//! One segment per update while the gaps are legible. The reader shows the
//! exact total even for very long runs. Arc endpoints are shared by rows of
//! the same count and GPUI caches the resulting path geometry.
//!
//! The ring's *footprint* is the caller's `size`, not the avatar's. A list
//! whose rows are 44px wide in one destination and 54px in another shifts its
//! own optical axis when you switch between them, and that is what happens if
//! the border and its gap are added on the outside.

use gpui::StyledImage as _;
use gpui::prelude::FluentBuilder as _;
use gpui::{App, Hsla, IntoElement, ParentElement, Pixels, Styled, div, px};
use gpui_component::ActiveTheme as _;

use crate::components::Avatar;
use crate::components::parts;
use crate::theme::ActiveProductTheme as _;

const MAX_SEGMENTS: usize = 24;

type ArcEnds = ((f32, f32), (f32, f32));

fn segments(count: usize) -> &'static [ArcEnds] {
    use std::sync::OnceLock;
    static ARCS: [OnceLock<Vec<ArcEnds>>; MAX_SEGMENTS + 1] =
        [const { OnceLock::new() }; MAX_SEGMENTS + 1];
    let n = count.min(MAX_SEGMENTS);
    if n < 2 {
        return &[];
    }
    ARCS[n].get_or_init(|| {
        let turn = std::f32::consts::TAU / n as f32;
        let gap = (turn * 0.18).min(0.075);
        let at = |angle: f32| (angle.sin(), -angle.cos());
        (0..n)
            .map(|i| (at(turn * i as f32 + gap), at(turn * (i + 1) as f32 - gap)))
            .collect()
    })
}

/// How wide the avatar inside a ring of this footprint is.
///
/// Its own function so the tests can exercise it rather than restate it. They
/// used to recopy the arithmetic, which meant nothing tied them to the
/// component: moving `thickness` or `gap` to a metrics token would have left
/// both of them green over a layout 10px out per row, which is the regression
/// the note above records.
fn inner_avatar(size: Pixels, thickness: Pixels, gap: Pixels) -> Pixels {
    // The avatar gives way to the ring rather than the other way round.
    (size - (thickness + gap) * 2.0).max(px(1.0))
}

/// An avatar ringed to show whether `unseen` of `count` updates are unwatched.
///
/// `size` is the whole thing, avatar and ring together, so it drops into a row
/// beside a bare avatar of the same size without moving anything.
// Each argument is one fact about the ring a caller already holds; a props
// struct would be built at the one call site and taken apart here.
#[allow(clippy::too_many_arguments)]
pub fn status_ring(
    identity: &str,
    name: &str,
    picture: Option<String>,
    size: Pixels,
    count: usize,
    unseen: usize,
    ground: Hsla,
    thumbnail: Option<std::sync::Arc<gpui::Image>>,
    cx: &App,
) -> impl IntoElement + use<> {
    let lit = cx.theme().primary;
    let spent = parts::faint(cx);
    let metrics = cx.product().metrics;
    let thickness = metrics.ring_thickness();
    let gap = metrics.ring_gap();
    let inner = inner_avatar(size, thickness, gap);

    let arcs = segments(count);
    let color = if unseen > 0 { lit } else { spent };

    div()
        .flex_shrink_0()
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .relative()
        .when(arcs.is_empty(), |el| {
            el.border(thickness).border_color(color)
        })
        .when(!arcs.is_empty(), |el| {
            el.child(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let radius = (bounds.size.width - thickness) / 2.;
                        if radius <= Pixels::ZERO {
                            return;
                        }
                        let center = bounds.center();
                        let at = |(x, y): (f32, f32)| {
                            gpui::point(center.x + radius * x, center.y + radius * y)
                        };
                        let mut path = gpui::PathBuilder::stroke(thickness);
                        for &(start, end) in arcs {
                            path.move_to(at(start));
                            path.arc_to(
                                gpui::point(radius, radius),
                                Pixels::ZERO,
                                false,
                                true,
                                at(end),
                            );
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        })
        .child(match thumbnail {
            // The latest update itself, as WhatsApp shows it: what is
            // waiting, rather than who posted it, which the name says.
            Some(image) => gpui::img(image)
                .size(inner)
                .rounded_full()
                .object_fit(gpui::ObjectFit::Cover)
                .into_any_element(),
            None => Avatar::new(identity.to_string(), name, inner)
                .picture(picture, None)
                .on(ground)
                .into_any_element(),
        })
}

/// The preview of `message`'s picture or video, decoded once and kept.
///
/// A status row is drawn on every frame the list scrolls, and building an
/// image from bytes copies them; this keeps one per update id, bounded.
pub fn status_thumbnail(message: &velo_core::ChatMessage) -> Option<std::sync::Arc<gpui::Image>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static CACHE: RefCell<HashMap<String, std::sync::Arc<gpui::Image>>> =
            RefCell::new(HashMap::new());
    }
    let media = message
        .media
        .as_ref()
        .filter(|_| !crate::labs::hidden_by_delete(message))?;
    if media.data.is_empty() {
        return None;
    }
    let format = match media.mime_type.as_str() {
        "image/png" => gpui::ImageFormat::Png,
        "image/webp" => gpui::ImageFormat::Webp,
        "image/gif" => gpui::ImageFormat::Gif,
        // A video's data is its JPEG poster frame, and so is most of the rest.
        _ => gpui::ImageFormat::Jpeg,
    };
    CACHE.with_borrow_mut(|cache| {
        if let Some(image) = cache.get(&message.id) {
            return Some(image.clone());
        }
        if cache.len() >= 256 {
            cache.clear();
        }
        let image = std::sync::Arc::new(gpui::Image::from_bytes(format, media.data.to_vec()));
        cache.insert(message.id.clone(), image.clone());
        Some(image)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Metrics;
    use gpui::px;

    #[test]
    fn segment_geometry_is_bounded_and_has_real_gaps() {
        assert!(segments(0).is_empty());
        assert!(segments(1).is_empty());
        for count in 2..=MAX_SEGMENTS {
            let arcs = segments(count);
            assert_eq!(arcs.len(), count);
            for (i, &(start, end)) in arcs.iter().enumerate() {
                assert_ne!(start, end);
                assert_ne!(end, arcs[(i + 1) % count].0);
            }
        }
        assert_eq!(segments(usize::MAX).len(), MAX_SEGMENTS);
    }

    /// The ring occupies what the caller asked for. Adding the border and its
    /// gap on the outside made the Status list 10px wider per row than the
    /// chat list, so switching destination slid every name sideways.
    #[test]
    fn the_ring_fits_inside_the_size_it_was_given() {
        let metrics = Metrics::default();
        let size = px(44.0);
        let inner = inner_avatar(size, metrics.ring_thickness(), metrics.ring_gap());

        assert_eq!(inner, px(34.0));
        assert!(inner < size, "the avatar has to give way to the ring");
    }

    /// A size smaller than the ring itself must not produce a negative avatar.
    #[test]
    fn an_impossibly_small_ring_still_holds_something() {
        let metrics = Metrics::default();
        assert_eq!(
            inner_avatar(px(4.0), metrics.ring_thickness(), metrics.ring_gap()),
            px(1.0)
        );
    }
}
