//! Settings (ZigZag › Settings…, ⌘,): what's set once for this computer and
//! then left alone. Your machines and which one new documents start on;
//! units, appearance and how stitches are drawn; which agent the Agent
//! panel runs and the server other agents connect to. What changes from
//! design to design (fabric, hoop, the layers' stitches) is in the panels;
//! what's flipped while working (the grid, the density map) in View.

use crate::app::Studio;
use crate::dialog;
use zigzag::editor::tools::agent::{PREVIEW_THREAD_DEFAULT_MM, PREVIEW_THREAD_MIN_MM, PREVIEW_THREAD_MAX_MM};
use crate::icons::Icon;
use crate::machines::hoop_name;
use crate::theme::{ROW_H, caption, hline, icon_button, pal_ui, section_break, semibold, space};
use eframe::egui::{self, Vec2};
use std::path::PathBuf;
use zigzag::document::{DEFAULT_MIN_STITCH_MM, DEFAULT_SPM, HOOP_SIDE_MM, MIN_STITCH_MM, SPM};
use zigzag::formats::{Lock, LockStyle, MACHINE_FORMATS};
use zigzag::machine::profile::{self, Profile};
use zigzag::{i18n::tr, tr, trn};

/// Light, dark, or whichever the system is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => tr("Match System"),
            Appearance::Light => tr("Light"),
            Appearance::Dark => tr("Dark"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn theme(self) -> egui::ThemePreference {
        match self {
            Appearance::System => crate::theme::system_theme_preference(),
            Appearance::Light => egui::ThemePreference::Light,
            Appearance::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// What draws the window (Settings › General › Performance), read when
/// ZigZag opens: eframe picks its renderer once, at launch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RendererChoice {
    /// The one that's best on this computer ([`crate::automatic_renderer`]).
    #[default]
    Automatic,
    /// wgpu: Metal on the Mac, Direct3D 12 or Vulkan elsewhere.
    Wgpu,
    OpenGl,
}

impl RendererChoice {
    pub const ALL: [RendererChoice; 3] = [
        RendererChoice::Automatic,
        RendererChoice::Wgpu,
        RendererChoice::OpenGl,
    ];

    pub fn id(self) -> &'static str {
        match self {
            RendererChoice::Automatic => "auto",
            RendererChoice::Wgpu => "wgpu",
            RendererChoice::OpenGl => "opengl",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.id() == id)
    }
}

/// The View menu's switches that hold from one launch to the next along with
/// those kept by themselves (Jump Stitches, Smart Guides…). The live ones are
/// in `ViewTools`, which the editor draws by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeptView {
    pub rulers: bool,
    pub grid: bool,
    pub hide_guides: bool,
    pub lock_guides: bool,
    pub points: bool,
}

impl KeptView {
    fn from_json(v: &serde_json::Value) -> KeptView {
        let on = |name: &str| v[name].as_bool().unwrap_or(false);
        KeptView {
            rulers: on("rulers"),
            grid: on("grid"),
            hide_guides: on("hide_guides"),
            lock_guides: on("lock_guides"),
            points: on("needle_points"),
        }
    }

    fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "rulers": self.rulers,
            "grid": self.grid,
            "hide_guides": self.hide_guides,
            "lock_guides": self.lock_guides,
            "needle_points": self.points,
        })
    }
}

/// The settings that aren't kept anywhere else (`settings.json` in
/// ZigZag's settings folder). Machines, units and the agent keep their own
/// files, as before there was a Settings window.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// The language the interface is in, by its code (`en`, `de`…):
    /// `None` for the system's (see `language`).
    pub language: Option<String>,
    /// The language last chosen in the Windows installer, once it's been
    /// taken up (see `take_installer_language`).
    pub installer_language: Option<String>,
    pub appearance: Appearance,
    /// Fixed theme id used when `appearance` is not `Appearance::System`.
    pub theme: String,
    /// Light/day theme id used when `appearance == Appearance::System` and the
    /// OS is in light mode.
    pub day_theme: String,
    /// Dark/night theme id used when `appearance == Appearance::System` and the
    /// OS is in dark mode.
    pub night_theme: String,
    /// How large the interface is drawn, in percent (see `ui_scale`).
    pub ui_size: u32,
    /// The Compact layout (Appearance › Layout): slimmer bars, docks that
    /// start at their narrowest, and panels that stack and wrap to fit them
    /// (see `theme::compact`). This computer's, so not synced.
    pub compact: bool,
    /// Draw stitches on the GPU when there is one.
    pub gpu: bool,
    /// Draw stitches as realistic thread, twist and all (View › Realistic
    /// Thread): on the GPU only, where its shader builds. Off, and on the
    /// CPU, they're drawn plainly. Kept from one launch to the next.
    pub realistic_thread: bool,
    /// Local preview only. Never saved in a design or used to plan stitches.
    pub preview_thread_mm: f64,
    /// Shortcuts changed in Edit › Keyboard Shortcuts, by command id (""
    /// takes a command's key away); the rest keep their defaults.
    pub shortcuts: crate::shortcuts::Overrides,
    /// What draws the window, from the next launch.
    pub renderer: RendererChoice,
    /// The AI features: the Agent panel and the server agents connect to
    /// (see `ai`). Off, whatever the rest of the agent settings say.
    pub ai: bool,
    /// Run the server agents connect to (MCP), on this port. Read when the
    /// app starts; `--mcp-port`, `--no-mcp` and `ZIGZAG_MCP_PORT` win.
    pub agent_server: bool,
    /// Let agents elsewhere (Claude.ai, cloud agents) work on the design
    /// in front, through zigzag.diy, while signed in (see `remote`). Off
    /// unless turned on.
    pub remote_agents: bool,
    pub agent_port: u16,
    /// The sections that fold away (the machine window's Before You Sew
    /// and Machine Details, the MCP chip's Tools), by name: whether each
    /// was left open. One that isn't here is as it comes.
    pub folds: std::collections::BTreeMap<String, bool>,
    /// Keep a log of the tool calls agents make (see `agent_log`).
    pub agent_log: bool,
    /// Keep the prompt the Agent panel's agent was given with each object
    /// it makes, in the design (see `Document::set_prompt`).
    pub agent_prompts: bool,
    /// How ZigZag lets you know when an agent finishes while ZigZag is in the
    /// background (Settings › Agent › Agent Panel). Local to this computer.
    pub agent_notify: crate::notify::AgentNotify,
    /// Teaching mode: the Agent panel's agent shows how a thing is done,
    /// in the window, instead of only doing it (see `teach`). For as long
    /// as ZigZag is open: it isn't kept, and each start is with it off,
    /// so that the agent does what it's asked unless told to teach.
    pub teaching: bool,
    /// How fast a lesson is played: 1 is a hand's pace (see `teach`).
    pub teach_speed: f32,
    /// The shape a lesson's video was last saved in.
    pub teach_shape: crate::teach::Shape,
    /// A lesson's video goes straight to each thing done: the pointer's
    /// trips across the window are cut to a dash (the Video button's
    /// Quick Cuts).
    pub teach_cuts: bool,
    /// Keep each document's chats with the agent on this computer (see
    /// `history`).
    pub agent_history: bool,
    /// Where agents put the files they save or export when they're given
    /// no folder (Settings › Agent › Exports): `None` for `Documents/ZigZag`
    /// (see `exports_folder`).
    pub exports_folder: Option<PathBuf>,
    /// The folder the last export went to (a USB stick, often): where
    /// Export's save panel opens next.
    pub export_folder: Option<PathBuf>,
    /// Look for a newer ZigZag when it opens (and once a day).
    pub auto_update: bool,
    /// Download an update that's found, and check it, so it's ready to
    /// go in (with `auto_update`).
    pub auto_download: bool,
    /// The version of ZigZag that last opened here: another one opening
    /// says it's been updated (empty: none has said).
    pub seen_version: String,
    /// The font text was last set in: what new text starts in.
    pub last_font: Option<String>,
    /// The model Trace Image's Remove Background last used,
    /// by its id (see `crate::matte::MODELS`): `None` for the default.
    pub matte_model: Option<String>,
    /// The thread chart colors are named from (Brother or Janome).
    pub thread_chart: crate::threads::Brand,
    /// My Charts (Settings › General › Threads): the only charts menus,
    /// search and names show. Empty: every chart (All Thread Charts).
    pub my_charts: Vec<crate::threads::Brand>,
    /// How the last design was shared (license, editable, who can see it,
    /// how long a link lasts): what the next share starts with.
    pub share_defaults: Option<serde_json::Value>,
    /// The Stitch and Document panels show every setting (Advanced), or
    /// the few that change how a design looks, leaving the rest to the
    /// fabric (Basic). Advanced unless it's turned off in Settings ›
    /// General: most people keep what they're given, and Basic is for
    /// someone who asks for less.
    pub advanced: bool,
    /// Draw the jump stitches between parts of a design (View › Jump
    /// Stitches): for every document, and kept from one launch to the next.
    pub show_jumps: bool,
    /// Draw where the hoop lets the machine sew, and the room to leave at
    /// its edge (View › Sewing Area): kept the same way.
    pub show_sewing_area: bool,
    /// Snap to the grid while it's showing (View › Snap to Grid): kept the
    /// same way.
    pub snap_to_grid: bool,
    /// Snap to other objects and the hoop while dragging (View › Smart
    /// Guides, ⌘U): kept the same way.
    pub smart_guides: bool,
    /// Smart Guides for the Pen and Curvature tools (Settings › General):
    /// kept the same way.
    pub pen_smart_guides: bool,
    /// Snap to the grid for the Pen and Curvature tools (Settings ›
    /// General): kept the same way.
    pub pen_grid: bool,
    /// Whether the pointer takes hold of the connections the thread is
    /// carried between objects by (View › Editable Connections) and of a
    /// selected fill's direction line or arrow (View › Editable Stitch
    /// Direction): kept the same way. Off, they're drawn as ever and the
    /// pointer goes through them to the shape, with any tool but the one
    /// that's for them (Fill Angle); the panels and the menus change them
    /// still.
    pub edit_connections: bool,
    pub edit_direction: bool,
    /// Rulers, guides, the grid and needle points as they were last
    /// turned on or off (see `Studio::keep_view`).
    pub view: KeptView,
    /// The preview fabrics are listed by name, not shown as pictures.
    pub fabric_list: bool,
    /// The zooms the keys 2 and 3 go to, in percent of the design's real
    /// size (1 is the real size: see `zoom`).
    pub zoom_keys: [u32; 2],
    /// Where the checks draw the line (Settings › Checks), and the name
    /// they were given (a shop's, say, when read from its file). Kept in a
    /// file of their own, `stitch-limits.json` beside this one, in the
    /// stitch limits format (see `zigzag::limits`).
    pub limits: zigzag::limits::Limits,
    pub limits_name: Option<String>,
    /// File › Print › Template: the margin, paper and colour or black and
    /// white last saved with.
    pub template_margin_mm: f64,
    pub template_paper: zigzag::formats::template::Paper,
    pub template_colors: bool,
    /// Font Explorer: how much of the room its preview takes, of what it
    /// shares with the list. None until the bar between them is moved.
    pub font_preview_share: Option<f32>,
    path: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            language: None,
            installer_language: None,
            appearance: Appearance::System,
            theme: crate::themes::DEFAULT_DARK.to_string(),
            day_theme: crate::themes::DEFAULT_LIGHT.to_string(),
            night_theme: crate::themes::DEFAULT_DARK.to_string(),
            ui_size: crate::platform::FIRST_UI_SIZE,
            compact: crate::platform::COMPACT_FIRST,
            gpu: true,
            realistic_thread: true,
            preview_thread_mm: PREVIEW_THREAD_DEFAULT_MM,
            shortcuts: Default::default(),
            renderer: RendererChoice::Automatic,
            ai: true,
            agent_server: true,
            remote_agents: false,
            agent_port: crate::mcp::DEFAULT_PORT,
            folds: Default::default(),
            agent_log: true,
            agent_prompts: true,
            agent_notify: crate::notify::AgentNotify::default(),
            teaching: false,
            teach_speed: 1.0,
            teach_shape: crate::teach::Shape::Window,
            teach_cuts: true,
            agent_history: true,
            exports_folder: None,
            export_folder: None,
            auto_update: true,
            auto_download: true,
            seen_version: String::new(),
            last_font: None,
            matte_model: None,
            thread_chart: Default::default(),
            my_charts: Vec::new(),
            share_defaults: None,
            advanced: true,
            show_jumps: true,
            show_sewing_area: false,
            snap_to_grid: true,
            smart_guides: true,
            pen_smart_guides: true,
            pen_grid: true,
            edit_connections: true,
            edit_direction: true,
            view: KeptView::default(),
            fabric_list: false,
            zoom_keys: crate::zoom::FIRST_KEYS,
            limits: Default::default(),
            limits_name: None,
            template_margin_mm: zigzag::formats::template::MARGIN_DEFAULT_MM,
            template_paper: zigzag::formats::template::Paper::A4,
            template_colors: true,
            font_preview_share: None,
            path: None,
        }
    }
}

/// The user's home directory, preferring `USERPROFILE` on Windows and `HOME` on Unix,
/// ignoring empty or relative values before falling back.
pub(crate) fn home_dir() -> Option<PathBuf> {
    let vars: [&str; 2] = if cfg!(windows) {
        ["USERPROFILE", "HOME"]
    } else {
        ["HOME", "USERPROFILE"]
    };
    vars.into_iter()
        .filter_map(std::env::var_os)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .find(|h| h.is_absolute())
}

/// `Documents/ZigZag` in the home folder (the Documents folder the desktop
/// names, on Linux): where agents' files go until another folder is
/// chosen. (In tests, a folder of the tests' own.)
pub(crate) fn default_exports_folder() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("zigzag-test-exports-{}", std::process::id())));
    }
    let home = home_dir()?;
    Some(documents_in(&home, std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)).join("ZigZag"))
}

/// Parse a shell-style double-quoted (or unquoted) value from an XDG
/// `user-dirs.dirs` line, handling trailing comments and backslash escapes.
fn parse_xdg_value(raw: &str) -> Option<String> {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        let mut closed = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                }
                '"' => {
                    closed = true;
                    break;
                }
                _ => out.push(c),
            }
        }
        closed.then_some(out)
    } else {
        let end = s.find('#').unwrap_or(s.len());
        let v = s[..end].trim();
        (!v.is_empty()).then(|| v.to_string())
    }
}

/// The Documents folder in `home`: on Linux and the like the one
/// `user-dirs.dirs` names (a German desktop's is `Dokumente`), else
/// `Documents`.
fn documents_in(home: &std::path::Path, config: Option<PathBuf>) -> PathBuf {
    let named = (!cfg!(any(target_os = "macos", target_os = "ios", windows)))
        .then(|| {
            config
                .filter(|c| !c.as_os_str().is_empty() && c.is_absolute())
                .unwrap_or_else(|| home.join(".config"))
                .join("user-dirs.dirs")
        })
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| {
            // Shell file: last assignment wins.
            t.lines().rev().find_map(|l| {
                let v = parse_xdg_value(l.trim().strip_prefix("XDG_DOCUMENTS_DIR=")?)?;
                let dir = if v == "$HOME" || v == "${HOME}" {
                    home.to_path_buf()
                } else if let Some(rest) = v.strip_prefix("$HOME/").or_else(|| v.strip_prefix("${HOME}/")) {
                    home.join(rest.trim_start_matches('/'))
                } else {
                    PathBuf::from(v)
                };
                // (`$HOME/` alone is how a desktop says it has none.)
                (dir.is_absolute() && dir != home).then_some(dir)
            })
        });
    named.unwrap_or_else(|| home.join("Documents"))
}

impl Prefs {
    /// Use `theme`: at night or by day when following the system, else for
    /// everything.
    pub(crate) fn pick_theme(&mut self, theme: &crate::themes::ThemeDef, night: bool) {
        let id = theme.id.clone();
        if self.appearance != Appearance::System {
            self.theme = id;
            self.appearance = if theme.dark { Appearance::Dark } else { Appearance::Light };
        } else if night {
            self.night_theme = id;
        } else {
            self.day_theme = id;
        }
    }

    /// Where agents put the files they save or export when they're given
    /// a file name and no folder: the one chosen in Settings, else
    /// `Documents/ZigZag`.
    pub fn exports_folder(&self) -> Option<PathBuf> {
        self.exports_folder.clone().or_else(default_exports_folder)
    }

    /// The settings from last time; saved from now on.
    pub fn load() -> Prefs {
        let mut p = Self::load_from(crate::dock::config_file("settings.json"));
        if p.take_installer_language(crate::language::installer()) {
            p.save();
        }
        p
    }

    /// The language chosen in the installer (`installed`), as the
    /// language from now on when it's a new choice: the first install, or
    /// an install where another was picked. The same choice again (each
    /// update runs the installer) leaves what's been picked in Settings
    /// since. True if anything changed.
    pub(crate) fn take_installer_language(&mut self, installed: Option<String>) -> bool {
        let Some(code) = installed.filter(|c| !c.is_empty()) else {
            return false;
        };
        if self.installer_language.as_deref() == Some(code.as_str()) {
            return false;
        }
        self.language = Some(code.clone());
        self.installer_language = Some(code);
        true
    }

    pub(crate) fn load_from(path: Option<PathBuf>) -> Prefs {
        let mut p = Prefs {
            path: path.clone(),
            ..Default::default()
        };
        let Some(v) = path
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            return p;
        };
        p.shortcuts = crate::shortcuts::load(&v["shortcuts"]);
        if let Some(code) = v["language"].as_str() {
            p.language = Some(code.to_string());
        }
        if let Some(code) = v["installer_language"].as_str() {
            p.installer_language = Some(code.to_string());
        }
        if let Some(on) = v["advanced"].as_bool() {
            p.advanced = on;
        }
        if let Some(width) = v["preview_thread_mm"].as_f64()
            .filter(|w| (PREVIEW_THREAD_MIN_MM..=PREVIEW_THREAD_MAX_MM).contains(w))
        {
            p.preview_thread_mm = width;
        }
        if let Some(on) = v["realistic_thread"].as_bool() {
            p.realistic_thread = on;
        }
        if let Some(on) = v["show_jumps"].as_bool() {
            p.show_jumps = on;
        }
        if let Some(on) = v["show_sewing_area"].as_bool() {
            p.show_sewing_area = on;
        }
        p.view = KeptView::from_json(&v["view"]);
        if let Some(on) = v["fabric_list"].as_bool() {
            p.fabric_list = on;
        }
        if let Some(mm) = v["template_margin_mm"]
            .as_f64()
            .filter(|mm| (0.0..=zigzag::formats::template::MARGIN_MAX_MM).contains(mm))
        {
            p.template_margin_mm = mm;
        }
        if let Some(paper) = [zigzag::formats::template::Paper::A4, zigzag::formats::template::Paper::Letter]
            .into_iter()
            .find(|paper| v["template_paper"].as_str() == Some(paper.name()))
        {
            p.template_paper = paper;
        }
        p.font_preview_share = v["font_preview_share"]
            .as_f64()
            .filter(|share| (0.0..=1.0).contains(share))
            .map(|share| share as f32);
        if let Some(on) = v["template_colors"].as_bool() {
            p.template_colors = on;
        }
        if let Some(keys) = v["zoom_keys"].as_array() {
            for (k, n) in p.zoom_keys.iter_mut().zip(keys) {
                if let Some(n) = n.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| crate::zoom::KEY_RANGE.contains(n)) {
                    *k = n;
                }
            }
        }
        if let Some(on) = v["snap_to_grid"].as_bool() {
            p.snap_to_grid = on;
        }
        if let Some(on) = v["smart_guides"].as_bool() {
            p.smart_guides = on;
        }
        if let Some(on) = v["pen_smart_guides"].as_bool() {
            p.pen_smart_guides = on;
        }
        if let Some(on) = v["pen_grid"].as_bool() {
            p.pen_grid = on;
        }
        if let Some(on) = v["edit_connections"].as_bool() {
            p.edit_connections = on;
        }
        if let Some(on) = v["edit_direction"].as_bool() {
            p.edit_direction = on;
        }
        if let Some(a) = v["appearance"]
            .as_str()
            .and_then(|s| Appearance::ALL.into_iter().find(|a| a.id() == s))
        {
            p.appearance = a;
            // Backward compatibility: older settings only saved `appearance`.
            match a {
                Appearance::Light => p.theme = crate::themes::DEFAULT_LIGHT.to_string(),
                Appearance::Dark => p.theme = crate::themes::DEFAULT_DARK.to_string(),
                Appearance::System => {}
            }
        }
        // (Themes are Linux's: elsewhere a file that has them changes nothing.)
        if THEMES {
            for (key, to) in [
                ("theme", &mut p.theme),
                ("day_theme", &mut p.day_theme),
                ("night_theme", &mut p.night_theme),
            ] {
                if let Some(id) = v[key].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    *to = id.to_string();
                }
            }
        }
        if let Some(size) = v["interface_size"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| crate::ui_scale::SIZES.contains(n))
        {
            p.ui_size = size;
        }
        match v["layout"].as_str() {
            Some("compact") => p.compact = true,
            Some("standard") => p.compact = false,
            _ => {}
        }
        if let Some(g) = v["gpu"].as_bool() {
            p.gpu = g;
        }
        if let Some(r) = v["renderer"].as_str().and_then(RendererChoice::from_id) {
            p.renderer = r;
        }
        if let Some(on) = v["ai_features"].as_bool() {
            p.ai = on;
        }
        if let Some(on) = v["agent_server"].as_bool() {
            p.agent_server = on;
        }
        if let Some(on) = v["remote_agents"].as_bool() {
            p.remote_agents = on;
        }
        for (name, open) in v["sections"].as_object().into_iter().flatten() {
            if let Some(open) = open.as_bool() {
                p.folds.insert(name.clone(), open);
            }
        }
        // (How Before You Sew alone was kept, for a few builds.)
        if let Some(open) = v["sew_checklist"].as_bool() {
            p.folds.entry("before-you-sew".into()).or_insert(open);
        }
        if let Some(on) = v["agent_log"].as_bool() {
            p.agent_log = on;
        }
        if let Some(on) = v["agent_prompts"].as_bool() {
            p.agent_prompts = on;
        }
        if let Some(n) = v["agent_notify"]
            .as_str()
            .and_then(crate::notify::AgentNotify::from_id)
        {
            p.agent_notify = n;
        }
        if let Some(s) = v["teach_shape"].as_str().and_then(crate::teach::Shape::from_key) {
            p.teach_shape = s;
        }
        if let Some(b) = v["teach_cuts"].as_bool() {
            p.teach_cuts = b;
        }
        if let Some(x) = v["teach_speed"].as_f64() {
            p.teach_speed = crate::teach::speed_near(x as f32);
        }
        if let Some(on) = v["agent_history"].as_bool() {
            p.agent_history = on;
        }
        if let Some(dir) = v["exports_folder"].as_str().map(PathBuf::from).filter(|d| d.is_absolute()) {
            p.exports_folder = Some(dir);
        }
        if let Some(dir) = v["export_folder"].as_str().map(PathBuf::from).filter(|d| d.is_absolute()) {
            p.export_folder = Some(dir);
        }
        if let Some(s) = v["seen_version"].as_str() {
            p.seen_version = s.to_string();
        }
        if let Some(on) = v["auto_download"].as_bool() {
            p.auto_download = on;
        }
        if let Some(on) = v["auto_update"].as_bool() {
            p.auto_update = on;
        }
        if let Some(font) = v["last_font"].as_str() {
            p.last_font = Some(font.to_string());
        }
        if let Some(id) = v["matte_model"].as_str() {
            p.matte_model = Some(id.to_string());
        }
        if let Some(b) = v["thread_chart"].as_str().and_then(crate::threads::Brand::from_id) {
            p.thread_chart = b;
        }
        p.my_charts = crate::threads::charts_from_json(&v["my_charts"]);
        if v["share_defaults"].is_object() {
            p.share_defaults = Some(v["share_defaults"].clone());
        }
        if let Some(f) = p
            .path
            .as_deref()
            .and_then(|f| std::fs::read_to_string(limits_file(f)).ok())
            .and_then(|t| zigzag::limits::File::parse(&t).ok())
        {
            p.limits = f.limits;
            p.limits_name = f.name;
        }
        if let Some(port) = v["agent_port"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n >= 1024)
        {
            p.agent_port = port;
        }
        p
    }

    pub fn save(&self) {
        crate::sync::touched();
        let Some(path) = &self.path else { return };
        self.write(path);
    }

    /// These settings written to `path` (their own file, or a copy for a
    /// lesson's rehearsal).
    pub(crate) fn write(&self, path: &std::path::Path) {
        let mut v = serde_json::json!({
            "language": self.language,
            "installer_language": self.installer_language,
            "appearance": self.appearance.id(),
            "interface_size": self.ui_size,
            "layout": if self.compact { "compact" } else { "standard" },
            "gpu": self.gpu,
            "realistic_thread": self.realistic_thread,
            "preview_thread_mm": self.preview_thread_mm,
            "shortcuts": self.shortcuts,
            "renderer": self.renderer.id(),
            "ai_features": self.ai,
            "agent_server": self.agent_server,
            "remote_agents": self.remote_agents,
            "agent_port": self.agent_port,
            "sections": self.folds,
            "agent_log": self.agent_log,
            "agent_prompts": self.agent_prompts,
            "teach_speed": self.teach_speed,
            "teach_shape": self.teach_shape.key(),
            "teach_cuts": self.teach_cuts,
            "agent_history": self.agent_history,
            "exports_folder": self.exports_folder,
            "export_folder": self.export_folder,
            "thread_chart": self.thread_chart.id(),
            "my_charts": crate::threads::charts_to_json(&self.my_charts),
            "share_defaults": self.share_defaults,
            "auto_update": self.auto_update,
            "auto_download": self.auto_download,
            "seen_version": self.seen_version,
            "last_font": self.last_font,
            "matte_model": self.matte_model,
            "advanced": self.advanced,
            "show_jumps": self.show_jumps,
            "zoom_keys": self.zoom_keys,
            "smart_guides": self.smart_guides,
            "edit_connections": self.edit_connections,
            "edit_direction": self.edit_direction,
            "fabric_list": self.fabric_list,
            "template_margin_mm": self.template_margin_mm,
            "template_paper": self.template_paper.name(),
            "template_colors": self.template_colors,
        });
        // (On its own: `json!` takes no more than it has.)
        if THEMES {
            v["theme"] = self.theme.clone().into();
            v["day_theme"] = self.day_theme.clone().into();
            v["night_theme"] = self.night_theme.clone().into();
        }
        v["snap_to_grid"] = self.snap_to_grid.into();
        v["show_sewing_area"] = self.show_sewing_area.into();
        v["agent_notify"] = self.agent_notify.id().into();
        v["font_preview_share"] = self.font_preview_share.into();
        v["pen_smart_guides"] = self.pen_smart_guides.into();
        v["pen_grid"] = self.pen_grid.into();
        v["view"] = self.view.to_json();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = zigzag::safe_write::write(path, serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes());
        // (The limits in their own file: only once they're not the usual,
        // and taken away when they're put back.)
        let limits = limits_file(path);
        if self.limits == zigzag::limits::Limits::default() && self.limits_name.is_none() {
            let _ = std::fs::remove_file(limits);
        } else {
            let f = zigzag::limits::File {
                name: self.limits_name.clone(),
                limits: self.limits,
                machine: Default::default(),
            };
            let _ = zigzag::safe_write::write(&limits, serde_json::to_string_pretty(&f.to_json()).unwrap_or_default().as_bytes());
        }
    }

    /// Whether the section called `name` is open: as it was left, or
    /// `usual` if it hasn't been touched.
    pub fn fold_open(&self, name: &str, usual: bool) -> bool {
        self.folds.get(name).copied().unwrap_or(usual)
    }

    /// Open or fold the section called `name`, and keep it that way.
    pub fn set_fold(&mut self, name: &str, open: bool) {
        self.folds.insert(name.to_string(), open);
        self.save();
    }

    /// Whether these are kept in a file (not in tests): what else is kept
    /// beside them goes by it.
    pub fn kept(&self) -> bool {
        self.path.is_some()
    }

    /// The port the agent server starts on, or `None` for no server.
    pub fn agent_port(&self) -> Option<u16> {
        self.agent_server.then_some(self.agent_port)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    #[default]
    Machines,
    Connect,
    General,
    Appearance,
    Checks,
    Agent,
    Account,
}

impl Section {
    pub(crate) const ALL: [Section; 7] = [
        Section::Machines,
        Section::Connect,
        Section::General,
        Section::Appearance,
        Section::Checks,
        Section::Agent,
        Section::Account,
    ];

    /// Whether there's anything in it: Appearance is currently Linux-only;
    /// Agent, only with the AI features on (`ai`: see `Studio::ai`).
    fn offered(self, ai: bool) -> bool {
        match self {
            Section::Appearance => THEMES,
            Section::Agent => ai,
            _ => true,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Section::Machines => tr("Machines"),
            Section::Connect => "ZigZag Connect",
            Section::General => tr("General"),
            Section::Appearance => tr("Appearance"),
            Section::Checks => tr("Checks"),
            Section::Agent => tr("Agent"),
            Section::Account => tr("Account"),
        }
    }
}

/// Filter pill active in the Appearance theme browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeFilter {
    #[default]
    All,
    Light,
    Dark,
    HighContrast,
    Imported,
}

/// The Settings window: whether it's open, and where in it you are.
#[derive(Clone, Debug, Default)]
pub struct SettingsUi {
    pub open: bool,
    pub section: Section,
    /// The machine shown in Machines (an id).
    pub machine: Option<String>,
    /// The hoop being typed in to add to it, mm.
    pub new_hoop: (f64, f64),
    /// Scroll to the machine's Connections when next drawn (opened from
    /// Send to Machine).
    pub to_connections: bool,
    /// The part of a machine being changed (its id), if any.
    pub edit: Option<(String, MachinePart)>,
    /// The machine being renamed in its row (its id), and the name typed.
    pub renaming: Option<(String, String)>,
    /// Appearance: in "Follow system" mode, whether the theme browser edits
    /// the Night slot (`true`) or Day slot (`false`).
    pub editing_night: bool,
    /// Appearance: active filter pill in the theme browser.
    pub theme_filter: ThemeFilter,
    /// Appearance: `true` for compact list view, `false` for card grid.
    pub theme_list_view: bool,
    /// Appearance: status or error notice from importing/exporting a theme
    /// `(message, is_error)`.
    pub theme_notice: Option<(String, bool)>,
    /// Appearance: the theme (its id) being exported, while the file dialog
    /// asks where.
    pub exporting: Option<String>,
}

/// The window, laid out as Illustrator's Preferences are: the sections
/// listed down the left, the chosen one's settings to the right in named
/// groups with a rule between them, and every row's label in one column.
///
/// How wide its contents are, and how tall under the heading.
/// Color themes, and the Appearance section that has them, are only on
/// Linux: ZigZag is light or dark, in its own colors, everywhere else.
pub(crate) const THEMES: bool = cfg!(target_os = "linux");
const WIDTH: f32 = if THEMES { 900.0 } else { 720.0 };
/// (It's taller where Appearance has its themes, but never more than the
/// window has room for: see `body_h`.)
const BODY_H: f32 = if THEMES { 600.0 } else { 480.0 };
/// What the window needs besides: the dialog's margins and heading, and a
/// little of the window showing round it.
const AROUND_BODY: f32 = 96.0;
/// The settings beside the list: as tall as it, less the bar at the foot
/// (a rule and Done, whose bottom edge is level with the list's). They
/// scroll when there's more.
fn pane_h(ctx: &egui::Context) -> f32 {
    body_h(ctx) - dialog::BUTTON_H - 2.0 * space::M - 1.0
}

/// How tall the contents are in this window.
fn body_h(ctx: &egui::Context) -> f32 {
    BODY_H.min(ctx.content_rect().height() - AROUND_BODY)
}
/// The list of sections (and the padding inside its well), and the gap
/// between it and the settings.
const SIDE_W: f32 = if THEMES { 180.0 } else { 168.0 };
const WELL: f32 = 6.0;
const GUTTER: f32 = 20.0;
const PANE_W: f32 = WIDTH - SIDE_W - GUTTER;
/// A row in your machines, and the + menu's list's height.
const MACHINE_ROW_H: f32 = 42.0;
const CATALOGUE_H: f32 = 360.0;
/// The column of row labels; a text field or menu; a hoop in a list.
const LABEL_W: f32 = if THEMES { 148.0 } else { 112.0 };
const FIELD_W: f32 = 280.0;
const HOOP_W: f32 = 260.0;

/// One section in the list down the left.
fn section_row(ui: &mut egui::Ui, label: &str, on: bool) -> egui::Response {
    let p = pal_ui(ui);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
    if on {
        ui.painter().rect_filled(rect, 6.0, p.accent);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    ui.painter().text(
        rect.left_center() + Vec2::new(space::S + 2.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        if on { crate::theme::on_color(p.accent) } else { p.text },
    );
    resp
}

/// A named group of settings, with a rule above it unless it's the first.
pub(crate) fn group(ui: &mut egui::Ui, title: &str, first: bool) {
    if !first {
        section_break(ui);
    }
    let p = pal_ui(ui);
    ui.label(
        egui::RichText::new(title)
            .font(semibold(13.0))
            .color(p.text),
    );
}

/// What was done to a row in your machines.
#[derive(Default)]
struct RowDone {
    picked: bool,
    default_check: bool,
    rename: bool,
    /// While renaming: kept (Return, or a click elsewhere), or not (Escape).
    renamed: Option<bool>,
}

/// A row in your machines: its name (a pencil beside it, with the pointer
/// over the row: click the name to rename it), and under it its model; at
/// its right, the default's check. `renaming`: the name being typed.
fn machine_row(
    ui: &mut egui::Ui,
    name: &str,
    line: &str,
    on: bool,
    default: bool,
    paired: bool,
    renaming: Option<&mut String>,
) -> RowDone {
    let p = pal_ui(ui);
    let (r, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), MACHINE_ROW_H),
        egui::Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, name));
    // The default's check: a blue circle on the default; a grey one, to
    // make it the default, with the pointer over the row. Clear of the
    // list's scroll bar at the edge, and easy to hit: the row's height.
    let circle = egui::Rect::from_center_size(
        egui::pos2(r.right() - 30.0, r.center().y),
        Vec2::splat(20.0),
    );
    let hit = egui::Rect::from_center_size(circle.center(), Vec2::new(36.0, MACHINE_ROW_H));
    let check = ui.interact(hit, egui::Id::unique(("default-check", name)), egui::Sense::click());
    check.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, true, default, tr!("Default: {name}", name = name))
    });
    let check = check.on_hover_text(if default {
        tr("ZigZag opens on this machine")
    } else {
        tr("Make it the default: ZigZag opens on it")
    });
    let row_over = resp.hovered() || check.hovered();
    if on {
        ui.painter().rect_filled(r, 6.0, p.pressed);
    } else if row_over {
        ui.painter().rect_filled(r, 6.0, p.hover);
    }
    // Just made the default: the check opens into "Set as Default" for a
    // moment, then closes back to the check.
    let said = egui::Id::unique(("default-said", name));
    if check.clicked() && !default {
        let now = ui.input(|i| i.time);
        ui.data_mut(|d| d.insert_temp(said, now));
    }
    let since = ui
        .data(|d| d.get_temp::<f64>(said))
        .map(|t| ui.input(|i| i.time) - t);
    let showing = since.is_some_and(|s| s < 1.4);
    let open = ui.ctx().animate_bool_with_time(said, showing, 0.18);
    if open > 0.0 {
        let font = egui::FontId::proportional(11.5);
        let word = ui
            .painter()
            .layout_no_wrap(tr("Set as Default").to_string(), font, p.on_accent());
        let full = word.size().x + 14.0;
        let pill = egui::Rect::from_min_max(
            egui::pos2(circle.right() - 18.0 - full * open, circle.top()),
            circle.max,
        );
        ui.painter().rect_filled(pill, 10.0, p.accent);
        if open > 0.6 {
            let at = egui::pos2(pill.left() + 8.0, circle.center().y - word.size().y / 2.0);
            let tint = p.on_accent().gamma_multiply((open - 0.6) / 0.4);
            ui.painter().with_clip_rect(pill).galley(at, word, tint);
        }
        if open < 1.0 || !showing {
            ui.ctx().request_repaint();
        } else if let Some(s) = since {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64((1.4 - s).max(0.01)));
        }
    }
    if default || row_over {
        let c = circle.center();
        let radius = 9.0;
        let (fill, mark) = if default {
            (p.accent, p.on_accent())
        } else if check.hovered() {
            (egui::Color32::TRANSPARENT, p.secondary)
        } else {
            (egui::Color32::TRANSPARENT, p.tertiary)
        };
        if default {
            ui.painter().circle_filled(c, radius, fill);
        } else {
            ui.painter().circle_stroke(c, radius, egui::Stroke::new(1.2, mark));
        }
        crate::icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(c, Vec2::splat(11.0)),
            Icon::Check,
            mark,
        );
    }
    let x = r.left() + space::S;
    let mut done = RowDone::default();
    match renaming {
        // The name as a field, where it was.
        Some(text) => {
            let field = egui::Rect::from_min_size(
                egui::pos2(x - 4.0, r.top() + 3.0),
                Vec2::new((r.width() * 0.62).max(160.0), 20.0),
            );
            let te = ui.put(
                field,
                egui::TextEdit::singleline(text)
                    .font(egui::FontId::proportional(13.0))
                    .margin(egui::Margin::symmetric(4, 1)),
            );
            te.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Machine name"))
            });
            if te.lost_focus() {
                done.renamed = Some(!ui.input(|i| i.key_pressed(egui::Key::Escape)));
            } else {
                te.request_focus();
            }
        }
        None => {
            // Leave the Z and rename pencil clear of the default check.
            let mut job = egui::text::LayoutJob::simple_singleline(
                name.to_owned(), egui::FontId::proportional(13.0), p.text,
            );
            let extra = if paired { 21. } else { 0. };
            job.wrap = egui::text::TextWrapping::truncate_at_width(
                (hit.left() - x - 26. - extra).max(1.),
            );
            let galley = ui.painter().layout_job(job);
            let at = egui::Rect::from_min_size(egui::pos2(x, r.top() + 7.), galley.size());
            ui.painter().galley(at.min, galley, p.text);
            let mut right = at.right();
            if paired {
                let z = egui::Rect::from_center_size(
                    egui::pos2(right + 14., at.center().y), Vec2::splat(14.),
                );
                crate::machines::connect_mark(ui, z);
                ui.interact(z, resp.id.with("connect"), egui::Sense::hover())
                    .on_hover_text(Section::Connect.label());
                right = z.right();
            }
            let pencil = egui::Rect::from_min_size(
                egui::pos2(right + 4.0, at.center().y - 9.0),
                Vec2::splat(18.0),
            );
            let hit = ui.interact(
                if paired { at.expand(2.0) } else { at.union(pencil).expand(2.0) },
                egui::Id::unique(("machine-name", name)),
                egui::Sense::click(),
            );
            hit.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Rename {name}", name = name))
            });
            let hit = hit.on_hover_text(tr("Rename"));
            let hit = if paired {
                hit.union(ui.interact(pencil, resp.id.with("pencil"), egui::Sense::click()).on_hover_text(tr("Rename")))
            } else {
                hit
            };
            if resp.hovered() || hit.hovered() || check.hovered() {
                if hit.hovered() {
                    ui.painter().rect_filled(pencil, 4.0, p.pressed);
                }
                crate::icons::paint(
                    ui.painter(),
                    pencil.shrink(4.0),
                    Icon::Pencil,
                    if hit.hovered() { p.text } else { p.secondary },
                );
            }
            done.rename = hit.clicked();
        }
    }
    ui.painter().text(
        egui::pos2(x, r.bottom() - 7.0),
        egui::Align2::LEFT_BOTTOM,
        line,
        egui::FontId::proportional(11.5),
        p.secondary,
    );
    done.picked = resp.clicked();
    done.default_check = check.clicked();
    done
}

/// Which part of a machine's settings is being changed, with its pencil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachinePart {
    About,
    Hoops,
    Stitches,
}

/// A part's heading, drawn by [`part_head`] and closed by [`part_end`].
struct PartHead {
    toggled: bool,
    top: f32,
    key: egui::Id,
}

/// A part of a machine's settings: its name, and at its right a pencil
/// while the pointer's over the part (Done while it's being changed).
fn part_head(ui: &mut egui::Ui, title: &str, first: bool, editing: bool) -> PartHead {
    if !first {
        section_break(ui);
    }
    let key = egui::Id::unique(("machine-part", title));
    let top = ui.cursor().top();
    let over = ui
        .data(|d| d.get_temp::<egui::Rect>(key))
        .is_some_and(|r| ui.rect_contains_pointer(r));
    let p = pal_ui(ui);
    let toggled = ui
        .horizontal(|ui| {
            ui.set_min_height(22.0);
            ui.label(egui::RichText::new(title).font(semibold(13.0)).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if editing {
                    let b = ui.small_button(tr("Done"));
                    // (Told apart from the window's Done.)
                    b.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            tr!("Done Editing {part}", part = title),
                        )
                    });
                    b.clicked()
                } else {
                    ui.scope(|ui| {
                        if !over {
                            ui.set_invisible();
                        }
                        icon_button(ui, Icon::Pencil, &tr!("Edit {part}", part = title), false, 22.0)
                            .clicked()
                    })
                    .inner
                }
            })
            .inner
        })
        .inner;
    PartHead { toggled, top, key }
}

/// Where a part ends: what its pencil shows over.
fn part_end(ui: &mut egui::Ui, h: &PartHead) {
    let r = egui::Rect::from_min_max(
        egui::pos2(ui.max_rect().left(), h.top),
        egui::pos2(ui.max_rect().right(), ui.cursor().top()),
    );
    ui.data_mut(|d| d.insert_temp(h.key, r));
}

/// One setting: its label, right-aligned in the label column, and what
/// `add` puts beside it. Gives `add` the label's id to be `labelled_by`.
pub(crate) fn row<R>(
    ui: &mut egui::Ui,
    label: &str,
    add: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    let p = pal_ui(ui);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::M;
        let l = ui
            .allocate_ui_with_layout(
                Vec2::new(LABEL_W, ROW_H),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_min_width(LABEL_W);
                    // (A translation wider than the column is shortened, and
                    // shown whole on hover.)
                    ui.add(egui::Label::new(egui::RichText::new(label).color(p.secondary)).truncate())
                },
            )
            .inner;
        ui.horizontal(|ui| {
            ui.set_min_height(ROW_H);
            ui.spacing_mut().item_spacing.x = space::S;
            add(ui, l.id)
        })
        .inner
    })
    .inner
}

/// A line of explanation under a row, in the controls' column.
pub(crate) fn note(ui: &mut egui::Ui, text: &str) {
    ui.add_space(space::XS - ui.spacing().item_spacing.y);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::M;
        ui.allocate_exact_size(Vec2::new(LABEL_W, 0.0), egui::Sense::hover());
        ui.vertical(|ui| caption(ui, text));
    });
}

/// Where the limits are kept, beside the settings file at `settings`.
pub(crate) fn limits_file(settings: &std::path::Path) -> PathBuf {
    settings.with_file_name("stitch-limits.json")
}

/// A folder as it's shown in Settings: in the home folder, from `~`.
pub(crate) fn shown_folder(dir: &std::path::Path) -> String {
    match home_dir().and_then(|h| dir.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        _ => dir.display().to_string(),
    }
}

/// A value that's shown, not changed (one of ZigZag's machines).
impl Studio {
    /// Settings › Agent › Agents Elsewhere: the agents let in, what each
    /// may do and last did, with Revoke, and their latest calls.
    fn agents_rows(&mut self, ui: &mut egui::Ui) {
        if self.account.signed_in().is_none() {
            return;
        }
        self.keep_agents_listed(false);
        let p = pal_ui(ui);
        let busy = self.agents.is_busy();
        let mut revoke = None;
        row(ui, tr("Agents"), |ui, _| {
            ui.vertical(|ui| {
                match &self.agents.list {
                    None => {
                        value(ui, tr("Looking…"));
                    }
                    Some((agents, _)) if agents.is_empty() => {
                        value(ui, tr("No agents yet"));
                    }
                    Some((agents, _)) => {
                        for a in agents {
                            ui.horizontal(|ui| {
                                value(ui, &a.name);
                                let access = if a.edit { tr("Look and change") } else { tr("Look") };
                                let when = match a.last_used {
                                    Some(t) => tr!("last worked {ago}", ago = crate::remote::ago_ms(t)),
                                    None => tr!("let in {ago}", ago = crate::remote::ago_ms(a.allowed)),
                                };
                                ui.label(egui::RichText::new(access).color(p.secondary));
                                ui.label(egui::RichText::new(when).color(p.secondary));
                                if ui
                                    .add_enabled_ui(!busy, |ui| ui.small_button(tr("Revoke")))
                                    .inner
                                    .clicked()
                                {
                                    revoke = Some(a.id.clone());
                                }
                            });
                        }
                    }
                }
                if let Some(e) = &self.agents.error {
                    ui.label(egui::RichText::new(e).color(p.error));
                }
            });
        });
        if let Some(id) = revoke {
            self.revoke_agent(id);
        }
        if let Some((_, done)) = &self.agents.list
            && !done.is_empty()
        {
            row(ui, tr("Latest"), |ui, _| {
                ui.vertical(|ui| {
                    for d in done.iter().take(8) {
                        let line = tr!(
                            "{agent}: {tool}, {ago}",
                            agent = d.agent,
                            tool = d.tool,
                            ago = crate::remote::ago_ms(d.at)
                        );
                        let color = if d.ok { p.secondary } else { p.error };
                        ui.label(egui::RichText::new(line).color(color));
                    }
                });
            });
        }
        note(
            ui,
            tr("Revoke ends an agent's access at once; it can ask to be let in again. Signing out everywhere ends them all."),
        );
    }
}

pub(crate) fn value(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = pal_ui(ui);
    ui.label(egui::RichText::new(text).color(p.text))
}

fn lock_name(s: LockStyle) -> &'static str {
    match s {
        LockStyle::Back => tr("Back and forth"),
        LockStyle::Triangle => tr("Triangle"),
        LockStyle::None => tr("None"),
    }
}

impl Studio {
    /// Open Settings at `section`. In Machines, on the document's machine
    /// (or the one new documents start on).
    pub fn open_settings(&mut self, section: Section) {
        let ai = self.ai();
        let ui = &mut self.settings_ui;
        ui.open = true;
        ui.section = if section.offered(ai) {
            section
        } else {
            Section::General
        };
        let known = |id: &Option<String>| {
            id.as_deref()
                .filter(|id| self.ws.machines.find(id).is_some())
                .map(str::to_string)
        };
        if known(&ui.machine).is_none() {
            ui.machine = known(&self.ed.doc.settings.machine)
                .or_else(|| known(&self.ws.machines.current))
                .or_else(|| profile::builtin().first().map(|p| p.id.clone()));
        }
        if ui.new_hoop == (0.0, 0.0) {
            ui.new_hoop = self.ed.doc.settings.hoop;
        }
    }

    /// The thread chart colors are named from: kept, and it follows you
    /// to other computers when signed in (see `sync`).
    pub(crate) fn set_thread_chart(&mut self, b: crate::threads::Brand) {
        if self.prefs.thread_chart != b {
            self.prefs.thread_chart = b;
            self.prefs.save();
        }
        self.brand = self.chart_in_use();
    }

    /// The chart colors are named from: the one chosen, if it's one of My
    /// Charts (or every chart is shown), else the first of My Charts.
    pub(crate) fn chart_in_use(&self) -> crate::threads::Brand {
        let b = self.prefs.thread_chart;
        match self.prefs.my_charts.first() {
            Some(&first) if !self.prefs.my_charts.contains(&b) => first,
            _ => b,
        }
    }

    /// Show only these thread charts (empty: all of them). Kept, and it
    /// follows you to other computers when signed in.
    pub(crate) fn set_my_charts(&mut self, charts: Vec<crate::threads::Brand>) {
        if self.prefs.my_charts != charts {
            self.prefs.my_charts = charts;
            self.prefs.save();
        }
        self.apply_my_charts();
    }

    /// Menus, search and names to My Charts, and the chart in use to one
    /// of them.
    pub(crate) fn apply_my_charts(&mut self) {
        crate::threads::set_shown(&self.prefs.my_charts);
        self.brand = self.chart_in_use();
        self.keep_palette_shown();
    }

    /// The palette chosen, if it's a chart that isn't one of My Charts:
    /// the chart in use instead.
    pub(crate) fn keep_palette_shown(&mut self) {
        if let crate::palettes::Source::Chart(b) = self.palettes.source
            && !b.is_shown()
        {
            self.palettes.source = crate::palettes::Source::Chart(self.brand);
        }
    }

    /// Rulers, guides, the grid and needle points changed by hand: kept
    /// for the next launch. (Density Map and Sewing Order aren't: they're
    /// for a look at one design, and each start is without them.)
    pub(crate) fn keep_view(&mut self) {
        let v = &self.ws.view_tools;
        let now = KeptView {
            rulers: v.rulers,
            grid: v.grid,
            hide_guides: v.hide_guides,
            lock_guides: v.lock_guides,
            points: v.points,
        };
        if self.prefs.view != now {
            self.prefs.view = now;
            self.prefs.save();
        }
    }

    /// The view as it was kept, at the start.
    pub(crate) fn show_kept_view(&mut self) {
        let kept = self.prefs.view;
        let v = &mut self.ws.view_tools;
        v.rulers = kept.rulers;
        v.grid = kept.grid;
        v.hide_guides = kept.hide_guides;
        v.lock_guides = kept.lock_guides;
        v.points = kept.points;
    }

    /// Put how the app looks and draws to what the settings say.
    pub(crate) fn apply_prefs(&mut self) {
        self.apply_my_charts();
        self.apply_limits();
        self.ws.view_tools.gpu_stitches = self.prefs.gpu;
        // (An appearance forced from outside, for screenshots, stays.)
        let forced = std::env::var_os("ZIGZAG_THEME").is_some()
            || std::env::var_os("THREADLINE_THEME").is_some();
        if let Some(ctx) = self.egui_ctx.as_ref().filter(|_| !forced) {
            if THEMES {
                if self.prefs.appearance == Appearance::System {
                    let day = self.themes.resolve(&self.prefs.day_theme, false).pal;
                    let night = self.themes.resolve(&self.prefs.night_theme, true).pal;
                    crate::theme::apply_palettes(ctx, day, night);
                    ctx.set_theme(self.prefs.appearance.theme());
                } else {
                    let fallback_dark = self.prefs.appearance == Appearance::Dark;
                    let chosen = self.themes.resolve(&self.prefs.theme, fallback_dark);
                    crate::theme::apply_palettes(ctx, chosen.pal, chosen.pal);
                    ctx.set_theme(if chosen.dark {
                        egui::ThemePreference::Dark
                    } else {
                        egui::ThemePreference::Light
                    });
                }
            } else {
                ctx.set_theme(self.prefs.appearance.theme());
            }
        }
        // (Not in tests: they run side by side, in English, whatever this
        // computer's language is.)
        if !cfg!(test) {
            let was = zigzag::i18n::language();
            let now = crate::language::apply(self.prefs.language.as_deref());
            // The menu bar, made again in the new language (the window's
            // own text is in it from the next frame).
            if now != was {
                self.remake_native_menu();
            }
        }
    }

    /// Make the Mac's menu bar again: in another language, or with other
    /// commands in it.
    pub(crate) fn remake_native_menu(&mut self) {
        #[cfg(target_os = "macos")]
        if self.native_menu.is_some()
            && let Some(ctx) = self.egui_ctx.clone()
            && let Ok(m) = crate::native_menu::NativeMenu::new(ctx, self)
        {
            self.native_menu = Some(m);
        }
    }

    /// One of your machines as it now is, from Settings: kept, and the
    /// document in front, if it's set up for that machine, takes on what
    /// changed (a design's hoop only if the machine no longer has it; an
    /// empty document's always, to the machine's default).
    pub(crate) fn update_machine(&mut self, p: Profile) {
        let id = p.id.clone();
        if !self.ws.machines.replace(p) {
            return;
        }
        self.ws.machines.save();
        if let Some(p) = self.ws.machines.find(&id).cloned() {
            if self.ed.doc.settings.machine.as_deref() == Some(id.as_str()) {
                // A design (including one with reference images or history) stays
                // in its hoop if the machine still has it; an empty blank tab
                // moves to the machine's default hoop, as a new one would start in.
                let keep_hoop = !self.tab_is_blank();
                let old_hoop = self.ed.doc.settings.hoop;
                p.apply(&mut self.ed.doc.settings, keep_hoop);
                if !keep_hoop {
                    p.apply(&mut self.ed.stable.settings, false);
                    if self.ed.doc.settings.hoop != old_hoop {
                        self.fit_pending = true;
                    }
                }
                self.hoop_custom = false;
            }
            self.update_inactive_tabs_machine(&p);
        }
    }

    /// The Settings window, while it's open: its sections down the left,
    /// the chosen one's settings beside them, Done at the foot.
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_ui.open || self.settings_ui.section != Section::Account {
            self.account.confirm_delete = None;
        }
        if !self.settings_ui.open {
            return;
        }
        let mut done = false;
        // (Escape while a machine's being renamed ends the renaming, not
        // Settings.)
        let renaming = self.settings_ui.renaming.is_some();
        let modal = dialog::show(
            ctx,
            egui::Id::unique("settings"),
            dialog::Place::Center,
            |ui| {
                ui.set_width(WIDTH);
                // Keep the account outside the scrolling pane, in the same
                // place whichever section is selected.
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(tr("Settings"))
                            .font(semibold(15.0))
                            .color(pal_ui(ui).text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(account) = &self.account.file().account {
                            let email = &account.email;
                            let text = egui::RichText::new(email).color(pal_ui(ui).secondary);
                            let link = ui
                                .add(egui::Label::new(text).truncate().sense(egui::Sense::click()))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_ui(|ui| {
                                    ui.weak(tr("Signed in as"));
                                    ui.label(email);
                                });
                            if link.clicked() {
                                self.settings_ui.section = Section::Account;
                            }
                        } else if self.settings_ui.section != Section::Account
                            && ui.link(tr("Sign In…")).clicked()
                        {
                            self.settings_ui.section = Section::Account;
                        }
                    });
                });
                ui.add_space(space::M);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GUTTER;
                    let p = pal_ui(ui);
                    egui::Frame::new()
                        .fill(if p.dark { p.dock } else { p.header })
                        .corner_radius(8)
                        .inner_margin(egui::Margin::same(WELL as i8))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(SIDE_W - 2.0 * WELL);
                                ui.set_min_height(body_h(ui.ctx()) - 2.0 * WELL);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let ai = self.ai();
                                for s in Section::ALL.into_iter().filter(|s| s.offered(ai)) {
                                    if section_row(ui, s.label(), self.settings_ui.section == s)
                                        .clicked()
                                    {
                                        self.settings_ui.section = s;
                                    }
                                }
                            });
                        });
                    // The chosen section, scrolling when it's taller than
                    // its room; under it, a rule and Done, the bar's foot
                    // level with the list's.
                    ui.vertical(|ui| {
                        ui.set_width(PANE_W);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::vertical()
                            .id_salt(("settings-pane", self.settings_ui.section))
                            .max_height(pane_h(ui.ctx()))
                            .min_scrolled_height(pane_h(ui.ctx()))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(PANE_W);
                                    ui.spacing_mut().item_spacing.y = space::S;
                                    match self.settings_ui.section {
                                        Section::Machines => self.settings_machines(ui),
                                        Section::Connect => self.settings_connect(ui),
                                        Section::General => self.settings_general(ui),
                                        Section::Appearance => self.settings_appearance(ui),
                                        Section::Checks => self.settings_checks(ui),
                                        Section::Agent => self.settings_agent(ui),
                                        Section::Account => self.settings_account(ui),
                                    }
                                    ui.add_space(space::S);
                                });
                            });
                        ui.add_space(space::M);
                        hline(ui);
                        ui.add_space(space::M);
                        ui.allocate_ui_with_layout(
                            Vec2::new(PANE_W, dialog::BUTTON_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                if THEMES
                                    && self.settings_ui.section == Section::Appearance
                                {
                                    let is_default = self.prefs.appearance == Appearance::System
                                        && self.prefs.day_theme == crate::themes::DEFAULT_LIGHT
                                        && self.prefs.night_theme == crate::themes::DEFAULT_DARK
                                        && self.prefs.ui_size == crate::platform::FIRST_UI_SIZE
                                        && self.prefs.compact == crate::platform::COMPACT_FIRST;
                                    ui.add_enabled_ui(!is_default, |ui| {
                                        if dialog::secondary(ui, tr("Restore Defaults")).clicked() {
                                            self.prefs.appearance = Appearance::System;
                                            self.prefs.theme =
                                                crate::themes::DEFAULT_DARK.to_string();
                                            self.prefs.day_theme =
                                                crate::themes::DEFAULT_LIGHT.to_string();
                                            self.prefs.night_theme =
                                                crate::themes::DEFAULT_DARK.to_string();
                                            self.prefs.ui_size = crate::platform::FIRST_UI_SIZE;
                                            self.prefs.compact = crate::platform::COMPACT_FIRST;
                                            self.settings_ui.editing_night = false;
                                            self.settings_ui.theme_filter = ThemeFilter::All;
                                            self.settings_ui.theme_notice = None;
                                            self.prefs.save();
                                            self.apply_prefs();
                                            ui.ctx().request_repaint();
                                        }
                                    });
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| done = dialog::primary(ui, tr("Done"), true).clicked(),
                                );
                            },
                        );
                    });
                });
            },
        );
        if done || (modal.should_close() && !renaming) {
            self.settings_ui.open = false;
        }
    }

    /// Machines: your machines, each with how it's reached; + adds one
    /// (from ZigZag's catalogue, or one of your own), − takes one off. The
    /// one chosen, under a rule, with everything about it.
    fn settings_machines(&mut self, ui: &mut egui::Ui) {
        let top = ui.cursor().top();
        let p = pal_ui(ui);
        let yours: Vec<Profile> = self.ws.machines.yours().into_iter().cloned().collect();
        // (The one shown: as chosen here, else the one in use, else the
        // first.)
        let selected = self
            .settings_ui
            .machine
            .clone()
            .filter(|id| self.ws.machines.is_yours(id))
            .or_else(|| self.ws.machines.current.clone().filter(|id| self.ws.machines.is_yours(id)))
            .or_else(|| yours.first().map(|m| m.id.clone()));
        let mut select: Option<String> = None;
        let mut toggle_default: Option<String> = None;
        let mut rename: Option<(String, String)> = None;
        let mut renamed: Option<(String, bool)> = None;
        let mut adding: Option<Option<String>> = None;
        let mut remove = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.label(
                egui::RichText::new(tr("Your Machines"))
                    .font(semibold(13.0))
                    .color(p.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                remove = ui
                    .add_enabled_ui(selected.is_some(), |ui| {
                        crate::theme::icon_control(ui, Icon::Minus, tr("Remove Machine"), false, ROW_H)
                            .on_hover_text(tr(
                                "Take this machine off your machines. Designs set up for it keep their hoop.",
                            ))
                            .clicked()
                    })
                    .inner;
                let plus = crate::theme::icon_control(ui, Icon::Plus, tr("Add Machine…"), false, ROW_H)
                    .on_hover_text(tr("Add a machine: one ZigZag knows, or one of your own"));
                egui::Popup::menu(&plus)
                    // (Opening a brand doesn't close the list: choosing does.)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                    // (One size: a brand opened scrolls the list, rather
                    // than the menu growing.)
                    ui.set_width(260.0);
                    egui::ScrollArea::vertical()
                        .max_height(CATALOGUE_H)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if let Some(id) = self.brand_menus(ui, "settings", None, false) {
                                adding = Some(Some(id));
                            }
                        });
                    ui.separator();
                    if ui
                        .button(tr("Custom Machine…"))
                        .on_hover_text(tr("One of your own, starting with this document's hoop"))
                        .clicked()
                    {
                        adding = Some(None);
                        ui.close();
                    }
                });
            });
        });
        if yours.is_empty() {
            caption(
                ui,
                tr("Add your machine with +: one ZigZag knows, or one of your own."),
            );
        }
        self.update_connect(ui.ctx(), true);
        // Your machines, a row each: its name, and its model.
        let list_h = (yours.len() as f32 * MACHINE_ROW_H).min(3.5 * MACHINE_ROW_H);
        egui::ScrollArea::vertical()
            .id_salt("settings-your-machines")
            .max_height(list_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let default = self.ws.machines.default_machine().map(str::to_string);
                for m in &yours {
                    let on = selected.as_deref() == Some(m.id.as_str());
                    // Its name, then what it is (ZigZag's model: two of the
                    // same are named apart). How it's reached is on its page.
                    let line = self
                        .ws.machines
                        .model_of(m)
                        .map_or_else(|| tr("Custom machine").to_string(), |b| b.name.clone());
                    let is_default = default.as_deref() == Some(m.id.as_str());
                    let paired = self.paired_machine(&m.id);
                    let typing = match &mut self.settings_ui.renaming {
                        Some((id, text)) if *id == m.id => Some(text),
                        _ => None,
                    };
                    let done = machine_row(ui, &m.name, &line, on, is_default, paired, typing);
                    if done.default_check {
                        toggle_default = Some(m.id.clone());
                    } else if done.rename {
                        rename = Some((m.id.clone(), m.name.clone()));
                    } else if done.picked {
                        select = Some(m.id.clone());
                    }
                    if let Some(keep) = done.renamed {
                        renamed = Some((m.id.clone(), keep));
                    }
                }
            });
        // Its name clicked: typed in place; kept, a name of yours (one of
        // ZigZag's first made yours, as its pencil does).
        if let Some((id, name)) = rename {
            self.settings_ui.machine = Some(id.clone());
            self.settings_ui.renaming = Some((id, name));
        }
        if let Some((id, keep)) = renamed {
            let text = self.settings_ui.renaming.take().map(|r| r.1).unwrap_or_default();
            let text = text.trim();
            let now = self.ws.machines.find(&id).map(|m| m.name.clone());
            if keep && !text.is_empty() && now.as_deref() != Some(text) {
                if let Some(own) = self.ws.machines.make_own(&id) {
                    if let Some(mut m) = self.ws.machines.find(&own).cloned() {
                        m.name = text.to_string();
                        self.update_machine(m);
                    }
                    self.settings_ui.machine = Some(own);
                }
            }
        }
        // The check on a row: that machine is the default (ZigZag opens on
        // it, and it's the one in use from now, for new documents too);
        // on the default, back to Automatic. (Your only machine is the
        // default anyway.)
        if let Some(id) = toggle_default {
            if self.ws.machines.default.as_deref() == Some(id.as_str()) {
                self.ws.machines.default = None;
                self.ws.machines.save();
            } else if self.ws.machines.default_machine() != Some(id.as_str())
                || self.ws.machines.default.is_some()
            {
                self.ws.machines.default = Some(id.clone());
                self.ws.machines.save();
                self.choose_machine(Some(&id));
            }
        }
        hline(ui);
        let shown = selected.as_deref().and_then(|id| self.ws.machines.find(id)).cloned();
        if let Some(m) = shown {
            let room = (pane_h(ui.ctx()) - (ui.cursor().top() - top)).max(ROW_H);
            egui::ScrollArea::vertical()
                .id_salt("settings-machine")
                .max_height(room)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(space::XS);
                    self.settings_machine(ui, m);
                    ui.add_space(space::XS);
                });
        }
        if let Some(id) = select {
            self.settings_ui.machine = Some(id);
            self.settings_ui.edit = None;
        }
        match adding {
            // One of ZigZag's (another of one you have: yours, numbered).
            Some(Some(id)) => {
                if let Some(id) = self.ws.machines.add_model(&id) {
                    self.settings_ui.machine = Some(id);
                }
                self.settings_ui.edit = None;
            }
            // One of your own: from the document's hoop, named first.
            Some(None) => {
                let id = self
                    .ws.machines
                    .add_from(tr("New Machine"), &self.ed.doc.settings.clone());
                self.settings_ui.machine = Some(id.clone());
                self.settings_ui.edit = Some((id, MachinePart::About));
            }
            None => {}
        }
        if remove && let Some(id) = selected.as_deref() {
            self.ws.machines.let_go(id);
            self.settings_ui.machine = None;
            self.settings_ui.edit = None;
        }
    }

    /// One machine: everything about it, to change if it's yours.
    fn settings_machine(&mut self, ui: &mut egui::Ui, was: Profile) {
        let editing = |part| {
            matches!(&self.settings_ui.edit, Some((id, x)) if *id == was.id && *x == part)
        };
        let (e_about, e_hoops, e_stitches) = (
            editing(MachinePart::About),
            editing(MachinePart::Hoops),
            editing(MachinePart::Stitches),
        );
        let mut toggle: Option<MachinePart> = None;
        let mut p = was.clone();
        let mut new_hoop = self.settings_ui.new_hoop;
        let format_name = |f: Option<&'static str>| match f {
            Some(f) => MACHINE_FORMATS
                .iter()
                .find(|(ext, _)| *ext == f)
                .map_or_else(|| f.to_uppercase(), |(_, label)| tr(label).to_string()),
            None => tr("Not set").to_string(),
        };

        let head = part_head(ui, tr("Machine"), true, e_about);
        row(ui, tr("Name"), |ui, lid| {
            if e_about {
                ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(FIELD_W))
                    .labelled_by(lid)
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Machine name"))
                    });
            } else {
                value(ui, &p.name).labelled_by(lid);
            }
        });
        row(ui, tr("File format"), |ui, lid| {
            if e_about {
                egui::ComboBox::from_id_salt("settings-format")
                    .selected_text(format_name(p.format))
                    .width(FIELD_W)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut p.format, None, tr("Not set"));
                        for (ext, label) in MACHINE_FORMATS {
                            ui.selectable_value(&mut p.format, Some(ext), tr(label));
                        }
                    })
                    .response
                    .labelled_by(lid)
                    .on_hover_text(tr("The file this machine reads: Export offers it first"));
            } else {
                value(ui, &format_name(p.format)).labelled_by(lid);
            }
        });
        // How a design gets to it: by a file, or straight from ZigZag
        // (which is what puts Send in the toolbar and the File menu).
        let link_name = |l: Option<&'static str>| {
            l.and_then(|l| profile::LINKS.iter().find(|k| k.0 == l))
                .map_or(tr("By file"), |k| tr(k.1))
        };
        row(ui, tr("Connection"), |ui, lid| {
            if e_about {
                egui::ComboBox::from_id_salt("settings-link")
                    .selected_text(link_name(p.link))
                    .width(FIELD_W)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut p.link, None, link_name(None));
                        for (id, label) in profile::LINKS {
                            ui.selectable_value(&mut p.link, Some(id), tr(label));
                        }
                    })
                    .response
                    .labelled_by(lid)
                    .on_hover_text(tr("How a design gets to this machine. One ZigZag connects to has Send in the toolbar and the File menu; the rest take an exported file."));
            } else {
                value(ui, link_name(p.link)).labelled_by(lid);
            }
        });

        part_end(ui, &head);
        if head.toggled {
            toggle = Some(MachinePart::About);
        }

        let head = part_head(ui, tr("Stitches"), false, e_stitches);
        row(ui, tr("Min stitch"), |ui, lid| {
            let mut v = p.min_stitch_mm.unwrap_or(DEFAULT_MIN_STITCH_MM);
            if e_stitches {
                ui.add(crate::units::drag_mm(&mut v, MIN_STITCH_MM, 0.01))
                    .labelled_by(lid)
                    .on_hover_text(tr("No stitch shorter than this, for machines that drop short stitches. Fill rows closer together than this are sewn every second row and then the rows between, and other short stitches are merged into their neighbours."));
                p.min_stitch_mm = (v != DEFAULT_MIN_STITCH_MM).then_some(v);
            } else {
                value(ui, &crate::units::fmt_mm(v)).labelled_by(lid);
            }
        });
        row(ui, tr("Speed"), |ui, lid| {
            let mut v = p.spm.unwrap_or(DEFAULT_SPM);
            if e_stitches {
                ui.add(
                    crate::units::drag(&mut v)
                        .range(SPM)
                        .speed(5.0)
                        .fixed_decimals(0)
                        .suffix(" spm"),
                )
                .labelled_by(lid)
                .on_hover_text(tr("How fast this machine sews, in stitches a minute. The stitch-out plays at this speed at 1×."));
                // (Kept as set, the usual included: one of yours made
                // from one of ZigZag's would otherwise take its model's.)
                if v != p.spm.unwrap_or(DEFAULT_SPM) {
                    p.spm = Some(v);
                }
            } else {
                value(ui, &tr!("{spm} spm", spm = format!("{v:.0}"))).labelled_by(lid);
            }
        });
        let ties_help = if p.format == Some("pen") {
            tr("The Skitch uses its own lock stitches.")
        } else {
            tr("On export, ZigZag adds short stitches to secure the thread at the start of each run and before each cut. Connected objects can share a run. Choose None to omit these stitches.")
        };
        row(ui, tr("Tie-ins & tie-offs"), |ui, lid| {
            let mut lock = p.lock.unwrap_or_default();
            if e_stitches {
                egui::ComboBox::from_id_salt("settings-lock")
                    .selected_text(lock_name(lock.style))
                    .width(132.0)
                    .show_ui(ui, |ui| {
                        for s in [LockStyle::Back, LockStyle::Triangle, LockStyle::None] {
                            ui.selectable_value(&mut lock.style, s, lock_name(s));
                        }
                    })
                    .response
                    .labelled_by(lid)
                    .on_hover_text(ties_help);
                if lock.style != LockStyle::None {
                    ui.add(crate::units::drag_mm(&mut lock.len_mm, Lock::LEN_MM, 0.01))
                        .on_hover_text(
                            tr("How long each lock stitch is (never shorter than the shortest stitch)"),
                        )
                        .widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::SpinButton,
                                true,
                                tr("Lock stitch length"),
                            )
                        });
                    ui.label("×");
                    ui.add(
                        crate::units::drag(&mut lock.count)
                            .range(2..=Lock::MAX_COUNT)
                            .speed(0.05),
                    )
                    .on_hover_text(
                        tr("How many lock stitches: twos back and forth, threes round a triangle"),
                    )
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("Lock stitches"))
                    });
                }
                let lock = Lock::new(lock.style, lock.len_mm, lock.count);
                p.lock = (lock != Lock::default()).then_some(lock);
            } else {
                value(
                    ui,
                    &match lock.style {
                        LockStyle::None => tr("None").to_string(),
                        s => format!(
                            "{}, {} × {}",
                            lock_name(s),
                            lock.count,
                            crate::units::fmt_mm(lock.len_mm)
                        ),
                    },
                )
                .labelled_by(lid)
                .on_hover_text(ties_help);
            }
        });
        part_end(ui, &head);
        if head.toggled {
            toggle = Some(MachinePart::Stitches);
        }

        let head = part_head(ui, tr("Hoops"), false, e_hoops);
        row(ui, tr("Sizes"), |ui, _| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut drop: Option<usize> = None;
                for (k, &h) in p.hoops.clone().iter().enumerate() {
                    let first = profile::same_hoop(h, p.default_hoop);
                    ui.horizontal(|ui| {
                        ui.set_min_height(ROW_H);
                        if !e_hoops {
                            value(ui, &hoop_name(h));
                            if first && p.hoops.len() > 1 {
                                caption(ui, tr("new documents start in this one"));
                            }
                            return;
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(HOOP_W, ROW_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(HOOP_W);
                                if ui
                                    .radio(first, hoop_name(h))
                                    .on_hover_text(tr("The hoop a new document starts in"))
                                    .clicked()
                                {
                                    p.default_hoop = h;
                                }
                            },
                        );
                        if p.hoops.len() > 1
                            && icon_button(ui, Icon::Close, tr("Remove Hoop"), false, 20.0).clicked()
                        {
                            drop = Some(k);
                        }
                    });
                }
                if let Some(k) = drop {
                    p.hoops.remove(k);
                    if !p.hoops.iter().any(|&h| profile::same_hoop(h, p.default_hoop)) {
                        p.default_hoop = p.hoops[0];
                    }
                }
                // Round ones and the like: to choose for a design, but not
                // what a new document starts in.
                let mut drop: Option<usize> = None;
                for (k, &h) in p.shaped_hoops.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.set_min_height(ROW_H);
                        let name = crate::machines::shaped_hoop_name(h);
                        if !e_hoops {
                            value(ui, &name);
                            return;
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(HOOP_W, ROW_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(HOOP_W);
                                ui.label(name);
                            },
                        );
                        if icon_button(ui, Icon::Close, tr("Remove Hoop"), false, 20.0).clicked() {
                            drop = Some(k);
                        }
                    });
                }
                if let Some(k) = drop {
                    p.shaped_hoops.remove(k);
                }
            });
        });
        if e_hoops {
            if p.hoops.len() > 1 {
                note(ui, tr("New documents start in the chosen hoop."));
            }
            row(ui, tr("Add"), |ui, _| {
                ui.add(crate::units::drag_mm(&mut new_hoop.0, HOOP_SIDE_MM, 1.0))
                    .on_hover_text(tr("Width of the hoop's sewing field"))
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("New hoop width"))
                    });
                ui.label("×");
                ui.add(crate::units::drag_mm(&mut new_hoop.1, HOOP_SIDE_MM, 1.0))
                    .on_hover_text(tr("Height of the hoop's sewing field"))
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, tr("New hoop height"))
                    });
                if ui
                    .add_enabled(!p.hoops.iter().any(|&h| profile::same_hoop(h, new_hoop)), egui::Button::new(tr("Add Hoop")))
                    .clicked()
                {
                    p.hoops.push(new_hoop);
                }
            });
        }

        part_end(ui, &head);
        if head.toggled {
            toggle = Some(MachinePart::Hoops);
        }

        // Machines sent to over Wi-Fi: those found or added, for one that
        // ZigZag sends to that way.
        if matches!(p.link, Some("brother-wlan" | "brother-wifi")) {
            group(ui, tr("Connections"), false);
            if std::mem::take(&mut self.settings_ui.to_connections) {
                ui.scroll_to_cursor(Some(egui::Align::TOP));
            }
            self.settings_connections(ui);
        }

        self.settings_ui.new_hoop = new_hoop;
        // (A name can't be nothing: what was there stays until it's something.)
        if p.name.trim().is_empty() {
            p.name = was.name.clone();
        }
        let mine = self.ws.machines.is_mine(&was.id);
        if mine && p != was {
            self.update_machine(p);
        }
        // A pencil: change that part (one of ZigZag's machines first made
        // yours to change, under the same name); Done: it's kept.
        if let Some(part) = toggle {
            let now = self.settings_ui.edit.as_ref().map(|(_, x)| *x);
            self.settings_ui.edit = if now == Some(part) {
                None
            } else {
                self.ws.machines.make_own(&was.id).map(|id| {
                    self.settings_ui.machine = Some(id.clone());
                    (id, part)
                })
            };
        }
    }

    fn settings_general(&mut self, ui: &mut egui::Ui) {
        let mut prefs = self.prefs.clone();
        let mut units = self.dock.units;
        let gpu = self.gpu.is_some();
        let mut open_keys = false;

        group(ui, tr("Language"), true);
        row(ui, tr("Language"), |ui, lid| {
            let system = crate::language::name(crate::language::system().unwrap_or("en"));
            let match_system = tr!("Match System ({language})", language = system);
            let shown = match prefs.language.as_deref() {
                None => match_system.clone(),
                Some(code) => crate::language::name(code).to_string(),
            };
            egui::ComboBox::from_id_salt("settings-language")
                .selected_text(shown)
                .width(160.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut prefs.language, None, match_system);
                    for (code, name) in crate::language::choices() {
                        ui.selectable_value(&mut prefs.language, Some(code.to_string()), name);
                    }
                })
                .response
                .labelled_by(lid)
                .on_hover_text(tr("The language of the menus and panels"));
        });
        note(
            ui,
            if self.ai() {
                tr("Translations are new: some panels are still in English. Agents, and the files ZigZag makes, use English.")
            } else {
                tr("Translations are new: some panels are still in English. The files ZigZag makes use English.")
            },
        );

        group(ui, tr("Measurements"), false);
        row(ui, tr("Units"), |ui, lid| {
            egui::ComboBox::from_id_salt("settings-units")
                .selected_text(tr(units.label()))
                .width(160.0)
                .show_ui(ui, |ui| {
                    for u in crate::units::Unit::ALL {
                        ui.selectable_value(&mut units, u, tr(u.label()));
                    }
                })
                .response
                .labelled_by(lid)
                .on_hover_text(tr("What lengths are shown and typed in"));
        });

        group(ui, tr("Threads"), false);
        row(ui, tr("Charts"), |ui, lid| {
            use crate::threads::Brand;
            let shown = match prefs.my_charts.as_slice() {
                [] => tr("All Thread Charts").to_string(),
                [b] => b.chart_name().to_string(),
                v => trn!("{n} Thread Chart", "{n} Thread Charts", n = v.len()),
            };
            egui::ComboBox::from_id_salt("settings-charts")
                .selected_text(shown)
                .width(160.0)
                .height(360.0)
                // (Several may be ticked: it stays open.)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(prefs.my_charts.is_empty(), tr("All Thread Charts")).clicked() {
                        prefs.my_charts.clear();
                    }
                    ui.separator();
                    for b in Brand::all() {
                        let mut on = prefs.my_charts.contains(&b);
                        if ui.checkbox(&mut on, b.chart_name()).changed() {
                            if on {
                                prefs.my_charts.push(b);
                            } else {
                                prefs.my_charts.retain(|&x| x != b);
                            }
                        }
                    }
                })
                .response
                .labelled_by(lid)
                .on_hover_text(tr("The thread charts you use: menus, search and thread names show only these"));
        });

        group(ui, tr("Panels"), false);
        row(ui, tr("Settings"), |ui, _| {
            ui.checkbox(&mut prefs.advanced, tr("Show advanced settings"));
        });
        note(
            ui,
            tr("Off, the Stitch and Document panels show the few settings most designs need, and the fabric sets the rest. A setting that's been changed still shows."),
        );
        note(
            ui,
            tr("More, at the bottom of a panel, has the rest. The Compact layout always keeps its less used settings there."),
        );

        group(ui, tr("Pen and Curvature"), false);
        row(ui, tr("Smart Guides"), |ui, _| {
            ui.checkbox(
                &mut prefs.pen_smart_guides,
                tr("Snap to guides and other objects"),
            );
        });
        row(ui, tr("Grid"), |ui, _| {
            ui.checkbox(&mut prefs.pen_grid, tr("Snap to the grid"));
        });
        note(
            ui,
            tr("These settings apply to the Pen and Curvature tools only; other tools keep their snapping."),
        );

        if !THEMES {
            group(ui, tr("Appearance"), false);
            row(ui, tr("Theme"), |ui, _| {
                let options = Appearance::ALL.map(|a| (a, a.label()));
                crate::theme::segmented(ui, "settings-appearance", &mut prefs.appearance, &options);
            });
            self.settings_interface_rows(ui, &mut prefs);
        }

        group(ui, tr("Shortcuts"), false);
        if crate::dialog::secondary(ui, tr("Keyboard Shortcuts…")).clicked() {
            open_keys = true;
        }

        group(ui, tr("Zoom Keys"), false);
        for n in 0..2 {
            row(ui, &tr!("Key {key}", key = n + 2), |ui, lid| {
                ui.add(
                    crate::units::drag(&mut prefs.zoom_keys[n])
                        .range(crate::zoom::KEY_RANGE)
                        .suffix("%")
                        .speed(5.0),
                )
                .labelled_by(lid)
                .on_hover_text(tr("The zoom this key goes to, in percent of your design's real size"));
            });
        }
        note(
            ui,
            tr("1 shows your design at its real size on this screen (View › Actual Size). 2 and 3 go to these zooms, about the pointer. The same key again goes back to where you were."),
        );

        if crate::platform::PROGRAMS {
            group(ui, tr("AI"), false);
            row(ui, tr("Features"), |ui, _| {
                ui.checkbox(&mut prefs.ai, tr("Use AI features"));
            });
            note(ui, crate::ai::about_off());
        }

        // (Only where there's a choice: see `platform`.)
        if crate::platform::STITCH_RENDERER_CHOICE {
            group(ui, tr("Performance"), false);
            row(ui, tr("Stitches"), |ui, _| {
                ui.add_enabled(
                    gpu,
                    egui::Checkbox::new(&mut prefs.gpu, tr("Draw stitches on the GPU")),
                )
                .on_disabled_hover_text(
                    tr("This computer's graphics can't draw them: they're drawn by the CPU."),
                );
            });
            note(
                ui,
                tr("Faster for big designs. Turn it off if stitches don't show, or show wrongly, on this computer."),
            );
            let running = self.renderer;
            row(ui, tr("Renderer"), |ui, lid| {
                let label = |r: RendererChoice| match r {
                    RendererChoice::Automatic => tr!(
                        "Automatic ({renderer})",
                        renderer = crate::gpu::label(crate::gpu::resolve(RendererChoice::Automatic))
                    ),
                    RendererChoice::Wgpu => crate::gpu::label(crate::gpu::Renderer::Wgpu).to_string(),
                    RendererChoice::OpenGl => "OpenGL".to_string(),
                };
                egui::ComboBox::from_id_salt("settings-renderer")
                    .selected_text(label(prefs.renderer))
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        for r in RendererChoice::ALL {
                            ui.add_enabled_ui(
                                r != RendererChoice::Wgpu || crate::gpu::HAS_WGPU,
                                |ui| ui.selectable_value(&mut prefs.renderer, r, label(r)),
                            )
                            .response
                            .on_disabled_hover_text(tr("This build of ZigZag has OpenGL only."));
                        }
                    })
                    .response
                    .labelled_by(lid)
                    .on_hover_text(tr("What draws ZigZag's window"));
            });
            let wanted = crate::gpu::resolve(prefs.renderer);
            note(
                ui,
                &if wanted != running {
                    tr!(
                        "Drawn with {running} now; with {wanted} from the next time ZigZag opens.",
                        running = crate::gpu::label(running),
                        wanted = crate::gpu::label(wanted)
                    )
                } else {
                    tr!(
                        "Drawn with {running}. A change takes effect the next time ZigZag opens; if it can't start, ZigZag opens with the other.",
                        running = crate::gpu::label(running)
                    )
                },
            );
        }

        if crate::platform::UPDATES {
            group(ui, tr("Updates"), false);
            let mut check = false;
            row(ui, tr("Automatic"), |ui, _| {
                ui.checkbox(&mut prefs.auto_update, tr("Look for updates when ZigZag opens"))
                    .on_hover_text(tr("Asks GitHub for ZigZag's latest release, when it opens and once a day. Nothing about you or your designs is sent."));
            });
            row(ui, "", |ui, _| {
                ui.add_enabled(
                    prefs.auto_update,
                    egui::Checkbox::new(&mut prefs.auto_download, tr("Download updates so they're ready")),
                )
                .on_hover_text(tr("Downloads an update that's found and checks it, without asking. Nothing changes until you choose Relaunch to Update. Off: the toolbar offers the update, and downloads it when you ask."));
            });
            row(ui, tr("This version"), |ui, lid| {
                value(ui, env!("CARGO_PKG_VERSION")).labelled_by(lid);
                check = ui.button(tr("Check Now")).clicked();
            });
            if check {
                let ctx = ui.ctx().clone();
                self.updater.check(&ctx, true);
            }
        }

        if open_keys {
            self.open_keys_dialog();
        }
        if units != self.dock.units {
            self.set_units(units);
        }
        if prefs != self.prefs {
            let ai = prefs.ai != self.prefs.ai;
            self.prefs = prefs;
            self.prefs.save();
            self.apply_prefs();
            if ai {
                self.apply_ai(&ui.ctx().clone());
            }
            // (The interface size is taken up at the start of a frame.)
            ui.ctx().request_repaint();
        }
    }

    fn settings_interface_rows(&self, ui: &mut egui::Ui, prefs: &mut Prefs) {
        let monitor = self.ui_scale.monitor;
        row(ui, tr("Interface size"), |ui, lid| {
            egui::ComboBox::from_id_salt("settings-interface-size")
                .selected_text(format!("{}%", prefs.ui_size))
                .width(160.0)
                .show_ui(ui, |ui| {
                    for size in crate::ui_scale::SIZES {
                        // (One that's in use stays choosable, wherever the
                        // window has since gone.)
                        let room = size <= crate::ui_scale::USUAL
                            || size == prefs.ui_size
                            || monitor.is_none_or(|m| crate::ui_scale::fits(size, m));
                        ui.add_enabled_ui(room, |ui| {
                            ui.selectable_value(&mut prefs.ui_size, size, format!("{size}%"))
                        })
                        .response
                        .on_disabled_hover_text(tr("This display doesn't have room for it."));
                    }
                })
                .response
                .labelled_by(lid)
                .on_hover_text(tr("How large everything in the window is drawn"));
        });
        let in_use = self.ui_size_in_use();
        note(
            ui,
            &if in_use < prefs.ui_size {
                tr!(
                    "Shown at {size}%, the most this display has room for. Panels, text, buttons and the handles on the canvas; your design stays the size it is.",
                    size = in_use
                )
            } else {
                tr("Panels, text, buttons and the handles on the canvas. Your design stays the size it is.").to_string()
            },
        );

        row(ui, tr("Layout"), |ui, _| {
            crate::theme::segmented(
                ui,
                "settings-layout",
                &mut prefs.compact,
                &[(false, tr("Standard")), (true, tr("Compact"))],
            );
        });
        note(
            ui,
            tr("Compact has slimmer bars, and panels that fit a narrow dock, leaving more of the window to your design."),
        );
    }

    /// Add the color theme in the file at `path`, and use it: in the slot
    /// being chosen for when following the system, else for everything.
    pub(crate) fn import_theme(&mut self, path: &std::path::Path) {
        match self.themes.import_from_path(path) {
            Ok(def) => {
                self.settings_ui.theme_notice =
                    Some((tr!("Imported \"{name}\".", name = def.name), false));
                self.prefs.pick_theme(&def, self.settings_ui.editing_night);
                self.prefs.save();
                self.apply_prefs();
            }
            Err(msg) => self.settings_ui.theme_notice = Some((msg, true)),
        }
    }

    /// Write the theme being exported to the file at `path`.
    pub(crate) fn export_theme(&mut self, path: &std::path::Path) {
        let Some(def) = self.settings_ui.exporting.take().and_then(|id| self.themes.find(&id)) else {
            return;
        };
        let json = crate::themes::export_theme_json(def);
        self.settings_ui.theme_notice = Some(match zigzag::safe_write::write(path, json.as_bytes()) {
            Ok(()) => (tr!("Exported \"{name}\".", name = def.display_name()), false),
            Err(_) => (tr("Could not save the theme file.").to_string(), true),
        });
    }

    fn settings_appearance(&mut self, ui: &mut egui::Ui) {
        let mut prefs = self.prefs.clone();
        let p = pal_ui(ui);

        let all_themes: Vec<crate::themes::ThemeDef> = self.themes.all().cloned().collect();
        let total = all_themes.len();
        let n_light = all_themes.iter().filter(|t| !t.dark).count();
        let n_dark = all_themes.iter().filter(|t| t.dark).count();
        let n_hc = all_themes.iter().filter(|t| t.high_contrast).count();
        let n_imported = all_themes.iter().filter(|t| !t.builtin).count();

        // Header: Theme + count
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("Theme"))
                    .font(semibold(13.0))
                    .color(p.text),
            );
            ui.add_space(space::XS);
            caption(ui, trn!("{n} theme", "{n} themes", n = total));
        });
        ui.add_space(space::XS);

        // Mode toggle (One theme / Follow system) + Import button
        let mut follow_system = prefs.appearance == Appearance::System;
        let mut import_clicked = false;
        ui.horizontal(|ui| {
            crate::theme::segmented(
                ui,
                "settings-theme-mode",
                &mut follow_system,
                &[(false, tr("One theme")), (true, tr("Follow system"))],
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::dialog::secondary(ui, tr("Import theme file…")).clicked() {
                    import_clicked = true;
                }
            });
        });

        if follow_system && prefs.appearance != Appearance::System {
            prefs.appearance = Appearance::System;
        } else if !follow_system && prefs.appearance == Appearance::System {
            let cur = self.themes.resolve(&prefs.theme, true);
            prefs.appearance = if cur.dark {
                Appearance::Dark
            } else {
                Appearance::Light
            };
        }

        if import_clicked {
            self.file_dialog(
                crate::file_dialog::Request::open().filter("JSON", &["json"]),
                crate::file_dialog::Then::ImportTheme,
            );
        }

        // Feedback notice from import / export.
        if let Some((msg, is_error)) = self.settings_ui.theme_notice.clone() {
            ui.add_space(space::XS);
            let tint = if is_error { p.error } else { p.accent };
            let icon = if is_error {
                Icon::Warning
            } else {
                Icon::Check
            };
            let resp = egui::Frame::new()
                .fill(tint.gamma_multiply(0.12))
                .stroke(egui::Stroke::new(1.0, tint.gamma_multiply(0.4)))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(space::S as i8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                        crate::icons::paint(ui.painter(), r, icon, tint);
                        ui.label(egui::RichText::new(&msg).size(12.0).color(p.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                self.settings_ui.theme_notice = None;
                            }
                        });
                    });
                });
            let _ = resp;
        }

        // Day / Night slot cards when following system.
        if prefs.appearance == Appearance::System {
            ui.add_space(space::XS);
            caption(ui, tr("Switches automatically with your operating system."));
            ui.add_space(space::XS);

            let day_def = self.themes.resolve(&prefs.day_theme, false).clone();
            let night_def = self.themes.resolve(&prefs.night_theme, true).clone();
            let slot_w = ((ui.available_width() - space::S) * 0.5).max(160.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                if theme_slot_card(
                    ui,
                    slot_w,
                    tr("Day theme"),
                    &day_def,
                    !self.settings_ui.editing_night,
                )
                .clicked()
                {
                    self.settings_ui.editing_night = false;
                }
                if theme_slot_card(
                    ui,
                    slot_w,
                    tr("Night theme"),
                    &night_def,
                    self.settings_ui.editing_night,
                )
                .clicked()
                {
                    self.settings_ui.editing_night = true;
                }
            });
        }

        ui.add_space(space::S);

        // Filter chips + Grid / List toggle.
        if n_hc == 0 && self.settings_ui.theme_filter == ThemeFilter::HighContrast {
            self.settings_ui.theme_filter = ThemeFilter::All;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(space::XS, space::XS);
            let mut chip = |filter: ThemeFilter, label: String| {
                let on = self.settings_ui.theme_filter == filter;
                if filter_chip(ui, &label, on).clicked() {
                    self.settings_ui.theme_filter = if on { ThemeFilter::All } else { filter };
                }
            };
            chip(ThemeFilter::Light, tr!("Light {n}", n = n_light));
            chip(ThemeFilter::Dark, tr!("Dark {n}", n = n_dark));
            if n_hc > 0 {
                chip(ThemeFilter::HighContrast, tr!("High contrast {n}", n = n_hc));
            }
            chip(ThemeFilter::Imported, tr!("Imported {n}", n = n_imported));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                crate::theme::segmented(
                    ui,
                    "settings-theme-view",
                    &mut self.settings_ui.theme_list_view,
                    &[(false, tr("Grid")), (true, tr("List"))],
                );
            });
        });

        ui.add_space(space::XS);

        // Active id for the currently edited slot (and the paired slot if Follow system).
        let active_id = if prefs.appearance == Appearance::System {
            if self.settings_ui.editing_night {
                self.themes.resolve(&prefs.night_theme, true).id.clone()
            } else {
                self.themes.resolve(&prefs.day_theme, false).id.clone()
            }
        } else {
            self.themes
                .resolve(&prefs.theme, prefs.appearance == Appearance::Dark)
                .id
                .clone()
        };
        let other_slot: Option<(String, &'static str)> = if prefs.appearance == Appearance::System {
            if self.settings_ui.editing_night {
                Some((
                    self.themes.resolve(&prefs.day_theme, false).id.clone(),
                    tr("Day"),
                ))
            } else {
                Some((
                    self.themes.resolve(&prefs.night_theme, true).id.clone(),
                    tr("Night"),
                ))
            }
        } else {
            None
        };

        let filtered: Vec<&crate::themes::ThemeDef> = all_themes
            .iter()
            .filter(|t| match self.settings_ui.theme_filter {
                ThemeFilter::All => true,
                ThemeFilter::Light => !t.dark,
                ThemeFilter::Dark => t.dark,
                ThemeFilter::HighContrast => t.high_contrast,
                ThemeFilter::Imported => !t.builtin,
            })
            .collect();

        let mut picked_id: Option<String> = None;
        let mut export_theme: Option<crate::themes::ThemeDef> = None;
        let mut remove_id: Option<String> = None;

        if filtered.is_empty() {
            egui::Frame::new()
                .fill(p.header)
                .stroke(egui::Stroke::new(1.0, p.separator))
                .corner_radius(8)
                .inner_margin(egui::Margin::same(space::M as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    caption(
                        ui,
                        tr("No imported themes yet. Use Import theme file… to add a JSON theme."),
                    );
                });
        } else {
            egui::Frame::new()
                .fill(if p.dark { p.desk } else { p.header })
                .stroke(egui::Stroke::new(1.0, p.separator))
                .corner_radius(8)
                .inner_margin(egui::Margin::same(space::S as i8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let browser_h = (pane_h(ui.ctx()) - 250.0).clamp(240.0, 340.0);
                    egui::ScrollArea::vertical()
                        .id_salt(("settings-theme-browser", self.settings_ui.theme_list_view))
                        .max_height(browser_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = space::S;
                            if self.settings_ui.theme_list_view {
                                for def in &filtered {
                                    let is_active = def.id == active_id;
                                    let other_badge = other_slot
                                        .as_ref()
                                        .filter(|(id, _)| id == &def.id)
                                        .map(|(_, lbl)| *lbl);
                                    let act = theme_list_row(ui, def, is_active, other_badge);
                                    if act.picked {
                                        picked_id = Some(def.id.clone());
                                    }
                                    if act.export {
                                        export_theme = Some((*def).clone());
                                    }
                                    if act.remove {
                                        remove_id = Some(def.id.clone());
                                    }
                                }
                            } else {
                                const COLS: usize = 3;
                                let gap = space::S;
                                let avail = (ui.available_width() - 6.0).max(360.0);
                                let card_w = ((avail - gap * (COLS as f32 - 1.0)) / COLS as f32)
                                    .floor()
                                    .max(110.0);
                                for row_chunk in filtered.chunks(COLS) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        for def in row_chunk {
                                            let is_active = def.id == active_id;
                                            let other_badge = other_slot
                                                .as_ref()
                                                .filter(|(id, _)| id == &def.id)
                                                .map(|(_, lbl)| *lbl);
                                            let act =
                                                theme_grid_card(ui, card_w, def, is_active, other_badge);
                                            if act.picked {
                                                picked_id = Some(def.id.clone());
                                            }
                                            if act.export {
                                                export_theme = Some((*def).clone());
                                            }
                                            if act.remove {
                                                remove_id = Some(def.id.clone());
                                            }
                                        }
                                    });
                                }
                            }
                        });
                });
        }

        if let Some(id) = picked_id {
            prefs.pick_theme(self.themes.resolve(&id, true), self.settings_ui.editing_night);
        }

        if let Some(def) = export_theme {
            self.settings_ui.exporting = Some(def.id.clone());
            self.file_dialog(
                crate::file_dialog::Request::save()
                    .filter("JSON", &["json"])
                    .file_name(format!("{}.json", def.id)),
                crate::file_dialog::Then::ExportTheme,
            );
        }

        if let Some(id) = remove_id
            && self.themes.remove_imported(&id)
        {
            // Fall back safely to built-in defaults if the removed theme was in use.
            if prefs.theme == id {
                prefs.theme = if prefs.appearance == Appearance::Light {
                    crate::themes::DEFAULT_LIGHT.to_string()
                } else {
                    crate::themes::DEFAULT_DARK.to_string()
                };
            }
            if prefs.day_theme == id {
                prefs.day_theme = crate::themes::DEFAULT_LIGHT.to_string();
            }
            if prefs.night_theme == id {
                prefs.night_theme = crate::themes::DEFAULT_DARK.to_string();
            }
        }

        // Interface size & Layout (moved from General on Linux).
        group(ui, tr("Interface"), false);
        self.settings_interface_rows(ui, &mut prefs);

        if prefs != self.prefs {
            self.prefs = prefs;
            self.prefs.save();
            self.apply_prefs();
            ui.ctx().request_repaint();
        }
    }

    fn settings_agent(&mut self, ui: &mut egui::Ui) {
        use crate::agent::AgentKind;
        let mut prefs = self.prefs.clone();
        let mut kind = self.agent.kind;

        group(ui, tr("Agent Panel"), true);
        row(ui, tr("Runs"), |ui, _| {
            let options = AgentKind::ALL.map(|k| (k, k.name()));
            crate::theme::segmented(ui, "settings-agent-kind", &mut kind, &options);
        });
        note(
            ui,
            tr("The agent the Agent panel talks to. Changing it starts a new chat."),
        );
        // Its model and effort (also /model and /effort in its prompt).
        let ctx = ui.ctx().clone();
        let models = self.agent.models(&ctx);
        let efforts = self.agent.efforts(&ctx);
        let mut model = self.agent.model().map(str::to_string);
        let mut effort = self.agent.effort().map(str::to_string);
        let name_of = |m: &Option<String>| match m {
            None => tr("Default").to_string(),
            Some(id) => models
                .iter()
                .find(|x| x.id.eq_ignore_ascii_case(id))
                .map_or(id.clone(), |x| x.name.clone()),
        };
        row(ui, tr("Model"), |ui, lid| {
            egui::ComboBox::from_id_salt("settings-agent-model")
                .selected_text(name_of(&model))
                .width(180.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut model, None, tr("Default"));
                    for m in &models {
                        ui.selectable_value(&mut model, Some(m.id.clone()), &m.name)
                            .on_hover_text(&m.about);
                    }
                })
                .response
                .labelled_by(lid);
        });
        row(ui, tr("Effort"), |ui, lid| {
            egui::ComboBox::from_id_salt("settings-agent-effort")
                .selected_text(effort.clone().unwrap_or_else(|| tr("Default").into()))
                .width(180.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut effort, None, tr("Default"));
                    for e in &efforts {
                        ui.selectable_value(&mut effort, Some(e.clone()), e);
                    }
                })
                .response
                .labelled_by(lid);
        });
        note(
            ui,
            tr("Default is what the agent uses on its own. A change applies from the next message. Each agent keeps its own."),
        );
        row(ui, tr("Notify"), |ui, _| {
            let options = crate::notify::AgentNotify::ALL.map(|m| (m, m.label()));
            crate::theme::segmented(ui, "settings-agent-notify", &mut prefs.agent_notify, &options);
        });
        note(
            ui,
            tr("When an agent finishes while ZigZag is in the background."),
        );
        row(ui, tr("Prompts"), |ui, _| {
            ui.checkbox(
                &mut prefs.agent_prompts,
                tr("Keep the prompt with what the agent makes"),
            );
        });
        note(
            ui,
            tr("Saved in the design with each object the agent adds, so it can look back at what was asked for. Shared files carry them too."),
        );
        let mut clear = false;
        row(ui, tr("History"), |ui, _| {
            ui.checkbox(&mut prefs.agent_history, tr("Keep chats on this computer"));
            clear = ui
                .add_enabled(self.agent.store.kept(), egui::Button::new(tr("Clear History")))
                .on_hover_text(tr("Forget every kept chat"))
                .clicked();
        });
        note(
            ui,
            tr("Each design's chats with the agent, kept in ZigZag's settings folder (not in the file). A design's last chat comes back with it for a day; older ones are under the clock in the Agent panel."),
        );
        let exports = prefs.exports_folder();
        let mut choose = false;
        row(ui, tr("Exports"), |ui, lid| {
            let shown = exports.as_deref().map_or_else(|| tr("None").to_string(), shown_folder);
            let color = pal_ui(ui).text;
            // Place the buttons right-to-left first so long folder paths
            // truncate cleanly instead of pushing Choose… / Default off-screen.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if prefs.exports_folder.is_some()
                    && ui
                        .button(tr("Default"))
                        .on_hover_text(tr("Back to Documents/ZigZag"))
                        .clicked()
                {
                    prefs.exports_folder = None;
                }
                choose = ui.button(tr("Choose…")).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let r = ui
                        .add(egui::Label::new(egui::RichText::new(&shown).color(color)).truncate())
                        .labelled_by(lid);
                    if let Some(dir) = &exports {
                        r.on_hover_text(dir.display().to_string());
                    }
                });
            });
        });
        note(
            ui,
            tr("Where agents put the files they save or export when you don't say where: the Agent panel's and those connected to the Agent Server."),
        );
        if clear {
            self.agent.store.clear();
            self.agent.forget_kept();
            for t in &mut self.tabs.list {
                t.chat.forget_kept();
            }
        }
        if model.as_deref() != self.agent.model() {
            self.agent.set_model(model, &ctx);
        } else if effort.as_deref() != self.agent.effort() {
            self.agent.set_effort(effort);
        }

        group(ui, tr("Agent Server"), false);
        row(ui, tr("Connections"), |ui, _| {
            ui.checkbox(&mut prefs.agent_server, tr("Let agents connect"));
        });
        note(
            ui,
            tr("For Claude Code, Claude Desktop, Codex and other agents on this computer (MCP). It listens to this computer only."),
        );
        row(ui, tr("Port"), |ui, lid| {
            ui.add_enabled(
                prefs.agent_server,
                crate::units::drag(&mut prefs.agent_port)
                    .range(1024..=u16::MAX)
                    .speed(1.0),
            )
            .labelled_by(lid);
        });
        row(ui, tr("Status"), |ui, lid| {
            value(
                ui,
                &match (&self.mcp_ui.start_error, self.mcp_ui.port) {
                    (Some(e), _) => tr!("Not running ({error})", error = e),
                    (None, Some(port)) => tr!("Listening on port {port}", port = port),
                    (None, None) => tr("Off").to_string(),
                },
            )
            .labelled_by(lid);
        });
        note(
            ui,
            tr("A change to the server takes effect the next time ZigZag opens."),
        );

        group(ui, tr("Agents Elsewhere"), false);
        row(ui, tr("Connections"), |ui, _| {
            ui.checkbox(&mut prefs.remote_agents, tr("Allow remote agents"));
        });
        note(
            ui,
            tr("For Claude.ai, ChatGPT and agents running in the cloud, through zigzag.diy: add https://api.zigzag.diy/mcp as a connector there and allow it. They work on the design in front while ZigZag is open, and can't open or save files on this computer or send to your machine."),
        );
        let said = self.remote_said(prefs.remote_agents);
        row(ui, tr("Status"), |ui, lid| {
            value(ui, &said).labelled_by(lid);
        });
        self.agents_rows(ui);

        group(ui, tr("Log"), false);
        let mut show = false;
        row(ui, tr("Tool calls"), |ui, _| {
            ui.checkbox(&mut prefs.agent_log, tr("Keep a log of what agents do"));
            let file = self.agent_log.file().is_some();
            show = ui
                .add_enabled(file, egui::Button::new(tr("Show Log")))
                .on_disabled_hover_text(tr("Nothing has been logged yet."))
                .clicked();
        });
        note(
            ui,
            tr("Every tool call: when, which tool, what it was asked and what it answered. Kept on this computer, in ZigZag's settings folder."),
        );
        if show && let Some(file) = self.agent_log.file() {
            crate::agent_log::open_text(file);
        }

        if kind != self.agent.kind {
            self.agent.set_kind(kind);
        }
        if prefs != self.prefs {
            let log = prefs.agent_log != self.prefs.agent_log;
            let banner = prefs.agent_notify == crate::notify::AgentNotify::Banner
                && self.prefs.agent_notify != crate::notify::AgentNotify::Banner;
            self.prefs = prefs;
            self.prefs.save();
            if log {
                self.apply_agent_log();
            }
            if banner {
                crate::notify::prepare_banners();
            }
        }
        // (After the settings above are kept: on Windows the folder is
        // chosen, and kept, before this returns.)
        if choose {
            let start = exports.filter(|d| d.is_dir());
            self.file_dialog(
                crate::file_dialog::Request::folder().directory(start),
                crate::file_dialog::Then::ExportsFolder,
            );
        }
    }
}

#[derive(Default)]
struct ThemeCardAction {
    picked: bool,
    export: bool,
    remove: bool,
}

fn theme_subtitle(def: &crate::themes::ThemeDef) -> String {
    match (def.builtin, def.high_contrast) {
        (true, true) => tr("Built-in · High contrast").to_string(),
        (true, false) => tr("Built-in").to_string(),
        (false, true) => tr("Imported · High contrast").to_string(),
        (false, false) => tr("Imported").to_string(),
    }
}

fn filter_chip(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let p = pal_ui(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(11.5), p.text);
    let size = Vec2::new(galley.size().x + 16.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let fill = if active {
        p.accent.gamma_multiply(0.18)
    } else if resp.hovered() {
        p.hover
    } else {
        p.control
    };
    let border = if active { p.accent } else { p.control_border };
    let ink = if active { p.accent } else { p.text };
    ui.painter()
        .rect(rect, 6.0, fill, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);
    let pos = egui::pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(pos, galley, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn theme_slot_card(
    ui: &mut egui::Ui,
    width: f32,
    slot_label: &str,
    def: &crate::themes::ThemeDef,
    selected: bool,
) -> egui::Response {
    let p = pal_ui(ui);
    let height = 56.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    let name = def.display_name();
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::RadioButton,
            true,
            selected,
            format!("{slot_label}: {name}"),
        )
    });
    let fill = if selected {
        p.accent.gamma_multiply(0.14)
    } else if resp.hovered() {
        p.header
    } else {
        p.control
    };
    let stroke = if selected {
        egui::Stroke::new(1.5, p.accent)
    } else {
        egui::Stroke::new(1.0, p.control_border)
    };
    ui.painter()
        .rect(rect, 8.0, fill, stroke, egui::StrokeKind::Inside);

    // Mini thumbnail on the left.
    let thumb = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 8.0, rect.top() + 9.0),
        Vec2::new(56.0, 38.0),
    );
    crate::theme_preview::paint(ui.painter(), thumb, def.pal, 4);

    // Slot title + active theme name.
    let text_left = thumb.right() + 8.0;
    let hint_text = if selected {
        tr("Pick below")
    } else {
        tr("Change")
    };
    let hint_galley = ui.painter().layout_no_wrap(
        hint_text.to_string(),
        egui::FontId::proportional(11.0),
        if selected { p.accent } else { p.secondary },
    );
    let max_text_w = (rect.right() - 10.0 - hint_galley.size().x - 6.0 - text_left).max(40.0);

    let slot_galley = ui.painter().layout_no_wrap(
        slot_label.to_string(),
        egui::FontId::proportional(11.0),
        p.secondary,
    );
    let text_clip = egui::Rect::from_min_size(
        egui::pos2(text_left, rect.top() + 6.0),
        Vec2::new(max_text_w, rect.height() - 12.0),
    );
    ui.painter()
        .with_clip_rect(text_clip)
        .galley(egui::pos2(text_left, rect.top() + 10.0), slot_galley, p.secondary);

    let name_galley = ui.painter().layout_no_wrap(
        name,
        semibold(12.5),
        p.text,
    );
    ui.painter()
        .with_clip_rect(text_clip)
        .galley(egui::pos2(text_left, rect.top() + 27.0), name_galley, p.text);

    ui.painter().galley(
        egui::pos2(
            rect.right() - 10.0 - hint_galley.size().x,
            rect.center().y - hint_galley.size().y * 0.5,
        ),
        hint_galley,
        if selected { p.accent } else { p.secondary },
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn theme_grid_card(
    ui: &mut egui::Ui,
    width: f32,
    def: &crate::themes::ThemeDef,
    active: bool,
    other_badge: Option<&str>,
) -> ThemeCardAction {
    let p = pal_ui(ui);
    let mut act = ThemeCardAction::default();
    let preview_h = crate::theme_preview::CARD_H;
    let footer_h = 38.0;
    let total_h = preview_h + footer_h + 12.0;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, total_h), egui::Sense::click());
    let name = def.display_name();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &name));

    let fill = if active {
        p.accent.gamma_multiply(0.10)
    } else if resp.hovered() {
        p.header
    } else {
        p.control
    };
    let stroke = if active {
        egui::Stroke::new(2.0, p.accent)
    } else {
        egui::Stroke::new(1.0, p.control_border)
    };
    ui.painter()
        .rect(rect, 8.0, fill, stroke, egui::StrokeKind::Inside);

    let preview = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 6.0, rect.top() + 6.0),
        Vec2::new(width - 12.0, preview_h),
    );
    crate::theme_preview::paint(ui.painter(), preview, def.pal, 5);

    // Active check badge in top-right of preview.
    if active {
        let badge_c = egui::pos2(preview.right() - 11.0, preview.top() + 10.0);
        ui.painter().circle_filled(badge_c, 7.5, p.accent);
        let check_rect = egui::Rect::from_center_size(badge_c, Vec2::splat(9.5));
        crate::icons::paint(ui.painter(), check_rect, Icon::Check, crate::theme::on_color(p.accent));
    }

    // The other slot it is used in (Day / Night), clear of the menus' words.
    if let Some(badge) = other_badge {
        let right = preview.right() - if active { 22.0 } else { 4.0 };
        let g = ui.painter().layout_no_wrap(
            badge.to_string(),
            egui::FontId::proportional(9.5),
            crate::theme::on_color(p.accent),
        );
        let pill = egui::Rect::from_min_size(
            egui::pos2(right - g.size().x - 8.0, preview.top() + 3.0),
            Vec2::new(g.size().x + 8.0, 14.0),
        );
        ui.painter()
            .rect_filled(pill, 4.0, p.accent.gamma_multiply(0.85));
        ui.painter().galley(
            egui::pos2(pill.left() + 4.0, pill.center().y - g.size().y * 0.5),
            g,
            crate::theme::on_color(p.accent),
        );
    }

    // Footer: centered display name + subtitle.
    let name_g = ui.painter().layout_no_wrap(name.clone(), semibold(12.0), p.text);
    let name_x = (rect.center().x - name_g.size().x * 0.5).max(rect.left() + 6.0);
    ui.painter()
        .with_clip_rect(rect.shrink(4.0))
        .galley(egui::pos2(name_x, preview.bottom() + 6.0), name_g, p.text);

    let sub = theme_subtitle(def);
    let sub_g = ui
        .painter()
        .layout_no_wrap(sub, egui::FontId::proportional(10.5), p.secondary);
    let sub_x = (rect.center().x - sub_g.size().x * 0.5).max(rect.left() + 6.0);
    ui.painter()
        .with_clip_rect(rect.shrink(4.0))
        .galley(egui::pos2(sub_x, preview.bottom() + 22.0), sub_g, p.secondary);

    if resp.clicked() {
        act.picked = true;
    }
    resp.context_menu(|ui| {
        if ui.button(tr("Export theme…")).clicked() {
            act.export = true;
            ui.close();
        }
        if !def.builtin && ui.button(tr("Remove theme")).clicked() {
            act.remove = true;
            ui.close();
        }
    });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr("Right-click to export or remove"));
    act
}

fn theme_list_row(
    ui: &mut egui::Ui,
    def: &crate::themes::ThemeDef,
    active: bool,
    other_badge: Option<&str>,
) -> ThemeCardAction {
    let p = pal_ui(ui);
    let mut act = ThemeCardAction::default();
    let name = def.display_name();
    let sub = theme_subtitle(def);

    egui::Frame::new()
        .fill(if active {
            p.accent.gamma_multiply(0.12)
        } else {
            p.control
        })
        .stroke(egui::Stroke::new(
            if active { 1.5 } else { 1.0 },
            if active { p.accent } else { p.control_border },
        ))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Clickable left/center area: mini preview + name + subtitle.
                let (thumb_rect, thumb_resp) =
                    ui.allocate_exact_size(Vec2::new(52.0, 34.0), egui::Sense::click());
                crate::theme_preview::paint(ui.painter(), thumb_rect, def.pal, 4);
                if thumb_resp.clicked() {
                    act.picked = true;
                }

                let label_resp = ui
                    .vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            let r = ui
                                .add(
                                    egui::Label::new(
                                        egui::RichText::new(&name).font(semibold(12.5)).color(p.text),
                                    )
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if r.clicked() {
                                act.picked = true;
                            }
                            if let Some(badge) = other_badge {
                                ui.label(
                                    egui::RichText::new(badge)
                                        .size(10.5)
                                        .color(p.accent),
                                );
                            }
                        });
                        caption(ui, sub);
                    })
                    .response;
                if label_resp.clicked() {
                    act.picked = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !def.builtin && ui.small_button(tr("Remove")).clicked() {
                        act.remove = true;
                    }
                    if ui.small_button(tr("Export…")).clicked() {
                        act.export = true;
                    }
                    if active {
                        let (cr, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                        crate::icons::paint(ui.painter(), cr, Icon::Check, p.accent);
                    }
                });
            });
        });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Documents folder is the one the desktop names, on Linux.
    /// All of the Settings window is in the smallest window, its heading
    /// and Done too, whichever section is open.
    #[test]
    fn settings_fits_the_smallest_window() {
        use egui_kittest::kittest::Queryable;
        let size = crate::ui_scale::MIN_WINDOW;
        let mut h = egui_kittest::Harness::builder().with_size(size).build_ui_state(
            |ui, s: &mut crate::app::Studio| s.frame(ui),
            crate::app::Studio::with_file(None, None),
        );
        for section in Section::ALL.into_iter().filter(|s| s.offered(true)) {
            h.state_mut().open_settings(section);
            h.run_steps(5);
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for name in ["Settings", "Done"] {
                let all: Vec<_> = h.query_all_by_label(name).map(|n| n.rect()).collect();
                assert!(
                    all.iter().any(|r| window.shrink(12.0).contains_rect(*r)),
                    "{name} in {section:?}: {all:?}"
                );
            }
        }
    }

    /// Anywhere but Linux there's no Appearance section, and a settings file
    /// with themes in it leaves ZigZag its own Light and Dark.
    #[test]
    fn themes_are_only_on_linux() {
        let dir = std::env::temp_dir().join(format!("zigzag-themes-linux-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let saved = r#"{"appearance": "system", "theme": "gruvbox-dark", "day_theme": "gruvbox-light", "night_theme": "gruvbox-dark"}"#;
        std::fs::write(&file, saved).unwrap();
        let prefs = Prefs::load_from(Some(file.clone()));
        let mut s = crate::app::Studio::with_file(None, None);
        let ctx = egui::Context::default();
        s.egui_ctx = Some(ctx.clone());
        s.prefs = prefs;
        s.apply_prefs();
        ctx.set_theme(egui::Theme::Light);
        let light = crate::theme::pal(&ctx);
        ctx.set_theme(egui::Theme::Dark);
        let dark = crate::theme::pal(&ctx);
        s.open_settings(Section::Appearance);
        let own = light == crate::theme::LIGHT && dark == crate::theme::DARK;
        assert_eq!(own, !cfg!(target_os = "linux"));
        assert_eq!(s.settings_ui.section == Section::Appearance, cfg!(target_os = "linux"));
        s.prefs.write(&file);
        let kept = std::fs::read_to_string(&file).unwrap().contains("gruvbox");
        assert_eq!(kept, cfg!(target_os = "linux"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A theme file chosen in the file dialog is added and used where it was
    /// asked for; one that can't be read says so and changes nothing.
    #[test]
    fn an_imported_theme_is_used_in_the_slot_being_chosen_for() {
        use crate::file_dialog::Then;
        let dir = std::env::temp_dir().join(format!("zigzag-theme-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("warm.json");
        std::fs::write(&file, r##"{"name": "Warm", "base": "dark", "colors": {"accent": "#d95f02"}}"##).unwrap();
        let mut s = crate::app::Studio::with_file(None, None);
        s.settings_ui.editing_night = true;
        s.file_chosen(Then::ImportTheme, Some(file.clone()), None);
        assert_eq!((s.prefs.night_theme.as_str(), s.prefs.day_theme.as_str()), ("warm", "light"));
        assert_eq!(s.prefs.appearance, Appearance::System);
        s.prefs.appearance = Appearance::Light;
        s.file_chosen(Then::ImportTheme, Some(file.clone()), None);
        assert_eq!((s.prefs.theme.as_str(), s.prefs.appearance), ("warm", Appearance::Dark));
        // Exported, it's the same theme.
        let out = dir.join("out.json");
        s.settings_ui.exporting = Some("warm".into());
        s.file_chosen(Then::ExportTheme, Some(out.clone()), None);
        let back = crate::themes::parse_theme_json(&std::fs::read_to_string(&out).unwrap(), "x").unwrap();
        assert_eq!(back.pal, s.themes.find("warm").unwrap().pal);
        // Not a theme.
        std::fs::write(&file, "{").unwrap();
        let before = s.prefs.clone();
        s.file_chosen(Then::ImportTheme, Some(file), None);
        assert!(s.settings_ui.theme_notice.as_ref().is_some_and(|(_, error)| *error));
        assert!(s.prefs == before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn documents_is_the_desktops() {
        let dir = std::env::temp_dir().join(format!("zigzag-user-dirs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let home = std::path::Path::new("/home/ana");
        std::fs::write(dir.join("user-dirs.dirs"), "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n").unwrap();
        let named = documents_in(home, Some(dir.clone()));
        if cfg!(any(target_os = "macos", target_os = "ios", windows)) {
            assert_eq!(named, home.join("Documents"));
        } else {
            assert_eq!(named, home.join("Dokumente"));
            // None named, or one that's the home folder itself: Documents.
            std::fs::write(dir.join("user-dirs.dirs"), "XDG_DOCUMENTS_DIR=\"$HOME/\"\n").unwrap();
            assert_eq!(documents_in(home, Some(dir.clone())), home.join("Documents"));
        }
        assert_eq!(documents_in(home, Some(dir.join("none"))), home.join("Documents"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pen_and_curvature_snapping_toggles_are_in_general_settings() {
        use egui::accesskit::Toggled;
        use egui_kittest::kittest::{NodeT, Queryable};
        let dir = std::env::temp_dir().join(format!("zigzag-pen-snap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"pen_smart_guides":true,"pen_grid":true}"#).unwrap();
        let mut s = crate::app::Studio::with_file(None, None);
        s.prefs = Prefs::load_from(Some(file.clone()));
        s.open_settings(Section::General);
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(
                |ui, s: &mut crate::app::Studio| s.frame(ui),
                s,
            );
        h.run_steps(5);
        h.get_by_label("Snap to guides and other objects").scroll_to_me();
        h.run_steps(20);
        assert_eq!(
            h.get_by_label("Snap to guides and other objects").accesskit_node().toggled(),
            Some(Toggled::True)
        );
        assert_eq!(
            h.get_by_label("Snap to the grid").accesskit_node().toggled(),
            Some(Toggled::True)
        );
        h.get_by_label("Snap to guides and other objects").click();
        h.run_steps(4);
        assert!(!h.state().prefs.pen_smart_guides && h.state().prefs.pen_grid);
        assert_eq!(
            h.get_by_label("Snap to guides and other objects").accesskit_node().toggled(),
            Some(Toggled::False)
        );
        assert_eq!(
            h.get_by_label("Snap to the grid").accesskit_node().toggled(),
            Some(Toggled::True)
        );
        let kept = Prefs::load_from(Some(file.clone()));
        assert!(!kept.pen_smart_guides && kept.pen_grid);

        h.get_by_label("Snap to the grid").scroll_to_me();
        h.run_steps(20);
        h.get_by_label("Snap to the grid").click();
        h.run_steps(4);
        assert!(!h.state().prefs.pen_smart_guides && !h.state().prefs.pen_grid);
        let kept = Prefs::load_from(Some(file.clone()));
        assert!(!kept.pen_smart_guides && !kept.pen_grid);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_are_remembered_and_odd_ones_ignored() {
        let file =
            std::env::temp_dir().join(format!("zigzag-settings-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut p = Prefs::load_from(Some(file.clone()));
        assert!(p.advanced, "every setting, unless it's turned off");
        assert_eq!(p.appearance, Appearance::System);
        assert!(p.gpu && p.agent_server && p.agent_log && p.auto_update);
        assert!(p.agent_prompts, "prompts kept unless it's turned off");
        assert!(p.fold_open("before-you-sew", true) && !p.fold_open("machine-details", false));
        assert_eq!(p.agent_port(), Some(crate::mcp::DEFAULT_PORT));
        assert_eq!(p.ui_size, 100);
        assert!(!p.compact, "the Standard layout, on a computer");
        p.ui_size = 125;
        p.compact = true;
        p.appearance = Appearance::Dark;
        p.gpu = false;
        assert!(p.realistic_thread);
        assert_eq!(p.preview_thread_mm, PREVIEW_THREAD_DEFAULT_MM);
        p.preview_thread_mm = 0.67;
        p.realistic_thread = false;
        assert_eq!(p.renderer, RendererChoice::Automatic);
        p.renderer = RendererChoice::OpenGl;
        assert!(p.ai, "the AI features, unless they're turned off");
        p.ai = false;
        p.agent_port = 9000;
        p.agent_log = false;
        p.agent_prompts = false;
        assert_eq!(p.agent_notify, crate::notify::AgentNotify::Off);
        p.agent_notify = crate::notify::AgentNotify::Banner;
        assert_eq!(p.exports_folder, None, "Documents/ZigZag until another is chosen");
        assert_eq!(p.exports_folder(), default_exports_folder());
        let chosen = std::env::temp_dir().join("zigzag-chosen-exports");
        p.exports_folder = Some(chosen.clone());
        assert_eq!(p.exports_folder(), Some(chosen));
        assert!(!p.teaching, "teaching mode is off until it's turned on");
        p.teach_shape = crate::teach::Shape::Vertical;
        p.auto_update = false;
        assert!(p.show_jumps, "jump stitches drawn unless they're turned off");
        p.show_jumps = false;
        assert!(!p.show_sewing_area, "the sewing area only when it's asked for");
        p.show_sewing_area = true;
        assert!(p.snap_to_grid, "snap to grid on unless it's turned off");
        p.snap_to_grid = false;
        assert!(p.smart_guides, "smart guides on unless they're turned off");
        p.smart_guides = false;
        assert!(p.pen_smart_guides, "pen smart guides on unless they're turned off");
        p.pen_smart_guides = false;
        assert!(p.pen_grid, "pen grid snapping on unless it's turned off");
        p.pen_grid = false;
        assert!(p.edit_connections && p.edit_direction, "editable unless they're turned off");
        p.edit_connections = false;
        p.edit_direction = false;
        assert_eq!(p.view, KeptView::default(), "none of them on, guides showing");
        p.view = KeptView { rulers: true, grid: true, hide_guides: true, lock_guides: true, points: true };
        p.set_fold("before-you-sew", false);
        p.set_fold("machine-details", true);
        assert!(!p.fold_open("before-you-sew", true) && p.fold_open("machine-details", false));
        let back = Prefs::load_from(Some(file.clone()));
        assert_eq!(back, p);
        // Teaching mode is for as long as ZigZag is open: not kept, and
        // not taken from a file an earlier version left it in.
        p.teaching = true;
        p.save();
        assert!(!Prefs::load_from(Some(file.clone())).teaching);
        p.teaching = false;
        std::fs::write(&file, r#"{"teaching":true}"#).unwrap();
        assert!(!Prefs::load_from(Some(file.clone())).teaching);
        p.save();
        p.agent_server = false;
        p.save();
        assert_eq!(Prefs::load_from(Some(file.clone())).agent_port(), None);
        // A file someone else wrote: what's readable is read, the rest is
        // as it comes.
        std::fs::write(
            &file,
            r#"{"appearance":"plaid","gpu":"yes","realistic_thread":"yes","preview_thread_mm":42,"agent_port":80,"agent_notify":"loud","interface_size":400,"layout":"tiny","renderer":"vulkan","exports_folder":"relative/dir"}"#,
        )
        .unwrap();
        let odd = Prefs::load_from(Some(file.clone()));
        assert!(odd.folds.is_empty());
        assert!(odd.advanced, "settings that don't say: every setting");
        assert_eq!(odd.exports_folder, None, "a folder that isn't absolute");
        assert!(!odd.compact, "a layout that isn't offered");
        std::fs::write(
            &file,
            r#"{"sew_checklist":false,"sections":{"mcp-tools":true,"x":"open"},"view":{"grid":true,"rulers":"yes"}}"#,
        )
        .unwrap();
        let kept = Prefs::load_from(Some(file.clone()));
        assert_eq!(kept.view, KeptView { grid: true, ..Default::default() });
        assert!(!kept.fold_open("before-you-sew", true) && kept.fold_open("mcp-tools", false));
        assert_eq!(kept.folds.len(), 2);
        assert_eq!(odd.appearance, Appearance::System);
        assert_eq!(odd.ui_size, 100, "a size that isn't offered");
        assert!(odd.gpu);
        assert!(odd.realistic_thread);
        assert!(odd.pen_smart_guides && odd.pen_grid, "pen snapping on unless turned off");
        assert_eq!(odd.preview_thread_mm, PREVIEW_THREAD_DEFAULT_MM);
        assert_eq!(odd.renderer, RendererChoice::Automatic, "a renderer that isn't offered");
        assert_eq!(odd.agent_port, crate::mcp::DEFAULT_PORT);
        assert_eq!(odd.agent_notify, crate::notify::AgentNotify::Off, "a notify mode that isn't offered");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn rulers_grid_guides_and_needle_points_are_as_they_were_left() {
        use crate::commands::Action;
        let file = std::env::temp_dir().join(format!("zigzag-kept-view-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut s = Studio::with_file(None, None);
        s.prefs = Prefs::load_from(Some(file.clone()));
        for a in [
            Action::ToggleRulers,
            Action::ToggleGrid,
            Action::ToggleGuides,
            Action::LockGuides,
            Action::TogglePoints,
            Action::ToggleDensity,
            Action::ToggleOrder,
        ] {
            s.run_action(a);
        }
        // The next launch.
        let launch = || {
            let mut s = Studio::with_file(None, None);
            s.prefs = Prefs::load_from(Some(file.clone()));
            s.show_kept_view();
            s
        };
        let v = launch().ws.view_tools;
        assert!(v.rulers && v.grid && v.hide_guides && v.lock_guides && v.points);
        assert!(!v.density && !v.order_labels, "these two are for a look at one design");
        // And off again.
        s.run_action(Action::ToggleGrid);
        let v = launch().ws.view_tools;
        assert!(!v.grid && v.rulers);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn preview_thread_width_resets_in_view_options() {
        use egui_kittest::kittest::Queryable;
        let mut s = Studio::with_file(None, None);
        s.prefs.preview_thread_mm = 0.70;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        h.get_by_label("View Options").click();
        h.run_steps(5);
        assert!(h.query_by_label("Thread width").is_some());
        h.get_by_label("Reset").click();
        h.run_steps(4);
        assert_eq!(h.state().prefs.preview_thread_mm, PREVIEW_THREAD_DEFAULT_MM);
    }

    #[test]
    fn rulers_turn_on_and_off_in_view_options() {
        use egui_kittest::kittest::Queryable;
        let s = Studio::with_file(None, None);
        let before = s.ws.view_tools.rulers;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        h.get_by_label("View Options").click();
        h.run_steps(5);
        let (rulers, grid) = (h.get_by_label("Rulers").rect(), h.get_by_label("Grid").rect());
        assert!(rulers.bottom() <= grid.top());
        for on in [!before, before] {
            h.get_by_label("Rulers").click();
            h.run_steps(4);
            assert_eq!(h.state().ws.view_tools.rulers, on);
        }
    }

    #[test]
    fn view_options_lists_the_stitch_overlays_as_the_view_menu_does() {
        use egui_kittest::kittest::Queryable;
        let s = Studio::with_file(None, None);
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        h.get_by_label("View Options").click();
        h.run_steps(5);
        let labels = ["Realistic thread", "Needle points", "Jump stitches", "Density map", "Sewing order"];
        let tops: Vec<f32> = labels.iter().map(|l| h.get_by_label(l).rect().top()).collect();
        assert!(tops.is_sorted_by(|a, b| a < b), "{labels:?} at {tops:?}");
        // They do what the View menu's do.
        let v = |h: &egui_kittest::Harness<'_, Studio>| (h.state().ws.view_tools.density, h.state().ws.view_tools.order_labels);
        let before = v(&h);
        assert!(!before.0, "the density map starts off");
        h.state_mut().ws.status.clear();
        h.get_by_label("Density map").click();
        h.run_steps(4);
        h.get_by_label("Sewing order").click();
        h.run_steps(4);
        assert_eq!(v(&h), (!before.0, !before.1));
        assert!(!h.state().ws.status.is_empty(), "the density map says what its colors mean");
    }

    #[test]
    fn tie_settings_are_visible_above_a_long_list_of_hoops() {
        use egui_kittest::kittest::Queryable;
        let mut s = Studio::with_file(None, None);
        s.ws.machines.add_model("bernina-7-series").unwrap();
        s.choose_machine(Some("bernina-7-series"));
        s.open_settings(Section::Machines);
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(6);
        let label = h.get_by_label("Tie-ins & tie-offs");
        assert!(label.rect().bottom() < h.get_by_label("Hoops").rect().top());
        h.get_by_label("Back and forth, 4 × 0.4 mm").hover();
        h.run_steps(45);
        assert!(h.query_by_label_contains("Connected objects can share a run").is_some());
        h.get_by_label("Edit Stitches").click();
        h.run_steps(5);
        assert!(h.query_by_label("Lock stitch length").is_some());
        assert!(h.query_by_label("Lock stitches").is_some());
    }

    #[test]
    fn a_machine_changed_in_settings_reaches_the_document_set_up_for_it() {
        let mut s = Studio::with_file(None, None);
        // One of your own, from the document as it is: its hoop.
        s.ed.doc.settings.hoop = (150.0, 220.0);
        let id = s.ws.machines.add_from("Shop Tajima", &s.ed.doc.settings.clone());
        s.choose_machine(Some(&id));
        assert_eq!(s.ed.doc.settings.hoop, (150.0, 220.0));
        assert_eq!(s.ed.doc.settings.min_stitch_mm, DEFAULT_MIN_STITCH_MM);
        // In Settings it's told it drops short stitches, wants triangle
        // locks and has another hoop: the document follows the first two,
        // and stays in the hoop it's in.
        let mut p = s.ws.machines.find(&id).unwrap().clone();
        p.min_stitch_mm = Some(0.4);
        p.lock = Some(Lock::new(LockStyle::Triangle, 0.5, 3));
        p.hoops.push((300.0, 200.0));
        p.format = profile::machine_format("dst");
        s.update_machine(p);
        assert_eq!(s.ed.doc.settings.min_stitch_mm, 0.4);
        assert_eq!(s.ed.doc.settings.lock.style, LockStyle::Triangle);
        assert_eq!(s.ed.doc.settings.hoop, (150.0, 220.0));
        assert_eq!(s.machine().and_then(|m| m.format), Some("dst"));
        // The hoop it's in taken away: it moves to the machine's default.
        let mut p = s.ws.machines.find(&id).unwrap().clone();
        p.hoops.retain(|&h| !profile::same_hoop(h, (150.0, 220.0)));
        p.default_hoop = p.hoops[0];
        s.update_machine(p);
        assert_eq!(s.ed.doc.settings.hoop, (300.0, 200.0));
        // Another hoop chosen for new documents: the empty document in
        // front starts in it too, though it still has the old one.
        let mut p = s.ws.machines.find(&id).unwrap().clone();
        p.hoops.push((100.0, 200.0));
        p.default_hoop = (100.0, 200.0);
        s.update_machine(p);
        assert_eq!(s.ed.doc.settings.hoop, (100.0, 200.0));
        assert_eq!(s.blank_document().settings.hoop, (100.0, 200.0));
        // A design stays in the hoop it's in.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><rect width="10" height="10" fill="red"/></svg>"#;
        s.ed.doc.shapes = zigzag::document::Document::from_svg(svg, "sq", None).unwrap().shapes;
        let mut p = s.ws.machines.find(&id).unwrap().clone();
        p.default_hoop = (300.0, 200.0);
        s.update_machine(p);
        assert_eq!(s.ed.doc.settings.hoop, (100.0, 200.0));
        s.ed.doc.shapes.clear();
        // A document on another machine is left alone; and ZigZag's own
        // machines aren't changed from here.
        s.choose_machine(Some("brother-5x7"));
        let mut p = s.ws.machines.find(&id).unwrap().clone();
        p.min_stitch_mm = Some(0.6);
        s.update_machine(p);
        assert_eq!(s.ed.doc.settings.min_stitch_mm, DEFAULT_MIN_STITCH_MM);
        let mut builtin = s.ws.machines.find("melco-summit").unwrap().clone();
        builtin.min_stitch_mm = Some(0.9);
        s.update_machine(builtin);
        assert_eq!(
            s.ws.machines.find("melco-summit").unwrap().min_stitch_mm,
            Some(0.4)
        );
        // A copy of one of ZigZag's is yours to change.
        let copy = s.ws.machines.duplicate("melco-summit").unwrap();
        assert!(s.ws.machines.is_mine(&copy));
        let c = s.ws.machines.find(&copy).unwrap();
        assert_eq!(
            (c.name.as_str(), c.min_stitch_mm, c.format),
            ("Melco Summit copy", Some(0.4), Some("exp"))
        );
        assert!(!c.tested && c.source.is_empty());
    }

    #[test]
    fn xdg_value_parser_handles_comments_escapes_and_home_boundaries() {
        assert_eq!(
            parse_xdg_value(r#""$HOME/My \"Docs\"" # trailing comment"#).as_deref(),
            Some(r#"$HOME/My "Docs""#)
        );
        assert_eq!(
            parse_xdg_value(r#""${HOME}/Dokumente""#).as_deref(),
            Some("${HOME}/Dokumente")
        );
        assert_eq!(parse_xdg_value(r#""unclosed"#), None);
        assert_eq!(parse_xdg_value("$HOME/Docs # comment").as_deref(), Some("$HOME/Docs"));
    }

    #[test]
    fn update_machine_preserves_hoop_on_tab_with_reference_image() {
        let mut s = Studio::with_file(None, None);
        s.ed.doc.settings.hoop = (150.0, 220.0);
        let id = s.ws.machines.add_from("Ref Machine", &s.ed.doc.settings.clone());
        s.choose_machine(Some(&id));
        // Simulate a design that only has a reference image so far (no stitched shapes yet).
        let ref_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><image width="50" height="50" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII="/></svg>"#;
        s.ed.doc.references = zigzag::document::Document::from_svg(ref_svg, "ref", None)
            .unwrap()
            .references;
        assert!(!s.ed.doc.references.is_empty());
        let mut p = s.ws.machines.find(&id).unwrap().clone();
        p.hoops.push((300.0, 200.0));
        p.default_hoop = (300.0, 200.0);
        s.update_machine(p);
        assert_eq!(
            s.ed.doc.settings.hoop,
            (150.0, 220.0),
            "tab with a reference image is not blank and must keep its hoop"
        );
    }

    #[test]
    fn agent_notify_setting_switches_modes_in_settings_panel() {
        use crate::notify::AgentNotify;
        use egui_kittest::kittest::Queryable;
        let mut s = Studio::with_file(None, None);
        s.open_settings(Section::Agent);
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(6);
        assert_eq!(h.state().prefs.agent_notify, AgentNotify::Off);
        assert!(h.query_by_label("Notify").is_some());
        h.get_by_role_and_label(egui::accesskit::Role::Tab, "Banner").click();
        h.run_steps(4);
        assert_eq!(h.state().prefs.agent_notify, AgentNotify::Banner);
        h.get_by_role_and_label(egui::accesskit::Role::Tab, "App Icon").click();
        h.run_steps(4);
        assert_eq!(h.state().prefs.agent_notify, AgentNotify::Icon);
        h.get_by_role_and_label(egui::accesskit::Role::Tab, "Off").click();
        h.run_steps(4);
        assert_eq!(h.state().prefs.agent_notify, AgentNotify::Off);
    }
}
