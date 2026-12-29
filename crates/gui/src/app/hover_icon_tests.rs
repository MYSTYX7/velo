//! The two icons beside the message under the pointer, in the window.

use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, VisualTestContext, point, px, size};
use velo_core::MessageStatus;

use super::*;
use crate::theme::Metrics;

const PEER: &str = "peer@example.invalid";

fn draw(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// A chat with one message received and one sent, both drawn.
fn two_messages(cx: &mut gpui::TestAppContext) -> (VisualTestContext, Entity<WhatsAppApp>) {
    let (mut visual, app) = super::body::tests::connected_app_fixture(cx);
    app.update(cx, |app, cx| {
        app.account_jid = Some("999000000001@s.whatsapp.net".into());
        let mut sent = ChatMessage::new_outgoing("out".into(), "Around four".into());
        sent.status = MessageStatus::Read;
        app.find_chat_mut(PEER).unwrap().messages.extend([
            ChatMessage::new_incoming("in".into(), PEER.into(), "Lunch?".into()),
            sent,
        ]);
        app.invalidate_message_cache(PEER, cx);
        cx.notify();
    });
    draw(&mut visual);
    (visual, app)
}

/// The icons of a message, which are only there with the pointer over it.
fn icons_of(visual: &mut VisualTestContext, message: &str) -> Option<Bounds<Pixels>> {
    let row = String::leak(format!("row-{message}"));
    let over = visual.debug_bounds(row).unwrap().center();
    visual.simulate_mouse_move(over, None, Modifiers::default());
    draw(visual);
    draw(visual);
    visual.debug_bounds(String::leak(format!("hover-icons-{message}")))
}

/// The middle of one of the icons, counted from the left.
fn icon_at(icons: Bounds<Pixels>, nth: usize, metrics: Metrics) -> Point<Pixels> {
    let first = icons.left() + metrics.space_xxs() + metrics.hover_target() / 2.0;
    let step = metrics.hover_target() + metrics.space_xxs();
    point(first + step * nth as f32, icons.center().y)
}

fn click(visual: &mut VisualTestContext, at: Point<Pixels>) {
    visual.simulate_mouse_move(at, None, Modifiers::default());
    draw(visual);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    draw(visual);
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    draw(visual);
}

#[gpui::test]
fn the_icons_stand_beside_the_bubble_and_move_nothing(cx: &mut gpui::TestAppContext) {
    let (mut visual, _app) = two_messages(cx);
    let received = visual.debug_bounds("msg-in").unwrap();
    let sent = visual.debug_bounds("msg-out").unwrap();
    assert_eq!(visual.debug_bounds("hover-icons-in"), None);
    let right = icons_of(&mut visual, "in").unwrap();
    assert_eq!(visual.debug_bounds("hover-icons-out"), None);
    let left = icons_of(&mut visual, "out").unwrap();
    assert_eq!(visual.debug_bounds("hover-icons-in"), None);
    assert!(right.left() > received.right());
    assert!(left.right() < sent.left());
    for (icons, bubble) in [(right, received), (left, sent)] {
        let off = icons.center().y - bubble.center().y;
        assert!(off.abs() <= px(1.), "{off:?}");
        assert!(icons.size.height <= bubble.size.height);
    }
    visual.simulate_mouse_move(right.center(), None, Modifiers::default());
    draw(&mut visual);
    assert_eq!(visual.debug_bounds("msg-in"), Some(received));
    assert_eq!(visual.debug_bounds("msg-out"), Some(sent));
}

#[gpui::test]
fn the_quick_reactions_float_and_the_icons_stay_meanwhile(cx: &mut gpui::TestAppContext) {
    let (mut visual, app) = two_messages(cx);
    let metrics = visual.update(|_, cx| cx.product().metrics);
    for (message, other) in [("in", "msg-out"), ("out", "msg-in")] {
        let bubble = String::leak(format!("msg-{message}"));
        let held = String::leak(format!("hover-icons-{message}-held"));
        let before = (visual.debug_bounds(bubble), visual.debug_bounds(other));
        let icons = icons_of(&mut visual, message).unwrap();
        assert!(visual.debug_bounds(held).is_none());

        click(&mut visual, icon_at(icons, 0, metrics));
        app.read_with(cx, |app, _| {
            assert_eq!(app.reaction_picker_for(), Some(message))
        });
        assert_eq!(visual.debug_bounds(held), Some(icons));
        let strip = visual.debug_bounds("quick-reactions").unwrap();
        assert!(!strip.intersects(&icons), "{strip:?} over {icons:?}");
        let now = (visual.debug_bounds(bubble), visual.debug_bounds(other));
        assert_eq!(now, before, "nothing makes room for them");

        // A press anywhere else puts them away.
        click(&mut visual, point(px(2.), px(2.)));
        app.read_with(cx, |app, _| assert_eq!(app.reaction_picker_for(), None));
        assert!(visual.debug_bounds("quick-reactions").is_none());
        assert!(visual.debug_bounds(held).is_none());
    }
}

/// A press outside the reactions closes them, and the click that follows on
/// their own icon must not bring them back.
#[gpui::test]
fn a_second_press_closes_what_the_first_opened(cx: &mut gpui::TestAppContext) {
    let (mut visual, app) = two_messages(cx);
    let metrics = visual.update(|_, cx| cx.product().metrics);
    let icons = icons_of(&mut visual, "in").unwrap();
    for open in [true, false, true, false] {
        click(&mut visual, icon_at(icons, 0, metrics));
        app.read_with(cx, |app, _| {
            assert_eq!(app.reaction_picker_for(), open.then_some("in"));
        });
    }
}

#[gpui::test]
fn the_full_picker_opens_under_the_bubble(cx: &mut gpui::TestAppContext) {
    let (mut visual, app) = two_messages(cx);
    let icons = icons_of(&mut visual, "in").unwrap();
    visual.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_full_reaction_picker("in", window, cx)
        });
    });
    draw(&mut visual);
    assert!(visual.debug_bounds("quick-reactions").is_none());
    // It is wider than the bubble and does not push the icons.
    let held = visual.debug_bounds("hover-icons-in-held").unwrap();
    assert_eq!((held.left(), held.size), (icons.left(), icons.size));
}

#[gpui::test]
fn replying_answers_its_message(cx: &mut gpui::TestAppContext) {
    let (mut visual, app) = two_messages(cx);
    let metrics = visual.update(|_, cx| cx.product().metrics);
    let icons = icons_of(&mut visual, "out").unwrap();
    let reply = icon_at(icons, 1, metrics);
    visual.simulate_mouse_move(reply, None, Modifiers::default());
    draw(&mut visual);
    visual.simulate_click(reply, Modifiers::default());
    visual.run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.reply_to.as_ref().map(|draft| draft.message_id.as_str()),
            Some("out")
        );
    });
}

/// A phone has its own buttons, and choosing messages needs the room.
#[gpui::test]
fn a_phone_and_choosing_messages_have_no_icons(cx: &mut gpui::TestAppContext) {
    let (mut visual, app) = two_messages(cx);
    assert!(icons_of(&mut visual, "in").is_some());
    app.update(cx, |app, cx| app.begin_selection(PEER, "out", cx));
    draw(&mut visual);
    assert_eq!(icons_of(&mut visual, "in"), None);
    app.update(cx, |app, cx| assert!(app.cancel_selection(cx)));
    visual.simulate_resize(size(px(420.), px(840.)));
    draw(&mut visual);
    assert_eq!(icons_of(&mut visual, "in"), None);
}

#[gpui::test]
fn escape_puts_the_quick_reactions_away(cx: &mut gpui::TestAppContext) {
    let (mut visual, app) = two_messages(cx);
    let metrics = visual.update(|_, cx| cx.product().metrics);
    let icons = icons_of(&mut visual, "in").unwrap();
    click(&mut visual, icon_at(icons, 0, metrics));
    visual.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert_eq!(app.reaction_picker_for(), Some("in"));
            app.close_overlay(window, cx);
            assert_eq!(app.reaction_picker_for(), None);
            assert!(app.selected_chat.is_some());
        });
    });
}
