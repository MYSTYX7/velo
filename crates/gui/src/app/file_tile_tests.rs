//! Files drawn as pages, in the window: each tile speaks for its own message.

use gpui::{Bounds, Modifiers, MouseButton, Pixels, VisualTestContext, px};

use super::*;
use velo_core::{MediaContent, fixtures};

const ANA: &str = "111@example.invalid";
const ME: &str = "1@lid";

struct Files {
    cx: VisualTestContext,
    app: Entity<WhatsAppApp>,
}

fn file(ix: usize) -> ChatMessage {
    let mut message = fixtures::message(&format!("f{ix}"), ANA, "");
    message.timestamp = fixtures::at(ix as i64);
    message.media = Some(
        MediaContent::document("application/pdf".into(), Some(format!("Plan {ix}.pdf")))
            .with_page_picture(Some(b"no picture at all".to_vec())),
    );
    message
}

/// A window on a chat with these messages.
fn open(cx: &mut gpui::TestAppContext, messages: Vec<ChatMessage>) -> Files {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::theme::init(cx);
        init_app_bindings(cx);
    });
    let mut app_entity = None;
    let window = cx.open_window(gpui::size(px(1000.), px(900.)), |window, cx| {
        let app = cx.new(|cx| {
            let mut app = WhatsAppApp::new(cx);
            app.app_state = AppState::Connected;
            app.account_lid = Some(ME.into());
            app.destination = Destination::Chats;
            let mut chat = Chat::new(fixtures::PEER.into());
            chat.messages = messages;
            app.chats.push(Arc::new(chat));
            app
        });
        app_entity = Some(app.clone());
        gpui_component::Root::new(app, window, cx)
    });
    let mut files = Files {
        cx: VisualTestContext::from_window(window.into(), cx),
        app: app_entity.unwrap(),
    };
    files.settle();
    files.update(|app, window, cx| {
        app.select_chat(fixtures::PEER.into(), ChatOpen::ToCompose, window, cx);
    });
    files
}

impl Files {
    fn settle(&mut self) {
        for _ in 0..3 {
            self.cx.run_until_parked();
            self.cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        self.cx.run_until_parked();
    }

    fn update<R>(
        &mut self,
        run: impl FnOnce(&mut WhatsAppApp, &mut Window, &mut Context<WhatsAppApp>) -> R,
    ) -> R {
        let app = self.app.clone();
        let answer = self
            .cx
            .update(|window, cx| app.update(cx, |app, cx| run(app, window, cx)));
        self.settle();
        answer
    }

    fn bounds(&mut self, name: String) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(Box::leak(name.into_boxed_str()))
    }

    fn tile(&mut self, ix: usize) -> Bounds<Pixels> {
        self.bounds(format!("file-tile-f{ix}"))
            .unwrap_or_else(|| panic!("no tile {ix}"))
    }

    fn click(&mut self, at: gpui::Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::default());
        self.settle();
    }

    #[cfg(target_os = "linux")]
    fn reactions(&mut self, ix: usize) -> usize {
        self.update(|app, _, _| app.chats[0].messages[ix].reactions.len())
    }
}

#[gpui::test]
fn three_files_stand_in_two_columns_and_the_last_lies_under_them(cx: &mut gpui::TestAppContext) {
    let mut files = open(cx, (0..3).map(file).collect());
    let (a, b, c) = (files.tile(0), files.tile(1), files.tile(2));
    let gap = px(3.);
    assert_eq!(a.top(), b.top());
    assert_eq!(a.size, b.size);
    assert!((b.left() - a.right() - gap).abs() < px(1.), "{a:?} {b:?}");
    assert!((c.top() - a.bottom() - gap).abs() < px(1.), "{a:?} {c:?}");
    assert_eq!(c.left(), a.left());
    assert!((c.right() - b.right()).abs() < px(1.));
    assert!(c.size.height < a.size.height);
}

#[gpui::test]
fn a_block_keeps_its_side_and_its_circle(cx: &mut gpui::TestAppContext) {
    let mut messages: Vec<_> = (0..4).map(file).collect();
    for message in &mut messages[2..] {
        message.is_from_me = true;
    }
    let mut files = open(cx, messages);
    let theirs = files.bounds("row-f0".into()).expect("their row");
    let ours = files.bounds("row-f2".into()).expect("our row");
    let (first, last) = (files.tile(0), files.tile(3));
    assert!((first.left() - theirs.left()).abs() < px(1.));
    assert!((last.right() - ours.right()).abs() < px(1.));

    files.update(|app, _, cx| app.toggle_selection(fixtures::PEER, "f2", cx));
    assert!(files.tile(0).left() > first.left(), "room for the circle");
}

#[gpui::test]
fn a_reaction_and_a_right_click_reach_the_file_they_are_on(cx: &mut gpui::TestAppContext) {
    let mut messages: Vec<_> = (0..3).map(file).collect();
    messages[1]
        .reactions
        .insert("👍".into(), vec![ANA.to_string()]);
    let mut files = open(cx, messages);

    let tile = files.tile(1);
    let chip = files
        .bounds("reaction-chip-f1-0".into())
        .expect("the reaction");
    assert!(tile.contains(&chip.origin) && tile.contains(&chip.bottom_right()));
    assert!(tile.right() - chip.right() < tile.size.width * 0.1);
    // Ours is drawn once a daemon can be asked, and a session that only
    // records exists on Linux alone.
    #[cfg(target_os = "linux")]
    {
        let path =
            std::env::temp_dir().join(format!("velo-file-tiles-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let endpoint = velo_ipc::Endpoint::connect_at(&path).unwrap();
        let (_peer, _) = listener.accept().unwrap();
        files.update(|app, _, _| {
            app.client = Some(crate::session::Session::recording_test_session(endpoint));
        });
        let _ = std::fs::remove_file(&path);
        files.click(chip.center());
        let from = files.update(|app, _, _| app.chats[0].messages[1].reactions["👍"].len());
        assert_eq!(from, 2, "ours is beside Ana's");
        assert_eq!((files.reactions(0), files.reactions(2)), (0, 0));
    }

    for ix in [2, 0, 1] {
        let at = files.tile(ix).center();
        files
            .cx
            .simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        files
            .cx
            .simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        files.settle();
        let open = files.update(|app, window, cx| {
            let id = app
                .message_menu
                .as_ref()
                .map(|menu| menu.message_id.clone());
            app.close_message_menu(window, cx);
            id
        });
        assert_eq!(open.as_deref(), Some(format!("f{ix}").as_str()));
    }
}

#[gpui::test]
fn while_choosing_a_click_takes_one_file_of_a_block(cx: &mut gpui::TestAppContext) {
    let mut files = open(cx, (0..4).map(file).collect());
    files.update(|app, _, cx| app.toggle_selection(fixtures::PEER, "f0", cx));
    let at = files.tile(2).center();
    files.click(at);
    let chosen = files.update(|app, _, _| {
        app.message_selection()
            .iter()
            .map(|(_, id)| id.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(chosen, ["f0", "f2"]);
}

#[gpui::test]
fn a_jump_marks_the_file_and_not_its_block(cx: &mut gpui::TestAppContext) {
    let mut files = open(cx, (0..4).map(file).collect());
    let app = files.app.clone();
    files.cx.update(|window, cx| {
        app.update(cx, |app, cx| app.point_out_message("f3", cx));
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let mark = files.bounds("pointed-out".into()).expect("a mark");
    let tile = files.tile(3);
    assert!((mark.left() - tile.left()).abs() <= px(1.));
    assert!((mark.size.width - tile.size.width).abs() <= px(2.));
}

/// The picture of a page is all there is here, and nothing may hand it out.
#[gpui::test]
fn a_page_picture_is_never_given_out_as_the_file(cx: &mut gpui::TestAppContext) {
    let mut files = open(cx, vec![file(0)]);
    let commands: [fn(&mut WhatsAppApp, &mut Context<WhatsAppApp>); 4] = [
        |app, cx| app.open_file("f0", cx),
        |app, cx| app.download_media("f0", cx),
        |app, cx| app.save_media_as("f0", cx),
        |app, cx| app.copy_current_message("f0", cx),
    ];
    for command in commands {
        files.update(|app, _, cx| command(app, cx));
        files.update(|app, _, cx| {
            assert!(app.file_transfer(fixtures::PEER, "f0", cx).is_none());
            assert!(app.saved_documents.is_empty());
            let media = app.chats[0].messages[0].media.as_ref().unwrap();
            assert!(!media.has_data() && media.page_picture.is_some());
            assert!(cx.read_from_clipboard().is_none());
        });
    }
}
