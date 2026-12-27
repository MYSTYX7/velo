use std::cell::Cell;

use gpui::{
    Context, Entity, InteractiveElement as _, ListAlignment, ParentElement as _, Render,
    ScrollDelta, ScrollHandle, StatefulInteractiveElement as _, TestAppContext, VisualTestContext,
    div, list,
};

use super::*;

thread_local! {
    static CLOCK: Cell<Option<(Instant, Duration)>> = const { Cell::new(None) };
}

/// The real time, until [`wait`] is first called: from then on only that moves
/// it. The review window is a test too, and has to go by the real one.
pub(super) fn now() -> Instant {
    CLOCK
        .get()
        .map_or_else(Instant::now, |(start, passed)| start + passed)
}

fn wait(seconds: f64) {
    let (start, passed) = CLOCK
        .get()
        .unwrap_or_else(|| (Instant::now(), Duration::ZERO));
    CLOCK.set(Some((start, passed + Duration::from_secs_f64(seconds))));
}

/// Where a spring is after `seconds` at this many frames in each.
fn after(mut spring: Spring, seconds: f64, rate: f64) -> f64 {
    let frames = (seconds * rate).round() as usize;
    (0..frames).map(|_| spring.step(1. / rate)).sum()
}

const NOTCH: f64 = 90.;

fn notch() -> Spring {
    let mut spring = Spring::default();
    spring.push(NOTCH);
    spring
}

#[test]
fn a_notch_is_done_in_time_and_never_goes_past() {
    let mut spring = notch();
    let (mut way, mut last) = (0., 0.);
    for frame in 1..=240 {
        way += spring.step(1. / 240.);
        assert!(way >= last && way <= NOTCH, "{way} after {last}");
        last = way;
        let ms = frame as f64 / 0.24;
        if ms <= 150. {
            assert!(way < NOTCH * 0.95, "{way} at {ms}");
        }
        if ms >= 180. {
            assert!(way > NOTCH * 0.95, "{way} at {ms}");
        }
    }
}

#[test]
fn every_screen_shows_the_same_place() {
    for seconds in [0.05, 0.1, 0.2] {
        let exact = notch().step(seconds);
        for rate in [60., 100., 240.] {
            let way = after(notch(), seconds, rate);
            assert!((way - exact).abs() < 1e-9, "{way} at {rate} Hz");
        }
    }
    // One late frame among others.
    let mut spring = notch();
    let way = spring.step(0.004) + spring.step(0.071) + spring.step(0.025);
    assert!((way - notch().step(0.1)).abs() < 1e-9);
}

#[test]
fn a_row_of_notches_is_one_movement() {
    let mut spring = notch();
    let (mut way, mut speeds) = (0., Vec::new());
    for frame in 0..240 {
        if frame % 12 == 0 && (12..=120).contains(&frame) {
            let before = spring.speed;
            spring.push(NOTCH);
            assert_eq!(spring.speed, before, "a notch does not change the speed");
        }
        way += spring.step(1. / 240.);
        speeds.push(spring.speed);
    }
    assert!((way - 11. * NOTCH).abs() < 0.1, "nothing is lost: {way}");
    // Once under way, at 20 notches a second, it hardly pulses. An
    // exponential that starts anew at each one falls to a third in between.
    let even = &speeds[72..120];
    let most = even.iter().copied().fold(0., f64::max);
    let least = even.iter().copied().fold(f64::MAX, f64::min);
    assert!(least > most * 0.75, "{least} to {most}");
}

#[test]
fn turning_back_brakes_and_drops_the_old_way() {
    let mut spring = notch();
    spring.push(NOTCH);
    spring.step(0.06);
    let speed = spring.speed;
    spring.push(-NOTCH);
    assert_eq!((spring.left, spring.speed), (-NOTCH, speed));
    let (mut way, mut most) = (0., 0f64);
    for frame in 1..=240 {
        way += spring.step(1. / 240.);
        most = most.max(way);
        if frame == 6 {
            assert!(spring.speed < 0., "on its way back within 25 ms");
        }
    }
    assert!(most < 25. && (way + NOTCH).abs() < 0.1, "{most} then {way}");
}

#[test]
fn whole_pixels_lose_nothing() {
    for scale in [1., 1.25, 1.5, 2.] {
        let mut axis = Axis::default();
        let far = px(f32::INFINITY);
        axis.push(90., far, far);
        let mut way = 0.;
        while !axis.rests() {
            let by = f32::from(axis.step(1. / 240., scale, far));
            let pixels = by * scale;
            assert!((pixels - pixels.round()).abs() < 1e-3, "{by} at {scale}");
            assert!(by >= 0.);
            way += by;
        }
        assert!((way - 90.).abs() <= 0.5 / scale, "{way} at {scale}");
    }
}

#[test]
fn a_notch_is_as_long_as_the_system_says() {
    let page = px(600.);
    assert_eq!(distance(3., page), 90.);
    assert_eq!(distance(-1., page), -30.);
    assert_eq!(distance(100., page), 540.);
    // "One screen at a time" is sent as the largest number there is.
    assert_eq!(distance(-(u32::MAX as f32), page), -540.);
}

const ROW: f32 = 50.;

/// A list on the left and two areas on the right, one inside the other.
struct Areas {
    list: ListState,
    outer: ScrollHandle,
    inner: ScrollHandle,
    covered: bool,
    /// Of the rows in the list.
    tall: f32,
    cover: ScrollHandle,
}

impl Render for Areas {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tall = self.tall;
        let rows = |count: usize| (0..count).map(|_| div().h(px(ROW)).flex_shrink_0().w_full());
        div()
            .size_full()
            .relative()
            .flex()
            .child(ends_on_click())
            .child(
                list(self.list.clone(), move |_, _, _| {
                    div().h(px(tall)).w_full().into_any_element()
                })
                .w(px(200.))
                .h_full(),
            )
            .child(
                div()
                    .id("outer")
                    .w(px(200.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.outer)
                    .child(
                        div()
                            .id("inner")
                            .h(px(200.))
                            .flex_shrink_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.inner)
                            .children(rows(6)),
                    )
                    .children(rows(40)),
            )
            .children(self.covered.then(|| {
                div()
                    .id("cover")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .overflow_y_scroll()
                    .track_scroll(&self.cover)
                    .children(rows(40))
            }))
    }
}

struct Page {
    cx: VisualTestContext,
    areas: Entity<Areas>,
}

const LIST: Point<Pixels> = point(px(100.), px(100.));
const INNER: Point<Pixels> = point(px(300.), px(100.));
const OUTER: Point<Pixels> = point(px(300.), px(300.));

fn open(cx: &mut TestAppContext) -> Page {
    wait(0.);
    cx.update(install);
    let mut areas = None;
    let window = cx.open_window(gpui::size(px(400.), px(400.)), |_, cx| {
        areas = Some(cx.entity());
        Areas {
            list: ListState::new(100, ListAlignment::Bottom, px(200.)),
            outer: ScrollHandle::new(),
            inner: ScrollHandle::new(),
            covered: false,
            tall: ROW,
            cover: ScrollHandle::new(),
        }
    });
    let mut page = Page {
        cx: VisualTestContext::from_window(window.into(), cx),
        areas: areas.unwrap(),
    };
    page.draw();
    page
}

impl Page {
    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn turn(&mut self, at: Point<Pixels>, lines: f32) {
        self.send(at, ScrollDelta::Lines(point(0., lines)));
    }

    fn send(&mut self, position: Point<Pixels>, delta: ScrollDelta) {
        self.cx.simulate_event(ScrollEvent {
            position,
            delta,
            ..Default::default()
        });
    }

    /// The next frame. Whether anything asked for it.
    fn frame(&mut self) -> bool {
        wait(1. / 240.);
        let asked = self
            .cx
            .update(|window, cx| window.simulate_next_frame(cx) > 0);
        self.draw();
        asked
    }

    fn settle(&mut self) {
        for _ in 0..240 {
            if !self.frame() {
                return;
            }
        }
        panic!("it never comes to rest");
    }

    /// How far the list is from its end.
    fn list(&mut self) -> f32 {
        self.cx.read(|cx| {
            let list = &self.areas.read(cx).list;
            let top = list.logical_scroll_top();
            if top.item_ix >= list.item_count() {
                return 0.;
            }
            let below = (list.item_count() - top.item_ix) as f32 * ROW;
            below - f32::from(top.offset_in_item) - 400.
        })
    }

    fn area(&mut self, pick: impl Fn(&Areas) -> &ScrollHandle) -> f32 {
        self.cx
            .read(|cx| -f32::from(pick(self.areas.read(cx)).offset().y))
    }

    fn change(&mut self, change: impl FnOnce(&mut Areas)) {
        self.areas.update(&mut self.cx, |areas, cx| {
            change(areas);
            cx.notify();
        });
        self.draw();
    }
}

#[gpui::test]
fn a_notch_shows_on_the_next_frame_and_ends_where_it_leads(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.turn(LIST, 3.);
    assert_eq!(page.list(), 0.);
    page.frame();
    assert!(page.list() > 0., "the very next frame");
    page.settle();
    assert_eq!(page.list(), 90.);
    // At rest nothing asks for a frame.
    assert!(!page.frame());

    page.turn(OUTER, -3.);
    page.settle();
    assert_eq!(page.area(|areas| &areas.outer), 90.);
}

#[gpui::test]
fn the_rest_is_dropped_at_an_end(cx: &mut TestAppContext) {
    let mut page = open(cx);
    for _ in 0..3 {
        page.turn(LIST, 3.);
    }
    page.settle();
    assert_eq!(page.list(), 270.);
    for _ in 0..12 {
        page.turn(LIST, -3.);
    }
    page.settle();
    assert_eq!(page.list(), 0.);
    // Nothing was saved up for the way back.
    page.turn(LIST, 3.);
    page.settle();
    assert_eq!(page.list(), 90.);
}

#[gpui::test]
fn a_glide_stays_with_its_area(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.turn(OUTER, -3.);
    page.frame();
    // Something opens under the pointer, and the pointer goes elsewhere.
    page.change(|areas| areas.covered = true);
    page.cx
        .simulate_mouse_move(LIST, None, gpui::Modifiers::default());
    page.settle();
    assert_eq!(page.area(|areas| &areas.cover), 0.);
    assert_eq!(page.list(), 0.);
    assert_eq!(page.area(|areas| &areas.outer), 90.);
}

#[gpui::test]
fn an_area_inside_another_keeps_the_wheel_at_its_end(cx: &mut TestAppContext) {
    let mut page = open(cx);
    for _ in 0..4 {
        page.turn(INNER, -3.);
        page.frame();
    }
    page.settle();
    assert_eq!(page.area(|areas| &areas.inner), 100.);
    page.turn(INNER, -3.);
    page.settle();
    assert_eq!(page.area(|areas| &areas.outer), 0.);
    // After a pause the wheel is for what is around it.
    wait(1.);
    page.turn(INNER, -3.);
    page.settle();
    assert_eq!(page.area(|areas| &areas.outer), 90.);
}

#[gpui::test]
fn anything_else_that_moves_it_ends_the_glide(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.turn(LIST, 9.);
    page.frame();
    page.change(|areas| {
        areas.list.scroll_to(gpui::ListOffset {
            item_ix: 20,
            offset_in_item: px(0.),
        })
    });
    let jumped = page.list();
    page.settle();
    assert_eq!(page.list(), jumped);

    page.turn(OUTER, -9.);
    page.frame();
    page.change(|areas| areas.outer.set_offset(point(px(0.), px(-700.))));
    page.settle();
    assert_eq!(page.area(|areas| &areas.outer), 700.);

    page.turn(OUTER, -9.);
    page.frame();
    let before = page.area(|areas| &areas.outer);
    page.cx.simulate_click(OUTER, gpui::Modifiers::default());
    page.settle();
    assert_eq!(page.area(|areas| &areas.outer), before);
}

#[gpui::test]
fn rows_that_come_and_go_do_not_disturb_it(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.turn(LIST, 9.);
    for _ in 0..6 {
        page.frame();
    }
    // Older messages above, a new one below.
    page.change(|areas| areas.list.splice(0..0, 30));
    let before = page.list();
    page.change(|areas| areas.list.splice(130..130, 1));
    assert_eq!(page.list(), before + ROW);
    page.settle();
    assert_eq!(page.list(), 270. + ROW);

    // On its way to the end it goes to the new end.
    page.turn(LIST, -60.);
    page.frame();
    page.change(|areas| areas.list.splice(131..131, 1));
    page.settle();
    assert_eq!(page.list(), 0.);
}

#[gpui::test]
fn a_touchpad_goes_through_untouched(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.send(LIST, ScrollDelta::Pixels(point(px(0.), px(17.))));
    page.draw();
    assert_eq!(page.list(), 17.);
    assert!(!page.frame());
}

#[gpui::test]
fn reduced_motion_is_as_before(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.cx.update(|_, cx| cx.set_reduce_motion(true));
    page.turn(LIST, 3.);
    page.draw();
    assert_eq!(page.list(), 60.);
    assert!(!page.frame());
}

#[gpui::test]
fn a_page_key_glides_too(cx: &mut TestAppContext) {
    let mut page = open(cx);
    let areas = page.areas.clone();
    page.cx.update(|window, cx| {
        let list = areas.read(cx).list.clone();
        super::page(&list, px(-400.), areas.entity_id(), window, cx);
    });
    assert_eq!(page.list(), 0.);
    let mut frames = 0;
    while page.frame() {
        frames += 1;
    }
    assert!(frames < 84, "{frames} frames are more than 350 ms");
    assert_eq!(page.list(), 400.);
}

#[gpui::test]
fn a_lost_frame_is_asked_for_again(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.turn(LIST, 3.);
    // The frame does not come, and no notch either.
    wait(0.2);
    page.cx.executor().advance_clock(LOST);
    page.cx.run_until_parked();
    let waiting = page.cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(waiting, 2, "the step, and what woke the window up for it");
    page.settle();
    assert_eq!(page.list(), 90.);
    // Nothing goes on watching once it is over.
    page.cx.executor().advance_clock(LOST);
    page.cx.run_until_parked();
    assert!(!page.frame());
}

#[gpui::test]
fn a_minimized_window_is_left_alone(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.turn(LIST, 3.);
    let later = |page: &mut Page| {
        wait(0.2);
        page.cx.executor().advance_clock(LOST);
        page.cx.run_until_parked();
    };
    for _ in 0..10 {
        later(&mut page);
    }
    let waiting = page.cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(waiting, 4, "the step, and three times what asked for it");
    page.draw();
    assert_eq!(page.list(), 0.);
    // The wheel is as good as before once the window is back.
    page.turn(LIST, 3.);
    page.settle();
    assert_eq!(page.list(), 90.);
}

#[gpui::test]
fn the_end_is_reached_exactly_and_followed_again(cx: &mut TestAppContext) {
    let mut page = open(cx);
    // The farthest place is between two pixels.
    page.change(|areas| {
        areas.tall = 50.3;
        areas.list.reset(100);
    });
    let at_end = |page: &mut Page| {
        page.cx.read(|cx| {
            let list = &page.areas.read(cx).list;
            list.logical_scroll_top().item_ix == list.item_count()
        })
    };
    assert!(at_end(&mut page));
    for lines in [3., 3., 3.] {
        page.turn(LIST, lines);
        page.settle();
    }
    assert!(!at_end(&mut page));
    for lines in [-3., -3., -3.] {
        page.turn(LIST, lines);
        page.settle();
    }
    assert!(at_end(&mut page));
}
