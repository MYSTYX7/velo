# Velo changes to gpui-fast-d3d11

Based on Longbridge's Apache-2.0 release 0.1.25 from crates.io, SHA-256
`82bafa37c5c8b160b36bb65a8ac33faf623461cb2bf68f4cd637ae0536236ca3`.
The root lockfile governs the build. The original license is in LICENSE.

Version 0.1.25 moves the Direct3D renderer out of the Windows platform
crate. Its optional `prism` feature keeps Velo's backdrop sampling in the
renderer that owns the target.

- `src/prism.rs` records gradient brushes on the UI thread. Equal brushes
  share an effect. One scratch texture per renderer is limited to 8 MiB.
- `src/fast/frame.rs` splits ordinary quad batches at registered brushes.
  Rounded clips inherit the frame target. Layer tiles use the gradient.
  Copying preserves the depth view. Slot 14 is unbound after each draw.
  Scratch is cleared at frame end and
  released on device changes.
- `src/shaders.hlsl` samples the scene only when the scratch texture is bound.
  `src/fast/rounded_clip_shader_build.rs` enables the same shader in debug and
  release builds. Check slot assignments, rounded clips, device reset and
  replay when updating the renderer.
