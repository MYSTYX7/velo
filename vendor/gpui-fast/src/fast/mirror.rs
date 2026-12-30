//! Velo: lays the window out from right to left, for languages written that way.
//!
//! While it is on, every box is laid out by Taffy in its right-to-left
//! direction, and what a style calls left is drawn on the right: insets,
//! margins, padding, borders and corners. Text nobody aligned starts at the
//! right, and pictures that point somewhere point the other way.
use crate::{
    AnyElement, App, Bounds, Corners, Edges, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, TextAlign, Window,
};
use std::cell::Cell;

thread_local! {
    static MIRRORED: Cell<bool> = const { Cell::new(false) };
}

/// Lays every window of this thread out from right to left, or stops doing so.
/// The windows have to be drawn again for it to show.
pub fn set_right_to_left(on: bool) {
    MIRRORED.set(on);
}

/// Whether what is being laid out or painted now runs from right to left.
pub fn right_to_left() -> bool {
    MIRRORED.get()
}

/// Keeps `content` as it is in a left-to-right window: a timeline, a photo
/// being edited, a phone number, or anything placed by the pointer's position.
pub fn left_to_right(content: impl IntoElement) -> LeftToRight {
    LeftToRight(content.into_any_element())
}

/// See [`left_to_right`].
pub struct LeftToRight(AnyElement);

struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        MIRRORED.set(self.0);
    }
}

fn unmirrored<R>(f: impl FnOnce() -> R) -> R {
    let _restore = Restore(MIRRORED.replace(false));
    f()
}

impl Element for LeftToRight {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (unmirrored(|| self.0.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        unmirrored(|| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        unmirrored(|| self.0.paint(window, cx));
    }
}

pub(crate) fn edges<T: Clone + std::fmt::Debug + Default + PartialEq>(
    edges: &Edges<T>,
) -> Edges<T> {
    let mut edges = edges.clone();
    if right_to_left() {
        std::mem::swap(&mut edges.left, &mut edges.right);
    }
    edges
}

pub(crate) fn corners<T: Clone + std::fmt::Debug + Default + PartialEq>(
    corners: &Corners<T>,
) -> Corners<T> {
    let mut corners = corners.clone();
    if right_to_left() {
        std::mem::swap(&mut corners.top_left, &mut corners.top_right);
        std::mem::swap(&mut corners.bottom_left, &mut corners.bottom_right);
    }
    corners
}

/// Where text starts that nobody aligned.
pub(crate) fn text_start() -> TextAlign {
    if right_to_left() {
        TextAlign::Right
    } else {
        TextAlign::Left
    }
}

/// A box that scrolls sideways keeps starting at its left: its offset counts
/// from there.
pub(crate) fn direction(style: &crate::Style) -> taffy::style::Direction {
    if right_to_left() && style.overflow.x != crate::Overflow::Scroll {
        taffy::style::Direction::Rtl
    } else {
        taffy::style::Direction::Ltr
    }
}

/// Whether the picture at `path` points sideways, and so points the other way
/// in a window laid out from right to left.
pub(crate) fn turns(path: &str) -> bool {
    if !right_to_left() {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_suffix(".svg").unwrap_or(name);
    name.split('-').any(|word| {
        matches!(
            word,
            "left" | "right" | "send" | "reply" | "forward" | "undo" | "redo"
        )
    })
}
