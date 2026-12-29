//! Scrolling with the wheel and the page keys glides instead of jumping.
//!
//! What is under the pointer is drawn to its goal by a critically damped
//! spring. A notch only moves the goal, and the speed goes on from what it is,
//! so a row of notches is one even movement and a turn back begins with
//! slowing down. The spring is solved exactly for the time that passed, which
//! makes it the same on every screen and after a late frame.
//!
//! GPUI offers every notch to [`turned`] together with the area it is over
//! (`WheelHandler`). Touchpads and touch have their own fine steps and never
//! come here.

use std::cell::RefCell;
use std::time::Duration;

use gpui::{
    App, DispatchPhase, EntityId, IntoElement, ListState, MouseDownEvent, Pixels, Point,
    ScrollEvent, ScrollMark, ScrollTarget, Styled as _, WheelHandler, WheelTurn, Window, WindowId,
    canvas, point, px,
};
use wacore::time::Instant;

// The three numbers that make the feel.

/// How stiff the spring is, in 1/s. The way is 95 % done after 4.74 / this:
/// here 165 ms. More is quicker, less is softer.
const STIFFNESS: f64 = 28.75;
/// Pixels for each line of a notch. Windows sends three unless told otherwise.
const LINE: f32 = 30.;
/// How much of its way a glide has behind it when it begins, in seconds, so
/// that the very next frame shows it even at 240 Hz.
const HEAD_START: f64 = 0.008;

/// The longest time one frame can stand for. After a longer one the glide
/// goes on where it was, rather than being over at once.
const LONGEST_FRAME: f64 = 0.1;
/// Windows may lose the frame that was asked for. A step this late is asked
/// for again.
const LOST: Duration = Duration::from_millis(150);
/// How long after a notch the next one still belongs to the same area, though
/// that one is at its end. What is around it does not start to move.
const SAME_TURN: Duration = Duration::from_millis(400);
/// More lines than anybody sets: "one screen at a time" in Windows.
const WHOLE_PAGE: f32 = 1_000_000.;
/// How much of a page a notch goes at most, so that no line is skipped.
const PAGE: f32 = 0.9;
/// How many pages a held key may be ahead of what is shown.
const PAGES_AHEAD: f32 = 2.;

/// One axis on its way. Positive leads towards the start, as with the wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spring {
    /// What is left of the way.
    left: f64,
    speed: f64,
}

impl Spring {
    /// How far it comes in `seconds`: the motion of x'' = -k²x - 2kx'.
    fn step(&mut self, seconds: f64) -> f64 {
        let before = self.left;
        let slope = STIFFNESS * before - self.speed;
        let fade = (-STIFFNESS * seconds).exp();
        self.left = (before + slope * seconds) * fade;
        self.speed = STIFFNESS * self.left - slope * fade;
        before - self.left
    }

    /// Moves the goal. A turn back drops what is left, and brakes.
    fn push(&mut self, by: f64) {
        if self.left * by < 0. {
            self.left = 0.;
        }
        self.left += by;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Axis {
    spring: Spring,
    /// Moved, but not yet a whole pixel of the screen.
    owed: f64,
    /// Goes to the very end, wherever that is by then.
    to_end: bool,
}

impl Axis {
    /// `back` and `on` are the room towards the start and the end.
    fn push(&mut self, by: f32, back: Pixels, on: Pixels) {
        if by == 0. {
            return;
        }
        self.spring.push(f64::from(by));
        let (back, on) = (f64::from(back), f64::from(on));
        self.to_end = self.spring.left + self.owed <= -on;
        self.spring.left = self.spring.left.clamp(-on - self.owed, back - self.owed);
    }

    /// The whole pixels of a screen of this `scale` to move by now.
    fn step(&mut self, seconds: f64, scale: f32, on: Pixels) -> Pixels {
        let scale = f64::from(scale);
        if self.to_end && f64::from(on).is_finite() {
            self.spring.left = (-f64::from(on) - self.owed).min(0.);
        }
        self.owed += self.spring.step(seconds);
        // The last pixel, instead of crawling to it.
        if self.spring.left.abs() * scale < 1. && self.spring.speed.abs() * scale < 60. {
            self.owed += self.spring.left;
            self.spring = Spring::default();
            self.to_end = false;
        }
        let whole = (self.owed * scale).round() / scale;
        self.owed -= whole;
        if self.rests() {
            self.owed = 0.;
        }
        px(whole as f32)
    }

    fn rests(&self) -> bool {
        self.spring == Spring::default()
    }
}

struct Glide {
    window: WindowId,
    target: ScrollTarget,
    /// Where it was left by the last step.
    mark: ScrollMark,
    x: Axis,
    y: Axis,
    /// The time the last step was for.
    at: Instant,
    /// Time to add to the first step.
    ahead: f64,
}

#[derive(Default)]
struct Glides {
    gliding: Vec<Glide>,
    /// Windows with a step on its way, and since when.
    asked: Vec<(WindowId, Instant)>,
    last: Option<(ScrollTarget, Instant)>,
}

thread_local! {
    // Not a global of GPUI: changing one would tell the scroll layers that
    // something besides the place of the rows is different.
    static GLIDES: RefCell<Glides> = RefCell::default();
}

#[cfg(not(test))]
fn now() -> Instant {
    Instant::now()
}

#[cfg(test)]
use tests::now;

/// Makes the wheel glide in every window. Call it once.
pub fn install(cx: &mut App) {
    cx.set_global(WheelHandler(turned));
}

/// Goes into the root of a window: a click ends what is gliding, so that it
/// meets what it was aimed at.
pub fn ends_on_click() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, _| {
                if phase == DispatchPhase::Capture {
                    let window = window.window_handle().window_id();
                    GLIDES.with_borrow_mut(|glides| glides.end(window));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Whether anything in this window glides.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub fn is_under_way(window: &Window) -> bool {
    let window = window.window_handle().window_id();
    GLIDES.with_borrow(|glides| glides.gliding.iter().any(|glide| glide.window == window))
}

fn is_still(cx: &App) -> bool {
    cx.reduce_motion()
        || crate::motion::level() == crate::motion::MotionLevel::Off
        || crate::platform::reduced_motion::wanted()
}

/// How far a notch of `lines` goes, where `page` can be seen at once.
fn distance(lines: f32, page: Pixels) -> f32 {
    let page = f32::from(page) * PAGE;
    if lines.abs() >= WHOLE_PAGE {
        return page * lines.signum();
    }
    (lines * LINE).clamp(-page, page)
}

fn turned(
    lines: Point<f32>,
    event: &ScrollEvent,
    target: &ScrollTarget,
    window: &mut Window,
    cx: &mut App,
) -> WheelTurn {
    if event.modifiers.control || event.modifiers.platform || is_still(cx) {
        return WheelTurn::Passes;
    }
    let page = target.page();
    let by = point(
        distance(lines.x, page.width),
        distance(lines.y, page.height),
    );
    let room = target.room();
    let can_go =
        |by: f32, back: Pixels, on: Pixels| by > 0. && back > px(0.) || by < 0. && on > px(0.);
    let now = self::now();
    if !can_go(by.x, room.back.x, room.on.x) && !can_go(by.y, room.back.y, room.on.y) {
        return GLIDES.with_borrow_mut(|glides| match &mut glides.last {
            Some((last, at))
                if last.is(target) && now.saturating_duration_since(*at) < SAME_TURN =>
            {
                *at = now;
                WheelTurn::Stays
            }
            _ => WheelTurn::Passes,
        });
    }
    push(target, by, None, window, cx);
    GLIDES.with_borrow_mut(|glides| glides.last = Some((target.clone(), now)));
    WheelTurn::Taken
}

/// Moves a list by `distance`, positive towards its end, as a page key does.
pub fn page(list: &ListState, distance: Pixels, view: EntityId, window: &mut Window, cx: &mut App) {
    if is_still(cx) {
        list.scroll_by(distance);
        cx.notify(view);
        return;
    }
    let target = ScrollTarget::list(list, view);
    push(
        &target,
        point(0., -f32::from(distance)),
        Some(f32::from(distance).abs() * PAGES_AHEAD),
        window,
        cx,
    );
}

/// Moves the goal of `target`, which is at most `ahead` away.
fn push(target: &ScrollTarget, by: Point<f32>, ahead: Option<f32>, window: &mut Window, cx: &App) {
    let id = window.window_handle().window_id();
    let now = self::now();
    let (room, mark) = (target.room(), target.mark());
    let ask = GLIDES.with_borrow_mut(|glides| {
        glides
            .gliding
            .retain(|glide| !glide.target.is(target) || glide.mark == mark);
        let place = glides
            .gliding
            .iter()
            .position(|glide| glide.target.is(target));
        let place = place.unwrap_or_else(|| {
            glides.gliding.push(Glide {
                window: id,
                target: target.clone(),
                mark,
                x: Axis::default(),
                y: Axis::default(),
                at: now,
                ahead: HEAD_START,
            });
            glides.gliding.len() - 1
        });
        let glide = &mut glides.gliding[place];
        glide.target = target.clone();
        glide.x.push(by.x, room.back.x, room.on.x);
        glide.y.push(by.y, room.back.y, room.on.y);
        if let Some(ahead) = ahead.map(f64::from) {
            glide.y.spring.left = glide.y.spring.left.clamp(-ahead, ahead);
        }
        glides.ask(id, now)
    });
    if ask {
        window.on_next_frame(step);
        watch(window, cx);
    }
}

/// Asks again for a frame that was lost, while the window glides. The step
/// that waits for it is still there. A window that shows no frames at all,
/// as when it is minimized, is left alone.
fn watch(window: &Window, cx: &App) {
    let id = window.window_handle().window_id();
    window
        .spawn(cx, async move |cx| {
            let mut lost = 0;
            loop {
                cx.background_executor().timer(LOST).await;
                let asked = GLIDES.with_borrow(|glides| glides.asked_at(id));
                let Some(asked) = asked else { return };
                if now().saturating_duration_since(asked) <= LOST {
                    lost = 0;
                    continue;
                }
                lost += 1;
                if lost > 3 {
                    return GLIDES.with_borrow_mut(|glides| glides.end(id));
                }
                let wake = |window: &mut Window, _: &mut App| window.on_next_frame(|_, _| ());
                if cx.update(wake).is_err() {
                    // The window was closed.
                    return GLIDES.with_borrow_mut(|glides| {
                        glides.end(id);
                        glides.asked.retain(|(window, _)| *window != id);
                    });
                }
            }
        })
        .detach();
}

impl Glides {
    fn asked_at(&self, window: WindowId) -> Option<Instant> {
        let asked = self.asked.iter().find(|(id, _)| *id == window);
        asked.map(|(_, at)| *at)
    }

    fn end(&mut self, window: WindowId) {
        self.gliding.retain(|glide| glide.window != window);
        self.last = None;
    }

    /// Whether a step has to be asked for, as none is on its way.
    fn ask(&mut self, window: WindowId, now: Instant) -> bool {
        let first = self.asked_at(window).is_none();
        if first {
            self.asked.push((window, now));
        }
        first
    }
}

/// One frame of everything that glides in this window.
fn step(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let now = self::now();
    let scale = window.scale_factor();
    let gliding = GLIDES.with_borrow_mut(|glides| {
        glides.asked.retain(|(window, _)| *window != id);
        std::mem::take(&mut glides.gliding)
    });
    let mut going = Vec::new();
    for mut glide in gliding {
        if glide.window != id {
            going.push(glide);
            continue;
        }
        // Something else has moved it: a jump, the scroll bar, another chat.
        if glide.target.mark() != glide.mark {
            continue;
        }
        let seconds = now.saturating_duration_since(glide.at).as_secs_f64() + glide.ahead;
        (glide.at, glide.ahead) = (now, 0.);
        let room = glide.target.room();
        let advance = |axis: &mut Axis, back: Pixels, on: Pixels| {
            let by = axis.step(seconds.min(LONGEST_FRAME), scale, on);
            let within = by.clamp(-on, back);
            if within != by {
                *axis = Axis::default();
            }
            // Rounding may leave less than a pixel to an end, and a list that
            // is not quite at its end does not follow what is new. A pixel too
            // much is cut off by the target.
            if !axis.rests() {
                within
            } else if on + within < px(1.) {
                -on - px(1.)
            } else if back - within < px(1.) {
                back + px(1.)
            } else {
                within
            }
        };
        let by = point(
            advance(&mut glide.x, room.back.x, room.on.x),
            advance(&mut glide.y, room.back.y, room.on.y),
        );
        if by != Point::default() {
            glide.target.scroll_by(by, window, cx);
            glide.mark = glide.target.mark();
        }
        if !(glide.x.rests() && glide.y.rests()) {
            going.push(glide);
        }
    }
    let more = going.iter().any(|glide| glide.window == id);
    let ask = GLIDES.with_borrow_mut(|glides| {
        glides.gliding.append(&mut going);
        more && glides.ask(id, now)
    });
    if ask {
        window.on_next_frame(step);
    }
}

#[cfg(test)]
mod tests;
