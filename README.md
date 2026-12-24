<img src="packaging/macos/AppIcon-dark.png" alt="ZigZag dark mode app icon" width="160" height="160">

# ZigZag

**[Visit zigzag.diy](https://zigzag.diy/)** · Download for
[Mac](https://github.com/simpsoka/zigzag/releases/latest/download/ZigZag.dmg),
[Windows](https://github.com/simpsoka/zigzag/releases/latest),
[Linux](https://github.com/simpsoka/zigzag/releases/latest),
[iPad](https://apps.apple.com/us/app/zigzag-embroidery/id6841150393) or
[Android](https://play.google.com/store/apps/details?id=dev.zigzag.studio)

ZigZag is a visual embroidery editor. Turn SVG artwork into stitches,
fine-tune it in the editor, and export it for your machine, or send it there
directly. Draw in Illustrator, draw in ZigZag, or let an AI agent draw: it has
**MCP (Model Context Protocol)** support built in, so agents work on the design
alongside you. It's written in Rust, and the same engine runs the `zigzag`
command-line tool.

## What it does

- **Draws like Illustrator:** Pen, Curvature, Brush, Shape Builder, Pathfinder,
  smart guides, groups and layers.
- **Digitizes:** tatami and gradient fills, satin, running stitch, appliqué,
  motifs, cross-stitch and more, with underlay, pull compensation and presets
  for eight kinds of fabric.
- **Sets lettering:** in system fonts, fonts you add or Embrilliance BX fonts,
  straight, on an arc or along a path.
- **Traces images:** logos and photos become flat shapes in real thread colors.
- **Keeps thread out of sight:** travel is routed under later stitches, and
  trims are kept to where nothing else works.
- **Checks before you sew:** design issues are shown on the canvas, with a
  stitch player that steps one stitch at a time, a density map and a worksheet.
  Export a test area to try part of a design first.
- **Opens** PES, PEC, DST, EXP, JEF, VP3, ZHS and CSE files, and **exports** PES, PEC,
  DST, EXP, JEF and VP3.
- **Sends to machines:** a Brother Skitch (PP1) over Bluetooth, or a Brother or
  Baby Lock machine over Wi-Fi or its USB cable.

See [every tool and stitch type](https://zigzag.diy/guides/tools/) in action.

If your embroidery machine reads designs from a USB drive,
[**ZigZag Connect**](https://zigzag.diy/connect-usb/) lets you send designs
from ZigZag over Wi-Fi while the USB stick stays in your machine. Pair it with
the eight digits it shows. On Mac and Linux, you can send to it over your own
network without an account. On Windows, it's added to your free zigzag.diy
account.

https://github.com/user-attachments/assets/94812f25-82f4-429f-85db-5e20c1d5e723

## Download

### Mac

**[Download ZigZag.dmg](https://github.com/simpsoka/zigzag/releases/latest/download/ZigZag.dmg)**

For Apple Silicon and Intel Macs, macOS 11 or later. Open the DMG, then drag
ZigZag into Applications. The release is signed and notarized by Apple.
No Rust installation is needed.

Or with [Homebrew](https://brew.sh):

```sh
brew install --cask simpsoka/zigzag/zigzag
```

To update a Homebrew installation:

```sh
brew upgrade --cask --greedy simpsoka/zigzag/zigzag
```

ZigZag also updates itself: it tells you when there's a newer release and
installs it when you say (ZigZag › Check for Updates…).

### Windows

**[Download ZigZag for Windows](https://github.com/simpsoka/zigzag/releases/latest)**
— the `ZigZag-<version>-x86_64-windows-setup.exe` asset on the latest release.

For 64-bit Windows 10 (version 1709 or later) and Windows 11. Run the
installer: it needs no administrator rights, adds ZigZag to the Start menu
and to *Open with* for SVG and stitch files, and can put `zigzag-cli` on the
PATH. Uninstall it from Settings › Apps. The
`ZigZag-<version>-x86_64-windows.zip` asset holds the same files without an
installer: unzip it and double-click **ZigZag.exe**. Windows SmartScreen may
warn the first time a download runs. Check the digital signature before
opening it. No Rust installation is needed.

Starting with 0.1.26, the installed app downloads future updates in the
background. Choose **Relaunch to Update** when you're ready. Windows may
ask for administrator approval if you installed for everyone. If you have
0.1.25 or earlier, run the new installer once. Portable ZIP copies still
open the GitHub release page.

### Linux

**[Download ZigZag for Linux](https://github.com/simpsoka/zigzag/releases/latest)**
— the `ZigZag-<version>-x86_64-linux.tar.gz` asset on the latest release.

For x86-64 Linux desktops with glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+),
X11 or Wayland, and OpenGL. Extract the archive and run `./zigzag-studio`
inside the extracted folder. It also includes the `zigzag` CLI and
`zigzag-mcp` bridge; no Rust installation is needed. See the included
`README.txt` for runtime dependencies and Bluetooth setup.

### iPad

**[ZigZag on the App Store](https://apps.apple.com/us/app/zigzag-embroidery/id6841150393)**

### Android

**[ZigZag on Google Play](https://play.google.com/store/apps/details?id=dev.zigzag.studio)**

For Android 10 or later.

[Release notes and checksums](https://github.com/simpsoka/zigzag/releases/latest)
· [Changelog](CHANGELOG.md)

## See ZigZag in action

**The five-minute introduction**

<a href="https://www.youtube.com/watch?v=jHyS5McgbJA">
  <img src="packaging/media/intro-video.jpg" alt="Watch the ZigZag introduction on YouTube (5 minutes)" width="720">
</a>

**Stitching on a Brother Skitch (PP1)**

<a href="https://github.com/simpsoka/zigzag/raw/refs/heads/main/packaging/media/skitch-pp1-demo.mp4">
  <img src="packaging/media/skitch-pp1-demo.jpg" alt="Download the video of ZigZag stitching a design on a Brother Skitch PP1" width="320">
</a>

[Download the video (MP4, 1080p)](https://github.com/simpsoka/zigzag/raw/refs/heads/main/packaging/media/skitch-pp1-demo.mp4)
· [Original post on X](https://x.com/simpsoka/status/2115254318161182876).

## Connect an agent

With ZigZag open, its MCP server is at `http://127.0.0.1:7878/mcp`. For Claude
Code:

```sh
claude mcp add --transport http zigzag http://127.0.0.1:7878/mcp
```

Then try: *"Draw a 50 mm round badge with mountains and a sun for my thin
cotton cap, check it, and show me the preview."* Other clients and every tool
are in [Agents](docs/agents.md).

## Use the command line

```sh
zigzag convert logo.svg -o logo.pes -o preview.png   # artwork to stitches
zigzag convert old.dst -o old.pes                    # one machine format to another
zigzag info logo.svg                                 # stats and checks
```

The rest is in [Command line](docs/command-line.md).

## Documentation

| | |
|---|---|
| [Tools and stitch types](https://zigzag.diy/guides/tools/) | Every tool, with a short animation, and every stitch type sewing out |
| [The studio](docs/studio.md) | Every tool, panel and setting |
| [Stitches](docs/stitches.md) | The stitch types, and how a design is planned |
| [Satin Path](docs/satin-path.md) | Satins with stitch directions you draw |
| [Stitch limits](docs/stitch-limits.md) | Check designs against a shop's limits |
| [Machines](docs/machines.md) | Sending over Bluetooth, Wi-Fi and USB, and simulating a transfer |
| [Agents](docs/agents.md) | Connecting over MCP, and the tools |
| [Command line](docs/command-line.md) | `zigzag`, and stitch settings in SVG layer names |
| [Comparison](docs/comparison.md) | Beside Ink/Stitch and Hatch |
| [Development](docs/development.md) | Building, the code, tests and the Mac app |

## Build from source

To try a change in the studio, quit ZigZag and run

```sh
cargo run --profile trial --features gui --bin zigzag-studio
```

The first `trial` build compiles its own dependencies, even if you've already
built with `--release`. Repeat the same command after each edit to reuse
that work. Use `--features gui,ble` if you're testing Bluetooth.

For release builds, use

```sh
cargo build --release                        # command line and MCP bridge
cargo build --release --features gui,ble     # and the studio, with Skitch upload
```

What each system needs, and how a source build differs from a release, is in
[Development](docs/development.md).

## Privacy

ZigZag works without an account, sends no usage statistics or crash reports,
and keeps your designs on your computer unless you share them. It asks GitHub
whether there's a newer release (Settings › General turns that off) and talks
to zigzag.diy only for features that use it, such as signing in, syncing,
sharing a design, getting fonts, or sending through your account with ZigZag
Connect. The details are in the [privacy policy](https://zigzag.diy/privacy/).

## Testing

- Over 2,900 tests of the library, the editor and its MCP server (UI
  interactions via egui_kittest, a full agent workflow, a real HTTP JSON-RPC
  session, the Skitch and Wi-Fi flows against simulated machines).
- Every writer (PES, DST, EXP, JEF, VP3) reads back through pyembroidery with
  identical stitch positions; our readers read pyembroidery-written files.
- PEN output checked against hand-computed sequences.
- Studio run on Mesa OpenGL and driven by an agent over MCP.
- Tested on a real Brother Skitch (PP1). Sending over Wi-Fi and USB cable hasn't
  yet been tried from ZigZag on a real machine.

## Forks and the ZigZag name

You're welcome to fork ZigZag under its [license](LICENSE). The license
covers the code, not the name: Apache 2.0 grants no rights to the project's
trademarks (section 6). If you publish a fork, give it its own identity:

- **Name:** don't call it ZigZag, or a name that could be mistaken for it
  ("ZigZag Pro", "ZigZag Studio", "ZagZig"). Saying it's "based on ZigZag" or
  "a fork of ZigZag" is fine, and appreciated.
- **Look:** use your own app icon, wordmark and colors, not ZigZag's icon,
  wordmark, intro video or color scheme.
- **Identifiers:** change the bundle identifier, file associations and
  anything else that would let your build install over, or be mistaken for,
  ZigZag on someone's computer.
- **StitchLetter:** the model in `letters/` that reads the words in stitch
  files has [its own license](letters/LICENSE.txt), not Apache 2.0. You can
  keep it in your fork's source, but leave it out of an app you publish:
  delete the folder and ZigZag builds without it.

Builds made from source already leave zigzag.diy and ZigZag's update
check alone (see [Build](docs/development.md#build)).

The aim is that nobody installs your fork thinking it's ZigZag, or sends us
a bug report for it. The more your project looks and sounds like its own
thing, the better. If you're unsure whether something is too close, open an
issue and ask.

## Credits

See [NOTICE](NOTICE), and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for
the licenses of the libraries ZigZag is built from (regenerate it with
`packaging/licenses/generate.sh` after changing dependencies). PES/PEC/DST layouts
and the Brother palette are from [pyembroidery](https://github.com/EmbroidePy/pyembroidery) (MIT).
Image Trace is vendored from [VectorCraft](https://github.com/storytold/vectorcraft)
(MIT OR Apache-2.0), whose curve fitting, live corners, snap targets and colour
difference were also ported (see [vendor/README.md](vendor/README.md)).
Tatami, satin and short-stitch approaches follow [Ink/Stitch](https://inkstitch.org).
