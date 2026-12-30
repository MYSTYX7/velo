//! The sender's picture beside a run of messages in a group.
//!
//! A run has one picture. It rests beside the foot of the last message, stays
//! above the message box while that one is still further down, and never goes
//! above the first. No row can draw that, so the rows only keep room for it
//! and [`layer`] draws the pictures over them.
//!
//! The list paints the rows it holds again without laying them out, so what a
//! row measured is kept, counted from its own corner, and the list says where
//! each row is in this frame.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Entity, InteractiveElement as _, IntoElement,
    ListState, ParentElement as _, Pixels, SharedString, Styled as _, canvas, div, point, px,
};
use velo_core::ChatMessage;

use crate::app::{BubbleIds, MessageListCache, TimelineItem, WhatsAppApp};
use crate::components::Avatar;
use crate::theme::Metrics;

/// Rows remembered from earlier chats before they are forgotten.
const KEPT_ROWS: usize = 4096;

/// What the rows of a group measured, by their element ids.
#[derive(Clone, Default)]
pub(crate) struct RunPictures(Rc<RefCell<Measured>>);

#[derive(Default)]
struct Measured {
    chat: SharedString,
    rows: HashMap<SharedString, Room>,
}

/// The room a row keeps for the picture, from the row's top left corner. It
/// is as tall as what the row shows.
#[derive(Clone, Copy)]
struct Room {
    left: Pixels,
    top: Pixels,
    bottom: Pixels,
}

/// Where one row notes the room it keeps.
#[derive(Clone)]
pub struct PicturePlace {
    room: Rc<Cell<Option<Bounds<Pixels>>>>,
    row: SharedString,
    pictures: RunPictures,
}

impl PicturePlace {
    /// Goes into the row after its content, over the whole of it.
    pub(crate) fn measured(self) -> impl IntoElement {
        canvas(
            move |row, _, _| {
                if let Some(room) = self.room.get() {
                    let room = Room {
                        left: if gpui::right_to_left() {
                            row.right() - room.right()
                        } else {
                            room.left() - row.left()
                        },
                        top: room.top() - row.top(),
                        bottom: room.bottom() - row.top(),
                    };
                    self.pictures.0.borrow_mut().rows.insert(self.row, room);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

/// The room beside a bubble, which `place` is told about.
pub(crate) fn picture_room(place: Option<PicturePlace>, metrics: Metrics) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .self_stretch()
        .w(metrics.avatar_inline())
        .min_h(metrics.avatar_inline())
        .children(place.map(|place| {
            canvas(
                move |bounds, _, _| place.room.set(Some(bounds)),
                |_, _, _, _| {},
            )
            .size_full()
        }))
}

/// The place of the picture in row `ix`, if it is a message of somebody else.
pub(crate) fn place_in(
    ix: usize,
    items: &[TimelineItem],
    messages: &[Arc<ChatMessage>],
    ids: &[BubbleIds],
    chat: &SharedString,
    app: &Entity<WhatsAppApp>,
    cx: &App,
) -> Option<PicturePlace> {
    let Some(TimelineItem::Message { ix, .. }) = items.get(ix) else {
        return None;
    };
    messages.get(*ix).filter(|message| is_received(message))?;
    let pictures = app.read(cx).run_pictures.clone();
    {
        let mut measured = pictures.0.borrow_mut();
        if measured.chat != *chat {
            measured.chat = chat.clone();
            if measured.rows.len() > KEPT_ROWS {
                measured.rows.clear();
            }
        }
    }
    Some(PicturePlace {
        room: Rc::default(),
        row: ids.get(*ix)?.row.clone(),
        pictures,
    })
}

fn is_received(message: &ChatMessage) -> bool {
    !message.is_from_me && message.system.is_none()
}

/// The rows of one run that are on screen.
#[derive(Debug, PartialEq)]
struct Run {
    /// The first and the last of them.
    rows: (usize, usize),
    /// Whether they are the first and the last of the whole run.
    starts: bool,
    ends: bool,
}

/// The runs of others among the rows `shown`. A run may be of any length.
fn runs_on_screen(
    items: &[TimelineItem],
    messages: &[Arc<ChatMessage>],
    shown: std::ops::Range<usize>,
) -> Vec<Run> {
    let goes_on = |row: usize| matches!(items.get(row), Some(TimelineItem::Message { starts_run, .. }) if !starts_run);
    let mut runs = Vec::new();
    let mut row = shown.start;
    while row < shown.end {
        let top = row;
        row += 1;
        let Some(TimelineItem::Message { ix, starts_run, .. }) = items.get(top) else {
            continue;
        };
        while row < shown.end && goes_on(row) {
            row += 1;
        }
        if messages
            .get(*ix)
            .is_some_and(|message| is_received(message))
        {
            runs.push(Run {
                rows: (top, row - 1),
                starts: *starts_run,
                ends: !goes_on(row),
            });
        }
    }
    runs
}

/// The top of a picture of this `size`: beside the foot of the last message,
/// `line` at the lowest, and not above the `first` message.
fn picture_top(
    size: Pixels,
    line: Pixels,
    first_top: Option<Pixels>,
    last_bottom: Option<Pixels>,
) -> Pixels {
    let mut top = line - size;
    if let Some(first) = first_top {
        top = top.max(first);
    }
    if let Some(last) = last_bottom {
        top = top.min(last - size);
    }
    top
}

/// The pictures over the rows of `list`, for a place beside it that lays
/// itself out after it. `foot` is how much of the list's foot has no rows when
/// it rests at its end.
pub(crate) fn layer(
    cache: &MessageListCache,
    list: ListState,
    app: Entity<WhatsAppApp>,
    foot: Pixels,
    size: Pixels,
) -> impl IntoElement + use<> {
    let items = Arc::clone(&cache.items);
    let messages = Arc::clone(&cache.messages);
    let ids = Arc::clone(&cache.ids);
    canvas(
        move |_, window, cx| {
            let placed = list.placed_items();
            let (Some((from, _)), Some((to, _))) = (placed.first(), placed.last()) else {
                return Vec::new();
            };
            let from = *from;
            // Rows stand on whole pixels of the screen, and so does this.
            let scale = window.scale_factor();
            let line =
                px((f32::from(list.viewport_bounds().bottom() - foot) * scale).round() / scale);
            let pictures = app.read(cx).run_pictures.clone();
            let measured = pictures.0.borrow();
            let message_of = |row: usize| match items.get(row) {
                Some(TimelineItem::Message { ix, .. }) => Some(*ix),
                _ => None,
            };
            let room = |row: usize| {
                let (_, bounds) = placed.get(row - from)?;
                let room = measured.rows.get(&ids.get(message_of(row)?)?.row)?;
                Some((bounds.origin, *room))
            };

            let mut drawn: Vec<AnyElement> = Vec::new();
            for run in runs_on_screen(&items, &messages, from..*to + 1) {
                // The person goes on writing in the next row, which has the
                // picture while it is on screen.
                if run.rows.1 < *to
                    && matches!(
                        items.get(run.rows.1),
                        Some(TimelineItem::Message {
                            ends_run: false,
                            ..
                        })
                    )
                {
                    continue;
                }
                // An arriving message slides in. The ones before it do not, so
                // the topmost says how far from the edge the picture stands.
                let Some((corner, at)) = room(run.rows.0) else {
                    continue;
                };
                let top = picture_top(
                    size,
                    line,
                    run.starts.then(|| corner.y + at.top),
                    run.ends
                        .then(|| room(run.rows.1))
                        .flatten()
                        .map(|(corner, room)| corner.y + room.bottom),
                );
                let Some(message) = message_of(run.rows.0).and_then(|ix| messages.get(ix)) else {
                    continue;
                };
                // One person can write from several addresses.
                let key = (run.rows.0..=run.rows.1).find_map(|row| {
                    let message = messages.get(message_of(row)?)?;
                    app.read(cx).person_picture(&message.sender)
                });
                let place = drawn.len();
                let selector = key.clone().unwrap_or_else(|| "none".into());
                let mut picture = div()
                    .debug_selector(move || format!("run-picture-{place}"))
                    .child(
                        div()
                            .debug_selector(move || format!("run-picture-of-{selector}"))
                            .child(
                                Avatar::new(
                                    message.sender.clone(),
                                    message.author_label().as_ref(),
                                    size,
                                )
                                .picture(key, None),
                            ),
                    )
                    .into_any_element();
                picture.prepaint_as_root(
                    point(corner.x + at.left, top),
                    gpui::size(size, size).map(AvailableSpace::Definite),
                    window,
                    cx,
                );
                drawn.push(picture);
            }
            drawn
        },
        |_, pictures, window, cx| {
            for mut picture in pictures {
                picture.paint(window, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_rests_follows_and_stops() {
        let top = |first: Option<f32>, last: Option<f32>| {
            f32::from(picture_top(px(30.), px(500.), first.map(px), last.map(px)))
        };
        // Beside the foot of the last message.
        assert_eq!(top(Some(100.), Some(400.)), 370.);
        assert_eq!(top(None, Some(20.)), -10.);
        // Above the message box while the last message is further down.
        assert_eq!(top(Some(100.), Some(900.)), 470.);
        assert_eq!(top(None, None), 470.);
        // Not above the first message, with which it leaves.
        assert_eq!(top(Some(480.), None), 480.);
        assert_eq!(top(Some(490.), Some(520.)), 490.);
    }

    /// Runs written as letters: `a` and `b` are people, `m` is ours and `-` a
    /// day.
    fn runs(rows: &str, shown: std::ops::Range<usize>) -> Vec<Run> {
        let mut messages = Vec::new();
        let mut items = Vec::new();
        let mut before = '-';
        for who in rows.chars() {
            if who == '-' {
                items.push(TimelineItem::Encryption);
            } else {
                items.push(TimelineItem::Message {
                    ix: messages.len(),
                    starts_run: before != who,
                    ends_run: false,
                    meets_above: before == who,
                    meets_below: false,
                    album: Arc::default(),
                });
                messages.push(Arc::new(if who == 'm' {
                    velo_core::fixtures::outgoing("id", "text")
                } else {
                    velo_core::fixtures::message("id", &who.to_string(), "text")
                }));
            }
            before = who;
        }
        runs_on_screen(&items, &messages, shown)
    }

    fn run(rows: (usize, usize), starts: bool, ends: bool) -> Run {
        Run { rows, starts, ends }
    }

    #[test]
    fn each_run_on_screen_has_one_picture() {
        assert_eq!(
            runs("-aaabbm-b", 0..9),
            [
                run((1, 3), true, true),
                run((4, 5), true, true),
                run((8, 8), true, true),
            ]
        );
        // Its ends are out of view.
        assert_eq!(runs("aaaaaa", 2..4), [run((2, 3), false, false)]);
        assert_eq!(runs("aaab", 1..4)[0], run((1, 2), false, true));
        assert_eq!(runs("baaa", 0..2)[1], run((1, 1), true, false));
    }
}
