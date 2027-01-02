Immutable upstream base: crates.io iced_tiny_skia 0.13.0 package.
Original archive SHA-256:
c625d368284fcc43b0b36b176f76eff1abebe7959dd58bd8ce6897d641962a50
Original package VCS: https://github.com/iced-rs/iced, commit
9458967963411b04dd8d41aa06b6349fbeb7a1f6, path tiny_skia.
MIT license declared by the exact upstream package; Iced's upstream project
copyright and MIT text are included in LICENSE, also retained in the existing
iced_graphics patch from this project.

WorldWriter change: SVG composition in src/engine.rs already calculates
physical bounds and rasterizes at that physical size. Do not apply viewport
scale/translation a second time. Rotate the physical pixmap around its
physical center with unit scale. The rotation-only clip test uses conservative
rotated bounds (including integer raster quantization); ordinary unrotated
clipping is unchanged. Raster, text, WGPU and cache internals
remain unchanged. Remove the path patch when moving to upstream Iced with
the equivalent software-renderer correction.

Additional WorldWriter correction: src/lib.rs composes the viewport scale
before the stored logical group transformation for geometry primitives
and text. With Iced's column-vector matrices this scales both the local
point and the logical translation (S * G), instead of leaving the Canvas
origin in logical pixels (G * S). Live and cached groups now use the same
physical-coordinate convention as pre-transformed images/quads. Existing
clip masks, damage, layout and WGPU stay unchanged.

Additional WorldWriter correction: src/raster.rs composes the exact
logical destination translation before source scaling and draws the
pixmap at source origin (0, 0). Truncating the logical origin in source
pixels displaced magnified rasters into neighboring labels and shifted
map backgrounds. Existing rotation/DPI transform, clip masks, filtering,
opacity, source pixels and cache semantics are preserved. WGPU's raster
path already uses the destination bounds; it is unchanged.
