//! Velo's own drawings, for the few screens with room for one.
//!
//! All of them are built from the same parts, the bubble of the logo, thin
//! arcs and round ends, in one ink of several strengths. So one file is right
//! in every theme: the ink is the theme's accent.

use gpui::{IntoElement, ParentElement as _, Pixels, Styled as _, div, svg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Artwork {
    /// Velo's mark at the middle of what turns around it.
    Engine,
    /// Two people talking.
    Talk,
    /// A status and the ring around it.
    Status,
    /// A heart with a pulse.
    Support,
}

impl Artwork {
    #[cfg(test)]
    const ALL: [Self; 4] = [Self::Engine, Self::Talk, Self::Status, Self::Support];

    fn path(self) -> &'static str {
        match self {
            Self::Engine => "icons/art/engine.svg",
            Self::Talk => "icons/art/talk.svg",
            Self::Status => "icons/art/status.svg",
            Self::Support => "icons/art/support.svg",
        }
    }

    /// The drawing, `height` tall. It says nothing to a screen reader: the
    /// words beside it do.
    pub fn render(self, height: Pixels, ink: gpui::Hsla) -> impl IntoElement {
        div()
            .flex_none()
            .w(height * 1.6)
            .h(height)
            .child(svg().path(self.path()).size_full().text_color(ink))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource as _;

    #[test]
    fn every_drawing_is_embedded_and_small() {
        for art in Artwork::ALL {
            let file = crate::assets::Assets
                .load(art.path())
                .expect("the asset loads")
                .unwrap_or_else(|| panic!("{art:?} is not embedded"));
            assert!(file.len() < 4096, "{art:?}: {} bytes", file.len());
        }
    }
}
