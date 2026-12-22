# Vendored crates

## vectorcraft-trace, vectorcraft-geom

From [VectorCraft](https://github.com/storytold/vectorcraft) (the ArtCraft
team), commit `a3b93d585b3458c9296776a32fe6924c748ec3f7` (2026-11-29),
dual-licensed MIT OR Apache-2.0 (license files in each folder).

- `vectorcraft-trace`: Image Trace, used by `src/trace.rs` to turn PNG/JPEG
  logos into stitchable shapes.
- `vectorcraft-geom`: its geometry types.

What differs from upstream:

- The manifests: concrete versions instead of workspace inheritance.
- In `vectorcraft-trace/src`, ZigZag adds `TraceParams::region_width`
  in `params.rs` and calls `smooth::regions` from `pipeline.rs` before
  speck removal. This lets Detail smooth shared colour boundaries at
  sewing scale. The filter defaults to off.
- `vectorcraft-trace/src/raster.rs` decodes and encodes with the `image`
  crate, as ZigZag does everywhere else. Upstream moved to its own
  `craft-image-codecs` (a git dependency on `storytold/craft-libs`, which
  brings in several more decoders). The size limits, the first-frame GIF
  check and the box-filtered downscale there are upstream's; only the
  three functions that call a decoder (`decode`, `decode_to_fit`,
  `encode_png`) and the header probe are ours.
- `vectorcraft-trace/src/opaque.rs` (the outline of an image's opaque
  area; ZigZag doesn't call it, and it needs that codec crate) is left
  out, with its four tests in `src/tests.rs`.
- `vectorcraft-trace/src/logo`: the same shapes, to the last digit, in
  about a third of the time. `field.rs` upsamples a row at a time instead
  of a whole plane at once (its test holds it to the plain version bit for
  bit), `pipeline.rs`, `march.rs`, `palette.rs` and `unmix.rs` share work
  among the cores through `parallel.rs`, and the per-pixel tables use the
  hash in `quick.rs`. Both of those files are ours.
- The trace image-quality harness (`tests/quality`) and the geom property
  tests (`tests/prop_geom.rs`) are left out.

To update: copy `crates/trace/src`, `crates/trace/tests/*.rs` and
`crates/geom/src` from a newer commit, put the changes above back,
and update the hash. Upstream's own tests can be run on the result from a
copy of the two folders outside this workspace (`cargo test --release` in
`vectorcraft-trace`): 376 unit and 11 boundary tests at this commit.

Every piece taken from VectorCraft, vendored or not, is listed in
`UPSTREAM.md` with the upstream file it came from.

## winit

[winit](https://github.com/rust-windowing/winit) 0.30.13 from crates.io,
Apache-2.0 (`winit/LICENSE`). It opens ZigZag's window on every desktop, and
`[patch.crates-io]` in `Cargo.toml` puts this copy in place of the
published one.

It's here for one change. On macOS, winit's window blur calls
`CGSSetWindowBackgroundBlurRadius` and `CGSMainConnectionID`, which are
private to Apple. ZigZag never blurs its window, but the names are in the
binary regardless, and App Review rejects an app for that
([winit 4574](https://github.com/rust-windowing/winit/issues/4574)). What
differs from upstream:

- `src/platform_impl/macos/window_delegate.rs`: `set_blur` does nothing.
- `src/platform_impl/macos/ffi.rs`: the two private functions are gone.
- The examples, tests and docs are left out, and `Cargo.toml` doesn't list
  them or what only they need.

Drop this folder and the patch once egui moves to winit 0.31, which leaves
the private calls out unless its `private-apple-apis` feature is on.
`packaging/macos/check-store.py` fails if they come back.

## Ported pieces

Ported pieces (not vendored) are credited where they live: CIEDE2000 in
`src/formats/mod.rs`, curve fitting and corner cutting in `src/bezier.rs`,
snap targets in `src/studio/snap.rs`, the Distort & Transform effects in
`src/distort.rs`.
