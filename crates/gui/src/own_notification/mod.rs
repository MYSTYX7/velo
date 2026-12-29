//! Notifications Velo draws itself on Windows, while its window is running.
//!
//! One card for a chat with its last messages, a field to answer in and the
//! quick reactions, in the corner of the main screen. Whatever Windows says
//! about notifications holds for it too: when they are off for Velo, or the
//! person asked for quiet, the message goes to Windows as before, which files
//! it or drops it. With no window running the background service still posts
//! Windows' own.

mod cards;
mod desktop;
mod stack;

use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Global, WeakEntity, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowId, WindowKind, WindowOptions,
    px, size,
};

use crate::app::WhatsAppApp;
pub(crate) use cards::Cards;
use cards::Shadows;
pub use cards::{Call, FACE_PIXELS, PHOTO_SHAPE, POSTER_PIXELS};
pub use stack::{Message, Person, Photo, Words};

/// Velo's own window, and what is in it.
#[derive(Clone)]
struct Home {
    app: WeakEntity<WhatsAppApp>,
    window: AnyWindowHandle,
}

impl Home {
    /// Bring Velo forward with this chat, as a click on Windows' own does.
    fn open(&self, chat: &str, cx: &mut App) {
        self.forward(cx, |app, window, cx| {
            app.open_notified_chat(chat, window, cx);
        });
    }

    fn forward(
        &self,
        cx: &mut App,
        act: impl FnOnce(&mut WhatsAppApp, &mut Window, &mut Context<WhatsAppApp>),
    ) {
        let _ = self.window.update(cx, |_, window, cx| {
            cx.activate(true);
            window.activate_window();
            let _ = self.app.update(cx, |app, cx| act(app, window, cx));
        });
    }
}

struct Notifications {
    home: Home,
    open: Option<(WindowHandle<Cards>, WindowHandle<Shadows>)>,
    /// Counts the accounts that went away. A card still on its way belongs to
    /// the one it was made for: shown after a switch, its answer would go out
    /// from the next account.
    departures: u64,
}

impl Global for Notifications {}

/// Remember which window the notifications belong to. Theirs are made with
/// the first one, and close with it.
pub fn start(app: WeakEntity<WhatsAppApp>, window: AnyWindowHandle, cx: &mut App) {
    cx.set_global(Notifications {
        home: Home { app, window },
        open: None,
        departures: 0,
    });
    cx.on_window_closed(move |cx, id| {
        if id == window.window_id()
            && let Some((cards, shadows)) = cx.global_mut::<Notifications>().open.take()
        {
            desktop::let_go();
            let _ = cards.update(cx, |_, window, _| window.remove_window());
            let _ = shadows.update(cx, |_, window, _| window.remove_window());
        }
    })
    .detach();
}

/// Show `message`, soon. `false` when it is for Windows to show, or to keep
/// quiet about.
pub fn show(message: Message, cx: &mut App) -> bool {
    if !crate::labs::tries(crate::labs::Trial::OwnNotifications)
        || !cx.has_global::<Notifications>()
        || !velo_platform::windows_desktop::may_show_own()
    {
        return false;
    }
    // Outside of whatever update this is called from: making a window makes
    // Windows call straight back into it.
    let departures = cx.global::<Notifications>().departures;
    cx.spawn(async move |cx| {
        if cx.update(|cx| cx.global::<Notifications>().departures) != departures {
            return;
        }
        if let Err(error) = receive(message, cx) {
            log::error!("could not show a notification: {error}");
        }
    })
    .detach();
    true
}

/// Show that somebody is calling, soon. `false` when that is for Windows to
/// say.
pub fn ring(call: Call, cx: &App) -> bool {
    if !crate::labs::tries(crate::labs::Trial::OwnNotifications)
        || !cx.has_global::<Notifications>()
        || !velo_platform::windows_desktop::may_show_own()
    {
        return false;
    }
    cx.spawn(async move |cx| {
        let shown = here(cx)
            .and_then(|cards| cards.update(cx, |cards, window, cx| cards.ring(call, window, cx)));
        if let Err(error) = shown {
            log::error!("could not show a call: {error}");
        }
    })
    .detach();
    true
}

/// Change the card of a call, once everything asked before has been done.
fn about_call(cx: &App, act: impl FnOnce(&mut Cards, &mut Window, &mut Context<Cards>) + 'static) {
    if !cx.has_global::<Notifications>() {
        return;
    }
    cx.spawn(async move |cx| {
        if let Some((cards, _)) = cx.update(|cx| cx.global::<Notifications>().open) {
            let _ = cards.update(cx, act);
        }
    })
    .detach();
}

/// The call is over, or somebody has answered it.
pub fn over(id: &str, cx: &App) {
    let id = id.to_owned();
    about_call(cx, move |cards, window, cx| cards.over(&id, window, cx));
}

/// The ringtone of the call has just started.
pub fn in_time(id: &str, cx: &App) {
    let id = id.to_owned();
    about_call(cx, move |cards, _, _| cards.in_time(&id));
}

/// The caller's picture, in the shapes the two cards have.
pub fn pictured(id: &str, face: Photo, poster: Photo, cx: &App) {
    let id = id.to_owned();
    about_call(cx, move |cards, _, cx| {
        cards.pictured(&id, face, poster, cx)
    });
}

/// The sample from Settings, which belongs to no chat.
pub fn show_test(cx: &mut App) -> bool {
    let text = crate::tr!(TestNotificationWorks);
    show(
        Message {
            chat: String::new(),
            title: "Velo".to_owned(),
            group: false,
            words: Words {
                line: text.to_owned(),
                text: text.to_owned(),
                ..Words::default()
            },
        },
        cx,
    )
}

/// Take down everything of an account that is going away.
pub fn clear(cx: &mut App) {
    if !cx.has_global::<Notifications>() {
        return;
    }
    let notifications = cx.global_mut::<Notifications>();
    notifications.departures += 1;
    let open = notifications.open;
    if let Some((cards, _)) = open {
        cx.defer(move |cx| {
            let _ = cards.update(cx, |cards, window, cx| cards.clear(window, cx));
        });
    }
}

/// Whether this is one of the two windows here, which nothing may raise.
pub fn owns(id: WindowId, cx: &App) -> bool {
    cx.try_global::<Notifications>()
        .and_then(|notifications| notifications.open)
        .is_some_and(|(cards, shadows)| id == cards.window_id() || id == shadows.window_id())
}

/// The cards on a plain ground in an ordinary window, for pictures.
#[cfg(test)]
pub(crate) fn review(
    app: &gpui::Entity<WhatsAppApp>,
    messages: Vec<Message>,
    calls: Vec<Call>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<Cards> {
    let home = Home {
        app: app.downgrade(),
        window: window.window_handle(),
    };
    let shadows = cx.new(|_| Shadows::default());
    let cards = cx.new(|cx| Cards::new(home, shadows, window, cx));
    cards.update(cx, |cards, cx| {
        for message in messages {
            cards.receive(message, window, cx);
        }
        for call in calls {
            cards.ring(call, window, cx);
        }
        cards.stay();
    });
    cards
}

fn receive(message: Message, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let group = message.group;
    let window = here(cx)?;
    let sound = window.update(cx, |cards, window, cx| cards.receive(message, window, cx))?;
    if sound {
        crate::platform::notifications::play_message_chime(group);
    }
    Ok(())
}

/// The window for the cards, made if this is the first one.
fn here(cx: &mut AsyncApp) -> anyhow::Result<WindowHandle<Cards>> {
    let open = cx.update(|cx| {
        desktop::set_width(cards::width(cx));
        cx.global::<Notifications>().open
    });
    match open {
        Some((window, _)) => Ok(window),
        None => make(cx),
    }
}

fn make(cx: &mut AsyncApp) -> anyhow::Result<WindowHandle<Cards>> {
    let (mut under, mut over) = (None, None);
    let cards = cx.update(|cx| -> anyhow::Result<_> {
        let shadow_window = cx.open_window(overlay(cx), |window, cx| {
            under = desktop::handle(window);
            cx.new(|_| Shadows::default())
        })?;
        let shadows = shadow_window.entity(cx)?;
        let home = cx.global::<Notifications>().home.clone();
        let card_window = cx.open_window(overlay(cx), |window: &mut Window, cx| {
            over = desktop::handle(window);
            cx.new(|cx| Cards::new(home, shadows, window, cx))
        })?;
        cx.global_mut::<Notifications>().open = Some((card_window, shadow_window));
        Ok(card_window)
    })?;
    for (hwnd, shadows) in [(under, true), (over, false)] {
        if let Some(hwnd) = hwnd {
            desktop::adopt(hwnd, shadows);
        }
    }
    Ok(cards)
}

fn overlay(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: gpui::point(px(0.), px(0.)),
            size: size(cards::width(cx), px(600.)),
        })),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        // It is never the active window, and still has to move smoothly.
        inactive_frame_interval: None,
        ..Default::default()
    }
}
