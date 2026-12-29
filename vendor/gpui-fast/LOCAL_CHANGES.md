# Velo changes to gpui-fast

Source is the Apache-2.0 crates.io release 0.1.13 from Longbridge. The root
lockfile governs the build. The original license is in LICENSE.

Everything here is about right-to-left text (Arabic, Hebrew, Urdu, Persian):

- src/text_system/bidi.rs wraps a paragraph in reading order, shapes each row
  in the paragraph's direction and joins the rows into one line. Upstream cuts
  the shaped paragraph from left to right, which puts its last words first.
- src/text_system/line_layout.rs calls it for text that holds such letters,
  keeps glyphs in visual order whatever order the shaper answered in, and
  answers caret positions in reading order. Other text takes upstream's path.
- src/text_system/line.rs finds the style of a glyph that comes after a later
  one, and starts a wrapped underline or background where an aligned row starts.
- src/elements/text.rs and src/fast/ remember the alignment, so a click on
  right-aligned text finds the character under the pointer.

Knowing where the rows of a list were painted:

- src/elements/list.rs has `ListState::placed_items`, the rows in the viewport
  with the places the last layout gave them, also while the list rests at its
  end. The sender's picture beside a run of messages is placed by it.

vendor/gpui-fast-windows places each DirectWrite run where DirectWrite says.
When upgrading, run the tests in bidi.rs and Velo's right-to-left tests on
Windows, macOS and Linux.

Smooth scrolling with the wheel:

- src/fast/wheel_turn.rs has `WheelHandler`, a global that is asked what a
  turn of the wheel does, and `ScrollTarget`, the list or element under the
  pointer, which can be moved in later frames. src/elements/div.rs and
  src/elements/list.rs offer a turn in lines to it before they move by it.
  Without a handler nothing changes. The spring is Velo's own.
