// Added by Velo.
//! Lets the application say how a turn of the wheel moves what it scrolls.
//!
//! A scroll container moves by a whole notch at once. With a [`WheelHandler`]
//! set, the container the wheel is over offers the turn to it first, together
//! with itself as a [`ScrollTarget`]. The target can be moved in later frames
//! wherever the pointer has gone by then, and every such step is noted like
//! one of the wheel, so that scroll layers go on being reused.

use std::{cell::RefCell, rc::Rc};

use smallvec::SmallVec;

use crate::{
    App, EntityId, Global, GlobalElementId, ListState, Pixels, Point, ScrollEvent, Size, Window,
    fast::layers::invalidate::ScrollContainer, point, px,
};

/// What the application does with a turn of the wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelTurn {
    /// It moves the target itself.
    Taken,
    /// The target moves as it does without a handler, and nothing around it.
    Stays,
    /// The target moves as it does without a handler, and what is around it
    /// is asked next.
    Passes,
}

/// Asked for every turn of a wheel that counts in lines, with the lines along
/// the axes the target scrolls on. A touchpad's pixels never come here.
#[derive(Clone, Copy)]
pub struct WheelHandler(
    pub fn(Point<f32>, &ScrollEvent, &ScrollTarget, &mut Window, &mut App) -> WheelTurn,
);

impl Global for WheelHandler {}

/// A list or a scrolling element.
#[derive(Clone)]
pub struct ScrollTarget(Kind);

#[derive(Clone)]
enum Kind {
    List(ListState, EntityId),
    Area(Rc<Area>),
}

pub(crate) struct Area {
    pub(crate) offset: Rc<RefCell<Point<Pixels>>>,
    pub(crate) max: Point<Pixels>,
    pub(crate) page: Size<Pixels>,
    pub(crate) view: EntityId,
    pub(crate) subtrees: SmallVec<[GlobalElementId; 2]>,
    pub(crate) container: ScrollContainer,
}

/// Where a target was left. It is another one as soon as anything but
/// [`ScrollTarget::scroll_by`] has moved the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMark(usize, Point<Pixels>);

/// How far a target can go: infinitely where it does not know yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollRoom {
    /// Towards the start on each axis, where a wheel's positive lines lead.
    pub back: Point<Pixels>,
    /// Towards the end on each axis.
    pub on: Point<Pixels>,
}

impl ScrollTarget {
    /// The list of `state`, which `view` renders.
    pub fn list(state: &ListState, view: EntityId) -> Self {
        Self(Kind::List(state.clone(), view))
    }

    pub(crate) fn area(area: Area) -> Self {
        Self(Kind::Area(Rc::new(area)))
    }

    /// Whether both are the same list or element.
    pub fn is(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Kind::List(a, _), Kind::List(b, _)) => Rc::ptr_eq(&a.0, &b.0),
            (Kind::Area(a), Kind::Area(b)) => Rc::ptr_eq(&a.offset, &b.offset),
            _ => false,
        }
    }

    /// Whether it is the list of `state`.
    pub fn is_list(&self, state: &ListState) -> bool {
        matches!(&self.0, Kind::List(list, _) if Rc::ptr_eq(&list.0, &state.0))
    }

    /// The size of what is seen of it at once.
    pub fn page(&self) -> Size<Pixels> {
        match &self.0 {
            Kind::List(state, _) => state.viewport_bounds().size,
            Kind::Area(area) => area.page,
        }
    }

    /// Where it is now.
    pub fn mark(&self) -> ScrollMark {
        match &self.0 {
            Kind::List(state, _) => ScrollMark(state.0.borrow().jumps, Point::default()),
            Kind::Area(area) => ScrollMark(0, *area.offset.borrow()),
        }
    }

    /// How far it can go from here.
    pub fn room(&self) -> ScrollRoom {
        match &self.0 {
            Kind::List(state, _) => {
                let (back, on) = state.0.borrow().room();
                ScrollRoom {
                    back: point(px(0.), back),
                    on: point(px(0.), on),
                }
            }
            Kind::Area(area) => {
                let offset = *area.offset.borrow();
                ScrollRoom {
                    back: (-offset).max(&Point::default()),
                    on: (area.max + offset).max(&Point::default()),
                }
            }
        }
    }

    /// Moves it as the wheel would, positive towards its start.
    pub fn scroll_by(&self, by: Point<Pixels>, window: &mut Window, cx: &mut App) {
        match &self.0 {
            Kind::List(state, view) => state.0.borrow_mut().step(by, *view, window, cx),
            Kind::Area(area) => {
                {
                    let mut offset = area.offset.borrow_mut();
                    let moved = (*offset + by).clamp(&-area.max, &Point::default());
                    if moved == *offset {
                        return;
                    }
                    *offset = moved;
                }
                crate::fast::retained::invalidate_retained_subtrees(window, &area.subtrees);
                crate::fast::layers::invalidate::note_scrolled(window, &area.container);
                cx.notify(area.view);
            }
        }
    }
}

/// Offers a turn by `lines` to the application. Whether the container is not
/// to move by itself.
pub(crate) fn offered(
    lines: Point<f32>,
    event: &ScrollEvent,
    target: impl FnOnce() -> ScrollTarget,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if window.wheel_taken {
        return true;
    }
    if lines == Point::default() {
        return false;
    }
    let Some(WheelHandler(handler)) = cx.try_global::<WheelHandler>().copied() else {
        return false;
    };
    let turn = handler(lines, event, &target(), window, cx);
    window.wheel_taken = turn != WheelTurn::Passes;
    turn == WheelTurn::Taken
}
