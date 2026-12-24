//! A macOS-flavoured look for the studio: system font, light and dark
//! palettes that follow the system appearance, accent blue, rounded controls,
//! and a few helpers for Mac-style forms (right-aligned labels, grouped
//! sections, segmented controls).

use crate::icons::{self, Icon};
use egui::style::HandleShape;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect,
    Response, Sense, Shadow, Stroke, TextStyle, Theme, Vec2, Visuals,
};
use std::sync::Arc;

/// Colors for custom painting, matching the active appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pal {
    pub dark: bool,
    /// Title bar / toolbar.
    pub toolbar: Color32,
    /// Docks and the tool strip.
    pub dock: Color32,
    /// Panel headers inside docks.
    pub header: Color32,
    /// Around the hoop.
    pub desk: Color32,
    pub separator: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub accent: Color32,
    /// Hover wash for rows and icon buttons.
    pub hover: Color32,
    /// Pressed / selected-but-unfocused wash.
    pub pressed: Color32,
    pub control: Color32,
    pub control_border: Color32,
    pub warning: Color32,
    pub error: Color32,
    /// Floating HUD capsules on the canvas.
    pub hud: Color32,
}

pub const LIGHT: Pal = Pal {
    dark: false,
    toolbar: Color32::from_rgb(246, 246, 246),
    dock: Color32::from_rgb(242, 242, 242),
    header: Color32::from_rgb(234, 234, 234),
    desk: Color32::from_rgb(222, 222, 222),
    separator: Color32::from_rgb(214, 214, 214),
    text: Color32::from_rgb(29, 29, 31),
    secondary: Color32::from_rgb(110, 110, 115),
    tertiary: Color32::from_rgb(160, 160, 165),
    accent: Color32::from_rgb(0, 122, 255),
    hover: Color32::from_rgba_premultiplied(0, 0, 0, 13),
    pressed: Color32::from_rgba_premultiplied(0, 0, 0, 26),
    control: Color32::WHITE,
    control_border: Color32::from_rgb(204, 204, 204),
    warning: Color32::from_rgb(255, 149, 0),
    error: Color32::from_rgb(255, 59, 48),
    hud: Color32::from_rgba_premultiplied(30, 30, 30, 215),
};

pub const DARK: Pal = Pal {
    dark: true,
    toolbar: Color32::from_rgb(44, 44, 46),
    dock: Color32::from_rgb(36, 36, 38),
    header: Color32::from_rgb(44, 44, 46),
    desk: Color32::from_rgb(24, 24, 26),
    separator: Color32::from_rgb(58, 58, 60),
    text: Color32::from_rgb(235, 235, 240),
    secondary: Color32::from_rgb(152, 152, 157),
    tertiary: Color32::from_rgb(99, 99, 102),
    accent: Color32::from_rgb(10, 132, 255),
    hover: Color32::from_rgba_premultiplied(16, 16, 16, 16),
    pressed: Color32::from_rgba_premultiplied(28, 28, 28, 28),
    control: Color32::from_rgb(64, 64, 68),
    control_border: Color32::from_rgb(78, 78, 82),
    warning: Color32::from_rgb(255, 159, 10),
    error: Color32::from_rgb(255, 69, 58),
    hud: Color32::from_rgba_premultiplied(20, 20, 22, 225),
};

/// Active palettes for Light and Dark modes on this context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActivePals {
    light: Pal,
    dark: Pal,
}

fn active_pals_id() -> egui::Id {
    egui::Id::unique("zigzag-active-pals")
}

/// Apply custom Light (day) and Dark (night) palettes to `ctx`, rebuilding
/// egui's Light and Dark styles while preserving fonts and spacing.
pub fn apply_palettes(ctx: &egui::Context, light: Pal, dark: Pal) {
    let next = ActivePals { light, dark };
    let same = ctx.data(|d| d.get_temp::<ActivePals>(active_pals_id())) == Some(next);
    if same {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(active_pals_id(), next));
    let base = (*ctx.global_style()).clone();
    ctx.set_style_of(Theme::Light, style_for(&light, &base));
    ctx.set_style_of(Theme::Dark, style_for(&dark, &base));
}

pub fn pal(ctx: &egui::Context) -> Pal {
    let dark = ctx.theme() == Theme::Dark;
    ctx.data(|d| d.get_temp::<ActivePals>(active_pals_id()))
        .map_or(if dark { DARK } else { LIGHT }, |p| {
            if dark { p.dark } else { p.light }
        })
}

pub fn pal_ui(ui: &egui::Ui) -> Pal {
    pal(ui.ctx())
}

/// Blend `a` toward `b` by `t` in `0.0..=1.0`.
pub fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let lerp = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

/// A color ZigZag's own Light and Dark have picked by hand, worked out from
/// the palette for every other theme.
fn shade(p: &Pal, light: Color32, dark: Color32, other: impl FnOnce() -> Color32) -> Color32 {
    if *p == LIGHT {
        light
    } else if *p == DARK {
        dark
    } else {
        other()
    }
}

/// Background fill for a selected icon/tool button, derived from `p`.
pub fn selected_bg(p: Pal) -> Color32 {
    shade(&p, Color32::from_rgb(222, 222, 224), Color32::from_rgb(70, 70, 74), || {
        if p.dark {
            mix_rgb(p.control, p.text, 0.12)
        } else {
            mix_rgb(p.header, p.separator, 0.45)
        }
    })
}

/// Contrasting ink (white or near-black) for text painted on top of `bg`.
pub fn on_color(bg: Color32) -> Color32 {
    let luma = 0.2126 * bg.r() as f32 + 0.7152 * bg.g() as f32 + 0.0722 * bg.b() as f32;
    if luma > 155.0 {
        Color32::from_rgb(20, 20, 22)
    } else {
        Color32::WHITE
    }
}

fn relative_luminance(c: Color32) -> f64 {
    let channel = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// How well two colors read on one another: WCAG's ratio, 1 to 21.
pub fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

impl Pal {
    /// Text and icons on the accent color.
    pub fn on_accent(&self) -> Color32 {
        on_color(self.accent)
    }

    /// Text and icons on the accent color let through to `strength`, over a
    /// panel: over a dark one a pale accent takes white after all.
    pub fn on_faded_accent(&self, strength: f32) -> Color32 {
        shade(self, Color32::WHITE, Color32::WHITE, || {
            let ground = mix_rgb(self.dock, self.accent, strength);
            let ink = Color32::from_rgb(20, 20, 22);
            let reads = |c| contrast_ratio(c, ground);
            if reads(ink) > reads(Color32::WHITE) { ink } else { Color32::WHITE }
        })
    }
}

/// System UI font: San Francisco on macOS, else Inter or another clean sans.
fn system_font() -> Option<(String, Vec<u8>, u32)> {
    system_font_at(usvg::fontdb::Weight::NORMAL)
}

/// The system UI font's face nearest a weight. (San Francisco is one file
/// with a weight axis: the same at any weight, and set on the axis by
/// whoever asked.)
fn system_font_at(weight: usvg::fontdb::Weight) -> Option<(String, Vec<u8>, u32)> {
    for path in [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/SFNSText.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(("system-ui".into(), bytes, 0));
        }
    }
    let db = zigzag::svg::fontdb();
    for family in [
        "Inter",
        "Segoe UI",
        "Cantarell",
        "Helvetica Neue",
        "Helvetica",
        "Arial",
        "DejaVu Sans",
    ] {
        let query = usvg::fontdb::Query {
            families: &[usvg::fontdb::Family::Name(family)],
            weight,
            ..Default::default()
        };
        if let Some(id) = db.query(&query)
            && let Some((bytes, index)) = db.with_face_data(id, |d, i| (d.to_vec(), i))
        {
            return Some(("system-ui".into(), bytes, index));
        }
    }
    None
}

fn visuals(p: &Pal) -> Visuals {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let r = CornerRadius::same(6);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.dock;
    w.noninteractive.weak_bg_fill = p.dock;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.separator);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = p.control;
    w.inactive.weak_bg_fill = p.control;
    w.inactive.bg_stroke = Stroke::new(1.0, p.control_border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;
    let hover_bg = shade(p, Color32::from_rgb(247, 247, 247), Color32::from_rgb(76, 76, 80), || {
        if p.dark {
            mix_rgb(p.control, p.text, 0.08)
        } else {
            mix_rgb(p.control, p.dock, 0.35)
        }
    });
    let active_bg = shade(p, Color32::from_rgb(232, 232, 232), Color32::from_rgb(90, 90, 95), || {
        if p.dark {
            mix_rgb(p.control, p.text, 0.16)
        } else {
            mix_rgb(p.control, p.dock, 0.75)
        }
    });
    w.hovered.bg_fill = hover_bg;
    w.hovered.weak_bg_fill = hover_bg;
    w.hovered.bg_stroke = Stroke::new(1.0, p.control_border);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = active_bg;
    w.active.weak_bg_fill = active_bg;
    w.active.bg_stroke = Stroke::new(1.0, p.control_border);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open = w.hovered;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, on_color(p.accent));
    v.hyperlink_color = p.accent;
    v.faint_bg_color = p.header;
    v.extreme_bg_color = shade(p, Color32::WHITE, Color32::from_rgb(28, 28, 30), || {
        if p.dark { mix_rgb(p.desk, p.dock, 0.35) } else { p.control }
    });
    v.text_edit_bg_color = Some(v.extreme_bg_color);
    v.warn_fg_color = p.warning;
    v.error_fg_color = p.error;
    v.panel_fill = p.dock;
    v.window_fill = shade(p, Color32::from_rgb(250, 250, 250), Color32::from_rgb(40, 40, 42), || {
        if p.dark {
            mix_rgb(p.dock, p.header, 0.5)
        } else {
            mix_rgb(p.toolbar, p.control, 0.45)
        }
    });
    v.window_stroke = Stroke::new(
        1.0,
        shade(p, Color32::from_rgb(208, 208, 208), Color32::from_rgb(70, 70, 74), || p.control_border),
    );
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    let shadow = Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 110 } else { 45 }),
    };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v.slider_trailing_fill = true;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    v.striped = false;
    v.weak_text_color = Some(p.secondary);
    v
}

fn style_for(p: &Pal, base: &egui::Style) -> egui::Style {
    let mut s = base.clone();
    s.visuals = visuals(p);
    s.text_styles = [
        (TextStyle::Heading, FontId::proportional(15.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    let sp = &mut s.spacing;
    sp.item_spacing = Vec2::new(space::S, space::S);
    sp.button_padding = Vec2::new(10.0, 3.0);
    sp.interact_size = Vec2::new(24.0, 22.0);
    sp.slider_width = 120.0;
    sp.combo_width = 140.0;
    // (The most a menu or popup is laid out in the first time it's shown,
    // and kept to after: one taller than egui's 400 would have its last
    // rows scrolled out of reach. A window's size is set where it's made.)
    sp.default_area_size = Vec2::new(600.0, 760.0);
    sp.menu_margin = Margin::same(space::XS as i8 + 2);
    sp.window_margin = pad();
    sp.icon_width = 14.0;
    sp.icon_width_inner = 8.0;
    sp.scroll.floating = true;
    sp.scroll.bar_width = 7.0;
    s.interaction.tooltip_delay = 0.6;
    s
}

const SEMIBOLD: &str = "semibold";
static HAS_SEMIBOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The heading font: the system font a weight up. (The ordinary font until
/// [`install`] has run, as in tests.)
pub fn semibold(size: f32) -> FontId {
    if HAS_SEMIBOLD.load(std::sync::atomic::Ordering::Relaxed) {
        FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
    } else {
        FontId::proportional(size)
    }
}

const HEAVY: &str = "heavy";

/// The font of a lesson's video captions: the system font at its heavy
/// weight, as the words over a phone video are. (The ordinary font where
/// the system's has no weights, and until [`install`] has run.)
pub fn heavy(size: f32) -> FontId {
    if HAS_SEMIBOLD.load(std::sync::atomic::Ordering::Relaxed) {
        FontId::new(size, FontFamily::Name(HEAVY.into()))
    } else {
        FontId::proportional(size)
    }
}

/// The desktop's light or dark, as last found on Linux (0: not known).
/// Asking takes other programs (`dbus-send`, `gsettings`), so it's only ever
/// done off the UI thread, by [`SystemThemeWatcher`], and read from here.
#[cfg(target_os = "linux")]
static DESKTOP_THEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The `ThemePreference` to give egui for "Match System".
///
/// On Linux, winit 0.30's `EventLoop::system_theme()` always returns `None`
/// (so egui falls back to Dark) and X11 maps `None` to `_GTK_THEME_VARIANT=dark`.
/// So there it's what the desktop itself said, so both the UI and the native
/// title bar match the system theme.
pub fn system_theme_preference() -> egui::ThemePreference {
    #[cfg(target_os = "linux")]
    match DESKTOP_THEME.load(std::sync::atomic::Ordering::Acquire) {
        1 => return egui::ThemePreference::Dark,
        2 => return egui::ThemePreference::Light,
        _ => {}
    }
    egui::ThemePreference::System
}

/// Finds the desktop's light/dark preference on Linux, watches it, and wakes
/// the window when it changes (winit 0.30 does not emit `ThemeChanged` there).
#[cfg(target_os = "linux")]
pub struct SystemThemeWatcher {
    changed: Arc<std::sync::atomic::AtomicBool>,
    child: Option<std::process::Child>,
}

/// How long the window waits for the desktop's first answer, so it opens in
/// the right colors. A desktop that's slower (a portal that's stuck can take
/// many seconds) is followed when it does answer.
#[cfg(target_os = "linux")]
const FIRST_ANSWER: std::time::Duration = std::time::Duration::from_millis(250);

#[cfg(target_os = "linux")]
impl SystemThemeWatcher {
    pub fn start(ctx: egui::Context) -> Option<Self> {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        use std::sync::atomic::{AtomicBool, Ordering};

        // (Listening before asking: a change between the two isn't missed.
        // Without `dbus-monitor` the desktop is still asked, once.)
        let mut child = Command::new("dbus-monitor")
            .args([
                "--session",
                "type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged',arg0='org.freedesktop.appearance',arg1='color-scheme'",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        let stdout = child.as_mut().and_then(|c| c.stdout.take());
        let changed = Arc::new(AtomicBool::new(false));
        let tell = Arc::clone(&changed);
        let (first, answered) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("system-theme-watch".into())
            .spawn(move || {
                let ask = || {
                    let code = match detect_linux_system_theme() {
                        Some(Theme::Dark) => 1,
                        Some(Theme::Light) => 2,
                        None => return,
                    };
                    if DESKTOP_THEME.swap(code, Ordering::AcqRel) != code {
                        tell.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                };
                ask();
                let _ = first.send(());
                let Some(stdout) = stdout else { return };
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if line.contains("member=SettingChanged") {
                        ask();
                    }
                }
            });
        let watcher = Self { changed, child };
        spawned.ok()?;
        let _ = answered.recv_timeout(FIRST_ANSWER);
        Some(watcher)
    }

    /// The preference to follow now, if it has changed since this was last asked.
    pub fn take_changed(&self) -> Option<egui::ThemePreference> {
        self.changed
            .swap(false, std::sync::atomic::Ordering::AcqRel)
            .then(system_theme_preference)
    }
}

#[cfg(target_os = "linux")]
impl Drop for SystemThemeWatcher {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct SystemThemeWatcher;

#[cfg(not(target_os = "linux"))]
impl SystemThemeWatcher {
    pub fn start(_ctx: egui::Context) -> Option<Self> {
        None
    }

    pub fn take_changed(&self) -> Option<egui::ThemePreference> {
        None
    }
}

/// Ask the desktop: runs other programs and waits for them, so never on the
/// UI thread.
#[cfg(target_os = "linux")]
fn detect_linux_system_theme() -> Option<Theme> {
    use std::process::{Command, Stdio};

    let run = |program: &str, args: &[&str]| -> Option<String> {
        let out = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };

    // 1. Standard XDG Desktop Portal (GNOME, KDE, Cinnamon, XFCE, COSMIC, …).
    if let Some(out) = run(
        "dbus-send",
        &[
            "--session",
            // (It waits 25 seconds for a portal that's stuck, left alone.)
            "--reply-timeout=2000",
            "--print-reply=literal",
            "--dest=org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings.Read",
            "string:org.freedesktop.appearance",
            "string:color-scheme",
        ],
    ) && let Some(theme) = parse_portal_color_scheme(&out)
    {
        return Some(theme);
    }

    // 2. GNOME / GTK color-scheme via gsettings.
    if let Some(out) = run("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"])
        && let Some(theme) = parse_gsettings_color_scheme(&out)
    {
        return Some(theme);
    }

    // 3. GTK theme name via gsettings (e.g. Mint-Y-Blue vs Mint-Y-Dark).
    if let Some(out) = run("gsettings", &["get", "org.gnome.desktop.interface", "gtk-theme"])
        && let Some(theme) = parse_theme_name(&out)
    {
        return Some(theme);
    }

    // 4. GTK_THEME environment variable.
    if let Ok(val) = std::env::var("GTK_THEME")
        && let Some(theme) = parse_theme_name(&val)
    {
        return Some(theme);
    }

    // 5. KDE Plasma kdeglobals window background luminance.
    let kdeglobals = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .map(|d| d.join("kdeglobals"));
    if let Some(path) = kdeglobals
        && let Ok(contents) = std::fs::read_to_string(path)
        && let Some(theme) = parse_kdeglobals(&contents)
    {
        return Some(theme);
    }

    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_portal_color_scheme(out: &str) -> Option<Theme> {
    let mut tokens = out.split_whitespace();
    while let Some(tok) = tokens.next() {
        if tok == "uint32" {
            return match tokens.next()?.parse::<u32>().ok()? {
                1 => Some(Theme::Dark),
                2 => Some(Theme::Light),
                _ => None, // 0 = no preference
            };
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_gsettings_color_scheme(out: &str) -> Option<Theme> {
    let v = out.trim().trim_matches('\'').trim_matches('"');
    match v {
        "prefer-dark" => Some(Theme::Dark),
        "prefer-light" => Some(Theme::Light),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_theme_name(out: &str) -> Option<Theme> {
    let v = out.trim().trim_matches('\'').trim_matches('"').trim();
    if v.is_empty() {
        return None;
    }
    if v.to_ascii_lowercase().contains("dark") {
        Some(Theme::Dark)
    } else {
        Some(Theme::Light)
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_kdeglobals(contents: &str) -> Option<Theme> {
    let mut in_window_colors = false;
    for raw in contents.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_window_colors = line == "[Colors:Window]";
            continue;
        }
        if in_window_colors
            && let Some(val) = line.strip_prefix("BackgroundNormal=")
        {
            let mut parts = val.split(',').filter_map(|s| s.trim().parse::<u32>().ok());
            let (Some(r), Some(g), Some(b)) = (parts.next(), parts.next(), parts.next()) else {
                return None;
            };
            let luma = (299 * r + 587 * g + 114 * b) / 1000;
            return Some(if luma < 128 { Theme::Dark } else { Theme::Light });
        }
    }
    None
}

/// Fonts and both appearances; the system setting picks between them.
pub fn install(ctx: &egui::Context) {
    install_look(ctx);
    HAS_SEMIBOLD.store(true, std::sync::atomic::Ordering::Relaxed);
    // Follow the system appearance; ZIGZAG_THEME=light|dark overrides it
    // (THREADLINE_THEME still works, from before the rename).
    let forced = std::env::var("ZIGZAG_THEME").or_else(|_| std::env::var("THREADLINE_THEME"));
    ctx.set_theme(match forced.as_deref() {
        Ok("light") => egui::ThemePreference::Light,
        Ok("dark") => egui::ThemePreference::Dark,
        _ => system_theme_preference(),
    });
}

/// The app's fonts and spacing on `ctx`, and nothing that reaches other
/// contexts (for tests that measure text as the app draws it, which run
/// beside tests that don't: their headings stay in the ordinary weight).
pub fn install_look(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut heavy = false;
    if let Some((name, bytes, index)) = system_font() {
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        // The same font a weight up, for headings (where the font has a
        // weight axis, as the system's does; elsewhere it's the same face).
        let mut bold = data.clone();
        bold.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
        fonts.font_data.insert(SEMIBOLD.into(), Arc::new(bold));
        // And at its heaviest, for the words over a lesson's video: on the
        // weight axis, or the family's bold face where it has no axis.
        let mut black = match system_font_at(usvg::fontdb::Weight::EXTRA_BOLD) {
            Some((_, bytes, index)) => {
                let mut d = FontData::from_owned(bytes);
                d.index = index;
                d
            }
            None => data.clone(),
        };
        black.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 800.0)]);
        fonts.font_data.insert(HEAVY.into(), Arc::new(black));
        heavy = true;
        fonts.font_data.insert(name.clone(), Arc::new(data));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, name);
    }
    let mut family = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if heavy {
        family.insert(0, SEMIBOLD.into());
    }
    let mut heaviest = family.clone();
    if heavy {
        heaviest[0] = HEAVY.into();
    }
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), family);
    fonts
        .families
        .insert(FontFamily::Name(HEAVY.into()), heaviest);
    ctx.set_fonts(fonts);
    let base = (*ctx.global_style()).clone();
    ctx.set_style_of(Theme::Light, style_for(&LIGHT, &base));
    ctx.set_style_of(Theme::Dark, style_for(&DARK, &base));
}

// ---------------------------------------------------------------- spacing

/// The spacing scale (points). Every gap and margin in the app is one of
/// these, so things line up the same way everywhere.
pub mod space {
    /// Between tightly related things: swatches, icons in a row, a label
    /// and its caption.
    pub const XS: f32 = 4.0;
    /// Between items: form rows, buttons, list entries.
    pub const S: f32 = 8.0;
    /// Padding inside panels, popovers and windows; between sections.
    pub const M: f32 = 12.0;
}

/// Height of a row in a list (objects, threads, sewing order).
pub const ROW_H: f32 = 24.0;
/// An icon button in a panel (Transform's, the Layers list's…): an icon
/// about 15 points, drawn with the toolbar's and the tool strip's stroke.
/// (A smaller one rounds to a thinner stroke: see `icons::line_width`.)
pub const PANEL_ICON: f32 = 26.0;
/// An icon on its own, not in a button (the status bar's issues, machine
/// and agent connection): as big, and drawn with the same stroke, as a
/// panel's.
pub const STATUS_ICON: f32 = 15.0;
/// A color swatch in a list row.
pub const LIST_SWATCH: f32 = 16.0;

/// How wide a bar floating on the canvas may be (a tool's options, the
/// selection's task bar): the canvas less a margin each side. What doesn't
/// fit goes on to another row.
pub fn canvas_bar_width(canvas: egui::Rect) -> f32 {
    (canvas.width() - 2.0 * space::M).max(120.0)
}

/// Things kept together on one row of a row that wraps (a label and its
/// slider, in a bar on the canvas): the group goes on to the next row whole.
/// (A slider is a row of its own inside, which wouldn't move on by itself:
/// the group is placed at the size it was last frame.)
pub fn keep_together<R>(
    ui: &mut egui::Ui,
    id_salt: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let id = ui.make_persistent_id(("keep-together", id_salt));
    let was = ui.data(|d| d.get_temp::<Vec2>(id));
    if was.is_none() {
        // Not drawn till its size is known (no row jumping under it).
        ui.ctx().request_discard("a group's size");
    }
    let size = was.unwrap_or(Vec2::new(0.0, ui.spacing().interact_size.y));
    let r = ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add);
    let now = r.response.rect.size();
    // (Past a rounding's difference: the same group at another x can come
    // out a hair wider, and would have it drawn again for nothing.)
    if was.is_none_or(|w| (w - now).abs().max_elem() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_repaint();
    }
    r.inner
}

/// Inner margin for panels, popovers and windows.
pub fn pad() -> Margin {
    Margin::same(space::M as i8)
}

/// A window's title bar: the window's own frame, but only a little taller
/// than the title (egui's default pads it as much as the window's content).
pub fn title_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::window(&ctx.global_style()).inner_margin(Margin::symmetric(space::M as i8, 6))
}

/// A gap between sections: space, a hairline, space.
pub fn section_break(ui: &mut egui::Ui) {
    ui.add_space(space::M - ui.spacing().item_spacing.y);
    hline(ui);
    ui.add_space(space::M - ui.spacing().item_spacing.y);
}

// ---------------------------------------------------------------- widgets

/// Secondary-colored small caption (section titles, units, hints).
pub fn caption(ui: &mut egui::Ui, text: impl Into<String>) -> Response {
    let p = pal_ui(ui);
    ui.label(
        egui::RichText::new(text.into())
            .size(11.0)
            .color(p.secondary),
    )
}

// ---------------------------------------------------------------- compact layout

/// Below this width a panel lays out for a narrow dock: its labels'
/// column is narrower, and values are underlined text without a box. It
/// goes by the panel's width, in either layout (Settings › General).
pub const NARROW_W: f32 = 240.0;

/// Where this frame's layout is kept, for what's drawn without the studio
/// to hand (see [`compact`]).
fn compact_id() -> egui::Id {
    egui::Id::unique("zigzag-compact-layout")
}

/// Whether the window is laid out compact (Settings › General › Layout):
/// slimmer bars, docks that start at their narrowest, and panels whose rows
/// are cut down to fit them (as a panel made narrow is in either layout). Set each frame by [`set_compact`].
pub fn compact(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(compact_id())).unwrap_or(false)
}

/// Say which layout this frame is drawn in.
pub fn set_compact(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(compact_id(), on));
}

/// Below this width a panel's rows each keep to one line: sliders are
/// shorter, what's still too long ends in "…", and choices that don't fit
/// side by side are a menu. (The right dock starts just wider.)
const SNUG_W: f32 = 302.0;

/// And below this one its lengths leave off the status bar's unit: a
/// slider and "0.25 mm" no longer fit beside a label.
const UNITS_W: f32 = 270.0;

/// The panel being drawn: everything in it goes by its width, not by
/// what's left of its row. Only on its own layer: a menu or a window
/// opened from it has room of its own.
#[derive(Clone, Copy)]
struct PanelFit {
    layer: egui::LayerId,
    w: f32,
}

fn panel_fit_id() -> egui::Id {
    egui::Id::unique("zigzag-panel-fit")
}

/// How wide the panel being drawn is. Endless outside one: a window is as
/// wide as what's in it, and nothing there is cut down to fit.
fn panel_w(ui: &egui::Ui) -> f32 {
    ui.data(|d| d.get_temp::<PanelFit>(panel_fit_id()))
        .filter(|f| f.layer == ui.layer_id())
        .map_or(f32::INFINITY, |f| f.w)
}

/// Draw what's in a panel `w` wide: it's fitted to that (see [`snug`]).
pub fn fitted<R>(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let id = panel_fit_id();
    let was = ui.data(|d| d.get_temp::<PanelFit>(id));
    let layer = ui.layer_id();
    ui.data_mut(|d| d.insert_temp(id, PanelFit { layer, w }));
    let r = add(ui);
    ui.data_mut(|d| match was {
        Some(was) => {
            d.insert_temp(id, was);
        }
        None => d.remove::<PanelFit>(id),
    });
    r
}

/// Whether this panel is narrow (see [`NARROW_W`]).
pub fn narrow(ui: &egui::Ui) -> bool {
    panel_w(ui) < NARROW_W
}

/// Whether this panel's rows are fitted to one line each (see [`SNUG_W`]):
/// so are a narrow one's.
pub fn snug(ui: &egui::Ui) -> bool {
    panel_w(ui) < SNUG_W
}

/// Whether this panel's lengths leave off the status bar's unit (see
/// [`UNITS_W`]).
pub fn drops_units(ui: &egui::Ui) -> bool {
    panel_w(ui) < UNITS_W
}

/// How wide a small button that says `label` is, with the gap before it.
pub fn small_button_w(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(label.to_string(), font, Color32::WHITE);
    text.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
}

/// A narrow field can omit the status bar's unit. Keep angles and percentages.
pub fn unit<'a>(ui: &egui::Ui, suffix: &'a str) -> &'a str {
    let said = suffix.trim() == crate::units::current().suffix();
    if said && drops_units(ui) { "" } else { suffix }
}

/// Draw what's added next as text alone, a link's color when pointed at:
/// a narrow panel's values, whose boxes would take the room they need.
fn as_text(ui: &mut egui::Ui) {
    let accent = pal_ui(ui).accent;
    let w = &mut ui.visuals_mut().widgets;
    for (v, lit) in [
        (&mut w.inactive, false),
        (&mut w.hovered, true),
        (&mut w.active, true),
        (&mut w.open, true),
    ] {
        v.bg_fill = Color32::TRANSPARENT;
        v.weak_bg_fill = Color32::TRANSPARENT;
        v.bg_stroke = Stroke::NONE;
        v.expansion = 0.0;
        if lit {
            v.fg_stroke.color = accent;
        }
    }
    let s = ui.spacing_mut();
    s.button_padding.x = 0.0;
    s.interact_size.x = 0.0;
    s.icon_width = 0.0;
}

/// A number to set. In a narrow panel it's underlined text, and a field
/// to type in once it's clicked (it's dragged either way).
pub fn number(ui: &mut egui::Ui, field: egui::DragValue) -> Response {
    if !narrow(ui) {
        return ui.add(field);
    }
    ui.scope(|ui| {
        // (The id the field is about to take: focused, it's typed in.)
        let id = ui.next_auto_id();
        if ui.memory(|m| m.has_focus(id)) {
            return ui.add(field);
        }
        as_text(ui);
        let r = ui.add(field);
        let ink = ui.style().interact(&r).fg_stroke.color;
        let y = r.rect.center().y + 7.5;
        ui.painter().hline(r.rect.x_range(), y, Stroke::new(1.0, ink));
        r
    })
    .inner
}

/// What's shown for a setting the selected objects have different values
/// of. (What's chosen for one is for them all, whatever it was.)
pub const MIXED: &str = "?";

/// A [`number`] for `v`, with its unit (`suffix`); `mixed`, it's [`MIXED`]
/// until it's set. Whether a person set it, to what it was or not.
pub fn number_of(
    ui: &mut egui::Ui,
    v: &mut f64,
    mixed: bool,
    suffix: &str,
    build: impl for<'a> FnOnce(egui::DragValue<'a>) -> egui::DragValue<'a>,
) -> (Response, bool) {
    let set = std::cell::Cell::new(false);
    let r = {
        // (A value outside the field's range, as a file can have, stays
        // what it is until it's set: clamped by being shown, it would be
        // "set" by a click in the field, for every object selected.)
        let field = build(egui::DragValue::from_get_set(|to| {
            if let Some(to) = to {
                *v = to;
                set.set(true);
            }
            *v
        })
        .custom_parser(crate::units::number))
        .clamp_existing_to_range(false);
        let field = if mixed {
            field.custom_formatter(|_, _| MIXED.to_string())
        } else {
            field.suffix(suffix.to_string())
        };
        number(ui, field)
    };
    let hand = r.dragged() || r.has_focus() || r.lost_focus();
    (r, set.get() && hand)
}

/// A slider for `v`; `mixed`, its bar alone, without a handle or the part
/// before it filled in, until it's set.
pub fn slider_of(
    ui: &mut egui::Ui,
    v: &mut f64,
    mixed: bool,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
) -> Response {
    bar(ui, egui::Slider::new(v, range), mixed, step)
}

fn bar(ui: &mut egui::Ui, slider: egui::Slider<'_>, mixed: bool, step: f64) -> Response {
    let slider = slider.show_value(false).step_by(step);
    if !mixed {
        return ui.add(slider);
    }
    // (In no scope: it's the same slider when it's set, so it can go on
    // being dragged.)
    let was = ui.visuals().widgets.clone();
    let rail = was.inactive.bg_fill;
    let w = &mut ui.visuals_mut().widgets;
    for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
        v.bg_fill = rail;
        v.fg_stroke = Stroke::NONE;
        v.expansion = 0.0;
    }
    let r = ui.add(
        slider
            .trailing_fill(false)
            .handle_shape(HandleShape::Rect { aspect_ratio: 0.0 }),
    );
    ui.visuals_mut().widgets = was;
    r
}

/// How near its default a slider dragged there is caught by it, points
/// along the bar. (Little: a point is 0.01 mm of some of them, and what's
/// beside the default is to be had too. Typed, or with the arrow keys,
/// it's never caught.)
const CATCH: f32 = 3.0;

/// A [`slider_of`] with a line across its bar at its default, `home`
/// while it's off it: dragged there it's caught by it, and a double-click
/// goes back to it. (The line says so: there's no tip about it.) Whether it was let go at its default, to be unset. (A
/// default at an end of the bar needs no line or catching: the end's
/// enough.)
#[allow(clippy::too_many_arguments)]
pub fn slider_home(
    ui: &mut egui::Ui,
    v: &mut f64,
    mixed: bool,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    home: f64,
) -> (Response, bool) {
    home_of(ui, v, mixed, range, (step, false), home, egui::SliderClamping::Always)
}

fn reset_joins_id() -> egui::Id {
    egui::Id::unique("slider-reset-joins")
}

/// Whether a slider was double-clicked back to its default this frame,
/// its first click having moved it: the two are one step to undo. (Asked
/// once a frame, after the panels are drawn.)
pub fn reset_joins(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(reset_joins_id())).unwrap_or(false)
}

/// [`slider_home`], a value past the range left as it is until it's set.
#[allow(clippy::too_many_arguments)]
pub fn slider_home_past(
    ui: &mut egui::Ui,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    home: f64,
) -> (Response, bool) {
    home_of(ui, v, false, range, (step, false), home, egui::SliderClamping::Edits)
}

/// `v` on a step of a slider whose values are spread (see
/// [`spread_row_of`]): `step` at the small end, 0.1 past 2 and 0.5 past 6.
fn spread_step(v: f64, step: f64, spread: bool) -> f64 {
    if !spread {
        return v;
    }
    let step = step_at(v, step);
    (v / step).round() * step
}

fn step_at(v: f64, step: f64) -> f64 {
    if v < 2.0 { step } else if v < 6.0 { step.max(0.1) } else { step.max(0.5) }
}

#[allow(clippy::too_many_arguments)]
fn home_of(
    ui: &mut egui::Ui,
    v: &mut f64,
    mixed: bool,
    range: std::ops::RangeInclusive<f64>,
    (step, spread): (f64, bool),
    home: f64,
    clamping: egui::SliderClamping,
) -> (Response, bool) {
    let (lo, hi) = (*range.start(), *range.end());
    let within = lo < home && home < hi;
    // The handle's middle goes from `inset` in from one end to the other.
    let shape = if mixed { HandleShape::Rect { aspect_ratio: 0.0 } } else { ui.visuals().handle_shape };
    let inset = |height: f32| {
        height / 2.5
            * match shape {
                HandleShape::Circle => 1.0,
                HandleShape::Rect { aspect_ratio } => aspect_ratio,
            }
    };
    let height = ui.text_style_height(&egui::TextStyle::Body).max(ui.spacing().interact_size.y);
    let travel = (ui.spacing().slider_width - 2.0 * inset(height)).max(1.0);
    // (How far along the bar a value is, 0 to 1.)
    let along = move |v: f64| if spread { (v / lo).ln() / (hi / lo).ln() } else { (v - lo) / (hi - lo) };
    let near = if within { f64::from(CATCH / travel) } else { 0.0 };
    // (Only while it's this one that's held: its id, as it last was. The
    // slider goes over its value whenever it's shown.)
    let key = ui.next_auto_id().with("slider-home");
    let held = ui.data(|d| d.get_temp::<egui::Id>(key)).is_some_and(|id| {
        ui.ctx().is_being_dragged(id) || ui.ctx().drag_stopped_id() == Some(id)
    });
    let slider = egui::Slider::from_get_set(range, |to| {
        if let Some(to) = to {
            *v = if held && (along(to) - along(home)).abs() <= near {
                home
            } else {
                let on = spread_step(to, step, spread);
                // (An arrow key moves it less than a step: a whole one then.)
                if spread && !held && on == *v && (to - *v).abs() > 1e-6 * v.abs() {
                    spread_step(*v + (to - *v).signum() * step_at(*v, step), step, spread)
                } else {
                    on
                }
            };
        }
        *v
    })
    .logarithmic(spread)
    .clamping(clamping);
    // (A spread one's steps are its own: see `spread_step`.)
    let mut r = bar(ui, slider, mixed, if spread { 0.0 } else { step });
    ui.data_mut(|d| d.insert_temp(key, r.id));
    // (By where the pointer is: both clicks can come in one slow frame,
    // which no drag starts or stops in.)
    // (Nor one that's disabled, which the pointer is still over; nor one
    // with no default to go back to.)
    let twice = r.enabled()
        && home.is_finite()
        && r.contains_pointer()
        && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
    // A double-click's first click has usually moved the handle to where
    // it was clicked: the going back is one change with that (see
    // [`reset_joins`]), for one Undo to put back what was there before.
    let now = ui.input(|i| i.time);
    let moved = egui::Id::unique("slider-pressed-to");
    if twice && *v != home {
        let first: Option<(egui::Id, f64)> = ui.data(|d| d.get_temp(moved));
        if first.is_some_and(|(id, t)| id == r.id && now - t < 0.6) {
            ui.data_mut(|d| d.insert_temp(reset_joins_id(), true));
        }
        *v = home;
        r.mark_changed();
    } else if r.changed() && ui.input(|i| i.pointer.primary_pressed()) {
        // (The press that moved it, not the frames of a drag after it.)
        ui.data_mut(|d| d.insert_temp(moved, (r.id, now)));
    }
    let back = (r.drag_stopped() || twice) && *v == home;
    let off = mixed || (*v - home).abs() > step * 1e-3;
    if off && within {
        let inset = inset(r.rect.height());
        let at = |v: f64| {
            let t = along(v).clamp(0.0, 1.0) as f32;
            egui::lerp(r.rect.left() + inset..=r.rect.right() - inset, t)
        };
        // (Not over the handle, which is all but on it.)
        let x = at(home);
        if mixed || (x - at(*v)).abs() > inset + 1.0 {
            let y = r.rect.center().y;
            let half = ui.spacing().slider_rail_height / 2.0 + 2.5;
            let x = ui.painter().round_to_pixel_center(x);
            ui.painter().vline(x, y - half..=y + half, Stroke::new(1.5, pal_ui(ui).secondary));
        }
    }
    (r, back)
}

/// Whether a person is setting a slider: with the pointer, or its keys.
/// (Not by its being shown with the keyboard's focus: a value off its
/// steps is moved onto one by that alone.)
pub fn slid(r: &Response) -> bool {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
    let keyed = || {
        r.ctx.input(|i| {
            [ArrowLeft, ArrowRight, ArrowUp, ArrowDown].iter().any(|&k| i.key_pressed(k))
        })
    };
    r.dragged() || r.clicked() || (r.has_focus() && r.changed() && keyed())
}

/// A checkbox; `mixed`, [`MIXED`] in its box, and a click checks it.
pub fn check_of(ui: &mut egui::Ui, on: &mut bool, label: &str, mixed: bool) -> Response {
    if !mixed {
        return ui.checkbox(on, label);
    }
    let mut none = false;
    let r = ui.checkbox(&mut none, label);
    let mid = Pos2::new(r.rect.left() + ui.spacing().icon_width / 2.0, r.rect.center().y);
    let ink = pal_ui(ui).text;
    let font = FontId::proportional(11.0);
    ui.painter().text(mid, egui::Align2::CENTER_CENTER, MIXED, font, ink);
    if r.changed() {
        *on = true;
    }
    r
}

/// Machine, Fabric and Hoop share a longer field for names and dimensions.
/// Bound the label too, since a combo box's width is only its minimum.
pub fn document_menu(ui: &mut egui::Ui, id: impl egui::AsIdSalt) -> egui::ComboBox<'static> {
    let width = ui.available_width().min(170.0);
    // A compact row shares its UI with the label and already clips at the edge.
    if !narrow(ui) {
        ui.set_max_width(width);
    }
    egui::ComboBox::from_id_salt(id).width(width).truncate()
}

/// What a menu is set to, as it says it: underlined in a narrow panel
/// (see [`ShowValue`]).
pub fn value_text(ui: &egui::Ui, now: impl Into<String>) -> egui::RichText {
    let text = egui::RichText::new(now);
    if narrow(ui) {
        // (In no color of its own, so that the line takes the text's, as
        // it's drawn: a line's is otherwise the text's at rest.)
        text.underline().color(Color32::PLACEHOLDER)
    } else {
        text
    }
}

/// A menu of choices: in a narrow panel just its text, underlined (its
/// text is [`value_text`]'s), that opens it when clicked.
pub trait ShowValue {
    fn show_value<R>(
        self,
        ui: &mut egui::Ui,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<Option<R>>;
}

impl ShowValue for egui::ComboBox<'_> {
    fn show_value<R>(
        self,
        ui: &mut egui::Ui,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        if !narrow(ui) {
            return self.show_ui(ui, add);
        }
        ui.scope(|ui| {
            as_text(ui);
            self.icon(|_, _, _, _| {}).show_ui(ui, add)
        })
        .inner
    }
}

/// Icons painted in a box in a color (one of [`icons::paint`]'s, or the
/// Layers list's marks), and how wide they are.
pub type PaintIcon<'a> = (f32, &'a dyn Fn(&egui::Painter, Rect, Color32));

/// A menu of checkboxes (what `add` puts in it), saying `now` what's on,
/// after `icon`s if it has any, `width` wide at most; pointed at, `all` of
/// it (`now` may be short of it). What `add` returned, if the menu was
/// open.
#[allow(clippy::too_many_arguments)]
pub fn checks_menu<R>(
    ui: &mut egui::Ui,
    id: &str,
    label: egui::Id,
    now: &str,
    all: &str,
    icon: Option<PaintIcon>,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let side = font.size;
    let text: egui::WidgetText = match icon {
        None => value_text(ui, now).into(),
        // (Room before the words for the icon, drawn over it.)
        Some((w, _)) => {
            let mut job = egui::text::LayoutJob::default();
            // (In the menu's own text color, as a menu's words are.)
            job.append(now, w + 4.0, egui::TextFormat::simple(font, Color32::PLACEHOLDER));
            job.into()
        }
    };
    let r = egui::ComboBox::from_id_salt(id)
        .selected_text(text)
        .width(width.min(ui.available_width()))
        .truncate()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_value(ui, add);
    if let Some((w, icon)) = icon {
        let left = r.response.rect.left() + ui.spacing().button_padding.x;
        let place = Rect::from_min_size(
            egui::Pos2::new(left, r.response.rect.center().y - side / 2.0),
            Vec2::new(w, side),
        );
        let c = if ui.is_enabled() { pal_ui(ui).secondary } else { pal_ui(ui).tertiary };
        icon(ui.painter(), place, c);
    }
    r.response.labelled_by(label).on_hover_text(all);
    r.inner
}

/// A slider's length: `usual`, or where rows keep to one line, what's
/// left beside the value after it (up to 38 points, "12.345", and the
/// gap; with the box it has unless the panel's narrow, 56) and `more`
/// points of other controls, but never under 24.
pub fn slider_w(ui: &egui::Ui, usual: f32, more: f32) -> f32 {
    let value = if narrow(ui) { 42.0 } else { 60.0 };
    if snug(ui) {
        (ui.available_width() - value - more).clamp(24.0, usual)
    } else {
        usual
    }
}

/// What a length's unit, where it shows, takes from its slider.
pub const UNIT_W: f32 = 16.0;

/// The track alone, leaving the value column free for a field or button.
pub fn length_slider_width(ui: &egui::Ui) -> f32 {
    slider_w(ui, 100.0, if drops_units(ui) { 0.0 } else { UNIT_W })
}

/// How far in a form's controls start (past its labels' column), for
/// something under them that isn't a row of its own.
pub fn control_indent(ui: &egui::Ui) -> f32 {
    if narrow(ui) { narrow_label_w(ui) + space::XS } else { LABEL_W + space::S }
}

/// A two-column form: labels right-aligned in a fixed column, controls after.
/// In a narrow panel (see [`narrow`]) the column is narrower, and nothing wraps.
pub fn form(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut Form)) {
    form_with(ui, id, true, None, add);
}

/// A form in a dock's panel whose advanced rows show only when `advanced`
/// (or when they've been changed: see [`Form::advanced`]). Returns how many
/// it left out. Its rows are fitted to one line each when the panel's
/// snug (see [`snug`]); wider, controls that still don't fit beside their
/// label go on under it, rather than past the panel's edge.
pub fn form_for(ui: &mut egui::Ui, id: &str, advanced: bool, add: impl FnOnce(&mut Form)) -> usize {
    let right = ui.max_rect().right();
    form_with(ui, id, advanced, Some(right), add)
}

/// What becomes of a panel's advanced rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advanced {
    /// They're among the others.
    Shown,
    /// Below the others, `open` by the panel's More or not. Shut, the
    /// changed ones are among the others, so that nothing out of sight
    /// changes the stitches. Opened, each stays where it is: those that
    /// were among the others are still, and the rest are below, where one
    /// that's changed stays until it's shut. (Afresh for another object:
    /// see [`basic_form`].)
    Folded { open: bool },
}

/// A panel's form, or where its advanced rows are folded away, all of it
/// but those: [`advanced_form`] draws them, with the same `add`. Returns
/// how many it left out. For that, rows that are neither advanced nor rare
/// are drawn when [`Form::basic`] says. `of`: what its settings are of (the
/// object, say), which its rows keep their places for.
pub fn basic_form(
    ui: &mut egui::Ui,
    id: &str,
    of: impl std::hash::Hash + std::fmt::Debug,
    how: Advanced,
    add: impl FnOnce(&mut Form),
) -> usize {
    let right = ui.max_rect().right();
    let of = egui::Id::unique(("form-of", of));
    let kept = ui.make_persistent_id(("form-rows-kept", id));
    let was: Option<(egui::Id, Vec<Asked>)> = ui.data(|d| d.get_temp(kept));
    let placed = was.filter(|w| w.0 == of && how == (Advanced::Folded { open: true })).map(|w| w.1);
    let part = match how {
        Advanced::Folded { open } => Part::Basic { open },
        _ => Part::Whole,
    };
    let (left_out, shown) =
        form_part(ui, id, (how == Advanced::Shown, part, placed), Some(right), add);
    ui.data_mut(|d| match how {
        Advanced::Folded { .. } => {
            d.insert_temp(kept, (of, shown));
        }
        // (None were folded: there are no places to keep.)
        Advanced::Shown => d.remove::<(egui::Id, Vec<Asked>)>(kept),
    });
    left_out
}

/// The advanced rows of a [`basic_form`] that folds them away, under a
/// divider: what's below it is what More opened.
pub fn advanced_form(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut Form)) {
    section_break(ui);
    let right = ui.max_rect().right();
    let kept = ui.make_persistent_id(("form-rows-kept", id));
    let above: Option<(egui::Id, Vec<Asked>)> = ui.data(|d| d.get_temp(kept));
    let above = Some(above.map_or_else(Vec::new, |a| a.1));
    let id = format!("{id}-advanced");
    form_part(ui, &id, (false, Part::Advanced, above), Some(right), add);
}

/// Which advanced row (or rows) [`Form::advanced`] was asked about: where
/// in the code it was. (Not how many had been before it: those come and
/// go.)
type Asked = &'static std::panic::Location<'static>;

/// How tall [`more_button`] is, its divider included.
pub const MORE_H: f32 = 1.0 + space::XS + 24.0;

/// At the bottom of a panel that folds its advanced rows away: More,
/// or Less while they're `open`, under a divider. True when it's clicked.
pub fn more_button(ui: &mut egui::Ui, open: bool) -> bool {
    use zigzag::i18n::trc;
    let label = if open { trc("panel", "Less") } else { trc("panel", "More") };
    // (As far from the divider wherever it is: see `MORE_H`.)
    ui.spacing_mut().item_spacing.y = 0.0;
    hline(ui);
    ui.add_space(space::XS);
    let size = Vec2::new(ui.available_width(), 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let p = pal_ui(ui);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    let ink = if resp.hovered() { p.text } else { p.secondary };
    // The words and a chevron after them, together in the middle.
    const GAP: f32 = 6.0;
    const CHEVRON: f32 = 8.0;
    let mut job = egui::text::LayoutJob::simple_singleline(label.into(), FontId::proportional(12.0), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - GAP - CHEVRON - 12.0);
    let text = ui.painter().layout_job(job);
    let left = rect.center().x - (text.size().x + GAP + CHEVRON) / 2.0;
    let at = Pos2::new(left, rect.center().y - text.size().y / 2.0);
    let mid = Pos2::new(left + text.size().x + GAP + CHEVRON / 2.0, rect.center().y);
    ui.painter().galley(at, text, ink);
    let dy = if open { -2.0 } else { 2.0 };
    let points = vec![
        mid + Vec2::new(-CHEVRON / 2.0, -dy),
        mid + Vec2::new(0.0, dy),
        mid + Vec2::new(CHEVRON / 2.0, -dy),
    ];
    ui.painter().add(egui::Shape::line(points, Stroke::new(1.3, ink)));
    resp.clicked()
}

/// Which of a form's rows are being drawn.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// All it shows.
    Whole,
    /// Those that aren't folded away, the rest being `open` or not.
    Basic { open: bool },
    /// Those that are.
    Advanced,
}

fn form_with(
    ui: &mut egui::Ui,
    id: &str,
    advanced: bool,
    wrap_at: Option<f32>,
    add: impl FnOnce(&mut Form),
) -> usize {
    form_part(ui, id, (advanced, Part::Whole, None), wrap_at, add).0
}

/// What a form shows: every row, or which of them; and, with its advanced
/// ones open, those that have kept their places among the others (none
/// yet: the changed ones do).
type Showing = (bool, Part, Option<Vec<Asked>>);

/// Returns how many rows it left out, and which advanced ones it didn't.
fn form_part(
    ui: &mut egui::Ui,
    id: &str,
    showing: Showing,
    wrap_at: Option<f32>,
    add: impl FnOnce(&mut Form),
) -> (usize, Vec<Asked>) {
    // (The changed rows Basic showed last frame, and whether something is
    // in hand: see [`Form::advanced`].)
    let rows = ui.make_persistent_id(("form-rows-shown", id));
    let was: Vec<Asked> = ui.data(|d| d.get_temp(rows)).unwrap_or_default();
    let in_hand = ui.ctx().egui_is_using_pointer() || ui.memory(|m| m.focused().is_some());
    let w = if wrap_at.is_some() { ui.available_width() } else { f32::INFINITY };
    let (left_out, shown) =
        fitted(ui, w, |ui| {
            form_rows(ui, id, showing, was, in_hand, wrap_at, add)
        });
    ui.data_mut(|d| d.insert_temp(rows, shown.clone()));
    (left_out, shown)
}

fn form_rows(
    ui: &mut egui::Ui,
    id: &str,
    (advanced, part, placed): Showing,
    was: Vec<Asked>,
    in_hand: bool,
    wrap_at: Option<f32>,
    add: impl FnOnce(&mut Form),
) -> (usize, Vec<Asked>) {
    let cell_ids = ui.make_persistent_id(("form-cell-heights", id));
    if narrow(ui) {
        return ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::XS;
                let label_w = narrow_label_w(ui);
                let mut f = Form {
                    ui,
                    tight: Some(label_w),
                    all: advanced,
                    part,
                    heading: None,
                    group: None,
                    mark: false,
                    left_out: 0,
                    placed,
                    was,
                    in_hand,
                    shown: Vec::new(),
                    wrap_at: None,
                    cells: Vec::new(),
                    last_label: egui::Id::unique("form-top"),
                    cell_ids,
                };
                add(&mut f);
                (f.left_out, f.shown)
            })
            .inner;
    }
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([space::S, space::S])
        .min_col_width(LABEL_W)
        .show(ui, |ui| {
            let mut f = Form {
                ui,
                tight: None,
                all: advanced,
                    part,
                    heading: None,
                    group: None,
                mark: false,
                left_out: 0,
                placed,
                was,
                in_hand,
                shown: Vec::new(),
                wrap_at,
                cells: Vec::new(),
                last_label: egui::Id::unique("form-top"),
                cell_ids,
            };
            add(&mut f);
            (f.left_out, f.shown)
        })
        .inner
}

pub const LABEL_W: f32 = 84.0;

/// The size a label is in a form's column of them: the usual one, or
/// smaller where it's a little too wide for it (as some are in a wider
/// font than the Mac's), which would push its row's start out. At 10 points
/// it may start in the panel's margin; one that would start before the
/// panel does, and be cut off, is smaller still.
fn label_size(ui: &egui::Ui, label: &str) -> f32 {
    let size = egui::TextStyle::Body.resolve(ui.style()).size;
    let w = label_text_w(ui, label);
    let in_margin = size * (LABEL_W + space::M - 1.0) / w;
    (size * LABEL_W / w).clamp(10.0, size).min(in_margin).max(8.0)
}

/// How wide a label is at the usual size.
fn label_text_w(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter().layout_no_wrap(label.to_owned(), font, Color32::WHITE).size().x.max(1.0)
}

/// How far into a form's column of labels, which end together, this one
/// starts.
pub fn label_start(ui: &egui::Ui, label: &str) -> f32 {
    (LABEL_W - label_text_w(ui, label)).max(0.0)
}

/// The labels' column at its narrowest, in a narrow panel.
const NARROW_LABEL_W: f32 = 58.0;

/// How wide a narrow panel's labels' column is (`ui` the whole panel's):
/// its values' starts [`space::XS`] after it.
pub fn narrow_label_w(ui: &egui::Ui) -> f32 {
    (ui.available_width() * 0.34).clamp(NARROW_LABEL_W, LABEL_W)
}

/// Before a row's first icon button, in a narrow panel: the icon itself,
/// not the room around it, starts where the other rows' values do.
pub fn icons_flush(ui: &mut egui::Ui) {
    ui.add_space(-(PANEL_ICON * 0.22));
}

/// The room a [`named_number`]'s name takes, its number after it.
pub const NUMBER_NAME_W: f32 = 13.0;

/// A number with its name, a letter or so, before it, `w` wide in all: so
/// that those over one another line up.
pub fn named_number(ui: &mut egui::Ui, w: f32, name: &str, field: egui::DragValue) -> Response {
    let size = Vec2::new(w, ui.spacing().interact_size.y);
    let row = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, row, |ui| {
        ui.set_min_width(w);
        ui.spacing_mut().item_spacing.x = 3.0;
        if !name.is_empty() {
            // (Letters aren't all as wide: the numbers start together.)
            let text = egui::RichText::new(name).size(11.0).color(pal_ui(ui).secondary);
            let start = ui.cursor().left();
            ui.label(text);
            let gap = start + NUMBER_NAME_W - ui.cursor().left();
            if gap > 0.0 {
                ui.add_space(gap);
            }
        }
        number(ui, field)
    })
    .inner
}

pub struct Form<'a> {
    pub ui: &'a mut egui::Ui,
    /// In a narrow panel, how wide the labels' column is: every row is one
    /// line, its label and its controls cut short to fit.
    tight: Option<f32>,
    /// Every row shows (Advanced), not only the basic ones.
    all: bool,
    /// Which rows are being drawn.
    part: Part,
    /// A group's heading, drawn before the first of its rows there is.
    heading: Option<String>,
    /// The group being drawn: its label, how many rows it had last time,
    /// and how many it's had so far.
    group: Option<(String, usize, usize)>,
    /// The next row is an advanced one shown in Basic because it's been
    /// changed: its label says so.
    mark: bool,
    /// Advanced rows left out.
    left_out: usize,
    /// With the advanced rows open, those among the others: see
    /// [`Showing`].
    placed: Option<Vec<Asked>>,
    /// Which advanced rows Basic showed last frame, whether a control is
    /// in hand (the pointer down on one, or one typed in), and which it
    /// shows this frame.
    was: Vec<Asked>,
    in_hand: bool,
    shown: Vec<Asked>,
    /// Where rows wrap (a panel's edge), or nowhere.
    wrap_at: Option<f32>,
    /// The wrapping cells there have been, this frame: each one's name (its
    /// row's label; a wide row's, the label before it) and how many of that
    /// name. A cell's height is remembered by these, not by how far down
    /// the form it is: rows coming and going (another stitch type, Advanced)
    /// leave the others' where they were.
    cells: Vec<(egui::Id, usize)>,
    /// The last row's label, naming the wide rows after it.
    last_label: egui::Id,
    /// Where they're remembered: this form's, by its own id.
    cell_ids: egui::Id,
}

/// What the dot by a changed advanced setting means.
fn changed_tip() -> &'static str {
    zigzag::i18n::tr(
        "An advanced setting, shown because it's been changed. Reset to Defaults puts it back.",
    )
}

/// The dot by a changed advanced setting's label, which says what it is
/// when it, or a little round it, is pointed at.
fn changed_dot(ui: &egui::Ui, at: Pos2) {
    ui.painter().circle_filled(at, 2.5, pal_ui(ui).accent);
    let near = Rect::from_center_size(at, Vec2::new(16.0, 22.0));
    let id = ui.next_auto_id().with("changed-dot");
    ui.interact(near, id, Sense::hover()).on_hover_text(changed_tip());
}

impl Form<'_> {
    /// Whether to show an advanced row (or rows): always in Advanced; in
    /// Basic only when `changed` from what the fabric would do, so that
    /// nothing out of sight changes the stitches (an agent's change
    /// included). Such a row's label is marked.
    ///
    /// A row that's showing stays while a control is in hand: dragged
    /// through the value it had before it was changed (a slider across
    /// its default), it would otherwise go from under the pointer.
    ///
    /// Where they're folded away, see [`Advanced::Folded`].
    #[track_caller]
    pub fn advanced(&mut self, changed: bool) -> bool {
        if self.all {
            return true;
        }
        let k = std::panic::Location::caller();
        let show = match &self.placed {
            // (Those that aren't among the others. They've no dots, all
            // of them being advanced.)
            Some(above) if self.part == Part::Advanced => return !above.contains(&k),
            Some(placed) => placed.contains(&k),
            None => changed || (self.in_hand && self.was.contains(&k)),
        };
        // (One that's been put back can keep its place, without its dot.)
        self.mark = show && changed;
        if show {
            self.shown.push(k);
        } else {
            self.left_out += 1;
        }
        show
    }

    /// Whether to show a row whose usual value is the only one most people
    /// want: only when it's `changed` (marked, like a changed advanced
    /// row), never among the advanced rows, so a ticked box that does
    /// nothing for them isn't there to read. Like [`Self::advanced`], it
    /// stays while a control is in hand, so putting it back doesn't pull
    /// it from under the pointer.
    #[track_caller]
    pub fn only_changed(&mut self, changed: bool) -> bool {
        if self.part == Part::Advanced {
            return false;
        }
        let k = std::panic::Location::caller();
        let show = changed || (self.in_hand && self.was.contains(&k));
        self.mark = show && changed;
        if show {
            self.shown.push(k);
        }
        show
    }

    /// Whether to show rows that are always there: not while the advanced
    /// ones below them are drawn.
    pub fn basic(&self) -> bool {
        self.part != Part::Advanced
    }

    /// Whether to show a row few designs need: in the Compact layout it's
    /// one of the advanced ones, shown when it's `changed`; otherwise it's
    /// always there.
    #[track_caller]
    pub fn rare(&mut self, changed: bool) -> bool {
        if !compact(self.ui.ctx()) || self.part == Part::Whole {
            return self.basic();
        }
        let show = self.advanced(changed);
        // (No dot: it isn't always one that Reset to Defaults puts back.)
        self.mark = false;
        show
    }

    /// Give a narrow form room for a longer label while leaving most of
    /// the row for the controls. Call before drawing the first row.
    pub fn fit_narrow_label(&mut self, label: &str) {
        if let Some(w) = &mut self.tight {
            let text = self.ui.painter().layout_no_wrap(
                label.to_owned(), FontId::proportional(11.0), pal_ui(self.ui).secondary,
            );
            let limit = (self.ui.available_width() * 0.45).min(LABEL_W);
            *w = w.max(text.size().x.ceil().min(limit));
        }
    }

    /// One row: a right-aligned label and whatever `add` puts next to it.
    /// Returns the label's id so controls can be `labelled_by` it.
    /// (What in it has no name of its own has `label`: a number's only
    /// name is its unit, which it may not show.)
    pub fn row<R>(&mut self, label: &str, add: impl FnOnce(&mut egui::Ui, egui::Id) -> R) -> R {
        let p = pal_ui(self.ui);
        let marked = std::mem::take(&mut self.mark);
        if let Some(w) = self.tight {
            return tight_line(self.ui, |ui| {
                let l = ui
                    .allocate_ui_with_layout(
                        Vec2::new(w, 22.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_size(Vec2::new(w, 22.0));
                            if marked {
                                let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                                changed_dot(ui, dot.center());
                            }
                            let text = egui::RichText::new(label).size(11.0).color(p.secondary);
                            ui.add(egui::Label::new(text).truncate())
                        },
                    )
                    .inner;
                let l = if marked {
                    l.on_hover_text(changed_tip())
                } else {
                    l
                };
                ui.label_inputs_by(l.id, |ui| add(ui, l.id))
            });
        }
        let put_label = |ui: &mut egui::Ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(LABEL_W, 22.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let mut text = egui::RichText::new(label).color(p.secondary);
                    if !snug(ui) {
                        text = text.size(label_size(ui, label));
                    }
                    let text = egui::Label::new(text);
                    // (Within its column, and clear of its dot.)
                    let l = if snug(ui) {
                        let w = LABEL_W - if marked { 6.0 + space::S } else { 0.0 };
                        ui.scope(|ui| {
                            ui.set_max_width(w);
                            ui.add(text.truncate())
                        })
                        .inner
                    } else {
                        ui.add(text)
                    };
                    if marked {
                        // (A dot before the label: an advanced setting,
                        // changed.)
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                        changed_dot(ui, dot.center());
                        l.on_hover_text(changed_tip())
                    } else {
                        l
                    }
                },
            )
            .inner
        };
        // A row whose controls wrap to more lines: its label level with the
        // first of them, not halfway down.
        self.last_label = egui::Id::unique(label);
        let key = self.cell_key(egui::Id::unique(("row", label)));
        let tall = self
            .wrap_at
            .and_then(|_| self.ui.data(|d| d.get_temp::<f32>(key)))
            // (One line of icons is a little taller than the label, which
            // is halfway down it.)
            .filter(|&h| h > PANEL_ICON + 1.0);
        let l = match tall {
            Some(h) => {
                self.ui
                    .allocate_ui_with_layout(
                        Vec2::new(LABEL_W, h),
                        egui::Layout::top_down(egui::Align::Max),
                        put_label,
                    )
                    .inner
            }
            None => put_label(self.ui),
        };
        let r = match self.wrap_at {
            Some(right) if snug(self.ui) => self.cell(right, key, false, |ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.label_inputs_by(l.id, |ui| add(ui, l.id))
            }),
            Some(right) => self.cell(right, key, true, |ui| ui.label_inputs_by(l.id, |ui| add(ui, l.id))),
            None => self.ui.horizontal(|ui| ui.label_inputs_by(l.id, |ui| add(ui, l.id))).inner,
        };
        self.ui.end_row();
        r
    }

    /// Keep the selector and its arrow on one line, including when the
    /// selector needs to switch from segments to a menu in a narrow panel.
    /// No arrow when there are no applicable details.
    pub fn disclosure_row<R>(
        &mut self,
        label: &str,
        id: egui::Id,
        changed: Option<bool>,
        options_label: Option<&str>,
        add: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
    ) -> (R, bool) {
        self.row(label, |ui, lid| {
            let result = add(ui, lid);
            let Some(changed) = changed else {
                return (result, false);
            };
            let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
            let tip = if open { zigzag::i18n::tr("Collapse") } else { zigzag::i18n::tr("Expand") };
            if disclosure_button(ui, options_label.unwrap_or(label), options_label.unwrap_or(tip), &mut open, changed) {
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            (result, open)
        })
    }

    /// A full-width inset below the selector. Its own columns keep padding
    /// and longer labels from shifting any of the surrounding rows.
    pub fn details(&mut self, id: egui::Id, add: impl FnOnce(&mut Form)) {
        let ui = &mut *self.ui;
        let padding = if narrow(ui) { space::S } else { space::M };
        let mut outline = ui.max_rect().expand2(Vec2::new(space::XS, 0.0));
        outline.min.y = ui.cursor().top();
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(id)
                .max_rect(outline.shrink(padding))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        const DETAILS_ID: &str = "details";
        form_for(&mut inner, DETAILS_ID, true, add);
        outline.max.y = inner.min_rect().bottom() + padding;
        ui.painter().rect_stroke(
            outline,
            6.0,
            Stroke::new(1.0, pal_ui(ui).control_border),
            egui::StrokeKind::Inside,
        );
        // Reserve just the height. The frame spans both columns of the grid.
        ui.allocate_space(Vec2::new(0.0, outline.height()));
        ui.end_row();
    }

    /// Rows that belong together and whose controls say what they are
    /// (checkboxes, a row of icons): [`Form::item`]s. In a narrow panel
    /// they're under `label`, set in from it, unless there's only one (and
    /// it isn't all the group is: it has a label of its own), which is a
    /// row like any other; otherwise each has its own.
    pub fn group<R>(&mut self, label: &str, add: impl FnOnce(&mut Self) -> R) -> R {
        self.heading = self.tight.is_some().then(|| label.to_string());
        let key = self.cell_key(egui::Id::unique(("group", label)));
        let had = self.ui.data(|d| d.get_temp::<usize>(key));
        self.group = Some((label.to_string(), had.unwrap_or(0), 0));
        let r = add(self);
        self.heading = None;
        let has = self.group.take().map_or(0, |g| g.2);
        if had != Some(has) {
            self.ui.data_mut(|d| d.insert_temp(key, has));
            if self.tight.is_some() && (has == 1 || had == Some(1)) {
                // (Drawn again before it's seen.)
                self.ui.ctx().request_discard("a group's rows came or went");
            }
        }
        r
    }

    /// One row of a [`Form::group`]; `label` is its own, where there's
    /// room for it.
    pub fn item<R>(&mut self, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let mut alone = false;
        if let Some((name, had, so_far)) = &mut self.group {
            *so_far += 1;
            alone = *had == 1 && name != label;
        }
        if self.tight.is_none() || alone {
            return self.row(label, |ui, _| add(ui));
        }
        let marked = std::mem::take(&mut self.mark);
        let p = pal_ui(self.ui);
        if let Some(heading) = self.heading.take() {
            tight_line(self.ui, |ui| {
                ui.set_min_height(22.0);
                let text = egui::RichText::new(heading).size(11.0).color(p.secondary);
                ui.add(egui::Label::new(text).truncate());
            });
        }
        tight_line(self.ui, |ui| {
            // (An advanced setting's dot is in the room it's set in by.)
            ui.spacing_mut().item_spacing.x = 0.0;
            let (dot, _) = ui.allocate_exact_size(Vec2::new(space::S, 22.0), Sense::hover());
            ui.spacing_mut().item_spacing.x = space::XS;
            if marked {
                changed_dot(ui, dot.left_center() + Vec2::new(2.5, 0.0));
            }
            add(ui)
        })
    }

    /// In a narrow panel, a divider between the rows before it and after.
    pub fn narrow_break(&mut self) {
        if self.tight.is_some() {
            section_break(self.ui);
        }
    }

    /// A divider across the panel, between the rows before it and after.
    pub fn divider(&mut self) {
        if self.tight.is_some() {
            return section_break(self.ui);
        }
        let ui = &mut *self.ui;
        let row = Rect::from_min_size(ui.cursor().min, Vec2::new(0.0, ui.spacing().interact_size.y));
        let left = ui.max_rect().left();
        let right = self.wrap_at.unwrap_or(ui.max_rect().right());
        let stroke = Stroke::new(1.0, pal_ui(ui).separator);
        ui.painter().hline(left..=right, row.center().y, stroke);
        // (Just its height: the line spans both columns of the grid.)
        ui.allocate_space(row.size());
        ui.end_row();
    }

    /// A line of controls that keeps to the form's columns itself (see
    /// [`narrow_label_w`]); with its label where there's room for it.
    pub fn columns<R>(&mut self, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        if self.tight.is_none() {
            return self.row(label, |ui, _| add(ui));
        }
        tight_line(self.ui, add)
    }

    /// A full-width row without a label (notes, checkbox groups).
    pub fn wide(&mut self, add: impl FnOnce(&mut egui::Ui)) {
        if self.tight.is_some() {
            self.ui.horizontal_wrapped(add);
            return;
        }
        self.ui.label("");
        match self.wrap_at {
            Some(right) => {
                let key = self.cell_key(egui::Id::unique(("wide", self.last_label)));
                self.cell(right, key, true, add);
            }
            None => {
                self.ui.horizontal_wrapped(add);
            }
        }
        self.ui.end_row();
    }

    /// Where a wrapping cell's height is remembered: by its name, and how
    /// many of that name came before it in the form (two rows with one
    /// label are two cells).
    fn cell_key(&mut self, name: egui::Id) -> egui::Id {
        let nth = match self.cells.iter_mut().find(|(n, _)| *n == name) {
            Some((_, count)) => {
                *count += 1;
                *count
            }
            None => {
                self.cells.push((name, 0));
                0
            }
        };
        self.cell_ids.with((name, nth))
    }

    /// A row's controls, up to `right` (a panel's edge), where they go on
    /// to another line if they `wrap`. Placed as
    /// wide as the rest of the panel and as tall as they were last frame,
    /// said outright: a grid lays a cell out at its first line's height,
    /// centred in the row, and a cell that wraps to more lines would start
    /// low and run into the row under it. (On a grid's first frame its
    /// column is narrower than the panel, too.)
    fn cell<R>(
        &mut self,
        right: f32,
        key: egui::Id,
        wrap: bool,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        let w = (right - self.ui.cursor().left()).max(0.0);
        let line = self.ui.spacing().interact_size.y;
        let was = self.ui.data(|d| d.get_temp::<f32>(key));
        let (inner, content) = self
            .ui
            .allocate_ui_with_layout(
                Vec2::new(w, was.unwrap_or(line)),
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(wrap),
                |ui| {
                    // (Measured on its own, in a line's height: the cell is
                    // as tall as asked, and what's centred in it would move
                    // down with it.)
                    // (One line of icons is as tall as they are, from its
                    // start: what's before the first of them is level with
                    // it, not with where a line of text would be.)
                    let one = was.filter(|&h| h <= PANEL_ICON + 1.0).unwrap_or(line);
                    let first = Rect::from_min_size(ui.max_rect().min, Vec2::new(w, one));
                    let r = ui.scope_builder(egui::UiBuilder::new().max_rect(first), add);
                    (r.inner, r.response.rect.height())
                },
            )
            .inner;
        let now = content.max(line);
        if was.is_none_or(|h| (h - now).abs() > 0.5) {
            // (Not shown at the wrong height: laid out again.)
            self.ui.data_mut(|d| d.insert_temp(key, now));
            self.ui.ctx().request_discard("a form row's height");
        }
        inner
    }
}

/// A narrow panel's row: one line, what doesn't fit cut short with "…".
fn tight_line<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        add(ui)
    })
    .inner
}

/// The decimals of a length set `step` mm at a time, shown in `u`.
fn length_decimals(u: crate::units::Unit, step: f64) -> usize {
    u.decimals().max((u.mm() / step).log10().ceil() as usize)
}

/// `mm` with its unit, as a [`length_of`] with the same `step` has it: a
/// readout's one decimal would make 0.25 mm into 0.2.
pub fn length_said(mm: f64, step: f64) -> String {
    let u = crate::units::current();
    format!("{:.*} {}", length_decimals(u, step), mm / u.mm(), u.suffix())
}

/// Lengths are stored in mm. Convert only at the field boundary, preserving
/// an unrounded value when the unit changes or the field just gets focus.
pub fn length_of(
    ui: &mut egui::Ui,
    mm: &mut f64,
    mixed: bool,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
) -> (Response, bool) {
    length_field(ui, mm, mixed.then_some(MIXED), range, step)
}

/// A length that can show a label in place of the number until set.
/// Typing the starting value still counts as an edit in that case.
pub fn length_field(
    ui: &mut egui::Ui,
    mm: &mut f64,
    placeholder: Option<&'static str>,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
) -> (Response, bool) {
    let u = crate::units::current();
    let k = u.mm();
    let suffix = format!(" {}", u.suffix());
    let suffix = if placeholder.is_some() { "" } else { unit(ui, &suffix) };
    let mut shown = *mm / k;
    let decimals = length_decimals(u, step);
    let (r, set) = number_of(ui, &mut shown, false, suffix, |d| {
        let field = d.range(range.start() / k..=range.end() / k)
            .speed(step / k)
            .fixed_decimals(decimals)
            .custom_parser(move |s| u.parse(s));
        match placeholder {
            Some(text) => field.custom_formatter(move |_, _| text.to_owned()),
            None => field,
        }
    });
    if set || r.changed() {
        *mm = shown * k;
    }
    let changed = r.changed();
    (r, if placeholder.is_some() { set } else { changed })
}

/// Slider plus an editable value field, for a setting that falls back to a
/// default until changed. Returns the slider's response. (A `default`
/// that's not a number, for a value that has none: nothing is marked on
/// the bar, and the value is never unset.)
#[allow(clippy::too_many_arguments)]
pub fn value_row(
    f: &mut Form,
    label: &str,
    value: &mut Option<f64>,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    step: f64,
    tip: &str,
) -> Response {
    value_row_of(f, label, value, default, range, suffix, step, tip, false).0
}

/// [`value_row`], `mixed` while the selected objects have different values
/// of it. Whether it was set then, too, if only to what `value` was.
#[allow(clippy::too_many_arguments)]
pub fn value_row_of(
    f: &mut Form,
    label: &str,
    value: &mut Option<f64>,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    step: f64,
    tip: &str,
    mixed: bool,
) -> (Response, bool) {
    row_of(f, label, value, default, range, suffix, (step, false), tip, mixed)
}

/// [`value_row_of`] for a value with a wide range, whose small ones differ
/// as much as its large ones do: as far along the slider from 0.5 to 1 as
/// from 5 to 10.
#[allow(clippy::too_many_arguments)]
pub fn spread_row_of(
    f: &mut Form,
    label: &str,
    value: &mut Option<f64>,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    step: f64,
    tip: &str,
    mixed: bool,
) -> (Response, bool) {
    row_of(f, label, value, default, range, suffix, (step, true), tip, mixed)
}

#[allow(clippy::too_many_arguments)]
fn row_of(
    f: &mut Form,
    label: &str,
    value: &mut Option<f64>,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    (step, spread): (f64, bool),
    tip: &str,
    mixed: bool,
) -> (Response, bool) {
    f.row(label, |ui, lid| {
        let usual = (default / step).round() * step;
        let shown = value.unwrap_or(usual);
        let mut v = shown;
        // (Wide enough for what the value is now: a control narrower than
        // its value would pull the value in just by being shown.)
        let range = range.start().min(shown)..=range.end().max(shown);
        let length = suffix == " mm";
        let decimals = if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else { 2 };
        let suffix = unit(ui, suffix);
        ui.spacing_mut().slider_width = if length {
            length_slider_width(ui)
        } else {
            slider_w(ui, 100.0, if suffix.len() > 2 { UNIT_W } else { 0.0 })
        };
        let (r, back) =
            home_of(ui, &mut v, mixed, range.clone(), (step, spread), usual, egui::SliderClamping::Always);
        let r = r.labelled_by(lid);
        let r = if tip.is_empty() {
            r
        } else {
            r.on_hover_text(tip)
        };
        if !slid(&r) {
            v = shown;
        }
        let (field, typed) = if length {
            length_of(ui, &mut v, mixed, range, step)
        } else {
            number_of(ui, &mut v, mixed, suffix, |d| {
                d.range(range).speed(step).fixed_decimals(decimals)
            })
        };
        // Only a change someone made counts: the slider snaps to its steps,
        // and a value that isn't on one would be moved by being shown.
        let touched = r.dragged()
            || r.clicked()
            || r.has_focus()
            || field.dragged()
            || field.has_focus()
            || field.lost_focus();
        let mut set = mixed && (slid(&r) || typed);
        let mut r = r;
        if set || ((r.changed() || field.changed()) && touched && v != shown) {
            *value = Some(v);
            r.mark_changed();
        }
        // Back at its default: unset, as it was before it was changed.
        // (Not till it's let go: a row that's only there for being set
        // would go from under the pointer dragging it past.)
        if back && (mixed || value.is_some()) {
            *value = None;
            set = mixed;
            r.mark_changed();
        }
        (r, set)
    })
}

const DISCLOSURE_WIDTH: f32 = 42.0;

pub fn disclosure_button(
    ui: &mut egui::Ui,
    label: &str,
    tip: &str,
    open: &mut bool,
    changed: bool,
) -> bool {
    // In a compact row the gap shares the space left for the button.
    let size = Vec2::new(ui.available_width().clamp(34., DISCLOSURE_WIDTH), 22.);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let clicked = r.clicked();
    if clicked {
        *open = !*open;
    }
    ui.ctx().accesskit_node_builder(r.id, |node| node.set_expanded(*open));
    let p = pal_ui(ui);
    if r.is_pointer_button_down_on() || r.hovered() {
        ui.painter().rect_filled(rect, 5., if r.is_pointer_button_down_on() { p.pressed } else { p.hover });
    }
    let color = if !ui.is_enabled() { p.tertiary } else if changed { p.accent } else { p.secondary };
    let mid = rect.center();
    for dx in [-5., 0., 5.] {
        ui.painter().circle_filled(mid + Vec2::new(dx - 7., 0.), 1.5, color);
    }
    let chevron = mid + Vec2::new(10., 0.);
    let dy = if *open { -1.65 } else { 1.65 };
    ui.painter().add(egui::Shape::line(
        vec![chevron + Vec2::new(-3.5, -dy), chevron + Vec2::new(0., dy), chevron + Vec2::new(3.5, -dy)],
        Stroke::new(1.45, color),
    ));
    r.on_hover_text(tip);
    clicked
}

/// A borderless square icon button (toolbar / tool strip style).
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    size: f32,
) -> Response {
    icon_control(ui, icon, label, selected, size).on_hover_text(label)
}

/// The same button with an accessible name, for callers supplying their own tooltip.
pub fn icon_control(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    size: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    paint_icon_control(ui, rect, &resp, icon, selected, selected);
    resp
}

fn paint_icon_control(
    ui: &egui::Ui,
    rect: Rect,
    resp: &Response,
    icon: Icon,
    selected: bool,
    accent: bool,
) {
    let p = pal_ui(ui);
    let enabled = ui.is_enabled();
    let bg = if selected {
        Some(selected_bg(p))
    } else if resp.is_pointer_button_down_on() {
        Some(p.pressed)
    } else if resp.hovered() && enabled {
        Some(p.hover)
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, 6.0, bg);
    }
    let c = if !enabled {
        p.tertiary
    } else if accent {
        p.accent
    } else {
        p.secondary
    };
    icons::paint(ui.painter(), rect.shrink(rect.width() * 0.22), icon, c);
}

/// How big an [`icon_menu`]'s icon is (a square, but for what's left off it
/// above and below), and its arrow in a narrow panel.
const MENU_ICON: f32 = 18.0;
const SMALL_ARROW: f32 = 7.0;

/// How wide an [`icon_menu`] is.
pub fn icon_menu_w(ui: &egui::Ui) -> f32 {
    let gap = ui.spacing().icon_spacing;
    if narrow(ui) {
        MENU_ICON + gap + SMALL_ARROW
    } else {
        MENU_ICON + gap + ui.spacing().icon_width + 2.0 * ui.spacing().button_padding.x
    }
}

/// A menu of choices like the others, at the end of a row, in `rect`, that
/// shows what's chosen in it by its icon alone ([`MIXED`] for none). Its
/// name is `label`, and what's chosen `now`. (In a narrow panel it keeps a
/// small arrow: there's no underlined text to say it's a menu.)
pub fn icon_menu<R>(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    icon: Option<Icon>,
    label: &str,
    now: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let small = narrow(&ui);
    if small {
        as_text(&mut ui);
        ui.spacing_mut().icon_width = SMALL_ARROW;
    }
    let menu = egui::ComboBox::from_id_salt(id).width(rect.width()).height(400.0);
    let menu = match icon {
        Some(icon) => menu.selected_text(egui::Atom::paint([MENU_ICON, 14.0], move |ui, args| {
            let square = Rect::from_center_size(args.rect.center(), Vec2::splat(MENU_ICON));
            icons::paint(ui.painter(), square, icon, args.fallback_text_color);
        })),
        None => menu.selected_text(MIXED),
    };
    let menu = if small {
        menu.icon(|ui, rect, visuals, _| {
            let r = Rect::from_center_size(rect.center(), Vec2::splat(SMALL_ARROW / 0.7));
            menu_arrow(ui.painter(), r, visuals.fg_stroke.color);
        })
    } else {
        menu
    };
    let shown = menu.show_ui(&mut ui, add);
    name_menu(shown.response, label, now);
    shown.inner
}

/// Name a menu that has no label beside it (`label`), for what it's set to
/// (`now`) to be told from others', and say both when it's pointed at.
pub fn name_menu(menu: Response, label: &str, now: &str) -> Response {
    menu.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, menu.enabled(), label);
        info.current_text_value = Some(now.to_string());
        info
    });
    menu.on_hover_text([label, now].join(": "))
}

/// The arrow of every menu of choices, in the square `rect`: an
/// [`egui::ComboBox`]'s own, for what can't be one. (A chevron is for what
/// folds open in place, and for menus that aren't settings.)
pub fn menu_arrow(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = Rect::from_center_size(rect.center(), Vec2::new(rect.width() * 0.7, rect.height() * 0.45));
    painter.add(egui::Shape::rotated_triangle(r, 0.0, color));
}

/// Mac segmented control. Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    segmented_of(ui, id, value, options, false)
}

/// [`segmented`], none of them on while it's `mixed`: then choosing any
/// counts, `value`'s own too.
pub fn segmented_of<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    options: &[(T, &str)],
    mixed: bool,
) -> bool {
    segmented_tips_of(ui, id, value, options, &[], mixed)
}

/// [`segmented_of`], each option with hover text from `tips` (in order).
pub fn segmented_tips_of<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    options: &[(T, &str)],
    tips: &[&str],
    mixed: bool,
) -> bool {
    let p = pal_ui(ui);
    let font = FontId::proportional(12.0);
    let text: Vec<f32> = options
        .iter()
        .map(|(_, l)| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), p.text)
                .size()
                .x
        })
        .collect();
    // Room either side of each label; less in a panel with less room, to
    // fit it, and where it still doesn't fit, a menu instead.
    let mut pad = 22.0;
    if panel_w(ui).is_finite() && !options.is_empty() {
        let room = ui.available_width() - 4.0 - text.iter().sum::<f32>();
        pad = (room / options.len() as f32).min(22.0);
        if pad < 8.0 {
            let was = *value;
            let mut changed = false;
            let now = options.iter().find(|o| o.0 == was && !mixed).map_or(MIXED, |o| o.1);
            egui::ComboBox::from_id_salt(id)
                .selected_text(value_text(ui, now))
                .width(ui.available_width())
                .truncate()
                .show_value(ui, |ui| {
                    for (k, (v, label)) in options.iter().enumerate() {
                        let on = !mixed && *v == was;
                        let mut r = ui.selectable_label(on, *label);
                        if let Some(t) = tips.get(k) {
                            r = r.on_hover_text(*t);
                        }
                        if r.clicked() && !on {
                            *value = *v;
                            changed = true;
                        }
                    }
                });
            return changed;
        }
    }
    let widths: Vec<f32> = text.iter().map(|t| t + pad).collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, 24.0), Sense::hover());
    let track = shade(&p, Color32::from_rgb(227, 227, 229), Color32::from_rgb(28, 28, 30), || {
        if p.dark {
            mix_rgb(p.desk, p.dock, 0.35)
        } else {
            mix_rgb(p.header, p.desk, 0.45)
        }
    });
    ui.painter().rect_filled(rect, 7.0, track);
    let mut x = rect.left() + 2.0;
    let mut changed = false;
    for (k, ((v, label), w)) in options.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(x, rect.top() + 2.0),
            Vec2::new(*w, rect.height() - 4.0),
        );
        let mut resp = ui.interact(r, ui.make_persistent_id((id, k)), Sense::click());
        if let Some(t) = tips.get(k) {
            resp = resp.on_hover_text(*t);
        }
        let on = !mixed && *value == *v;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, *label));
        if on {
            let sel = shade(&p, Color32::WHITE, Color32::from_rgb(99, 99, 102), || {
                if p.dark { mix_rgb(p.control, p.text, 0.20) } else { p.control }
            });
            ui.painter().rect_filled(r, 5.0, sel);
            if !p.dark {
                ui.painter().rect_stroke(
                    r,
                    5.0,
                    Stroke::new(0.5, Color32::from_black_alpha(30)),
                    egui::StrokeKind::Inside,
                );
            }
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 5.0, p.hover);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            p.text,
        );
        if resp.clicked() && !on {
            *value = *v;
            changed = true;
        }
        x += w;
    }
    changed
}

/// The heading of a section that folds away: a chevron and its name, the
/// whole row to click. `open` is how it stands; the caller keeps that
/// (in the settings, so it's the same next time: see `Prefs::fold_open`)
/// and draws what's under it when it's open.
pub fn fold_header(ui: &mut egui::Ui, title: &str, open: bool) -> Response {
    let p = pal_ui(ui);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
    let ink = if resp.hovered() { p.text } else { p.secondary };
    let chevron = Rect::from_center_size(
        Pos2::new(rect.left() + 5.0, rect.center().y),
        Vec2::splat(9.0),
    );
    icons::paint(
        ui.painter(),
        chevron,
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        ink,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        p.text,
    );
    resp
}

/// A thin horizontal separator line.
pub fn hline(ui: &mut egui::Ui) {
    let p = pal_ui(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.center().y, Stroke::new(1.0, p.separator));
}

fn callout_frame(p: &Pal, color: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(color.gamma_multiply(if p.dark { 0.18 } else { 0.12 }))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(space::S as i8, space::XS as i8 + 2))
}

/// The most lines of a [`callout_brief`] there are until it's clicked.
const BRIEF_LINES: usize = 2;

/// A [`callout`] of what a check says (see `checks::brief`): where that's
/// more than a couple of lines, only what it's about, till it's clicked
/// for the rest, and again to put that away. `id`: what it's of, and which
/// it is.
pub fn callout_brief(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    color: Color32,
    icon: Icon,
    text: &str,
) {
    const ICON: f32 = 14.0;
    const CHEVRON: f32 = 9.0;
    let p = pal_ui(ui);
    let frame = callout_frame(&p, color);
    let gap = ui.spacing().item_spacing.x;
    let room = ui.available_width() - frame.total_margin().sum().x - ICON - gap;
    let lay = |ui: &egui::Ui, text: &str, w: f32, most: usize| {
        let font = FontId::proportional(12.0);
        let mut job = egui::text::LayoutJob::simple(text.into(), font, p.text, w.max(20.0));
        job.wrap.max_rows = most;
        ui.painter().layout_job(job)
    };
    if lay(ui, text, room, usize::MAX).rows.len() <= BRIEF_LINES {
        return callout(ui, color, icon, text);
    }
    let id = ui.make_persistent_id(("callout", id));
    let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let w = room - CHEVRON - gap;
    let galley = if open {
        lay(ui, text, w, usize::MAX)
    } else {
        lay(ui, &zigzag::checks::brief(text), w, BRIEF_LINES)
    };
    let said = galley.text().to_string();
    let rect = frame
        .show(ui, |ui| {
            let size = Vec2::new(ui.available_width(), galley.size().y.max(ICON));
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            let mark = Rect::from_min_size(r.min, Vec2::splat(ICON));
            icons::paint(ui.painter(), mark, icon, color);
            let at = Pos2::new(mark.right() + gap, r.top());
            ui.painter().galley(at, galley, p.text);
        })
        .response
        .rect;
    let r = ui
        .interact(rect, id.with("click"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &said));
    let ink = if r.hovered() || r.has_focus() { p.text } else { p.secondary };
    let mid = Pos2::new(
        rect.right() - space::S - CHEVRON / 2.0,
        rect.top() + space::XS + 2.0 + ICON / 2.0,
    );
    let dy = if open { -2.0 } else { 2.0 };
    let half = CHEVRON / 2.0;
    let points = [(-half, -dy), (0.0, dy), (half, -dy)].map(|(x, y)| mid + Vec2::new(x, y));
    ui.painter().add(egui::Shape::line(points.to_vec(), Stroke::new(1.3, ink)));
    if r.clicked() {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
}

/// Rounded "callout" box (tips, issues inside a panel).
pub fn callout(ui: &mut egui::Ui, color: Color32, icon: Icon, text: &str) {
    let p = pal_ui(ui);
    callout_frame(&p, color)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, color);
                ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(p.text)).wrap());
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_icons_have_the_toolbars_stroke() {
        // An icon button's glyph is its size less 22% each side.
        let stroke = |button: f32, ppp: f32| icons::line_width(button * 0.56, ppp);
        for ppp in [1.0, 2.0] {
            let panel = stroke(PANEL_ICON, ppp);
            assert_eq!(panel, stroke(28.0, ppp), "the toolbar's, at {ppp}×");
            assert_eq!(panel, stroke(30.0, ppp), "the tool strip's, at {ppp}×");
            assert_eq!(
                panel,
                icons::line_width(STATUS_ICON, ppp),
                "the status bar's, at {ppp}×"
            );
        }
    }

    /// The colors worked out for other themes leave ZigZag's own two as they
    /// were, on every system.
    #[test]
    fn zigzags_own_light_and_dark_keep_their_colors() {
        let rgb = Color32::from_rgb;
        for (p, hover, active, window, edge, picked) in [
            (LIGHT, rgb(247, 247, 247), rgb(232, 232, 232), rgb(250, 250, 250), rgb(208, 208, 208), rgb(222, 222, 224)),
            (DARK, rgb(76, 76, 80), rgb(90, 90, 95), rgb(40, 40, 42), rgb(70, 70, 74), rgb(70, 70, 74)),
        ] {
            let v = visuals(&p);
            assert_eq!(v.widgets.hovered.bg_fill, hover);
            assert_eq!(v.widgets.active.bg_fill, active);
            assert_eq!(v.window_fill, window);
            assert_eq!(v.window_stroke.color, edge);
            assert_eq!(selected_bg(p), picked);
            assert_eq!(p.on_accent(), Color32::WHITE);
            assert_eq!(p.on_faded_accent(0.55), Color32::WHITE);
        }
    }

    #[test]
    fn linux_theme_parsers() {
        assert_eq!(
            parse_portal_color_scheme("   variant       variant          uint32 2\n"),
            Some(Theme::Light)
        );
        assert_eq!(
            parse_portal_color_scheme("   variant       variant          uint32 1\n"),
            Some(Theme::Dark)
        );
        assert_eq!(
            parse_portal_color_scheme("   variant       variant          uint32 0\n"),
            None
        );

        assert_eq!(parse_gsettings_color_scheme("'prefer-dark'\n"), Some(Theme::Dark));
        assert_eq!(parse_gsettings_color_scheme("'prefer-light'\n"), Some(Theme::Light));
        assert_eq!(parse_gsettings_color_scheme("'default'\n"), None);

        assert_eq!(parse_theme_name("'Mint-Y-Blue'\n"), Some(Theme::Light));
        assert_eq!(parse_theme_name("'Mint-Y-Dark-Blue'\n"), Some(Theme::Dark));
        assert_eq!(parse_theme_name("Adwaita:dark"), Some(Theme::Dark));
        assert_eq!(parse_theme_name("''\n"), None);

        assert_eq!(
            parse_kdeglobals("[Colors:Window]\nBackgroundNormal=239,240,241\n"),
            Some(Theme::Light)
        );
        assert_eq!(
            parse_kdeglobals("[Colors:Window]\nBackgroundNormal=35,38,41\n"),
            Some(Theme::Dark)
        );
    }
}
