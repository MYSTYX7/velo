//! Invite links that arrive from the operating system.
//!
//! Two doors, one queue: a desktop launch carries its link in its
//! arguments (Windows protocol command, Linux `%u`), and macOS delivers
//! one to a running app as an Apple Event instead. Both land here, and
//! the app drains the queue through the same prompt a clicked link
//! opens. Only text the shared parser accepts is ever queued.

use std::sync::Mutex;

// Only one prompt can be displayed. Keep the last parsed code and discard URL parameters.
static QUEUED: Mutex<Option<velo_core::WhatsAppInvite>> = Mutex::new(None);
static READY: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// The first command-line argument that is a WhatsApp invite link.
pub fn startup_link() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|arg| velo_core::parse_whatsapp_invite(arg).is_some())
}

/// Queue `url` for the prompt when it parses as a WhatsApp invite.
pub fn queue(url: &str) {
    if let Some(invite) = velo_core::parse_whatsapp_invite(url)
        && let Ok(mut queued) = QUEUED.lock()
    {
        *queued = Some(invite);
        READY.notify_one();
    }
}

pub async fn next_invite() -> velo_core::WhatsAppInvite {
    loop {
        READY.notified().await;
        if let Some(invite) = QUEUED.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return invite;
        }
    }
}

/// Receive `whatsapp://` links sent to the running app, where the
/// platform delivers them that way (macOS Apple Events). Everywhere
/// else a link arrives as a launch argument instead, and takes the
/// startup path.
pub fn install_url_handler() {
    imp::install_url_handler();
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::AllocAnyThread as _;
    use objc2::define_class;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::sel;
    use objc2_foundation::{NSAppleEventManager, NSString};

    use super::queue;

    /// 'GURL': the event class and event ID.
    const GET_URL: u32 = u32::from_be_bytes(*b"GURL");

    define_class!(
        #[unsafe(super(NSObject))]
        struct VeloUrlHandler;

        impl VeloUrlHandler {
            #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
            fn handle_get_url(&self, event: &AnyObject, _reply: &AnyObject) {
                // The direct object uses keyDirectObject. Both Cocoa lookups can return nil.
                let descriptor: Option<Retained<AnyObject>> =
                    unsafe { msg_send![event, paramDescriptorForKeyword: u32::from_be_bytes(*b"----")] };
                let Some(descriptor) = descriptor else { return };
                let text: Option<Retained<NSString>> = unsafe { msg_send![&*descriptor, stringValue] };
                if let Some(text) = text { queue(&text.to_string()); }
            }
        }
    );

    pub(super) fn install_url_handler() {
        static HANDLER: std::sync::OnceLock<objc2::rc::Retained<VeloUrlHandler>> =
            std::sync::OnceLock::new();
        let handler = HANDLER.get_or_init(|| -> objc2::rc::Retained<VeloUrlHandler> {
            // SAFETY: `VeloUrlHandler` inherits `NSObject` and has no ivars,
            // so the inherited `init` returns a valid instance of `Self`.
            unsafe { msg_send![VeloUrlHandler::alloc(), init] }
        });
        let manager = NSAppleEventManager::sharedAppleEventManager();
        let handler_ref: &AnyObject = (&**handler).as_ref();
        let selector = sel!(handleGetURLEvent:withReplyEvent:);
        unsafe {
            let _: () = msg_send![
                &*manager,
                setEventHandler: handler_ref,
                andSelector: selector,
                forEventClass: GET_URL,
                andEventID: GET_URL
            ];
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub(super) fn install_url_handler() {}
}

#[test]
fn startup_keeps_the_last_valid_invite_before_a_window_exists() {
    queue("whatsapp://chat?code=Earlier");
    queue("whatsapp://channel/Test?ignored=1");
    queue("whatsapp://chat.invalid?code=Bad");
    let mut next = Box::pin(next_invite());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert_eq!(
        next.as_mut().poll(&mut cx),
        std::task::Poll::Ready(velo_core::WhatsAppInvite::Channel("Test".into()))
    );
}
