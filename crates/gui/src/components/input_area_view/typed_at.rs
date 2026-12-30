//! Small panels that open above the word being typed.
use super::*;

/// Where the message box was last drawn.
#[derive(Clone, Default)]
pub(super) struct BoxPlace(Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>);

impl BoxPlace {
    /// Part of the message box, for as long as there is one.
    pub(super) fn measure(&self) -> impl IntoElement + use<> {
        let left = self.0.clone();
        gpui::canvas(move |bounds, _, _| left.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .inset_0()
    }
}

impl InputAreaView {
    /// How far into the message box the character at `offset` is drawn.
    fn typed_at(&self, offset: usize, cx: &App) -> Option<gpui::Pixels> {
        let typed = self.input.read(cx).range_to_bounds(&(offset..offset))?;
        let into = typed.left() - self.place.0.get()?.left();
        Some(if gpui::right_to_left() {
            self.place.0.get()?.size.width - into
        } else {
            into
        })
    }

    /// `panel` over the message box, its left edge `inset` before the
    /// character at `offset`, or as far right as it still fits.
    pub(super) fn above_typed(
        &self,
        offset: usize,
        inset: gpui::Pixels,
        panel: impl IntoElement,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let at = self.typed_at(offset, cx);
        // What was just typed is laid out with this frame, and may have gone
        // to the next line.
        let entity = cx.entity();
        cx.defer(move |cx| {
            entity.update(cx, |view, cx| {
                if view.typed_at(offset, cx) != at {
                    cx.notify();
                }
            });
        });
        let before = (at.unwrap_or_default() - inset).max(gpui::px(0.));
        div()
            .absolute()
            .bottom(gpui::relative(1.))
            .left_0()
            .right_0()
            .mb(metrics.space_md())
            .flex()
            .items_end()
            // Gives way when the panel would not fit beside it.
            .child(div().w(before).min_w_0().flex_shrink_1())
            .child(div().flex_none().max_w_full().child(panel))
    }

    /// The key that takes the chosen one.
    pub(super) fn tab_key(metrics: Metrics, cx: &App) -> gpui::Div {
        div()
            .flex_none()
            .px(metrics.space_md())
            .py(metrics.space_xxs())
            .rounded(metrics.radius_sm())
            .bg(cx.theme().foreground.opacity(0.1))
            .text_size(metrics.text_small())
            .text_color(cx.theme().muted_foreground)
            .child("Tab")
    }
}
