# Development

## Build

To try a change in the studio, quit ZigZag and run

```sh
cargo run --profile trial --features gui --bin zigzag-studio
```

The first `trial` build compiles its own dependencies, even if you've already
built with `--release`. Repeat the same command after each edit to reuse
that work. Use `--features gui,ble` if you're testing Bluetooth.

The `trial` profile skips optimization for the Studio app and splits it
into 256 codegen units. This lets the compiler reuse most of the window
code after a small edit. The stitch engine, editor, shared controls and
dependencies keep release-level optimization. Studio and the core crate
enable debug assertions so the app finds the checkout's fonts and leaves
the installed app's `zigzag://` link registration alone.

Use `--release` for runtime benchmarks. It optimizes the whole app with
thin LTO and one codegen unit.

For the development profile with optimization level 1 and no debug symbols, run

```sh
cargo run --config profile.dev.opt-level=1 --config profile.dev.debug=0 --features gui --bin zigzag-studio
```

To time a rebuild, add `--timings` just after `cargo run`. Cargo writes
the report to `target/cargo-timings/cargo-timing.html` by default. Run the
command once to warm the cache, edit a control in `src/studio/trace_ui.rs`,
then repeat it with the same features. Only the Studio binary should appear
in the new report. Append `-- --help` to time the build and process startup
without opening a window.

For release builds, use

```sh
cargo build --release                        # CLI + MCP bridge, no system deps
cargo build --release --features gui,ble     # + the studio editor and Skitch upload
cargo install --locked --path .              # Install the CLI and MCP bridge
```

Linux needs the usual X11/Wayland and OpenGL dev libraries for `gui`. libdbus
is vendored for `ble`.

A copy built from source doesn't connect to zigzag.diy (sharing, signing in,
Cloud Designs, the font catalogue, support messages) or look for updates:
only ZigZag's own releases, built with `ZIGZAG_OFFICIAL_BUILD=1`, do.
`ZIGZAG_SERVER` points any build at a server of your own.

## Where things are

The workspace manifests in `crates/` point to the existing files in `src/`.
The root package builds Studio, the CLI and the MCP bridge and re-exports
the library as `zigzag`. The CLI and bridge entry points call their own
packages. To build just the bridge without the embroidery engine, run
`cargo build -p zigzag-mcp --example zigzag-mcp`.

The `matte` feature exposes `zigzag::matte` with ONNX inference on all
desktop platforms. Studio on macOS uses Vision and needs only the model
catalog to read saved traces.

| Package | What it builds |
| --- | --- |
| `zigzag-core` | Document, stitch planning, file formats, tracing and machine support |
| `zigzag-editor` | Window-independent editing tools and optional wgpu rendering |
| `zigzag-studio-ui` | Shared egui controls, icons, theme, units and canvas input |
| `zigzag-matte` | Background removal models and optional ONNX inference |
| `zigzag-letters` | Reading the words in a stitch file with StitchLetter |
| `zigzag-cli` | The `zigzag` command |
| `zigzag-mcp` | The standalone MCP bridge |

StitchLetter's model is in `letters/`, with
[a license of its own](../letters/LICENSE.txt). The code that runs it is under
the same license as the rest. You can use the model in a copy of ZigZag you
build for yourself, and keep it in a fork's source. An app you publish from a
fork has to leave it out: delete the `letters` folder before you build. ZigZag
works without it, and Make Editable leaves letters as shapes (on a Mac, the
system's own reader still finds some).

For a new version of the model, replace `letters/stitchletter.onnx` and put its
SHA-256 in `packaging/letters.sh`. Every version stays in the repository's
history, about 3 MB each, so add one only when it's ready for a release.

```
zigzag/
  src/svg.rs              SVG import (usvg): fill and stroke parts, transforms, text
  src/document/           editable document; settings saved back into SVG ids,
                          layout edits as SVG transforms, lettering
  src/params.rs           stitch settings tokens + fabric presets
  src/stitch/fill.rs      tatami fill (scanline sections, staggered rows)
  src/stitch/satin.rs     satin columns: two rails, auto-satin, underlays, short stitches, lean
  src/stitch/cat.rs       letters into satin columns by their chordal axis (strokes, joins, mitres)
  src/stitch/columns.rs   shapes that branch or have holes, cut into satin columns (`cut`)
  src/stitch/stroke.rs    running / triple-run stitch
  src/boolean.rs          polygon booleans and offsets (i_overlay)
  src/design.rs           planner: overlap removal, cap order, routing, trims
  src/route.rs            travel out of sight: a way through fills and under what covers
  src/checks.rs           digitizing checks (sizes, widths, lettering, hoop, travel in sight)
  src/machine/profile.rs  machine profiles: hoops and file format, built in (profiles.json) or your own
  src/formats/            PES (+PEC), DST, EXP, JEF, VP3, Skitch PEN writers;
                          PES/PEC/DST/EXP/JEF/VP3/ZHS/CSE readers; preview; worksheet;
                          ZigZag's stitch-plan file (plan.rs)
  src/machine/            Skitch Bluetooth protocol (+ btleplug client, `ble` feature),
                          Brother Wireless LAN send (wlan.rs, over the system's curl)
  src/studio/             editor (egui on OpenGL via glow) + MCP server (`gui` feature)
  src/mcp_bridge.rs       stdio ↔ HTTP bridge for MCP clients that launch a command
```

## Tests and tools

Run the studio's tests with `cargo test --features gui` (plain `cargo test`
skips them).

- **Letter census:** `tools/census/census.sh NAME` sets every letter and digit of about 50 popular fonts of every kind of type (`tools/census/fonts.txt`) as a satin and counts how many come out clean on every measure (no filled parts, stitches off the letter, extra cuts, travel in sight, bare cloth, off-square stitches, seams or satin piled three deep), with trims and letters sewn in one piece. It takes about half a minute; `quick` sweeps every 8th installed family and `full` all of them. Each process is stopped past 2 GB. `ZIGZAG_FONT_SIZE=11` sets letters about 8 mm tall. `tools/census/summary.py` compares runs in `target/census/`. To try a change, `tools/census/try.sh [VAR=VALUE …]` runs the popular fonts at 8 and 15 mm as sewn and with the settings given, in one go, and shows each against the last try (results for code that hasn't changed are kept). `tools/census/letter.sh FAMILY CHAR [8|15] [VAR=VALUE …]` plans one letter and says where each trim is and why (`ZIGZAG_TRIMS=1` does that for any `zigzag convert`); `tools/census/trims.py` sorts a census's trims that way, for a census run with `ZIGZAG_TRIMS=1`. `tools/census/sheet.py OUT.png [8|15] FAMILY=CHARS …` draws letters' stitches in a few settings side by side over their outlines, to judge by eye; `tools/census/judged.txt` is a set judged that way and `tools/census/judge.py` checks the census's faults against it (the census counts stitches crowded into one place, the narrow end of a fan, and needle points outside the letter, but judges fans poorly). They use the same incremental `trial` profile as the studio development command.

- **App icons:** the embroidered icons live in `packaging/macos/AppIcon.png`
  (light) and `packaging/macos/AppIcon-dark.png` (dark). The Mac build
  regenerates both `.icns` files if the pictures changed; `bash packaging/macos/make-icons.sh` does it
  separately. Finder and the unopened app use the light icon; while the studio
  runs, its Dock icon follows the app's theme.
- For **screenshots and videos**, use [the mosaic](../examples/mosaic.svg).
  Run `ZIGZAG_CAPTURE=<folder> zigzag-studio examples/mosaic.svg`.
  Press ⌃⌥⌘S to save a full-resolution PNG or ⌃⌥⌘R to start and stop
  recording. `packaging/media/encode.sh <folder>/take-001 demo` turns a
  recording into `demo.mp4` and `demo.gif` (needs ffmpeg).

## Mac app

On a Mac with [Rust](https://rustup.rs) and the Xcode command line tools
(`xcode-select --install`):

```sh
packaging/macos/make-app.sh --install    # a quicker build for this Mac, in /Applications
packaging/macos/make-app.sh --dmg        # also makes dist/ZigZag-<version>.dmg to share
packaging/macos/make-app.sh --universal  # one app for Apple Silicon and Intel Macs
packaging/macos/make-app.sh --release    # the DMG to publish: universal, signed, notarized
```

On its own, `--install` uses the `local` profile. It's optimized like a
release but compiled in many pieces at once, and after an edit only what
changed is built again. Everything else is a full `--release` build, so run
`make-app.sh` without options, or with `--dmg`, for an app to share.

`--release` signs with your Developer ID and has Apple notarize the app and
the DMG, so it opens on any Mac without warnings. Once, beforehand: add a
*Developer ID Application* certificate (Xcode › Settings › Accounts › Manage
Certificates › +), make an app-specific password at account.apple.com, and
save the notarization credentials in your keychain:

```sh
xcrun notarytool store-credentials zigzag-notary --apple-id YOUR_APPLE_ID --team-id YOUR_TEAM_ID
```

The app bundles the studio, the `zigzag` command-line tool and the MCP
bridge. To use the command line from anywhere:
`ln -s /Applications/ZigZag.app/Contents/MacOS/zigzag /usr/local/bin/zigzag`.
For Claude Desktop, point the MCP config at
`/Applications/ZigZag.app/Contents/MacOS/zigzag-mcp`.

Without `--release` the app is signed ad hoc, not notarized. It opens normally on the Mac that
built it. On another Mac, macOS blocks it the first time: open System
Settings › Privacy & Security and click Open Anyway (on macOS 14 and earlier,
right-click the app and choose Open instead). macOS asks for Bluetooth
permission the first time you send to the Skitch.

Publishing a release is in [RELEASE.md](../RELEASE.md).
