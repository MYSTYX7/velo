//! The stack of transient lines, drawn over whatever is up.
//!
//! Bottom-trailing rather than centred: a notice is not a dialog and must not
//! read as one, and the bottom corner is where the eye goes last, which is
//! right for something that resolves itself. It sits above every screen
//! because the root draws it, and it takes no keyboard for the same reason it
//! takes no decision.
//!
//! Nothing here is dismissed automatically by the reader's attention, only by
//! the clock or by a click. The whole surface is the dismiss target; the cross
//! in its corner is what says so.

use gpui::{
    App, InteractiveElement as _, IntoElement, ParentElement, StatefulInteractiveElement as _,
    Styled, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _};

use crate::app::notices::{Notice, Tone};
use crate::theme::ActiveProductTheme as _;

/// Draw the notices, newest at the bottom. Where the stack stands is the
/// root's to say: it knows what is under it.
///
/// Takes what to do on dismissal rather than an entity, so the caller keeps
/// the listener and this stays a plain render helper like everything else in
/// here.
pub fn render_notices<F: Fn(u64, &mut App) + Clone + 'static>(
    notices: &[Notice],
    on_dismiss: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let metrics = cx.product().metrics;
    let theme = cx.theme();

    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(metrics.space_sm())
        .children(notices.iter().map(|notice| {
            // Only the mark takes the colour. A whole card in red shouted
            // louder than a sentence that leaves by itself is worth.
            let (mark, ink) = match notice.tone {
                Tone::Problem => (IconName::TriangleAlert, theme.danger),
                Tone::Info => (IconName::Info, theme.muted_foreground),
            };
            let id = notice.id;
            let dismiss = on_dismiss.clone();
            let close = on_dismiss.clone();
            let rise = metrics.space_lg();
            // One line of text, so the mark and the cross stay level with the
            // first line when the sentence wraps.
            let line_height = metrics.text_secondary() * 1.5;
            let line = div()
                // Keyed by the notice's own id: gpui tracks interaction state
                // per id, and reusing one across notices would carry a hover
                // from a line that has already gone.
                .id(("notice", id as usize))
                .debug_selector(|| "notice".into())
                .flex()
                .items_start()
                .gap(metrics.space_md())
                // A line is read left to right and this one is short, so the
                // box is sized to the text rather than to the window, with a
                // ceiling so a long message wraps instead of spanning it.
                .max_w(metrics.notice_width())
                .px(metrics.space_lg())
                .py(metrics.space_md())
                .rounded(metrics.radius_lg())
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .text_size(metrics.text_secondary())
                .line_height(line_height)
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .shadow_md()
                .on_click(move |_, _, cx| dismiss(id, cx))
                .child(
                    div()
                        .flex_shrink_0()
                        .h(line_height)
                        .flex()
                        .items_center()
                        .child(Icon::new(mark).size(metrics.icon_small()).text_color(ink)),
                )
                // Its own box, free to shrink: bare text in a row keeps to
                // one line and runs out of the card.
                .child(div().flex_1().min_w_0().child(notice.text.clone()))
                .child(
                    Button::new(("notice-close", id as usize))
                        .icon(IconName::Close)
                        .ghost()
                        .xsmall()
                        .size(line_height)
                        .flex_shrink_0()
                        .tab_stop(false)
                        .accessibility_label(crate::tr!(Close))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            close(id, cx);
                        }),
                );
            // Keyed by the notice, so each rises once when it is raised and
            // the ones already showing stay put as another joins them.
            crate::motion::rise_in(line, ("notice-in", id as usize), rise)
        }))
}
