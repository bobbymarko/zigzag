//! Studio app state and panels.

use crate::canvas::{self, DrawOptions};
use crate::canvas_input::Button;
use crate::widgets::*;
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, Vec2};
use std::path::{Path, PathBuf};
use std::time::Instant;
use zigzag::editor::objects::shown_kind;
use zigzag::checks::Level;
use zigzag::design::{self, Design};
use zigzag::document::Document;
use zigzag::formats::template::{self, Outline, Paper, TemplateOptions};
use zigzag::geom::{Bounds, P};
use zigzag::params::{Kind, Params};
use zigzag::svg::{Geometry, Shape};
use zigzag::{i18n::tr, tr, trn};

pub use zigzag::editor::machines::{
    HOOPS, MIGHTY_HOOP_BRAND, MIGHTY_HOOPS, SPM, mighty_hoop_menu_label, mighty_hoop_preset,
    standard_hoop,
};
pub use zigzag::editor::objects::mean_satin_width;

pub use zigzag::editor::{Connection, History, SatinInfo};

pub use zigzag::editor::tool::Tool;

/// Cheap fingerprint of everything editable, compared every frame to detect edits.
pub(crate) use zigzag::editor::history::DocSnap as Snap;

pub use zigzag::editor::history::UNDO_STEPS;

pub struct Studio {
    /// The document being edited and all that follows from it (see `editor`).
    pub ed: zigzag::editor::Editor,
    /// The view, the tool in hand and what the tools are part way
    /// through, the status line (see `zigzag::editor::workspace`).
    pub ws: zigzag::editor::workspace::Workspace,
    pub(crate) pattern_editor: Option<crate::patterns::PatternEditor>,
    pub(crate) pattern_tabs: std::collections::HashMap<u32, crate::patterns::PatternTab>,
    pub(crate) rulers: crate::rulers::Rulers,

    /// The fingers on a touch screen, and whether two of them are moving
    /// the view (see `touch`).
    pub(crate) fingers: crate::touch::Fingers,
    pub(crate) fit_pending: bool,
    /// The last scrolling came from a wheel (which zooms), not a trackpad
    /// (which pans).
    pub(crate) wheel: bool,
    pub(crate) layout: crate::layout::LayoutState,
    pub(crate) images: crate::reference_images::Images,
    pub(crate) trace: Option<crate::trace_ui::TraceUi>,
    /// File › Print › Template's window, while it's open.
    pub(crate) template: Option<crate::template_ui::TemplateUi>,
    /// A picture being read for the Trace Image window, off the window's
    /// thread (a file in iCloud not yet downloaded can take minutes).
    pub(crate) reading_image: Option<crate::trace_ui::Reading>,
    /// Designs dropped on the window, to be opened: a question about the
    /// document in front is answered first.
    dropped: Vec<PathBuf>,
    /// Designs whose files aren't on this disk yet (kept in iCloud or the
    /// like, to be downloaded as they're read), being read off the
    /// window's thread: each opened once it's here. (Read on the window's
    /// thread, a slow download froze the app, at launch too when it was a
    /// tab to reopen.)
    pub(crate) fetching: Vec<(PathBuf, std::sync::mpsc::Receiver<std::io::Result<()>>)>,
    /// Tool group flyouts and torn-off toolbars.
    pub(crate) flyouts: crate::flyout::Flyouts,
    pub(crate) palettes: crate::palettes::Palettes,
    /// File › Open Recent (see `recent.rs`).
    pub(crate) recent: crate::recent::Recent,
    /// The open documents' files as last read or written.
    pub(crate) on_disk: crate::on_disk::OnDisk,
    /// Settings kept for this computer, and the Settings window.
    pub(crate) prefs: crate::settings::Prefs,
    pub(crate) settings_ui: crate::settings::SettingsUi,
    /// Edit › Keyboard Shortcuts while it's open.
    pub(crate) keys_dialog: Option<crate::shortcuts::KeysDialog>,
    /// The in-app agent (Claude Code or Codex) and its prompt bar.
    pub(crate) agent: crate::agent::AgentState,
    /// Notes pinned for the agent, its turns' before and after, and the
    /// versions it tries (see `review`).
    pub(crate) review: crate::review::Review,
    /// Making the stitch file in front editable (each tab has its own).
    pub(crate) convert: crate::convert_review::ConvertReview,
    /// The space between the docks, where what floats over the canvas for
    /// that sits.
    pub(crate) convert_area: Option<Rect>,
    /// Room taken from the bottom of the canvas for its HUD (none now).
    pub(crate) hud_lift: f32,
    /// Open the issues list (Window › Issues) next frame.
    pub(crate) open_issues: bool,
    /// Issues' own menu is open (see `issues_button`).
    pub(crate) issues_menu_open: bool,
    /// An MCP call whose edit is made, its answer waiting for the worker's
    /// plan (see `handle_mcp`).
    pub(crate) mcp_waiting: Option<WaitingCall>,
    /// A Make Editable waiting for recognition, bound to its original tab.
    pub(crate) mcp_reading: Option<(crate::mcp::Call, u32, u64)>,
    /// Teaching mode: the lesson being given, if one is (see `teach`).
    pub teach: crate::teach::Teach,
    /// When the menu bar's states were last brought up to date (egui time).
    pub(crate) menu_synced: f64,
    /// The stitches, tessellated (see `canvas::draw_design_cached`).
    pub(crate) stitch_mesh: std::cell::RefCell<Option<canvas::StitchMesh>>,
    /// The Shapes view's drawings (see `shapes_view`).
    pub(crate) shape_meshes: std::cell::RefCell<crate::shapes_view::ShapeMeshes>,
    /// The stitches drawn by the GPU (None: by the painter, as in tests).
    pub(crate) gpu: Option<std::cell::RefCell<crate::gpu::StitchGpu>>,
    /// Comparing the renderers (`ZIGZAG_BENCH`, see `render_bench`).
    pub(crate) render_bench: Option<crate::render_bench::RenderBench>,
    /// What draws the window, this launch (Settings › General › Renderer).
    pub(crate) renderer: crate::gpu::Renderer,
    /// Screenshots and recordings for the README (`ZIGZAG_CAPTURE`).
    pub(crate) capture: Option<crate::capture::Capture>,
    /// Last per-frame edit-detection snapshot, avoiding fresh `Snap` clones on idle frames.
    pub(crate) snap_memo: Option<Snap>,
    /// The thread color picker is open, anchored at this point.
    pub(crate) picker: Option<Pos2>,
    /// When editing an outline, its owning shape's uid. An outline
    /// needn't exist yet. None targets the selection's normal thread.
    pub(crate) picker_for: Option<usize>,
    /// The one thread it changes, of several the selected objects have.
    pub(crate) picker_swap: Option<[u8; 3]>,
    /// A gradient being aimed on the canvas.
    pub(crate) gradient_aim: Option<crate::color_stops::Aim>,
    /// Delete was pressed for the gradient's selected color.
    pub(crate) gradient_delete: bool,
    pub(crate) lettering: crate::lettering::LetteringState,
    /// Fonts beyond the computer's: the catalogue, downloads, and the
    /// lettering waiting on them.
    pub(crate) font_store: crate::fonts::FontStore,
    /// Many fonts being added at once (see `add_fonts`).
    pub(crate) adding_fonts: Option<crate::add_fonts::Adding>,
    /// The thread charts the Threads panel names threads by.
    pub(crate) brand: crate::threads::Brand,
    pub(crate) dock: crate::dock::DockState,
    /// The panel layout as last written to disk.
    pub(crate) dock_saved: crate::dock::DockState,
    pub(crate) dock_ui: crate::dock::DockUi,
    /// The macOS menu bar (None elsewhere, and in tests).
    pub(crate) native_menu: Option<crate::native_menu::NativeMenu>,
    /// The gaps Connect sews across are lit up on the canvas until then
    /// (while its bar is being dragged, and a moment after).
    pub(crate) bridges_peek: Option<Instant>,
    /// The Document panel shows the hoop's width and height fields: Custom
    /// was chosen (a hoop that isn't a standard one shows them anyway).
    pub(crate) hoop_custom: bool,
    /// An object or a group being renamed in the Layers list: which, the
    /// name as typed so far, and whether the field has just appeared (to
    /// be given the keyboard, its text selected).
    pub(crate) renaming: Option<(RenameOf, String, bool)>,

    pub(crate) find_stitch: crate::stitch_bar::FindStitch,
    pub(crate) player: Option<usize>,
    pub(crate) playing: bool,
    /// How fast the stitch-out plays: times the machine's own speed
    /// (the document's stitches a minute).
    pub(crate) speed: f32,
    pub(crate) player_acc: f32,
    /// A step held down (by how many stitches) and when it next steps:
    /// see `hold_step`.
    pub(crate) step_hold: Option<(isize, f64)>,
    /// The step button held down, if one, as the status bar last drew it.
    pub(crate) step_button: Option<isize>,
    /// The arrows held to step, if one, as the canvas's keys last saw
    /// them (see `step_keys`).
    pub(crate) step_key: Option<isize>,

    /// An Open / Save As / Export panel on screen (a sheet on macOS).
    pub(crate) file_dialog: Option<crate::file_dialog::Pending>,
    /// File › Export All Formats being written, off the UI thread.
    pub(crate) export_all_writing: Option<crate::export_all::Writing>,
    /// An export of a design too big for the machine, till it's answered.
    pub(crate) export_held: Option<crate::machine_export::Held>,

    pub(crate) title: String,
    pub mcp: Option<crate::mcp::Server>,
    /// Agents elsewhere, through zigzag.diy, while that's allowed (see
    /// `remote` and `keep_remote`).
    pub(crate) remote: Option<crate::remote::Remote>,
    /// The agents this account has let in from elsewhere, as Settings › Agent lists them.
    pub(crate) agents: crate::remote::AgentsUi,
    /// The status bar's MCP chip: recent calls, and why the server is off.
    pub(crate) mcp_ui: crate::mcp_chip::McpUi,
    /// Updates: the latest release, and installing it.
    pub(crate) updater: crate::update::Updater,
    /// Looking for updates by itself (not in tests, nor headless).
    pub(crate) updates_on: bool,
    /// The log of a crash last time that nobody has been told about yet:
    /// the window offering to report it is up.
    pub(crate) crash: Option<std::path::PathBuf>,
    /// The About window is open.
    pub(crate) about: bool,
    /// Keeping the interface at the size Settings says (see `ui_scale`).
    pub(crate) ui_scale: crate::ui_scale::UiScale,
    /// Zoom from the design's real size: the display's size, and where a
    /// zoom key goes back to (see `zoom`).
    pub(crate) zoom: crate::zoom::Zoom,
    /// The file agents' tool calls are logged to (none in tests).
    pub(crate) agent_log: crate::agent_log::AgentLog,
    /// The UI context, for waking the window from background work.
    pub egui_ctx: Option<egui::Context>,
    /// Ignore Snapping's key is held this frame: a dragged point snaps to
    /// nothing.
    pub(crate) free_held: bool,
    /// The Skitch: the connection, and what was sent to it.
    pub machine: crate::machine::Machine,
    /// Sending over Wi-Fi to a machine on the network.
    pub wlan: crate::wlan::WlanSend,
    pub(crate) rehearsal: crate::rehearse::Rehearsal,
    /// File › Export Names…, while it's open.
    pub(crate) names_window: Option<crate::personalise::NamesWindow>,
    pub(crate) sizes_window: Option<crate::sizes::SizesWindow>,
    pub(crate) test_region: Option<crate::test_region::TestRegion>,
    /// The stitches still to sew (the player part way, a sew in progress),
    /// tessellated faded.
    pub(crate) faded_mesh: std::cell::RefCell<Option<canvas::StitchMesh>>,
    /// Stitches drawn up to a limit (the player, a sew in progress).
    pub(crate) limited_mesh: std::cell::RefCell<Option<canvas::StitchMesh>>,
    /// The Sew window's preview of what's sewn so far.
    pub(crate) preview_sewn_mesh: std::cell::RefCell<Option<canvas::StitchMesh>>,
    /// The Skitch window's picture of the design, tessellated.
    pub(crate) preview_mesh: std::cell::RefCell<Option<canvas::StitchMesh>>,
    /// What's open, kept for next time (see `session.rs`).
    pub(crate) session: crate::session::SessionState,
    /// The documents open in tabs (the one in front is `doc` and the rest
    /// of these fields; see `tabs.rs`).
    pub(crate) tabs: crate::tabs::Tabs,
    /// The density map of the current plan (by plan number).
    pub(crate) density: std::cell::RefCell<Option<(u64, std::rc::Rc<crate::density::DensityMap>)>>,
    /// Files that later launches of ZigZag hand to this window (see
    /// `instance.rs`).
    pub(crate) inbox: Option<crate::instance::Inbox>,
    /// Bring the window to the front again next frame (it may only just
    /// have been restored from the taskbar or Dock).
    pub(crate) focus_again: bool,
    /// File › Share… (see `share.rs`).
    pub(crate) share: crate::share::ShareUi,
    /// File › Open from Cloud (see `library`).
    pub(crate) library: crate::library::LibraryUi,
    /// File › Browse…: this computer's side of the Cloud Designs window.
    pub(crate) browse: crate::browse::BrowseUi,
    /// Help › Contact Support… (see `support.rs`).
    pub(crate) support: crate::support::SupportUi,
    /// Settings › Account: signed in to zigzag.diy (see `account.rs`).
    pub(crate) account: crate::account::AccountUi,
    /// Settings that follow you between computers (see `sync.rs`).
    pub(crate) sync: crate::sync::Sync,
    /// Built-in and user-imported color themes (see `themes.rs`).
    pub(crate) themes: crate::themes::ThemeCatalog,
    /// Watches the Linux desktop's light/dark preference for live updates.
    pub(crate) theme_watcher: Option<crate::theme::SystemThemeWatcher>,
}

impl Studio {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Vec<PathBuf>,
        select: Option<usize>,
        mcp_port: Option<u16>,
        inbox: Option<crate::instance::Inbox>,
    ) -> Self {
        crate::theme::install(&cc.egui_ctx);
        // (A script taking pictures of a file shows just that file.)
        let reopen = paths.is_empty() || std::env::var_os("ZIGZAG_CAPTURE").is_none();
        let mut s = Self::with_file(None, None);
        s.load_machines();
        // Kept from now on: what was open comes back, and a file asked for
        // opens on top of it.
        s.session = crate::session::SessionState::in_config();
        // (Before the tabs come back: a kept plan is found by the limits
        // it was made under, which are among these.)
        s.prefs = crate::settings::Prefs::load();
        s.start_with(&paths, select, reopen);
        // What a later launch hands over wakes the window to open it.
        if let Some(i) = &inbox {
            let ctx = cc.egui_ctx.clone();
            i.on_arrival(move || ctx.request_repaint());
        }
        s.inbox = inbox;
        // And so does a `zigzag://` link's download, when it's done.
        let ctx = cc.egui_ctx.clone();
        crate::link::on_news(move || ctx.request_repaint());
        // So do files the Mac asks to open (from the Finder).
        let ctx = cc.egui_ctx.clone();
        crate::open_documents::on_arrival(move || ctx.request_repaint());
        // A job on the Skitch outlives the app: pick it up too.
        let resume = s.restore_sent() && s.session.resume_skitch;
        s.dock = crate::dock::DockState::load();
        s.palettes = crate::palettes::Palettes::load();
        // (Read after the session's tabs came back, which aren't newly
        // opened; the files this launch asked for are.)
        s.recent = crate::recent::Recent::load();
        for p in &paths {
            if s.tab_with_path(p).is_some() {
                s.recent.note(p);
            }
        }
        s.agent = crate::agent::AgentState::load();
        s.dock_saved = s.dock.clone();
        s.egui_ctx = Some(cc.egui_ctx.clone());
        if crate::settings::THEMES {
            s.themes = crate::themes::ThemeCatalog::load();
        }
        s.theme_watcher = crate::theme::SystemThemeWatcher::start(cc.egui_ctx.clone());
        // (An open menu is what's at a point on it, for assistive tools.)
        cc.egui_ctx.add_plugin(crate::popup_order::PopupsOnTop);
        // (Another version than opened here last: it says so once, in the
        // toolbar. Not while a script is taking pictures or in the tests,
        // which have no settings of their own to write.)
        let here = env!("CARGO_PKG_VERSION");
        if s.prefs.seen_version != here && s.prefs.kept() {
            // (Only a newer one: going back to the version before, or one
            // put back because an update didn't open, isn't an update.)
            s.updater.updated = crate::update::newer_than(&s.prefs.seen_version);
            s.prefs.seen_version = here.to_string();
            s.prefs.save();
        }
        crate::ui_scale::install(&cc.egui_ctx, s.prefs.ui_size);
        s.apply_prefs();
        s.show_kept_view();
        s.dock.without_agent = !s.ai();
        s.dock_saved = s.dock.clone();
        s.apply_agent_log();
        // (Not while a script is taking pictures.)
        // (Nor where updates come from elsewhere: see `platform`.)
        s.updates_on = std::env::var_os("ZIGZAG_CAPTURE").is_none() && crate::platform::UPDATES;
        if s.updates_on {
            s.crash = crate::crash::dir().and_then(|d| crate::crash::unreported(&d));
        }
        s.capture = crate::capture::Capture::from_env();
        // (For screenshots taken by a script: see `capture`.)
        if s.capture.is_some() {
            use crate::settings::Section;
            match std::env::var("ZIGZAG_CAPTURE_SHOW").as_deref() {
                // The Stitch Lines view.
                Ok("lines") => s.ws.view_tools.stitch_view = crate::canvas::StitchView::Lines,
                // The Shapes view.
                Ok("shapes") => s.ws.view_tools.stitch_view = crate::canvas::StitchView::Shapes,
                Ok("settings") => s.open_settings(Section::Machines),
                Ok("settings-general") => s.open_settings(Section::General),
                Ok("settings-appearance") => {
                    // (General, where there is no Appearance.)
                    s.open_settings(Section::Appearance);
                }
                Ok("settings-agent") => s.open_settings(Section::Agent),
                Ok("settings-connect") => s.open_settings(Section::Connect),
                Ok(w @ ("send-machine" | "send-connect")) => {
                    s.choose_machine(Some("brother-4x4"));
                    s.wlan.open = true;
                    if w == "send-connect" {
                        s.wlan.page = crate::wlan::Page::Connect;
                        s.wlan.shown_page = crate::wlan::Page::Connect;
                    }
                }
                Ok("settings-account") => s.open_settings(Section::Account),
                // Changing the screen name.
                Ok("settings-account-name") => {
                    s.open_settings(Section::Account);
                    s.account.editing = true;
                }
                // Signing in, a code on its way.
                Ok("settings-account-code") => {
                    s.open_settings(Section::Account);
                    s.account.step = crate::account::Step::Code("you@example.com".into());
                }
                // The Cloud Designs window (File › Open from Cloud…).
                Ok("cloud") => s.open_library(),
                // Its Recent tab (File › Open Recent › Show More…).
                Ok("recent") => s.open_recent_gallery(),
                Ok("select") => s.select_index(Some(0)),
                Ok(show @ ("paired" | "paired-off" | "paired-outline" | "outline-off" | "paired-idle" | "edge-satin" | "satin-edges" | "satin-edge-a" | "satin-edge-b" | "export-menu")) => {
                    use crate::dock::PanelId;
                    if s.dock.visible(PanelId::Agent) { s.dock.toggle(PanelId::Agent); }
                    s.dock.task_bar = show == "paired-idle";
                    if show != "export-menu" {
                        s.select_index(Some(0));
                        s.dock.reveal(PanelId::Stitch);
                    }
                    if show.starts_with("satin-edge") {
                        s.dock.heights[PanelId::Stitch.index()] = Some(770.);
                        for panel in [PanelId::Objects, PanelId::Sequence, PanelId::Transform, PanelId::Threads, PanelId::Document] {
                            if s.dock.visible(panel) { s.dock.toggle(panel); }
                        }
                    }
                    if let Some((fill, outline)) = s.thread_pair() {
                        match show {
                            "paired-off" | "edge-satin" => s.set_part_thread(fill, None),
                            "outline-off" => if let Some(o) = outline { s.set_part_thread(o, None); },
                            _ => {}
                        }
                        if show == "edge-satin" {
                            s.set_kind_selected(zigzag::params::Kind::Satin);
                        } else if matches!(show, "paired" | "paired-off" | "paired-outline" | "outline-off") {
                            let uid = matches!(show, "paired-outline" | "outline-off")
                                .then_some(s.ed.doc.shapes[fill].uid);
                            s.open_picker(Pos2::new(51., 485.), uid);
                        }
                    }
                }
                Ok(show @ ("test-region" | "detach-outline" | "stitch-settings" | "stitch-details" | "stitch-styles" | "ripple-lines" | "make-ripple" | "outline-only" | "cut-outline")) => {
                    use crate::dock::PanelId;
                    if s.dock.visible(PanelId::Agent) { s.dock.toggle(PanelId::Agent); }
                    s.dock.task_bar = false;
                    s.dock.reveal(PanelId::Stitch);
                    if show == "test-region" {
                        s.open_test_region();
                    } else if matches!(show, "ripple-lines" | "make-ripple") && s.ed.doc.shapes.len() >= 2 {
                        s.set_selection(&[0, 1]);
                        if show == "make-ripple" { s.ripple_selected(); }
                    } else {
                        s.select_index(Some(0));
                        if matches!(show, "detach-outline" | "cut-outline") {
                            s.detach_outline_selected();
                        }
                        if show == "cut-outline" && let Some(i) = s.sel_index() {
                            let mut keep = None;
                            let _ = s.structural(|d| {
                                let open = d.scissors(i, 0, 0, 0.8)?;
                                let pieces = d.scissors(open[0], 0, 1, 0.93)?;
                                if let [a, b] = pieces[..] {
                                    keep = Some(d.shapes[b].uid);
                                    d.delete(a)?;
                                }
                                Ok(())
                            });
                            s.select_index(s.ed.doc.shapes.iter().position(|x| Some(x.uid) == keep));
                        }
                        if show == "outline-only" { s.set_kind_selected(Kind::Skip); }
                    }
                }
                Ok(view @ ("lettering" | "font-explorer" | "font-compare" | "font-zoom")) => {
                    s.dock.reveal(crate::dock::PanelId::Lettering);
                    if view != "lettering" {
                        s.run_action(crate::commands::Action::FontExplorer);
                        if let Some(explorer) = &mut s.lettering.explorer {
                            explorer.capture(view);
                        }
                    }
                }
                // The Stitch panel with the dock to itself (all it says
                // of the object `--select` names); and with the Fill Angle
                // tool in hand too: the fill's angle, or the line its rows
                // follow; or with Direct Selection: the object's points,
                // its fill's line and its connection, as paths.
                Ok(show @ ("stitch-panel" | "satin-brushes" | "satin-corners" | "satin-options" | "fill-angle" | "direct")) => {
                    use crate::dock::PanelId;
                    for p in [
                        PanelId::Objects,
                        PanelId::Sequence,
                        PanelId::Transform,
                        PanelId::Threads,
                        PanelId::Document,
                    ] {
                        if s.dock.visible(p) {
                            s.dock.toggle(p);
                        }
                    }
                    if show == "fill-angle" {
                        s.ws.tool = Tool::Angle;
                    }
                    if show == "direct" {
                        s.ws.tool = Tool::Direct;
                    }
                }
                Ok("issues") => s.open_issues = true,
                // (A selection box, part way through being dragged out.)
                Ok("marquee") => s.ws.marquee = Some((P::new(-220.0, -120.0), P::new(60.0, 90.0))),
                // The windows about ZigZag itself.
                Ok("about") => s.about = true,
                // The floating Agent panel with its menu open.
                Ok("agent-menu") => {
                    use crate::dock::{PanelId, Place};
                    s.dock.move_panel(PanelId::Agent, Place::Float, None);
                    s.dock.reveal(PanelId::Agent);
                    s.dock_ui.peek_menu = Some(PanelId::Agent);
                }
                // A Sequence row's After menu.
                Ok("row-command") => s.dock_ui.peek_command = true,
                // Every text's letters listed under it.
                Ok("letters") => s.dock_ui.peek_letters = true,
                // File › Share… on the design.
                Ok("share") => {
                    s.open_share();
                    s.share.from_menu = false;
                }
                // File › Share…: the popover at the left.
                Ok("share-menu") => s.open_share(),
                // Its menus, open.
                Ok(show @ ("share-who" | "share-license" | "share-downloads" | "share-length")) => {
                    s.open_share();
                    s.share.from_menu = false;
                    s.share.peek = Some(match show {
                        "share-who" => "who",
                        "share-license" => "license",
                        "share-length" => "length",
                        _ => "downloads",
                    });
                }
                Ok("share-export") => {
                    s.open_share();
                    s.share.from_menu = false;
                    s.share.tab = crate::share::Tab::Export;
                }
                Ok("crash") => s.crash = Some(std::path::PathBuf::from("crash.txt")),
                // Simplify Design, part way: half the threads, no small details.
                Ok(
                    show
                    @ ("simplify-design" | "simplify-design-similar" | "simplify-design-unite"),
                ) => {
                    s.open_design_dialog();
                    let half = s.ed.doc.threads().len().div_ceil(2).max(1);
                    if let Some(d) = &mut s.layout.design_dialog {
                        d.opt.threads = Some(half);
                        d.opt.min_size_mm = 1.5;
                        d.opt.connect_mm = 2.0;
                        d.opt.unite = match show {
                            "simplify-design-unite" => zigzag::document::Unite::All,
                            "simplify-design-similar" => zigzag::document::Unite::Similar,
                            _ => zigzag::document::Unite::Off,
                        };
                    }
                }
                // An agent at work: on everything, selected (as it is when
                // a prompt is sent with it all selected), or (`agent-one`)
                // on the last object alone.
                Ok(show @ ("agent" | "agent-one")) => {
                    let n = if show == "agent" { usize::MAX } else { 1 };
                    let uids: Vec<usize> =
                        s.ed.doc.shapes.iter().rev().map(|x| x.uid).take(n).collect();
                    s.agent.work.pose(&uids);
                    if show == "agent" {
                        let all: Vec<usize> = (0..s.ed.doc.shapes.len()).collect();
                        s.set_selection(&all);
                    }
                }
                // The Agent panel's slash command menu: the commands, or
                // (`agent-slash-model`) the models after /model.
                Ok(show @ ("agent-slash" | "agent-slash-model")) => {
                    s.dock.reveal(crate::dock::PanelId::Agent);
                    s.agent.prompt = if show == "agent-slash" {
                        "/"
                    } else {
                        "/model "
                    }
                    .into();
                    s.agent.focus = true;
                }
                // Messages written while it works, waiting for its turn to end.
                Ok("agent-queued") => {
                    use crate::agent::Entry;
                    s.dock.reveal(crate::dock::PanelId::Agent);
                    s.agent.log = vec![
                        Entry::You("make the sun satin".into()),
                        Entry::Said("Changing the sun to satin and checking the trims.".into()),
                    ];
                    s.agent.queued = vec![
                        "can you make the surrounding box a little less wide".into(),
                        "and use a darker blue for the ring".into(),
                        "then check it for problems before I sew, and if anything\nlooks off, tell me what you'd change".into(),
                        "one more thing".into(),
                    ];
                    s.agent.start_fake_run();
                }
                // The panel put away: the Agent button's spinner while it
                // works, or its dot for a reply not read yet.
                Ok(away @ ("agent-away-working" | "agent-away-unread")) => {
                    if s.dock.visible(crate::dock::PanelId::Agent) {
                        s.dock.toggle(crate::dock::PanelId::Agent);
                    }
                    if away.ends_with("working") {
                        s.agent.start_fake_run();
                    } else {
                        s.agent.unread = true;
                    }
                }
                // One change on offer: a question and two buttons.
                Ok("agent-choice") => {
                    use crate::agent::{Choice, Entry};
                    s.dock.reveal(crate::dock::PanelId::Agent);
                    s.agent.log = vec![
                        Entry::You("can you clean up the trims".into()),
                        Entry::Said("I joined the sun's stray pieces and sewed the swoosh in one pass: 4 trims now, down from 9.".into()),
                        Entry::Choices {
                            title: "Fewer trims".into(),
                            question: "Let the thread run over the disc, so it sews faster?".into(),
                            choices: vec![
                                Choice {
                                    label: "Yes, do it".into(),
                                    detail: "Cuts the thread once instead of 4 times; a short thread line shows on the ring.".into(),
                                    steps: serde_json::json!([{ "tool": "set_document", "arguments": { "over_sewn": true } }]),
                                    picked: false,
                                },
                                Choice {
                                    label: "Keep it as it is".into(),
                                    detail: String::new(),
                                    steps: serde_json::json!([]),
                                    picked: false,
                                },
                            ],
                            applied: None,
                        },
                        Entry::Done("1 turn · 41 s".into()),
                    ];
                }
                // The Agent panel with a card of choices (`offer_choices`),
                // as an agent leaves one after a review.
                Ok("agent-choices") => {
                    use crate::agent::{Choice, Entry};
                    s.dock.reveal(crate::dock::PanelId::Agent);
                    let set = |k: &str, v: serde_json::Value| serde_json::json!([{ "tool": "set_document", "arguments": { k: v } }]);
                    s.agent.log = vec![
                        Entry::You("can you clean up the trims".into()),
                        Entry::Said("I joined the sun's stray pieces and sewed the swoosh in one pass. The review found two more ways to cut trims, but each changes how the badge looks a little, so they're yours to choose.".into()),
                        Entry::Choices {
                            title: "Fewer trims".into(),
                            question: "These make the badge quicker to sew, but each changes the look a little. Which should I do?".into(),
                            choices: vec![
                                Choice {
                                    label: "Let the thread run over the disc".into(),
                                    detail: "Cuts the thread once instead of 4 times; a short thread line shows on the ring.".into(),
                                    steps: set("over_sewn", serde_json::json!(true)),
                                    picked: false,
                                },
                                Choice {
                                    label: "Stitch across tiny gaps".into(),
                                    detail: "One fewer cut; two tiny stitches show near the sun.".into(),
                                    steps: set("connect_mm", serde_json::json!(3.0)),
                                    picked: false,
                                },
                                Choice {
                                    label: "Make the swoosh smooth and shiny".into(),
                                    detail: "Long side-to-side stitches that catch the light; same sewing time.".into(),
                                    steps: serde_json::json!([{ "tool": "set_object", "arguments": { "object": "swoosh", "kind": "satin" } }]),
                                    picked: false,
                                },
                                Choice {
                                    label: "Do all of these".into(),
                                    detail: String::new(),
                                    steps: serde_json::json!([]),
                                    picked: false,
                                },
                                Choice {
                                    label: "Keep it as it is".into(),
                                    detail: String::new(),
                                    steps: serde_json::json!([]),
                                    picked: false,
                                },
                            ],
                            applied: None,
                        },
                        Entry::Done("1 turn · 48 s".into()),
                    ];
                }
                // (The update window, offering a release that isn't out; or
                // the toolbar's button alone at one of its steps:
                // `update-btn-offer`, `update-btn-downloading`,
                // `update-btn-checking`, `update-btn-ready`,
                // `update-btn-failed`, `update-btn-menu` (ready, its menu
                // open), `update-updated`; `update-ready` and
                // `update-whats-new` for those windows; or the window
                // at another of its steps: `update-checking`,
                // `update-downloading`, `update-installing`,
                // `update-relaunch`, `update-up-to-date`, `update-go-back`
                // (up to date, with the version before kept),
                // `update-going-back`, `update-put-back`, `update-failed`,
                // `update-failed-download` (with the release to get by
                // hand).)
                Ok(w) if w == "update" || w.starts_with("update-") => {
                    use crate::update::Status;
                    let here = crate::update::this_version();
                    let mut v = here;
                    v[2] += 1;
                    let mut before = here;
                    before[2] = before[2].saturating_sub(1);
                    let release = crate::update::Release {
                        version: v,
                        notes: std::env::var("ZIGZAG_CAPTURE_NOTES")
                            .ok()
                            .and_then(|f| std::fs::read_to_string(f).ok())
                            .unwrap_or_default(),
                        page: crate::update::DOWNLOAD_PAGE.into(),
                        asset: Some(crate::update::Asset {
                            name: "ZigZag.dmg".into(),
                            url: String::new(),
                            size: 25_000_000,
                        }),
                        sums: None,
                    };
                    let why = "The download didn't finish (the connection was lost). Nothing was changed.";
                    s.updater.show(match w {
                        "update-checking" => Status::Checking,
                        "update-downloading" | "update-btn-downloading" => Status::Downloading {
                            release,
                            got: 9_400_000,
                        },
                        "update-installing" | "update-btn-checking" => Status::Installing(release),
                        "update-ready" | "update-btn-ready" | "update-btn-menu" => Status::Ready {
                            release,
                            stage: std::path::PathBuf::new(),
                        },
                        "update-btn-failed" => Status::Failed {
                            release: Some(release),
                            why: why.into(),
                        },
                        "update-relaunch" => Status::Relaunch,
                        "update-up-to-date" | "update-go-back" => Status::UpToDate,
                        "update-going-back" => Status::GoingBack(before),
                        "update-put-back" => Status::PutBack(v),
                        "update-failed" => Status::Failed {
                            release: None,
                            why: why.into(),
                        },
                        "update-failed-download" => Status::Failed {
                            release: Some(release),
                            why: why.into(),
                        },
                        _ => Status::Available(release),
                    });
                    match w {
                        "update-updated" => {
                            s.updater.show(Status::Idle);
                            s.updater.updated = true;
                        }
                        "update-whats-new" => {
                            s.updater.show(Status::Idle);
                            s.updater.whats_new = true;
                        }
                        "update-btn-menu" => {
                            s.updater.show_menu = true;
                            s.updater.show_previous(before);
                        }
                        w if w.starts_with("update-btn-") => {}
                        _ => s.updater.open = true,
                    }
                    if w == "update-go-back" {
                        s.updater.show_previous(before);
                    }
                }
                // (The Wi-Fi Send window, on a simulated machine: found,
                // sent to, or on another network so none is found.
                // Development builds only: a release build has no
                // simulated machine to show.)
                #[cfg(debug_assertions)]
                Ok(w @ ("wlan" | "wlan-sent" | "wlan-none" | "wlan-permission" | "wlan-connecting" | "wlan-advanced" | "wlan-several")) => {
                    s.choose_machine(Some("brother-5x7"));
                    if w == "wlan-connecting" {
                        // (Partway through a search that never ends.)
                        s.wlan.chosen = None;
                        s.wlan.shared.lock().unwrap().searching = Some((96, 254));
                    } else if w == "wlan-none" || w == "wlan-permission" {
                        if w == "wlan-permission" {
                            s.wlan.page = crate::wlan::Page::Permission;
                        }
                        s.wlan.sim = Some(
                            zigzag::machine::wlan::SimMachine::new("10.99.0.7")
                                .searching([10, 98, 0]),
                        );
                        s.wlan.chosen = None;
                        s.wlan.search(&cc.egui_ctx);
                    } else {
                        s.wlan.use_sim(true, &cc.egui_ctx);
                    }
                    s.wlan.open = true;
                    if w == "wlan-advanced" {
                        s.open_connections();
                    }
                    if w == "wlan-several" || w == "wlan-advanced" {
                        // (Two more machines on the network, and one the
                        // design is too big for.)
                        for _ in 0..100 {
                            if s.wlan.snapshot().searched {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        let mut snap = s.wlan.shared.lock().unwrap();
                        if let Some(first) = snap.found.first().cloned() {
                            let memory = snap.memory.first().map(|m| m.1.clone());
                            for (host, name, field) in [
                                ("10.99.0.12", "Sewing Room PE900", Some((130.0, 180.0))),
                                ("10.99.0.31", "Studio M370", Some((40.0, 40.0))),
                            ] {
                                let mut f = first.clone();
                                f.host = host.into();
                                f.info.name = name.into();
                                f.info.field_mm = field;
                                snap.found.push(f);
                                // (The last of them off: known, not found.)
                                if host == "10.99.0.31" {
                                    snap.missing.push(host.into());
                                } else if let Some(m) = &memory {
                                    snap.memory.push((host.into(), m.clone()));
                                }
                            }
                        }
                    }
                    if w == "wlan-sent" {
                        let _ = s.wlan_send_design();
                    }
                }
                // (Send to Machine for a machine on its USB cable, a
                // simulated one plugged in: development builds only.)
                #[cfg(debug_assertions)]
                Ok(w @ ("usb" | "usb-sent" | "usb-none")) => {
                    s.choose_machine(Some(
                        &std::env::var("ZIGZAG_CAPTURE_MACHINE")
                            .unwrap_or_else(|_| "brother-4x4".into()),
                    ));
                    let drives = zigzag::machine::usb::SimDrives::new();
                    if w != "usb-none" {
                        let dir = std::env::temp_dir().join("zigzag-capture-usb");
                        let _ = std::fs::remove_dir_all(&dir);
                        drives.plug(&dir, "SE600", "Brother SE600");
                    }
                    s.wlan.sim_drives = Some(drives);
                    s.wlan.list_drives_now();
                    s.wlan.open = true;
                    if w == "usb-sent" {
                        s.wlan.drive = s.wlan.snapshot().drives.first().map(|d| d.path.clone());
                        let _ = s.wlan_send_design();
                    }
                }
                // (The machine window, on a simulated machine.)
                Ok("skitch") => {
                    s.machine.open = true;
                    s.machine.connect(true, &cc.egui_ctx);
                }
                _ => {}
            }
        }
        s.renderer = if cc.gl.is_some() {
            crate::gpu::Renderer::OpenGl
        } else {
            crate::gpu::Renderer::Wgpu
        };
        // Started with the other renderer, the chosen one having failed.
        if let Ok(why) = std::env::var(crate::gpu::FALLBACK_ENV) {
            s.ws.status = why;
        }
        if std::env::var_os("TL_NO_GPU").is_none() {
            let made = if let Some(gl) = cc.gl.clone() {
                Some(crate::gpu::StitchGpu::new(gl))
            } else {
                #[cfg(feature = "wgpu")]
                {
                    cc.wgpu_render_state
                        .as_ref()
                        .map(crate::gpu::StitchGpu::new_wgpu)
                }
                #[cfg(not(feature = "wgpu"))]
                None
            };
            match made {
                Some(Ok(g)) => s.gpu = Some(std::cell::RefCell::new(g)),
                Some(Err(e)) => s.ws.status = tr!("Stitches drawn by the CPU ({error}).", error = e),
                None => {}
            }
        }
        s.render_bench = crate::render_bench::RenderBench::from_env();
        if resume && !s.machine.open {
            // Reopens the Skitch window, which reconnects; once the machine
            // reports the design, its progress shows on it again.
            s.toggle_machine_window();
            let name = s
                .machine
                .sent
                .as_ref()
                .map(|x| x.design.name.clone())
                .unwrap_or_default();
            s.ws.status = format!(
                "{} · {}",
                s.ws.status,
                tr!("Picking up the job on the Skitch: {name}.", name = name)
            );
        }
        #[cfg(target_os = "macos")]
        match crate::native_menu::NativeMenu::new(cc.egui_ctx.clone(), &s) {
            Ok(m) => s.native_menu = Some(m),
            Err(e) => s.ws.status = tr!("Menu bar unavailable: {error}", error = e),
        }
        s.mcp_ui.port = mcp_port;
        s.mcp_ui.from_settings = mcp_port.is_some() && mcp_port == s.prefs.agent_port();
        s.start_mcp(&cc.egui_ctx);
        s
    }

    /// Construct without an eframe context (used by tests).
    pub fn with_file(path: Option<PathBuf>, select: Option<usize>) -> Self {
        // zigzag.diy through curl, which a rehearsing lesson can't reach.
        zigzag::cloud::set_transport(std::sync::Arc::new(zigzag::cloud::Curl {
            program: || crate::teach::rehearse::program("curl"),
        }));
        let doc = Document::empty();
        let mut s = Studio {
            pattern_editor: None,
            pattern_tabs: Default::default(),
            rulers: Default::default(),
            ws: {
                let mut ws = zigzag::editor::workspace::Workspace::default();
                ws.status = tr("Open an SVG (or drop one on the window).").into();
                ws
            },
            ed: {
                #[allow(unused_mut)]
                let mut ed = zigzag::editor::Editor::new(doc);
                // (In tests, plans are made where the test reads them,
                // unless it asks for the app's timing: see `Planner::timed`.)
                #[cfg(test)]
                {
                    ed.planner.timed = false;
                }
                ed
            },
            fingers: Default::default(),
            fit_pending: true,
            wheel: false,
            layout: Default::default(),
            images: Default::default(),
            trace: None,
            template: None,
            reading_image: None,
            dropped: Vec::new(),
            fetching: Vec::new(),
            flyouts: Default::default(),
            palettes: Default::default(),
            recent: Default::default(),
            on_disk: Default::default(),
            prefs: Default::default(),
            settings_ui: Default::default(),
            keys_dialog: None,
            picker: None,
            picker_for: None,
            picker_swap: None,
            gradient_aim: None,
            gradient_delete: false,
            agent: Default::default(),
            review: Default::default(),
            convert: Default::default(),
            convert_area: None,
            hud_lift: 0.0,
            open_issues: false,
            issues_menu_open: false,
            mcp_waiting: None,
            mcp_reading: None,
            teach: Default::default(),
            menu_synced: f64::NEG_INFINITY,
            stitch_mesh: Default::default(),
            shape_meshes: Default::default(),
            gpu: None,
            render_bench: None,
            renderer: crate::gpu::Renderer::OpenGl,
            capture: None,
            snap_memo: None,
            lettering: Default::default(),
            font_store: crate::fonts::font_store(),
            adding_fonts: None,
            brand: Default::default(),
            dock: Default::default(),
            dock_saved: Default::default(),
            dock_ui: Default::default(),
            native_menu: None,
            bridges_peek: None,
            hoop_custom: false,
            renaming: None,
            find_stitch: Default::default(),
            player: None,
            playing: false,
            speed: 1.0,
            player_acc: 0.0,
            step_hold: None,
            step_button: None,
            step_key: None,
            file_dialog: None,
            export_all_writing: None,
            export_held: None,
            title: String::new(),
            mcp: None,
            mcp_ui: Default::default(),
            agent_log: Default::default(),
            updater: Default::default(),
            updates_on: false,
            crash: None,
            about: false,
            ui_scale: Default::default(),
            zoom: Default::default(),
            egui_ctx: None,
            free_held: false,
            machine: Default::default(),
            wlan: Default::default(),
            rehearsal: Default::default(),
            names_window: None,
            sizes_window: None,
            test_region: None,
            faded_mesh: Default::default(),
            limited_mesh: Default::default(),
            preview_sewn_mesh: Default::default(),
            preview_mesh: Default::default(),
            session: Default::default(),
            tabs: Default::default(),
            density: Default::default(),
            inbox: None,
            focus_again: false,
            share: Default::default(),
            library: Default::default(),
            browse: Default::default(),
            support: Default::default(),
            account: Default::default(),
            sync: Default::default(),
            themes: crate::themes::ThemeCatalog::in_memory(),
            theme_watcher: None,
            remote: None,
            agents: Default::default(),
        };
        if let Some(p) = path {
            s.load(&p);
        }
        if let Some(i) = select.filter(|&i| i < s.ed.doc.shapes.len()) {
            s.select_index(Some(i));
        }
        s.replan();
        s
    }

    /// Read `path` off the window's thread (which downloads it, if it's a
    /// file kept in the cloud), and open it once it's here.
    pub(crate) fn fetch_then_open(&mut self, path: &Path) {
        if self.fetching.iter().any(|f| f.0 == path) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let read = path.to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(std::fs::read(&read).map(|_| ()));
        });
        self.fetching.push((path.to_path_buf(), rx));
        self.ws.status = tr!("Reading {file}…", file = path.display());
    }

    /// The files being fetched that have come: opened (each frame).
    pub(crate) fn open_fetched(&mut self, ctx: &egui::Context) {
        if self.fetching.is_empty() || self.opens_later(ctx) {
            return;
        }
        let mut here = Vec::new();
        self.fetching.retain(|(path, rx)| match rx.try_recv() {
            Ok(r) => {
                here.push((path.clone(), r));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        for (path, r) in here {
            match r {
                Ok(()) => self.load_here(&path),
                Err(e) => {
                    self.ws.status = tr!("Couldn't read {file}: {error}", file = path.display(), error = e);
                }
            }
        }
        if !self.fetching.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    pub fn load(&mut self, path: &Path) {
        // Not on this disk yet: fetched first, off the window's thread.
        if not_downloaded(path) {
            self.fetch_then_open(path);
            return;
        }
        self.load_here(path);
    }

    /// [`Studio::load`], of a file that's on this disk.
    fn load_here(&mut self, path: &Path) {
        // A font (Embrilliance's BX, TTF, OTF): added to the fonts.
        if crate::fonts::is_addable(path) {
            self.add_font_file(path);
            return;
        }
        if path
            .extension()
            .is_some_and(|e| zigzag::trace::is_image(&e.to_string_lossy()))
        {
            self.open_image(path, crate::trace_ui::Target::Open);
            return;
        }
        let existing = self.tab_with_path(path);
        if self.show_open_tab(path, existing) {
            return;
        }
        self.finish_open(path, Document::open(path), existing);
    }

    pub(crate) fn show_open_tab(&mut self, path: &Path, existing: Option<usize>) -> bool {
        if let Some(i) = existing && i != self.active_tab() {
            self.switch_tab(i);
            self.recent.note(path);
            self.ws.status = tr!("{file} is open in this tab.", file = path.display());
            return true;
        }
        false
    }

    pub(crate) fn finish_open(
        &mut self, path: &Path, result: anyhow::Result<Document>, existing: Option<usize>,
    ) {
        match result {
            Ok(doc) => {
                let n = doc.shapes.len();
                let incomplete = doc.incomplete;
                if !self.open_document_at(doc, existing) {
                    self.ws.status = tr!(
                        "{file} is already open, with unsaved changes (kept).",
                        file = path.display()
                    );
                    return;
                }
                self.recent.note(path);
                self.ws.status = trn!("Opened {file} ({n} object).", "Opened {file} ({n} objects).", n = n, file = path.display());
                if incomplete {
                    self.ws.status = incomplete_file(path);
                }
                // Artwork too big for the hoop is scaled down to fit (one
                // undo step). Stitch files keep their size.
                let svg = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
                if svg && let Some(s) = self.fit_to_hoop(true) {
                    self.ws.status = tr!(
                        "Opened {file}. It was bigger than the hoop, so it's scaled to {percent}%. Undo puts it back to full size.",
                        file = path.display(),
                        percent = format!("{:.0}", s * 100.0)
                    );
                }
            }
            Err(e) => {
                self.ws.status = tr!(
                    "Couldn't open {file}: {error}",
                    file = path.display(),
                    error = format!("{e:#}")
                )
            }
        }
    }

    /// Replace the whole document (open, new). Clears history.
    pub fn set_document(&mut self, mut doc: Document) {
        self.rulers = Default::default();
        self.pattern_editor = None;
        self.detach_pattern_tabs(self.session.rec);
        // (Another design in a lesson's place: the lesson is over, unless
        // opening it was a step of the lesson.)
        self.teach_replaced();
        self.forget_zoom_back();
        self.convert = Default::default();
        self.images.cancel_import_for(self.session.rec);
        self.dock_ui.image_drag = None;
        self.dock_ui.layer_drag = None;
        self.layout.recolor_dialog = None;
        self.layout.convert_dialog = None;
        self.layout.merge_error = None;
        self.hoop_custom = false;
        self.let_go_of_route();
        self.forget_planned_after();
        self.images.strength = None;
        // (A point, rotate preview or path-text bracket was on the document this replaces.)
        self.ws.reset_for_document();
        self.ws.sequence_listed.clear();
        self.ed.agent_set.remove(&self.session.rec);
        // (Fixes tried on the last design here say nothing of this one,
        // and one being worked out was for that.)
        let here = self.session.rec;
        self.dock_ui.fix_tried.retain(|t| t.tab != here);
        self.dock_ui.satin_amounts.retain(|&(tab, _), _| tab != here);
        self.dock_ui.auto_fixing = None;
        let file = doc.file.take();
        if let Some(p) = &doc.path {
            match file {
                Some(file) => self.on_disk.note_contents(here, p, file),
                None => self.on_disk.note(here, p),
            }
        }
        self.ed.replace(doc);
        self.hoop_to_fit();
        // Which groups are open in Layers was the last document's.
        self.layout.expanded.clear();
        self.layout.open_runs.clear();
        // (Nor were its objects', by uid, this one's.)
        self.layout.kind_spacing.retain(|k, _| k.0 != here);
        self.open_lone_groups();
        self.find_stitch = Default::default();
        self.player = None;
        self.playing = false;
        // (A design with a lot to plan is planned on the worker from the
        // start: the window stays live, showing the artwork, instead of
        // standing still for as long as the first plan takes.)
        self.fit_pending = true;
        // A document opened into this tab: its own chats are looked for
        // (unless a conversation is already under way here).
        if self.agent.log.is_empty() && !self.agent.running() {
            self.agent.forget_document();
        }
        // Lettering in fonts that aren't here: downloaded, or said so.
        self.check_document_fonts();
    }

    /// A machine file just opened goes in the smallest hoop it fits (see
    /// `Document::hoop_to_fit`). Not an edit: nothing to undo or save.
    fn hoop_to_fit(&mut self) {
        if !std::mem::take(&mut self.ed.doc.hoop_to_fit) {
            return;
        }
        self.ed.stable.hoop_to_fit = false;
        let all: Vec<usize> = (0..self.ed.doc.shapes.len()).collect();
        let b = self.art_bounds(&all);
        if b.is_empty() {
            return;
        }
        // (Measured as the file checker does: a VP3's 0.001 mm positions
        // 100.04 mm apart sew 100.0 mm apart, and fit the 100 mm hoop.)
        if let Some(hoop) = self.ws.hoop_for_size(zigzag::formats::size_on_grid_mm(b)) {
            self.ed.doc.settings.hoop = hoop;
            self.ed.doc.settings.hoop_preset = None;
            self.ed.stable.settings.hoop = hoop;
            self.ed.stable.settings.hoop_preset = None;
        }
    }

    pub(crate) fn has_photo(&self) -> bool {
        self.ed.has_photo()
    }

    /// Whether the document's plan may well be slow (see `Editor::heavy_to_plan`).
    pub(crate) fn heavy_to_plan(&self) -> bool {
        self.ed.heavy_to_plan()
    }

    pub(crate) fn plan_is_current(&self) -> bool {
        self.ed.plan_is_current()
    }

    pub fn replan(&mut self) {
        let planned = self.ed.plan();
        self.after_plan(planned);
    }

    /// What the window does once a plan is made (here, or by the worker):
    /// the stitch-out player keeps up with it, the text being typed stays
    /// hidden, or the status line says why the last plan is still shown.
    pub(crate) fn after_plan(&mut self, planned: zigzag::editor::history::Planned) {
        match planned {
            Ok(was) => {
                self.follow_plan(was);
                self.hide_planned_text();
            }
            Err(e) => {
                self.ws.status = tr!(
                    "Couldn't update the stitches ({error}); showing the last plan.",
                    error = e
                );
            }
        }
    }

    /// Keep the last plan visible if planning failed, but never send or
    /// write it as the stitches of the edited document.
    pub(crate) fn require_plan(&mut self) -> anyhow::Result<()> {
        self.plan_now();
        if let Some(reason) = self.plan_problem() {
            anyhow::bail!(reason);
        }
        Ok(())
    }

    pub(crate) fn plan_problem(&self) -> Option<String> {
        (!self.plan_is_current()).then(|| {
            let reason = if self.ed.planner.failed { "internal error" } else { "edit in progress" };
            tr!("Couldn't update the stitches ({error}); showing the last plan.", error = reason)
        })
    }

    /// The stitch position after a new plan, whose last had `was`
    /// stitches. Played to the end, it stays at the end, so stitches the
    /// edit added (a paste, a duplicate) show; part way through, it stays
    /// where it is, or goes to the end if the plan is now shorter than that.
    pub(crate) fn follow_plan(&mut self, was: usize) {
        self.find_stitch = Default::default();
        let now = self.ed.design.stitch_count();
        self.player = self.player.filter(|&p| p < was && p < now);
        // (Being played when the plan got shorter than that: it's at the
        // end. None and playing would begin again from the first stitch.)
        if self.player.is_none() {
            self.playing = false;
        }
    }

    /// Draw a design's stitches: on the GPU, or by the painter (tests, or
    /// a GL context that can't). `slot` and `generation`: see
    /// [`crate::gpu::StitchGpu::draw`].
    fn paint_stitches(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        d: &Design,
        opt: &DrawOptions,
        slot: usize,
        generation: u64,
    ) -> Option<Pos2> {
        self.paint_stitches_in(painter, rect, &self.ws.view, d, opt, slot, generation)
    }

    /// [`Studio::paint_stitches`] through any view. Slots 2 and 3 are
    /// for the Font Explorer, and slots from 4 are the review panes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_stitches_in(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        view: &crate::canvas::View,
        d: &Design,
        opt: &DrawOptions,
        slot: usize,
        generation: u64,
    ) -> Option<Pos2> {
        if let Some(gpu) = &self.gpu
            && self.ws.view_tools.gpu_stitches
        {
            return gpu
                .borrow_mut()
                .draw(painter, rect, view, d, opt, slot, generation, self.prefs.realistic_thread);
        }
        if slot >= 2 && opt.limit == usize::MAX {
            let mut panes = self.review.meshes.borrow_mut();
            if panes.len() <= slot - 2 {
                panes.resize_with(slot - 1, || None);
            }
            return canvas::draw_design_cached(
                painter,
                rect,
                view,
                d,
                opt,
                generation,
                &mut panes[slot - 2],
            );
        }
        let cache = if opt.limit != usize::MAX {
            // The player, or what's sewn so far: kept apart from the whole
            // design's meshes, which are drawn in the same frame.
            &self.limited_mesh
        } else if opt.faded {
            &self.faded_mesh
        } else {
            &self.stitch_mesh
        };
        canvas::draw_design_cached(
            painter,
            rect,
            view,
            d,
            opt,
            generation,
            &mut cache.borrow_mut(),
        )
    }

    /// Object `i` is the text being typed on the canvas.
    pub(crate) fn typing_into(&self, i: usize) -> bool {
        match (&self.lettering.typing, self.ed.doc.shapes.get(i)) {
            (Some(t), Some(s)) => t.uid == s.uid,
            _ => false,
        }
    }

    pub(crate) fn drop_planned(&mut self, indices: &[usize]) {
        self.ed.drop_planned(indices);
    }

    /// The current plan's bounds (units): measured once per plan, not every
    /// frame (a scan of every stitch).
    pub(crate) fn design_bounds(&self) -> Bounds {
        if let Some((plan, b)) = self.ed.bounds_memo.get()
            && plan == self.ed.replans
        {
            return b;
        }
        let b = self.ed.design.bounds();
        self.ed.bounds_memo.set(Some((self.ed.replans, b)));
        b
    }

    /// Keep `doc` as an undo step (see `Editor::push_undo`), saying if
    /// stitches edited by hand had to go.
    pub(crate) fn push_undo(&mut self, doc: Document) {
        let lost = self.ed.push_undo(doc);
        self.say_stitch_edits_lost(lost);
    }

    /// Apply a structural change (add, delete, replace…) as one undo step.
    pub fn structural(
        &mut self,
        f: impl FnOnce(&mut Document) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.tell_ws();
        let r = self.ws.structural(&mut self.ed, f);
        self.after_ws();
        r
    }

    pub fn apply_history(&mut self, h: History) -> bool {
        self.tell_ws();
        let r = self.ws.apply_history(&mut self.ed, h);
        if r {
            self.convert_history();
            let before = match h {
                History::Undo => self.ed.redo.last(),
                History::Redo => self.ed.undo.last(),
            };
            // Undo can restore a preset without changing the field dimensions.
            if before.is_some_and(|d| {
                d.settings.hoop != self.ed.doc.settings.hoop
                    || d.settings.hoop_preset != self.ed.doc.settings.hoop_preset
            }) {
                self.hoop_custom = false;
            }
            if let Some((old, new)) = before.and_then(|d| group_rename(d, &self.ed.doc)) {
                self.follow_group_rename(&old, &new);
            }
        }
        self.after_ws();
        r
    }

    pub fn sel_index(&self) -> Option<usize> {
        self.ed.sel_index()
    }

    pub fn select_index(&mut self, i: Option<usize>) {
        self.ed.select_index(i);
    }

    /// Show lengths in `u` (View › Units).
    pub fn set_units(&mut self, u: crate::units::Unit) {
        self.dock.units = u;
        crate::units::set_current(u);
        self.ws.status = tr!("Showing lengths in {unit}.", unit = tr(u.label()));
    }

    /// The density map of the current plan, worked out once per plan.
    pub(crate) fn density_map(&self) -> std::rc::Rc<crate::density::DensityMap> {
        let mut slot = self.density.borrow_mut();
        if let Some((k, m)) = slot.as_ref()
            && *k == self.ed.replans
        {
            return m.clone();
        }
        // (A change of the person's limits is checked again: a new plan.)
        let m = std::rc::Rc::new(crate::density::DensityMap::of(&self.ed.design, self.ed.limits.thickest_thread));
        *slot = Some((self.ed.replans, m.clone()));
        m
    }

    /// Number each object at its center, in sewing order (View › Sewing
    /// Order), like Ink/Stitch's stacking-order labels.
    fn draw_order_labels(&self, painter: &egui::Painter, rect: Rect) {
        let p = crate::theme::pal(painter.ctx());
        let font = egui::FontId::proportional(11.0);
        // Objects with the same center (a ring round a disc) would hide
        // each other's numbers: later ones step down.
        let mut placed = PlacedLabels::default();
        for (k, &i) in self.ed.design.sew_order.iter().enumerate() {
            let Some(s) = self.ed.doc.shapes.get(i) else {
                continue;
            };
            if s.params.kind == Some(zigzag::params::Kind::Skip)
                || self.ed.design.per_shape.get(i).copied().unwrap_or(0) == 0
            {
                continue;
            }
            let at = self.ws.view.to_screen(rect, shape_bounds(s).center());
            if !rect.contains(at) {
                continue;
            }
            let g = painter.layout_no_wrap((k + 1).to_string(), font.clone(), p.on_accent());
            let size = Vec2::new(g.size().x.max(g.size().y) + 8.0, g.size().y + 4.0);
            let mut r = Rect::from_center_size(at, size);
            // (One that has stepped off the canvas shows no more, however
            // much further down it would have to go.)
            while r.min.y <= rect.max.y && placed.covers(r) {
                r = r.translate(Vec2::new(0.0, size.y + 2.0));
            }
            if r.min.y > rect.max.y {
                continue;
            }
            placed.add(r);
            painter.rect_filled(r, size.y / 2.0, p.accent);
            painter.galley(r.min + (size - g.size()) / 2.0, g, p.on_accent());
        }
    }

    pub fn request_fit(&mut self) {
        self.fit_pending = true;
    }

    pub fn hoop_dims(&self) -> (f64, f64) {
        self.ed.doc.settings.hoop
    }

    /// The hoop's name (see `Workspace::hoop_label`): in English, as it's
    /// written into the worksheet.
    pub fn hoop_label(&self) -> String {
        self.ws.hoop_label(&self.ed, false)
    }

    /// The hoop's name on the canvas, in the interface's language.
    pub(crate) fn hoop_label_shown(&self) -> String {
        self.ws.hoop_label(&self.ed, true)
    }

    pub(crate) fn design_over_hoop(&self) -> bool {
        self.ed.issues
            .iter()
            .any(|i| i.shape.is_none() && i.level == Level::Error)
    }

    /// Save the document; false if it couldn't be written (the status says why).
    pub fn save(&mut self, path: Option<&Path>) -> bool {
        self.teach_own_design();
        // A preview can restore its old document on release, including
        // its old file name. Save the committed artwork and any drawn path.
        self.cancel_previews();
        self.ws.cancel_drag(&mut self.ed);
        self.cancel_point_drag();
        self.finish_document_input();
        if path.is_none() && self.is_pattern_tab() {
            return self.save_pattern_tab();
        }
        // (Save As has asked about a file that's there already.)
        if path.is_none()
            && let Some(p) = self.ed.doc.path.clone()
            && self.on_disk.changed(self.session.rec, &p)
        {
            self.ws.status = tr!(
                "“{name}” has been changed since you opened it.",
                name = crate::tabs::shown_name(crate::tabs::display_name(&self.ed.doc))
            );
            self.tabs.outside = Some(crate::tabs::AfterSave::Stay);
            self.tabs.about = self.session.rec;
            return false;
        }
        let before = self.ed.doc.clone();
        match self.ed.doc.save(path) {
            Ok(p) => {
                // Save As gives a pattern canvas its own independent file.
                self.pattern_tabs.remove(&self.session.rec);
                self.recent.note(&p);
                if let Some(file) = self.ed.doc.file.take() {
                    self.on_disk.note_contents(self.session.rec, &p, file);
                }
                self.ed.stable = self.ed.doc.clone();
                self.ed.modified = false;
                self.ws.status = tr!(
                    "Saved {file} (settings are stored in the object names)",
                    file = p.display()
                );
                self.ed.dirty |= plan_changed(&self.ed.doc, &before);
                // (One of your designs on zigzag.diy goes up too: last, so
                // what it says, signed out or failing, is what shows.)
                self.library_after_save(&p);
                true
            }
            Err(e) => {
                self.ws.status = tr!("Couldn't save: {error}", error = format!("{e:#}"));
                false
            }
        }
    }

    pub(crate) fn save_as_dialog(&mut self) {
        self.save_as_then(crate::tabs::AfterSave::Stay);
    }

    pub(crate) fn save_as_then(&mut self, after: crate::tabs::AfterSave) {
        let name = format!(
            "{}.svg",
            if self.ed.doc.name.is_empty() {
                "design"
            } else {
                &self.ed.doc.name
            }
        );
        let req = crate::file_dialog::Request::save()
            .filter("SVG", &["svg"])
            .file_name(name)
            .directory(self.doc_dir());
        let tab = self.session.rec;
        self.file_dialog(req, crate::file_dialog::Then::SaveAs { tab, after });
    }

    /// The open document's folder, where its panels start.
    pub(crate) fn doc_dir(&self) -> Option<PathBuf> {
        self.ed.doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
    }

    pub fn export_to(&mut self, ext: &str, path: &Path) -> anyhow::Result<()> {
        self.teach_own_design();
        self.require_plan()?;
        if ext == "html" {
            zigzag::safe_write::write(path, self.worksheet_html()?.as_bytes())?;
        } else {
            // (With the files that go beside it: BERNINA's colors for EXP.)
            zigzag::formats::write_file_with(
                &self.ed.design,
                ext,
                &self.ed.doc.settings.export_options(),
                path,
            )?;
        }
        Ok(())
    }

    /// The printable template (English texts, as the agent reads them) at `path`.
    pub(crate) fn write_template(
        &mut self,
        path: &Path,
        shape: Outline,
        margin_mm: f64,
        paper: Paper,
        colors: bool,
    ) -> anyhow::Result<()> {
        self.require_plan()?;
        let title = match self.ed.doc.name.as_str() {
            "" => "Untitled",
            n => n,
        };
        let (header, footer) =
            template::default_labels(title, template::stitch_bounds(&self.ed.design), shape, margin_mm);
        let o = TemplateOptions { shape, margin_mm, paper, colors, header, footer };
        zigzag::safe_write::write(path, &template::pdf(&self.ed.design, &o)?)?;
        Ok(())
    }

    /// File › Print Worksheet: write the worksheet where temporary files go
    /// and open it in the browser, whose Print button (or the browser's own
    /// print) prints it or saves it as a PDF.
    pub(crate) fn print_worksheet(&mut self) {
        if let Err(e) = self.require_plan() {
            self.ws.status = e.to_string();
            return;
        }
        let name: String = match self.ed.doc.name.as_str() {
            "" => "design".into(),
            n => n
                .chars()
                .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
                .collect(),
        };
        let path = std::env::temp_dir()
            .join("zigzag-worksheets")
            .join(format!("{name}.html"));
        let written = self.worksheet_html().and_then(|html| {
            std::fs::create_dir_all(path.parent().expect("a folder"))?;
            std::fs::write(&path, html)?;
            Ok(())
        });
        self.ws.status = match written {
            Ok(()) => {
                crate::sew::open_url(&path.to_string_lossy());
                tr("Opened the worksheet in your browser to print").into()
            }
            Err(e) => tr!("Couldn't make the worksheet: {error}", error = e),
        };
    }

    /// The save panel for an export (`export_dialog` asks first about a
    /// design that's too big).
    pub(crate) fn export_panel(&mut self, ext: &'static str) {
        if ext == "all" {
            return self.export_all_dialog();
        }
        let default = format!(
            "{}.{ext}",
            if self.ed.doc.name.is_empty() {
                "design"
            } else {
                &self.ed.doc.name
            }
        );
        let req = crate::file_dialog::Request::save()
            .filter(ext.to_uppercase(), &[ext])
            .file_name(default)
            .directory(self.export_dir());
        self.file_dialog(req, crate::file_dialog::Then::Export(ext));
    }

    /// Set the stitch type of every selected object that can take it.
    pub fn set_kind_selected(&mut self, kind: Kind) {
        let subjects = self.subjects();
        if let Some(o) = self.outline_only(&subjects) {
            if kind == Kind::Skip {
                self.set_part_thread(o, None);
                return;
            }
            if zigzag::editor::objects::takes_kind(&self.ed.doc.shapes[o], kind) {
                self.set_kind_of(&[o], kind);
                return;
            }
        }
        self.set_kind_of(&subjects, kind);
    }

    /// Make those of the objects `of` that can be sewn as `kind` so.
    pub(crate) fn set_kind_of(&mut self, of: &[usize], kind: Kind) {
        let idx: Vec<usize> = of
            .iter()
            .copied()
            .filter(|&i| {
                let s = &self.ed.doc.shapes[i];
                (self.ed.doc.trace_id(i).is_none() || (s.photo.is_some() && kind == Kind::Manual))
                    && s.params.stitch_style() != kind && zigzag::editor::objects::takes_kind(s, kind)
            })
            .collect();
        if idx.is_empty() {
            return;
        }
        // An edit of its own (undo step, unsaved, re-planned) wherever it's
        // called from: a key or the menu bar runs outside the frame's own
        // tracking of edits made in the panels.
        // (A photo made manual stitches is its needle points, to be edited
        // one by one, not its frame's four corners: from then on it's no
        // longer sewn again from its picture.)
        let leaving_satin_path = idx.iter().any(|&i| {
            let s=&self.ed.doc.shapes[i];
            s.satin_guides.is_some() && kind != Kind::Skip && kind != Kind::Satin
        });
        let is_photo = |s: &zigzag::svg::Shape| s.params.kind == Some(Kind::Photo) && s.photo.is_some();
        let photos: Vec<usize> = idx
            .iter()
            .map(|&i| &self.ed.doc.shapes[i])
            .filter(|s| kind == Kind::Manual && is_photo(s))
            .map(|s| s.uid)
            .collect();
        // (Couching's spacing is a triangle's width, a few times a fill's
        // rows: one carried over to the other is far too wide or too
        // narrow, so each has the one it last had, or its own default.)
        let kept = &mut self.layout.kind_spacing;
        let rec = self.session.rec;
        let mut spacing: Vec<(usize, Option<f64>)> = Vec::new();
        for &i in &idx {
            let s = &self.ed.doc.shapes[i];
            let was = s.params.kind.unwrap_or(Kind::Fill) == Kind::Couching;
            let now = kind == Kind::Couching;
            if was != now {
                kept.insert((rec, s.uid, was), s.params.spacing);
                spacing.push((i, kept.get(&(rec, s.uid, now)).copied().flatten()));
            }
        }
        let done = self.structural(|d| {
            for &(i, v) in &spacing {
                d.shapes[i].params.spacing = v;
            }
            for i in idx {
                if !photos.contains(&d.shapes[i].uid) {
                    let filled = matches!(d.shapes[i].geometry, Geometry::Fill { .. });
                    let p = &mut d.shapes[i].params;
                    p.resume_fill = (kind == Kind::Skip && filled)
                        .then(|| p.stitch_style());
                    // (An open contour's rows are far too wide apart for any
                    // other stitch.)
                    if kind != Kind::Skip && p.stitch_style() == Kind::Contour {
                        if p.contour_opens() {
                            p.spacing = None;
                        }
                        p.open = None;
                    }
                    p.kind = Some(kind);
                    if kind == Kind::Contour {
                        p.rings.get_or_insert(zigzag::stitch::contour::RingJoin::Sewn);
                    }
                    if kind == Kind::Fill {
                        p.clear_pattern();
                    } else if kind == Kind::Motif && p.motif.is_none() {
                        let pattern = d.settings.patterns.last()
                            .unwrap_or(&zigzag::document::patterns::STARTERS[0]);
                        pattern.apply(p, false);
                    }
                    if kind != Kind::Satin && kind != Kind::Skip {
                        d.shapes[i].satin_guides = None;
                    }
                }
            }
            for uid in &photos {
                if let Some(i) = d.shapes.iter().position(|s| s.uid == *uid) {
                    d.photo_to_manual(i)?;
                }
            }
            Ok(())
        });
        match done {
            Ok(()) if !photos.is_empty() => {
                self.ws.status =
                    tr("Made manual stitches: no longer sewn again from the picture.").to_string();
            }
            Ok(()) => {}
            Err(why) => {
                self.ws.status = tr!("Couldn't make the photo manual stitches: {why}.", why = why)
            }
        }
        if leaving_satin_path && self.ws.selected_satin_guides(&self.ed).is_none() {
            self.ws.satin_guides=Default::default();
            if self.ws.tool==Tool::Angle {self.set_tool(Tool::Select);}
        }
    }

    pub(crate) fn sewn_alike(&self, i: usize) -> Vec<usize> {
        self.ed.sewn_alike(i)
    }

    /// Edit › Paste Stitch Settings: the copied object's stitch type and
    /// settings onto the selection. Each object keeps its own thread, order
    /// and start/end points.
    pub fn paste_settings(&mut self) {
        let Some(src) = self.layout.settings_clip.clone() else {
            return;
        };
        // (Not onto an outline selected along with its shape: its settings
        // are its own.)
        let idx = self.subjects();
        if idx.is_empty() {
            return;
        }
        let mut n = 0;
        let _ = self.structural(|d| {
            for &i in &idx {
                give_settings(&mut d.shapes[i], &src);
                n += 1;
            }
            Ok(())
        });
        self.ws.status = trn!(
            "Pasted stitch settings onto {n} object.",
            "Pasted stitch settings onto {n} objects.",
            n = n
        );
    }

    /// Edit › Select Same Stitch Type.
    pub fn select_same_kind(&mut self) {
        let Some(i) = self.sel_index() else { return };
        let kind = shown_kind(&self.ed.doc.shapes[i]);
        let same: Vec<usize> = (0..self.ed.doc.shapes.len())
            .filter(|&j| shown_kind(&self.ed.doc.shapes[j]) == kind)
            .collect();
        let n = same.len();
        self.set_selection(&same);
        self.ws.status = trn!(
            "{n} object selected: {kind}.",
            "{n} objects selected: {kind}.",
            n = n,
            kind = tr(crate::widgets::kind_name(kind))
        );
    }

    /// Object › Path › Reverse Direction: each selected path the other way
    /// round, so a satin or run sews from its other end.
    pub fn reverse_paths(&mut self) {
        let idx = self.sel_indices();
        if idx.is_empty() {
            return;
        }
        let r = self.structural(|d| d.reverse_paths(&idx));
        self.ws.status = match r {
            Ok(()) => tr("Reversed: it sews from the other end now.").into(),
            Err(e) => tr!("Couldn't reverse: {error}", error = format!("{e:#}")),
        };
    }

    /// Where the objects with these uids are among the objects now.
    pub(crate) fn uid_indices(&self, uids: &[usize]) -> Vec<usize> {
        self.ed.uid_indices(uids)
    }

    /// Layers dropped in the Layers list: the objects at `moving` put into
    /// the group `group` (None: out of every group) and sewn just before
    /// the one at `before` (past the last: at the end). One undo step.
    /// False when nothing came of it.
    pub(crate) fn drop_layers(
        &mut self,
        moving: &[usize],
        before: usize,
        group: Option<&str>,
    ) -> bool {
        let uids: Vec<usize> = moving
            .iter()
            .filter_map(|&i| self.ed.doc.shapes.get(i))
            .map(|s| s.uid)
            .collect();
        let mut in_moving = vec![false; self.ed.doc.shapes.len()];
        for &i in moving {
            if let Some(slot) = in_moving.get_mut(i) {
                *slot = true;
            }
        }
        // (The first that isn't moving, from there on: where they go.)
        let before = (before..self.ed.doc.shapes.len())
            .find(|&i| !in_moving[i])
            .map(|i| self.ed.doc.shapes[i].uid);
        let label = match moving {
            [i] => self.ed.names.get(*i).cloned().unwrap_or_default(),
            many => trn!("{n} layer", "{n} layers", n = many.len()),
        };
        let moving = moving.to_vec();
        let done = self.structural(|d| {
            d.regroup(&moving, group)?;
            zigzag::editor::objects::reorder(d, &uids, before);
            Ok(())
        });
        match done {
            Ok(()) => {
                self.ws.status = match group {
                    Some(g) => tr!(
                        "Moved {what} into {group}.",
                        what = label,
                        group = self.group_label(g)
                    ),
                    None => tr!("Moved {what} out of its group.", what = label),
                };
                true
            }
            Err(e) => {
                self.ws.status = tr!("Couldn't move {what}: {error}", what = label, error = e);
                false
            }
        }
    }

    /// Object › Group: the selected objects made one group, sewn together
    /// where the last of them is.
    pub fn group_selected(&mut self) {
        let sel = self.sel_indices();
        if self.subjects().len() < 2 {
            self.ws.status = tr("Select two or more layers to group.").into();
            return;
        }
        let uids: Vec<usize> = sel.iter().map(|&i| self.ed.doc.shapes[i].uid).collect();
        let last = sel.iter().copied().max().unwrap_or(0);
        let before = self.ed.doc.shapes.get(last + 1).map(|s| s.uid);
        let mut made = None;
        let done = self.structural(|d| {
            made = Some(d.group(&sel)?);
            zigzag::editor::objects::reorder(d, &uids, before);
            Ok(())
        });
        match done {
            Ok(()) => {
                // (Shown shut, as one thing, and selected as that.)
                let members = made.map(|g| self.group_members(&g)).unwrap_or_default();
                self.set_selection(&members);
                self.ws.status = trn!("Grouped {n} layer.", "Grouped {n} layers.", n = members.len());
            }
            Err(e) => self.ws.status = tr!("Couldn't group: {error}", error = e),
        }
    }

    /// Object › Ungroup: the selected objects taken out of the group each
    /// is in (a group left empty is gone).
    pub fn ungroup_selected(&mut self) {
        let sel = self.sel_indices();
        let uids: Vec<usize> = sel.iter().map(|&i| self.ed.doc.shapes[i].uid).collect();
        let mut out = 0;
        let done = self.structural(|d| {
            out = d.ungroup(&sel)?;
            if out == 0 {
                anyhow::bail!("{}", tr("nothing selected is in a group"));
            }
            Ok(())
        });
        match done {
            Ok(()) => {
                let now = self.uid_indices(&uids);
                self.set_selection(&now);
                self.ws.status = trn!(
                    "Took {n} layer out of its group.",
                    "Took {n} layers out of their group.",
                    n = out
                );
            }
            Err(e) => self.ws.status = tr!("Couldn't ungroup: {error}", error = e),
        }
    }

    /// Move the objects at `moving` to just before the one at `before`
    /// (as they're numbered now; past the last: to the end) in the sewing
    /// order, keeping their own order among themselves. One undo step;
    /// nothing, and false, when that's where they are already.
    pub(crate) fn move_layers(&mut self, moving: &[usize], before: usize) -> bool {
        let n = self.ed.doc.shapes.len();
        let mut moving: Vec<usize> = moving.iter().copied().filter(|i| *i < n).collect();
        moving.sort_unstable();
        moving.dedup();
        if moving.is_empty() {
            return false;
        }
        let before = before.min(n);
        let mut in_moving = vec![false; n];
        for &i in &moving {
            in_moving[i] = true;
        }
        let stays = |i: &usize| !in_moving[*i];
        let mut order: Vec<usize> = (0..before).filter(stays).collect();
        order.extend(&moving);
        order.extend((before..n).filter(stays));
        if order.iter().enumerate().all(|(k, i)| k == *i) {
            return false;
        }
        let label = match moving.as_slice() {
            [i] => self.ed.names.get(*i).cloned().unwrap_or_default(),
            many => trn!("{n} layer", "{n} layers", n = many.len()),
        };
        let done = self.structural(|d| {
            let mut old: Vec<Option<zigzag::svg::Shape>> = std::mem::take(&mut d.shapes)
                .into_iter()
                .map(Some)
                .collect();
            d.shapes = order.iter().filter_map(|&i| old[i].take()).collect();
            Ok(())
        });
        if done.is_ok() {
            self.ws.status = tr!("Moved {what} in the sewing order.", what = label);
        }
        done.is_ok()
    }

    pub(crate) fn move_selected(&mut self, delta: isize) {
        if let Some(i) = self.sel_index() {
            let j = i as isize + delta;
            if j >= 0 && (j as usize) < self.ed.doc.shapes.len() {
                let _ = self.structural(|d| {
                    d.shapes.swap(i, j as usize);
                    Ok(())
                });
            }
        }
    }

    /// Add a file's artwork to the document (Illustrator's Place): an SVG,
    /// an image to trace, or a machine file, whose stitches come in as
    /// manual-stitch objects at the size they were digitized.
    pub fn place_svg(&mut self, path: &Path) {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if zigzag::trace::is_image(&ext) {
            self.open_image(path, crate::trace_ui::Target::Place);
            return;
        }
        if zigzag::formats::READABLE_FORMATS.contains(&ext.as_str()) {
            self.place_stitches(path);
            return;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.ws.status = tr!("Couldn't read {file}: {error}", file = path.display(), error = e);
                return;
            }
        };
        let omitted_images = zigzag::document::references::reference_free_svg(&text)
            .is_ok_and(|clean| clean != text);
        let mut added = Vec::new();
        match self.structural(|d| {
            added = d.add_svg(&text, zigzag::document::Placement::default())?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&added);
                self.ws.status = trn!(
                    "Placed {file} ({n} object).",
                    "Placed {file} ({n} objects).",
                    n = added.len(),
                    file = path.display()
                );
                if let Some(s) = self.fit_to_hoop(true) {
                    self.ws.status = tr!(
                        "Placed {file}. It was bigger than the hoop, so it's scaled to {percent}%. Undo puts it back to full size.",
                        file = path.display(),
                        percent = format!("{:.0}", s * 100.0)
                    );
                }
                if omitted_images {
                    self.ws.status = tr!(
                        "Placed the vector artwork. Open the SVG to keep its reference images."
                    )
                    .into();
                }
            }
            Err(e) => {
                self.ws.status = tr!(
                    "Couldn't place {file}: {error}",
                    file = path.display(),
                    error = format!("{e:#}")
                )
            }
        }
    }
}

/// What's said of a machine file that opened with stitches missing, or
/// that may have (see `Document::incomplete`).
pub(crate) fn incomplete_file(path: &Path) -> String {
    tr!("{file} may be damaged or cut short. Some stitches could be missing.", file = path.display())
}

impl Studio {
    /// Place a machine file: its stitches come in as manual stitches at the
    /// size they were digitized (scaled, they'd be longer or shorter than
    /// they were made to be), in one group named after the file, selected.
    fn place_stitches(&mut self, path: &Path) {
        let mut added = Vec::new();
        match self.structural(|d| {
            added = d.place_file(path, zigzag::document::Placement::default())?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&added);
                self.ws.status = trn!(
                    "Placed {file} ({n} object).",
                    "Placed {file} ({n} objects).",
                    n = added.len(),
                    file = path.display()
                );
                if self.ed.doc.incomplete {
                    self.ws.status = incomplete_file(path);
                }
            }
            // (Not a file of the kind its name says, or one with no stitches.)
            Err(e) => {
                self.ws.status = tr!(
                    "Couldn't read {file}: {error}",
                    file = path.display(),
                    error = format!("{e:#}")
                )
            }
        }
    }
}

impl eframe::App for Studio {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll_file_dialog(Some(frame));
        self.poll_export_all();
        if let Some(c) = &mut self.capture {
            c.frame(ctx);
        }
        self.keep_remote(ctx);
        let calls_done = self.handle_mcp(Some(ctx));
        self.rehearse_poll(ctx);
        self.rehearse_ahead();
        // (A call that waits on the window: looked at again soon, drawn
        // or not, so it's answered if the window is out of sight.)
        if self.teach_asked() {
            self.teach_unseen(ctx);
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let handed_done = self.take_handed_over(ctx);
        if !(calls_done && handed_done) {
            // Calls (or files from another launch) may be waiting on a
            // gesture or a dialog: look again soon (their arrival was the
            // only wake-up).
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(mut m) = self.native_menu.take() {
            for a in m.poll() {
                // (Nor while the teacher has the pointer: a step isn't
                // broken into, but for the person's files and documents,
                // which are theirs at any time: the step is taken back and
                // the lesson waits.)
                // (Quit is never lost: it ends the lesson, as closing
                // the window does.)
                if a == crate::commands::Action::Quit {
                    self.teach_end();
                }
                if a == crate::commands::Action::AskAgent && self.teach_bar_asks() {
                    self.teach_ask_toggle();
                    continue;
                }
                if self.teach.busy() && crate::teach::of_files(a) {
                    self.teach_interrupt();
                }
                // (Quit goes through whatever is open: it asks about unsaved
                // changes itself, as closing the window does.)
                if a == crate::commands::Action::Quit
                    || !self.modal_open() && !self.teach.busy()
                {
                    self.run_action(a);
                }
            }
            // The menu bar's enabled / checked states, ten times a second at
            // most (not every frame: each item asks about the selection).
            let now = ctx.input(|i| i.time);
            if now - self.menu_synced >= 0.1 || now < self.menu_synced {
                // While typing (a field, or text on the canvas), the Edit
                // menu's keys belong to the text.
                let typing = crate::stitch_bar::typing(ctx) || self.lettering.typing.is_some();
                m.sync(self, typing);
                self.menu_synced = now;
            }
            self.native_menu = Some(m);
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        immediate_scrolling(&mut raw_input.events);
        self.file_dialog_holds_input(raw_input);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // (The person's own design back in front, if a lesson's copy is.)
        self.teach_end();
        // (A lesson being rehearsed out of sight: the copy at it goes too.)
        self.teach.rehearsal = None;
        // (And one making a lesson's video.)
        self.teach.making = None;
        // A launch from now on opens a window of its own once this one is
        // gone, rather than handing it files that would never open.
        if let Some(i) = &self.inbox {
            i.close();
        }
        // Stop remote relay so zigzag.diy drops this session promptly.
        self.remote = None;
        self.mcp = None;
        // Agents still working stop with the app (they'd go on editing
        // nothing, holding their chats).
        self.agent.setup.cancel();
        self.agent.stop();
        for t in &mut self.tabs.list {
            if t.chat.running() {
                self.agent.stop_parked(&mut t.chat);
            }
        }
        // Quitting from the menu bar ends the app without a closing frame.
        self.flush_session();
        if let Some(g) = &self.gpu {
            g.borrow_mut().destroy();
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::app_icon::sync(ui.ctx());
        crate::lights::sync(crate::chrome::bars(ui.ctx()).titlebar);
        crate::profile::whole_frame(frame.info().cpu_usage);
        if let Some(mut b) = self.render_bench.take() {
            b.tick(self, ui.ctx(), frame.info().cpu_usage);
            self.render_bench = Some(b);
        }
        self.frame(ui);
        #[cfg(target_os = "macos")]
        crate::mac_cursor::settle();
        // A copy from a panel button, this frame.
        self.flush_system_clipboard(ui.ctx());
        if crate::profile::enabled() {
            // Profiling: frame after frame, for steady readings.
            ui.ctx().request_repaint();
        }
    }
}

/// An MCP call made, its answer waiting for the worker's plan (see
/// [`Studio::handle_mcp`]): the answer so far, the design problems before
/// it, and the document it was made in.
pub(crate) struct WaitingCall {
    call: crate::mcp::Call,
    at: Instant,
    result: crate::mcp::ToolResult,
    before: crate::tools::Problems,
    tab: usize,
    rec: u32,
}

impl Studio {
    /// Answer queued MCP tool calls (on the UI thread, between frames).
    /// False when they have to wait.
    ///
    /// With `ctx` (the app; tests may pass none), a big design's edit
    /// asked for a short answer is made here and its stitches planned on
    /// the worker, as the person's own edits are: the answer goes once the
    /// plan is back (it says what the edit broke), and the next call waits
    /// for it, so each still starts from the stitches as they are. The
    /// window keeps drawing meanwhile, where planning here would freeze it.
    pub fn handle_mcp(&mut self, ctx: Option<&egui::Context>) -> bool {
        if self.mcp.is_none() && self.remote.is_none() {
            return true;
        }
        // (An agent's call doesn't wait out a pause in editing.)
        if self.calls_pending() {
            self.hurry_plan();
        }
        if self.mcp_waiting.is_some() || self.ed.planner.pending {
            // (The worker wakes the window when it's done.)
            self.take_plan();
            if self.ed.planner.pending {
                return true;
            }
            if let Some(w) = self.mcp_waiting.take() {
                // The plan it waited for never came (set aside for a look
                // at another tab, or the worker failed): planned here, so
                // the answer isn't about the stitches from before the edit.
                if self.ed.dirty && (self.tabs.active, self.session.rec) == (w.tab, w.rec) {
                    self.replan();
                }
                self.answer_waiting(w);
            }
        }
        if self.mid_gesture_own() {
            return !self.calls_pending();
        }
        // The window is a lesson's for now (a step being shown, or the
        // teacher's copy in front): the lesson's own calls are taken all
        // the same (its next steps, what's on screen, the guide), and any
        // other is told the lesson is playing, not left to wait out its
        // client's patience.
        let in_lesson = self.teach.busy();
        let frozen_lesson = self.teach.frozen();
        // One at a time: a call that leaves its answer waiting on the
        // worker holds the rest back, in order.
        // (Paused mid-step to ask the teacher: its answer, a lesson going
        // on `from` this one, is what the person is waiting for.)
        let goes_on = |c: &crate::mcp::Call| c.name == "teach" && c.args.get("from").is_some_and(|v| !v.is_null());
        let mut released = if frozen_lesson {
            self.teach.held.take()
        } else {
            None
        };
        while let Some(mut call) = released.take().or_else(|| self.next_call(in_lesson)) {
            let at = Instant::now();
            // Its client gave up waiting (a dialog was open): it was told
            // the call failed, so running it now would surprise it.
            if at > call.deadline {
                continue;
            }
            // An agent elsewhere is refused what it wasn't allowed before
            // anything below runs it (a lesson, a picture, a look at the
            // screen are taken before `answer_mcp` is reached).
            if let Some(scope) = call.remote
                && let Some(no) = crate::tools::remote_refuses_call(scope, &call.name, &call.args)
            {
                let result = crate::mcp::ToolResult::error(no);
                self.mcp_ui.note(&call.name, &call.args, at, &result);
                self.log_call(&call.name, &call.args, at, &result);
                let _ = call.reply.send(result);
                continue;
            }
            // The panel's agent was stopped (Stop, Send Now, its time up)
            // while this call of its waited here, for a drag or a plan:
            // it's not run after all, on whatever document is in front, or
            // as part of the next turn.
            if call.panel
                && (self.agent_tab().is_none()
                    || crate::agent::run_ended_at().is_some_and(|ended| call.sent() <= ended))
            {
                let _ = call.reply.send(crate::mcp::ToolResult::error("That turn has ended."));
                continue;
            }
            // (A lesson of its own, given while a step of another is
            // shown: it waits for the step, as it would for a drag; but not
            // the answer to a question asked mid-step.)
            if in_lesson
                && call.name == "teach"
                && !(frozen_lesson && goes_on(&call))
                && self.teach_waits_its_turn(&call.args)
            {
                if frozen_lesson {
                    let _ = call.reply.send(crate::mcp::ToolResult::error(
                        "Paused mid-step. Use from to revise this lesson, answer in words, or ask the person to end it before a new lesson.",
                    ));
                    continue;
                }
                self.teach.held = Some(call);
                continue;
            }
            let allowed_while_lesson = matches!(call.name.as_str(), "teach" | "gui_guide")
                || (frozen_lesson
                    && crate::tools::is_read_only_tool(&call.name));
            if in_lesson && !allowed_while_lesson {
                let result = self.teach_playing_answer(&call.name);
                self.mcp_ui.note(&call.name, &call.args, at, &result);
                self.log_call(&call.name, &call.args, at, &result);
                let _ = call.reply.send(result);
                continue;
            }
            // What's on screen: answered once the window has been read.
            if call.name == "gui_guide"
                && call.args.get("topic").and_then(serde_json::Value::as_str) == Some("screen")
            {
                self.teach_look(call, at);
                continue;
            }
            // A lesson is rehearsed out of sight first, where it can be:
            // it's shown, or its agent told what stopped it, when that's
            // done (see `teach::rehearse`).
            if call.name == "teach" {
                match self.rehearse_start(call, at) {
                    Ok(()) => continue,
                    Err(back) => call = back,
                }
            }
            // A picture for a lesson: made off the window's thread, and
            // answered when it's there (see `teach::picture`).
            if call.name == "make_picture" {
                self.picture_start(call, at);
                continue;
            }
            if let Some(ctx) = ctx
                && call.name == "make_editable"
                && (!call.panel || self.agent_tab().is_some_and(|chat| {
                    self.agent.follow.and_then(|rec| self.tab_of(rec)).unwrap_or(chat) == self.tabs.active
                }))
            {
                match self.reading_for_tool(ctx) {
                    Ok(true) => {
                        self.mcp_reading = Some((call, self.session.rec, self.ed.doc.rev()));
                        return false;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        let _ = call.reply.send(crate::mcp::ToolResult::error(e));
                        continue;
                    }
                }
            }
            if let Some(ctx) = ctx
                && self.plans_later(&call)
            {
                let before = self.problems();
                let (tab, rec) = (self.tabs.active, self.session.rec);
                self.ed.defer_plan = true;
                let result = self.answer_mcp(&call);
                self.ed.defer_plan = false;
                if self.ed.undo.len() > UNDO_STEPS {
                    let extra = self.ed.undo.len() - UNDO_STEPS;
                    self.ed.undo.drain(..extra);
                }
                let w = WaitingCall {
                    call,
                    at,
                    result,
                    before,
                    tab,
                    rec,
                };
                if w.result.is_error || !(self.ed.dirty || self.dirty_needs_plan()) {
                    // (A call that changed something and then failed: the
                    // next starts from the stitches as they are.)
                    if self.ed.dirty || self.dirty_needs_plan() {
                        self.replan();
                    }
                    self.answer_waiting(w);
                    continue;
                }
                self.plan_changes(ctx);
                if self.ed.planner.pending {
                    self.mcp_waiting = Some(w);
                    return true;
                }
                // (Planned here after all.)
                self.answer_waiting(w);
                continue;
            }
            let result = self.answer_mcp(&call);
            // A lesson started: its answer is how it went, once it's over
            // (or the person takes it up themselves).
            if call.name == "teach" && !result.is_error && self.teach.is_open() {
                if let Some(run) = &mut self.teach.open {
                    run.from_panel = call.panel;
                }
                // (With more steps to come it's answered now: they're
                // written while these are shown.)
                if !crate::teach::more_follows(&call.args) {
                    self.teach.parked = Some(crate::teach::Parked { call, at });
                    continue;
                }
            }
            self.mcp_ui.note(&call.name, &call.args, at, &result);
            self.log_call(&call.name, &call.args, at, &result);
            let _ = call.reply.send(result);
        }
        true
    }

    /// The next call to answer: one a lesson's step held back, once the
    /// window is free again, before the ones that came after it.
    fn next_call(&mut self, in_lesson: bool) -> Option<crate::mcp::Call> {
        if let Some((call, rec, rev)) = self.mcp_reading.take() {
            if self.session.rec == rec && self.ed.doc.rev() == rev {
                return Some(call);
            }
            let _ = call.reply.send(crate::mcp::ToolResult::error("The document changed while it was being read."));
        }
        if !in_lesson && let Some(held) = self.teach.held.take() {
            return Some(held);
        }
        if in_lesson && self.teach.held.is_some() {
            // (In order: nothing overtakes it.)
            return None;
        }
        self.mcp
            .as_ref()
            .and_then(|s| s.try_recv())
            .or_else(|| self.remote.as_ref().and_then(|r| r.try_recv()))
    }

    /// Whether agents' calls are queued, from this computer or elsewhere.
    fn calls_pending(&self) -> bool {
        self.mcp_reading.is_some()
            || self.mcp.as_ref().is_some_and(|s| s.has_pending())
            || self.remote.as_ref().is_some_and(|r| r.has_pending())
    }

    /// Answer one queued call, as from whoever sent it.
    fn answer_mcp(&mut self, call: &crate::mcp::Call) -> crate::mcp::ToolResult {
        match call.remote {
            Some(scope) => self.answer_remote_call(scope, &call.name, &call.args),
            None => self.answer_call(&call.name, &call.args, call.panel),
        }
    }

    /// Connected to zigzag.diy's relay exactly while agents elsewhere are
    /// allowed (Settings › Agent), the AI features are on and this
    /// computer is signed in: started, stopped or started again for
    /// another sign-in here, every frame (see `remote`).
    fn keep_remote(&mut self, ctx: &egui::Context) {
        if !(self.prefs.remote_agents && self.ai()) {
            self.remote = None;
            return;
        }
        let Some(account) = self.account.signed_in() else {
            self.remote = None;
            return;
        };
        let base = self.account.base.clone().or_else(crate::share::server);
        let Some(base) = base else {
            self.remote = None;
            return;
        };
        if self.remote.as_ref().is_some_and(|r| r.device_token == account.device) {
            return;
        }
        let all = crate::tools::cached_tool_specs();
        let tools = (
            crate::tools::remote_specs(all, crate::tools::Scope::Read),
            crate::tools::remote_specs(all, crate::tools::Scope::Edit),
        );
        let ctx = ctx.clone();
        self.remote = Some(crate::remote::Remote::start(base, account.device, tools, move || {
            ctx.request_repaint()
        }));
    }

    /// Whether `call` is one [`handle_mcp`] answers once the worker has
    /// planned what it changed: a short answer asked for, on a design big
    /// enough to plan on the worker, in the document in front, by a tool
    /// that edits without reading the stitches (or switching documents).
    fn plans_later(&self, call: &crate::mcp::Call) -> bool {
        let tool = call.name.as_str();
        self.ed.planner.slow
            && call.args.get("terse").and_then(serde_json::Value::as_bool) == Some(true)
            && !crate::tools::is_read_only_tool(tool)
            && !crate::tools::reads_stitches(tool)
            && !matches!(
                tool,
                "batch" | "trace_image" | "reference_shapes" | "make_picture" | "undo" | "redo" | "teach"
            )
            && !changes_tabs(tool, &call.args)
            && self
                .agent_tab()
                .filter(|_| call.panel)
                .is_none_or(|chat| {
                    self.agent.follow.and_then(|rec| self.tab_of(rec)).unwrap_or(chat)
                        == self.tabs.active
                })
    }

    /// Send a waiting call's answer, with the design problems its edit
    /// made (unless the document in front changed while it waited).
    fn answer_waiting(&mut self, w: WaitingCall) {
        let mut result = w.result;
        if !result.is_error
            && (self.tabs.active, self.session.rec) == (w.tab, w.rec)
            && let Some(crate::mcp::Content::Text(text)) = result.content.first_mut()
            && let Ok(mut v @ serde_json::Value::Object(_)) =
                serde_json::from_str::<serde_json::Value>(text)
        {
            self.ws.report_new_problems(&self.ed, &mut v, &w.before);
            *text = v.to_string();
        }
        let call = w.call;
        self.mcp_ui.note(&call.name, &call.args, w.at, &result);
        self.log_call(&call.name, &call.args, w.at, &result);
        let _ = call.reply.send(result);
    }

    /// A dialog previews into the document, or something is dragged: an
    /// agent's call or another launch's file waits (the drag works from the
    /// document as it was when it began, and would drop an edit made under
    /// it).
    pub(crate) fn mid_gesture(&self) -> bool {
        self.mid_gesture_own() || self.teach.busy()
    }

    /// The person's own: a drag, a dialog, a preview (not a lesson's hold
    /// on the window).
    pub(crate) fn mid_gesture_own(&self) -> bool {
        self.previewing()
            || self.lettering.explorer.is_some()
            || self.file_dialog_open()
            || self.ws.drag.is_some()
            || self.ws.path_edit.drag.is_some()
            || self.ws.view_tools.curve.held.is_some()
            || self.ws.bracket.is_some()
            || self.ws.around.is_some()
            || self.asking()
    }

    /// Open what later launches of ZigZag handed over, and the files the
    /// Mac asked to open (`open_documents`), each file in a tab, and bring
    /// the window to the front. False when they have to wait.
    pub(crate) fn take_handed_over(&mut self, ctx: &egui::Context) -> bool {
        use egui::ViewportCommand;
        if std::mem::take(&mut self.focus_again) {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if self.mid_gesture() {
            let pending = self.inbox.as_ref().is_some_and(|i| i.has_pending())
                || crate::open_documents::has_pending()
                || crate::link::has_pending();
            return !pending;
        }
        self.take_links(ctx);
        let mut requests = match &self.inbox {
            Some(i) => i.take(),
            None => Vec::new(),
        };
        let finder = crate::open_documents::take();
        if !finder.is_empty() {
            requests.push(crate::instance::Request {
                files: finder,
                select: None,
                links: Vec::new(),
            });
        }
        if requests.is_empty() {
            return true;
        }
        for r in &requests {
            self.open_handed_over(r);
        }
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        self.focus_again = true;
        ctx.request_repaint();
        true
    }

    /// What `zigzag://` links brought (see `link`): a downloaded design
    /// opens in a tab, in front, like a file opened with ZigZag.
    pub(crate) fn take_links(&mut self, ctx: &egui::Context) {
        use crate::link::Event;
        let mut opened = false;
        for e in crate::link::take() {
            match e {
                Event::Started(name) => self.ws.status = tr!("Downloading {name}…", name = name),
                Event::Failed(why) => self.ws.status = why,
                Event::Ready(path) => {
                    self.load(&path);
                    opened = true;
                }
            }
        }
        if opened {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.focus_again = true;
            ctx.request_repaint();
        }
    }

    /// Another launch's files, as if they'd been opened here.
    pub(crate) fn open_handed_over(&mut self, r: &crate::instance::Request) {
        for l in &r.links {
            crate::link::open(l);
        }
        let (fonts, designs): (Vec<PathBuf>, Vec<PathBuf>) =
            r.files.iter().cloned().partition(|f| crate::fonts::is_addable(f));
        for f in &designs {
            self.load(f);
        }
        self.add_fonts(fonts);
        if !r.files.is_empty()
            && let Some(i) = r.select.filter(|&i| i < self.ed.doc.shapes.len())
        {
            self.select_index(Some(i));
        }
    }

    /// One UI frame. Separate from `eframe::App::ui` so tests can drive it with plain egui.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let free = crate::shortcuts::free_key(&self.prefs.shortcuts);
        self.free_held = ctx.input(|i| free.held(i));
        self.poll_images(&ctx);
        // Settings that follow you, while signed in (see `sync`).
        self.take_account_news();
        self.sync_tick(&ctx);
        crate::units::set_current(self.dock.units);
        // (The person's limits, and the machine's longest stitch, as they
        // are now: the machine can change from anywhere.)
        self.settle_limits(&ctx);
        self.apply_limits();
        // (What's drawn without the studio to hand asks the frame's layout.)
        crate::theme::set_compact(&ctx, self.prefs.compact);
        if self.prefs.appearance == crate::settings::Appearance::System
            && let Some(theme) = self
                .theme_watcher
                .as_ref()
                .and_then(|w| w.take_changed())
            && std::env::var_os("ZIGZAG_THEME").is_none()
            && std::env::var_os("THREADLINE_THEME").is_none()
        {
            ctx.set_theme(theme);
        }
        // A finger is blunter than a pointer: on a touch screen, a touch that
        // lands near a control (within 10 points, twice egui's own
        // allowance) is a touch on it.
        if crate::dock::touch_screen(&ctx) && ctx.global_style().interaction.interact_radius < 10.0 {
            ctx.all_styles_mut(|s| s.interaction.interact_radius = 10.0);
        }
        crate::profile::begin();
        self.sync_ui_scale(&ctx);
        self.measure_screen(&ctx);
        // The workspace hears what the window knows each frame, so code
        // that asks it directly never goes by last frame's.
        self.tell_ws();

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        // Images dropped on the Agent panel go with the prompt (where it
        // was last frame: it's drawn again below). A file dragged in from
        // another program brings no pointer moves with it, so the system
        // is asked where its cursor is (see `drop_point`).
        let agent_at = self.agent.panel_rect.take();
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let pointer = if hovering || !dropped.is_empty() {
            crate::drop_point::pointer(&ctx).or_else(|| ctx.input(|i| i.pointer.latest_pos()))
        } else {
            None
        };
        let on_panel = agent_at.is_some_and(|r| pointer.is_some_and(|p| r.contains(p)));
        // (Or on one of its icons, the panel put away.)
        let icons = std::mem::take(&mut self.agent.drop_icons);
        let on_icon = pointer.and_then(|p| icons.iter().copied().find(|r| r.contains(p)));
        let on_agent = on_panel || on_icon.is_some();
        // (Lit only for what it takes: images. A design held over it would
        // be opened.)
        let images_held = hovering
            && ctx.input(|i| {
                i.raw.hovered_files.iter().any(|f| match f.path.as_ref() {
                    Some(p) => p
                        .extension()
                        .is_some_and(|e| zigzag::trace::is_image(&e.to_string_lossy())),
                    None => f.mime.starts_with("image/"),
                })
            });
        let over = hovering && images_held && on_panel;
        let icon = on_icon.filter(|_| hovering && images_held);
        if over != self.agent.drop_over || icon != self.agent.drop_icon {
            self.agent.drop_over = over;
            self.agent.drop_icon = icon;
            ctx.request_repaint();
        }
        if hovering {
            // (Nothing wakes the window while a drag goes on over it: it
            // looks again a few times a second to follow it.)
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        let (images_to_attach, dropped): (Vec<PathBuf>, Vec<PathBuf>) = if on_agent {
            dropped.into_iter().partition(|p| {
                p.extension().is_some_and(|e| {
                    zigzag::trace::is_image(&e.to_string_lossy().to_ascii_lowercase())
                })
            })
        } else {
            (Vec::new(), dropped)
        };
        let openable = |e: &std::ffi::OsStr| {
            let e = e.to_string_lossy().to_ascii_lowercase();
            e == "svg"
                || zigzag::formats::READABLE_FORMATS.contains(&e.as_str())
                || zigzag::trace::is_image(&e)
        };
        let (fonts_dropped, files_dropped): (Vec<PathBuf>, Vec<PathBuf>) = dropped
            .into_iter()
            .partition(|p| crate::fonts::is_addable(p) || p.is_dir());
        // Load any dropped design first so images dropped alongside it onto
        // the Agent panel attach to the newly opened tab.
        if let Some(p) = files_dropped
            .into_iter()
            .find(|p| p.extension().is_some_and(openable))
        {
            self.dropped.push(p);
        }
        if !self.dropped.is_empty() && !self.opens_later(&ctx) {
            for p in std::mem::take(&mut self.dropped) {
                self.load(&p);
            }
        }
        self.add_fonts(fonts_dropped);
        if !images_to_attach.is_empty() {
            for p in images_to_attach {
                if !self.attach_file(&p) {
                    self.ws.status = tr!("Couldn't attach {file}.", file = p.display());
                }
            }
            // Dropped on an icon, or on the panel's header with the panel
            // put away: it opens, to write what goes with it.
            if !self.teach_bar_asks() {
                self.ask_agent();
            }
        }

        self.flush_system_clipboard(&ctx);
        self.shortcuts(&ctx);
        self.apply_tab_op(&ctx);
        self.tidy_isolation();
        self.tidy_stitch_edit();
        if let Some(h) = self.ed.pending_history.take() {
            self.apply_history(h);
        }
        self.tick_fonts(&ctx);
        self.poll_adding_fonts();
        self.take_plan();
        crate::profile::mark("input");
        // (A file opened, or a tab come to the front, set up for another
        // machine than the app's: see `follow_app_machine`.)
        self.follow_app_machine();
        // (A design just opened waits a moment for fonts it's downloading,
        // rather than being planned in a stand-in first.)
        if self.ed.dirty && !self.fonts_hold_plan() {
            self.plan_changes(&ctx);
        }
        self.tick_held_plan(&ctx);
        crate::profile::mark("plan");
        self.tick_player(&ctx);
        self.agent_tick(&ctx);
        self.update_title(&ctx);

        self.ed.note_in_place_snap(&mut self.snap_memo);
        crate::profile::mark("snapshot");

        let pal = crate::theme::pal(&ctx);
        let bars = crate::chrome::bars(&ctx);
        // (A lesson's video has the step's words on a band at its top:
        // the app is laid out under it, so nothing is behind them.)
        if let Some(h) = self.teach.film_band(ctx.content_rect()) {
            egui::Panel::top("lesson-words")
                .exact_size(h)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(egui::Color32::from_rgb(12, 12, 14)))
                .show(ui, |_| {});
        }
        egui::Panel::top("titlebar")
            .exact_size(bars.titlebar)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.toolbar)
                    .inner_margin(egui::Margin::symmetric(crate::chrome::TITLEBAR_PAD, 0)),
            )
            .show(ui, |ui| self.titlebar(ui));
        egui::Panel::bottom("statusbar")
            .exact_size(bars.statusbar)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.toolbar)
                    .inner_margin(egui::Margin::symmetric(10, 0)),
            )
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("tools")
            .exact_size(bars.tools)
            .resizable(false)
            .frame(egui::Frame::new().fill(pal.dock))
            .show(ui, |ui| self.tool_strip(ui));
        // The docks: full panels, or collapsed to a strip of icons.
        self.tidy_agent_dock();
        use crate::dock::Place;
        // The docks' resizable edges, for their grabbers (painted after the
        // canvas, which would cover the half of each over it).
        let mut grabbers = Vec::new();
        // Window › Reset Panels: the docks back to the widths they start
        // at, in both layouts (egui keeps each as it was left, by its id).
        if std::mem::take(&mut self.dock_ui.reset_widths) {
            for id in ["left-dock", "left-dock-compact", "right-dock", "right-dock-compact"] {
                let id = ui.scope_id().with(id);
                ctx.data_mut(|d| d.remove::<egui::PanelState>(id));
            }
        }
        for side in [Place::Left, Place::Right] {
            if !self.dock_shown(side) {
                continue;
            }
            // Separate ids so each mode, and each layout, keeps its own
            // width.
            let compact = self.prefs.compact;
            let id = match (side, self.dock_iconic(side), compact) {
                (Place::Left, false, false) => "left-dock",
                (Place::Left, false, true) => "left-dock-compact",
                (Place::Left, true, _) => "left-dock-icons",
                (_, false, false) => "right-dock",
                (_, false, true) => "right-dock-compact",
                (_, true, _) => "right-dock-icons",
            };
            let mut panel = if side == Place::Left {
                egui::Panel::left(id)
            } else {
                egui::Panel::right(id)
            };
            let resizable = !self.dock_iconic(side);
            panel = if !resizable {
                panel.exact_size(bars.icon_strip).resizable(false)
            } else if side == Place::Left {
                let start = if compact { 240.0 } else { 340.0 };
                panel.default_size(start).min_size(240.0).max_size(560.0)
            } else if compact {
                // (Starts at its narrowest, its panels fitted to it: see
                // `theme::narrow`.)
                panel
                    .default_size(RIGHT_DOCK_NARROWEST)
                    .min_size(RIGHT_DOCK_NARROWEST)
                    .max_size(460.0)
            } else {
                // (The stitch types in one row, those that don't fit
                // under its "…"; wider, there's room for them all and for
                // the Transform panel's rows side by side.)
                panel
                    .default_size(RIGHT_DOCK_START)
                    .min_size(RIGHT_DOCK_NARROWEST)
                    .max_size(460.0)
            };
            // A wider band to take hold of the edge in (a finger's, on a
            // touch screen) than egui's few points; the contents keep theirs.
            let grab = ui.style().interaction.resize_grab_radius_side;
            ui.style_mut().interaction.resize_grab_radius_side =
                crate::dock::grab_radius(&ctx, grab);
            let shown = panel
                .frame(egui::Frame::new().fill(pal.dock))
                .show(ui, |ui| {
                    ui.style_mut().interaction.resize_grab_radius_side = grab;
                    // The dock is as wide as it's been made, and what's in it
                    // is laid out in that width. (Not left to widen it: egui
                    // keeps a panel as wide as its contents have ever been,
                    // so a wider row, shown once, would widen it for good.)
                    let rect = ui.max_rect();
                    let mut inner =
                        ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(*ui.layout()));
                    inner.set_clip_rect(rect.intersect(ui.clip_rect()));
                    self.dock_column(&mut inner, side);
                    ui.advance_cursor_after_rect(rect);
                });
            ui.style_mut().interaction.resize_grab_radius_side = grab;
            if resizable {
                let r = shown.response.rect;
                let edge = if side == Place::Left {
                    r.right()
                } else {
                    r.left()
                };
                // (egui's id for the panel's resize handle.)
                let handle = ui.scope_id().with(id).with("__resize");
                grabbers.push((edge, r.y_range(), handle));
            }
        }
        crate::profile::mark("chrome+docks");
        // The open documents' tabs, over the canvas between the docks.
        egui::Panel::top("doc-tabs")
            .exact_size(crate::tabs::STRIP_H)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(pal.dock))
            .show(ui, |ui| self.doc_tabs(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            self.convert_area = Some(ui.available_rect_before_wrap());
            if self.review.showing.is_some() {
                self.review_canvas(ui);
            } else if self.teach.beside() {
                self.teach_canvas(ui);
            } else if self.convert_side() {
                self.convert_side_canvas(ui);
            } else {
                self.canvas(ui);
                self.convert_canvas_marks(ui);
            }
        });
        for (x, ys, handle) in grabbers {
            crate::dock::paint_grabber(ui, x, ys, handle);
        }
        crate::profile::mark("canvas");
        self.floating_panels(&ctx);
        self.torn_toolbars(&ctx);
        self.panel_drag(&ctx);
        if self.lettering.explorer.is_none() {
            self.text_window(&ctx);
            self.typing_box(&ctx, self.ws.canvas_rect);
        }
        self.font_explorer_window(&ctx);
        self.note_editor(&ctx);
        self.annotation_bar(&ctx);
        self.convert_tick(&ctx);
        self.convert_overlays(&ctx);
        crate::profile::mark("typing_box");
        self.offset_window(&ctx);
        self.corner_window(&ctx);
        self.simplify_window(&ctx);
        self.convert_window(&ctx);
        self.recolor_window(&ctx);
        self.distort_window(&ctx);
        self.design_window(&ctx);
        self.names_window(&ctx);
        self.sizes_window(&ctx);
        self.test_region_window(&ctx);
        self.machine_window(&ctx);
        self.rehearsal_window(&ctx);
        self.cleanup_window(&ctx);
        self.merge_error_window(&ctx);
        self.swatch_window(&ctx);
        self.share_window(&ctx);
        self.library_window(&ctx);
        self.wlan_window(&ctx);
        self.shape_window(&ctx);
        self.guide_window(&ctx);
        self.pattern_window(&ctx);
        self.rotate_window(&ctx);
        self.trace_window(&ctx);
        self.template_window(&ctx);
        self.close_prompt(&ctx);
        self.outside_prompt(&ctx);
        self.quit_prompt(&ctx);
        self.export_prompt(&ctx);
        self.settings_window(&ctx);
        self.keys_window(&ctx);
        if crate::platform::UPDATES {
            self.update_tick(&ctx);
        }
        self.update_window(&ctx);
        self.crash_window(&ctx);
        self.about_window(&ctx);
        self.support_window(&ctx);
        self.font_warning_window(&ctx);
        // A lesson, over all of it: the teacher's next move, then its
        // bar, pointer and notes.
        self.teach_tick(&ctx);
        self.teach.options_rect = None;
        self.teach_overlay(&ctx);

        // (Not on every frame of dragging a panel or a divider: when it's let go.)
        if self.dock != self.dock_saved && !ctx.input(|i| i.pointer.any_down()) {
            self.dock.save();
            self.dock_saved = self.dock.clone();
        }

        // Coalesce a slider drag (or any burst of edits) into one undo step.
        // Structural edits (delete, move, paste…) push their own undo step and
        // update `stable`; only in-place edits are coalesced here. (Not a
        // dialog's preview: that isn't an edit until it's kept.)
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let previewing = self.previewing();
        self.ed.join_burst = crate::theme::reset_joins(&ctx);
        if !pointer_down {
            self.keep_around();
        }
        let (edited, differs_stable) = self.ws.finish_in_place(
            &mut self.ed,
            &mut self.snap_memo,
            pointer_down,
            previewing,
            self.review.annotating,
        );
        if edited {
            ctx.request_repaint();
        }
        self.keep_session(&ctx);
        // Pinning comments ends with another tool or an edit of one's own.
        // (Settings changed in place don't make a new revision: those are
        // told by what the last undo step left.)
        let edited = edited || (self.review.annotating && differs_stable);
        self.watch_annotating(edited);
        // And what it asked of the window this frame is done by its end,
        // however it was asked.
        self.after_ws();
        self.apply_ws_cursor(&ctx);
        crate::profile::mark("undo+session");
        crate::profile::end();
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = if self.ed.doc.name.is_empty() {
            tr("untitled")
        } else {
            &self.ed.doc.name
        };
        let title = format!("{}{} — ZigZag", if self.ed.modified { "• " } else { "" }, name);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// A modal window that takes no other commands while it's up: a
    /// question, a dialog, or Export Names. (Like the native menu,
    /// which is shut behind them too. Print Template isn't one: it's a
    /// window beside the design, and follows what's done to it.)
    fn modal_open(&self) -> bool {
        self.asking()
            || self.pattern_editor.is_some()
            || self.previewing()
            || self.asks_values()
            || self.test_region.is_some()
            || self.names_window.is_some()
            || self.sizes_window.is_some()
            || self.lettering.explorer.is_some()
            || self.guide_window_open()
    }

    /// A dialog that asks for values and then does something with them.
    pub(crate) fn asks_values(&self) -> bool {
        self.layout.offset_dialog.is_some()
            || self.layout.cleanup_dialog.is_some()
            || self.layout.merge_error.is_some()
            || self.layout.swatch_dialog.is_some()
            || self.ws.shapes.dialog.is_some()
            || self.lettering.new.is_some()
    }

    /// Whether the app's keys are held back: a modal window is up, one of
    /// those above or any other (egui knows of it once it's been drawn).
    pub(crate) fn keys_held(&self, ctx: &egui::Context) -> bool {
        self.modal_open() || ctx.memory(|m| m.top_modal_layer().is_some())
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // (Set again below only if the keys get as far as the canvas's.)
        self.step_key = None;
        if self.keys_dialog_takes_keys(ctx) {
            return;
        }
        // A question takes no keys but its own, and Quit's.
        if self.asking() {
            self.quit_shortcut(ctx);
            return;
        }
        // (While the picker searches, Escape is its search field's: it
        // clears what's typed, then puts the palette's chooser back.)
        if ((self.picker.is_some() && !self.palettes.searching)
            || self.layout.offset_dialog.is_some()
            || self.previewing()
            || self.layout.cleanup_dialog.is_some()
            || self.ws.shapes.dialog.is_some()
            || self.trace.is_some()
            || self.template.is_some()
            || (self.dock_ui.flyout.is_some() && self.renaming.is_none()))
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            if self.trace.as_mut().is_some_and(crate::trace_ui::TraceUi::cancel_crop) {
                return;
            }
            self.close_picker();
            self.layout.offset_dialog = None;
            // Cancel any preview.
            self.cancel_previews();
            self.layout.cleanup_dialog = None;
            self.ws.shapes.dialog = None;
            if self.trace.take().is_some() {
                self.ws.status = tr("Trace canceled.").into();
            }
            self.template = None;
            self.dock_ui.flyout = None;
            return;
        }
        // A modal dialog takes no other commands, but for Quit.
        if self.keys_held(ctx) || self.library.open {
            self.quit_shortcut(ctx);
            return;
        }
        // Typing with the Type tool: every key is text (Escape ends it in
        // the typing box).
        if self.lettering.typing.is_some() {
            return;
        }
        // Reviewing an agent's work: its own keys (and while something
        // covers the canvas, nothing else).
        if self.review_keys(ctx) {
            return;
        }
        if self.dismiss_find_stitch(ctx) {
            return;
        }
        // (Not while the thread picker searches: Escape is its search's.)
        let searching = self.picker.is_some() && self.palettes.searching;
        // Cancel an active canvas drag/gesture before tool-specific keys or deselect.
        if !crate::stitch_bar::typing(ctx)
            && !searching
            && ctx.input(|i| i.key_pressed(Key::Escape))
        {
            // Let the open window or menu take Escape on its own.
            if ctx.memory(|m| m.top_modal_layer().is_some()) || egui::Popup::is_any_open(ctx) {
                return;
            }
            self.tell_ws();
            if self.cancel_gradient_drag(ctx) || self.ws.cancel_active_gesture(&mut self.ed) {
                self.after_ws();
                if self.ed.dirty {
                    self.replan_soon();
                }
                return;
            }
            // With no gesture to cancel, leave the preview before a tool
            // can finish a path, clear picked points or exit stitch editing.
            if self.stop_play() {
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
                return;
            }
        }
        if self.satin_guide_keys(ctx) || self.pen_keys(ctx)
            || self.curvature_keys(ctx)
            || self.column_keys(ctx)
            || self.lasso_keys(ctx)
            || self.build_keys(ctx)
            || self.direct_keys(ctx)
            || self.shape_keys(ctx)
            || self.rotate_keys(ctx)
        {
            return;
        }
        self.action_shortcuts(ctx);
        self.layout_shortcuts(ctx);
        if !crate::stitch_bar::typing(ctx) && !searching && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.exit_stitch_edit() {
                return;
            }
            if self.ws.tool == Tool::Select && self.exit_group() {
                return;
            }
            self.set_selection(&[]);
            self.set_tool(Tool::Select);
            self.ws.view_tools.measure = None;
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        if self.playing {
            self.playing = false;
        } else {
            // (From the Shapes view, it's of the design as it is now.)
            self.hurry_plan();
            let total = self.ed.design.stitch_count();
            if self.player.is_none_or(|p| p >= total) {
                self.player = Some(0);
            }
            self.playing = true;
        }
    }

    /// Leave a playing or paused preview. The next Play starts at stitch one.
    pub(crate) fn stop_play(&mut self) -> bool {
        if !self.playing && self.player.is_none() {
            return false;
        }
        self.playing = false;
        self.player = None;
        self.player_acc = 0.0;
        true
    }

    fn tick_player(&mut self, ctx: &egui::Context) {
        // A step button or arrow held: a stitch at a time.
        let held = self.step_button.take().or(self.step_key.take());
        self.hold_step(ctx, held);
        if !self.playing {
            return;
        }
        let total = self.ed.design.stitch_count();
        let per_second = self.speed * self.spm() as f32 / 60.0;
        self.player_acc += per_second * ctx.input(|i| i.stable_dt).min(0.1);
        let step = self.player_acc.floor() as usize;
        self.player_acc -= step as f32;
        let p = (self.player.unwrap_or(0) + step).min(total);
        // (At the end it's the whole design again, not a stitch count that
        // the next edit's stitches would be past.)
        self.player = (p < total).then_some(p);
        if p >= total {
            self.playing = false;
        }
        ctx.request_repaint();
    }
}

/// The sewing-order labels drawn so far, by the squares of a grid they
/// touch, so each new one is only compared with those near it.
#[derive(Default)]
struct PlacedLabels(std::collections::HashMap<(i32, i32), Vec<Rect>>);

impl PlacedLabels {
    fn squares(r: Rect) -> impl Iterator<Item = (i32, i32)> {
        let at = |v: f32| (v / 32.0).floor() as i32;
        let (x, y) = (at(r.min.x)..=at(r.max.x), at(r.min.y)..=at(r.max.y));
        x.flat_map(move |x| y.clone().map(move |y| (x, y)))
    }

    fn covers(&self, r: Rect) -> bool {
        Self::squares(r).any(|s| self.0.get(&s).is_some_and(|rs| rs.iter().any(|q| q.intersects(r))))
    }

    fn add(&mut self, r: Rect) {
        for s in Self::squares(r) {
            self.0.entry(s).or_default().push(r);
        }
    }
}

#[cfg(test)]
mod placed_label_tests {
    use super::*;

    #[test]
    fn the_grid_sees_every_label_a_full_look_would() {
        let mut placed = PlacedLabels::default();
        let mut all: Vec<Rect> = Vec::new();
        let mut at = 7u32;
        let mut next = |most: u32| {
            at = at.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (at >> 16) % most
        };
        let mut hits = 0;
        for _ in 0..400 {
            let min = egui::pos2(next(900) as f32 - 100.0, next(700) as f32 - 100.0);
            let r = Rect::from_min_size(min, egui::vec2(14.0 + next(30) as f32, 14.0));
            let full = all.iter().any(|o| o.intersects(r));
            assert_eq!(placed.covers(r), full, "{r:?}");
            hits += usize::from(full);
            placed.add(r);
            all.push(r);
        }
        assert!(hits > 50 && hits < 380, "{hits}: some of each");
    }
}

// ---------------------------------------------------------------- canvas

impl Studio {
    /// Send with the selected machine's connection or save its transfer file.
    pub fn send_action(&mut self) {
        use crate::machines::SendTarget;
        match self.send_target() {
            Some(SendTarget::Skitch) => self.toggle_machine_window(),
            Some(SendTarget::Transfer) => self.toggle_wlan_window(),
            Some(SendTarget::MyPatterns(_)) => self.toggle_rehearsal(),
            Some(SendTarget::PesToUsb | SendTarget::PesToApp) => self.export_dialog("pes"),
            None => {}
        }
    }

    /// The object a click at `p` picks (see `Editor::pick`).
    pub(crate) fn pick(&self, p: P, tol: f64) -> Option<usize> {
        self.ed.pick(p, tol)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn shape_of(&self, i: usize) -> usize {
        self.ed.shape_of(i)
    }

    pub(crate) fn free(&self, i: usize) -> bool {
        self.ed.free(i)
    }

    /// The gaps Connect sews across in the open, lit up while its bar is
    /// in hand: these are the stitches that will show.
    /// The way the thread is sewn to a selected object from the one before
    /// it, shown on the canvas: a connection is its object's, there to see
    /// and to reshape only while that object is selected. With the path
    /// tools (Direct Selection, the Pen's group) it's a path among the
    /// object's own, edited as they are (see `path_edit`), and drawn with
    /// them; with the Selection tool it shows as it goes (the one object
    /// selected's, or of several, the routes kept with them), and a
    /// double-click on it takes up Direct Selection.
    fn show_routes(&mut self, ui: &egui::Ui, painter: &egui::Painter, rect: Rect) {
        self.ws.route_active = None;
        self.ws.route_hover = None;
        // (Nor in the Shapes view: it's the shapes alone, with no way the
        // thread goes among them.)
        if self.review.annotating || self.shows_shapes() {
            return;
        }
        // (With View › Editable Connections off they're drawn and no
        // more: nothing of them lights up or is taken hold of, with the
        // path tools either, which then leave the connection out of the
        // path they edit.)
        let editable = self.prefs.edit_connections;
        let looked_at = !editable && self.line_tools() && !self.ws.path_edit.lines_away;
        let [r, g, b] = crate::tools::ROUTE_RGB;
        let green = Color32::from_rgb(r, g, b);
        let edge = Color32::from_rgba_unmultiplied(0, 0, 0, 150);
        let mut shown = Vec::new();
        if let Some(uid) = self.edited_route() {
            shown.push(uid);
            if self.ws.borrowed.is_none() {
                self.ws.route_taken = self.ws.route_taken.filter(|&t| t == uid);
            }
        } else if self.ws.tool == Tool::Select || looked_at {
            // The routes kept with the objects selected; and, of one
            // object alone, the planner's connection once it's been
            // clicked. Of one alone, with the points it turns at: they're
            // dragged where they are, and so is a stretch of it, for a
            // new one.
            let sel = self.sel_indices();
            let taken = match sel[..] {
                [i] if editable => {
                    self.ws.route_taken.filter(|&uid| self.ed.doc.shapes.get(i).is_some_and(|s| s.uid == uid))
                }
                _ => None,
            };
            // (A path tool shows the one object's connection whichever
            // it is, as it does when it edits it.)
            let whichever = looked_at && sel.len() == 1;
            self.ws.route_taken = taken;
            for &i in &sel {
                let Some(s) = self.ed.doc.shapes.get(i) else { continue };
                if s.params.via.is_none() && taken != Some(s.uid) && !whichever {
                    continue;
                }
                let uid = s.uid;
                let Some(path) = self.route_of(i) else { continue };
                let last = path.anchors.len().saturating_sub(1);
                let turns: Vec<Pos2> = path
                    .anchors
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k > 0 && *k < last)
                    .map(|(_, a)| self.ws.view.to_screen(rect, a.p))
                    .collect();
                for (line, _) in zigzag::svg::flatten_bez(&vec![path.clone()]) {
                    let pts: Vec<Pos2> = line.iter().map(|&q| self.ws.view.to_screen(rect, q)).collect();
                    draw_route(painter, &pts);
                }
                // The middle of each straight stretch, to pull a new turn
                // out of (where there's room between its ends).
                if sel.len() == 1 && editable && self.ws.drag.is_none() && self.ws.path_edit.drag.is_none() {
                    for (a, m) in crate::path_edit::route_middles(&path) {
                        let ends = (path.anchors[a].p, path.anchors[(a + 1) % path.anchors.len()].p);
                        let (e0, e1) = (self.ws.view.to_screen(rect, ends.0), self.ws.view.to_screen(rect, ends.1));
                        if crate::path_edit::middle_has_room(e0, e1) {
                            let mut o = zigzag::editor::overlay::Overlay::default();
                            crate::path_edit::draw_route_middle(&mut o, self.ws.view.to_screen(rect, m));
                            crate::canvas::paint_overlay(painter, o);
                        }
                    }
                }
                for (k, at) in turns.into_iter().enumerate().filter(|_| sel.len() == 1 && editable) {
                    painter.circle_filled(at, 4.5, edge);
                    painter.circle_filled(at, 3.5, green);
                    // (Named for assistive tools. The pointer is the
                    // canvas's: these take none of it.)
                    ui.interact(
                        Rect::from_center_size(at, Vec2::splat(14.0)),
                        ui.make_persistent_id(("route-point", uid, k)),
                        Sense::hover(),
                    )
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            tr!("Thread route point {n}", n = k + 1),
                        )
                    });
                }
                shown.push(uid);
            }
        }
        if let [uid] = shown[..] {
            self.ws.route_active = Some(uid);
        }
        // One under the pointer (not one shown already) lights up: a
        // click selects the object it leads to.
        // (Not while an object's stitches are edited: nothing else is
        // there to pick up.)
        let picking = matches!(self.ws.tool, Tool::Select | Tool::Direct)
            && self.ws.view_tools.stitch_edit.is_none()
            && !self.ws.path_edit.lines_away
            && self.ws.borrowed.is_none()
            && self.ws.drag.is_none()
            && self.ws.path_edit.drag.is_none();
        let ctx = painter.ctx().clone();
        if picking
            && let Some(at) = ctx.pointer_hover_pos().filter(|p| rect.contains(*p))
            && ctx.layer_id_at(at).is_none_or(|l| l == painter.layer_id())
            && let Some(c) = self.connector_under(rect, at)
            && !shown.contains(&c.uid)
        {
            self.ws.route_hover = Some(c.uid);
            let pts: Vec<Pos2> = c.way.iter().map(|&q| self.ws.view.to_screen(rect, q)).collect();
            painter.add(egui::Shape::line(pts.clone(), egui::Stroke::new(4.0, edge)));
            painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, green)));
            ui.interact(
                Rect::from_center_size(at, Vec2::splat(16.0)),
                ui.make_persistent_id("route-connector"),
                Sense::hover(),
            )
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Reshape this connection"))
            });
        }
    }

    /// Let go of the connection shown. (Its objects are known by their
    /// uids, which another document has too.)
    pub(crate) fn let_go_of_route(&mut self) {
        self.ws.route_active = None;
        self.ws.route_hover = None;
        self.ws.route_taken = None;
        self.ws.route_ends = None;
        self.ws.route_last.set(None);
    }

    /// Which objects the connection lit on the canvas goes between, for
    /// the lists. While a plan is behind the document, as they were.
    fn light_route_ends(&mut self) {
        match self.ws.route_active {
            None => self.ws.route_ends = None,
            Some(uid) if self.plan_is_current() => {
                let ways = self.connections();
                self.ws.route_ends = ways.iter().find(|c| c.uid == uid).map(|c| (c.from, uid));
            }
            Some(_) => {}
        }
    }

    pub(crate) fn connections(&self) -> std::sync::Arc<[Connection]> {
        self.ed.connections()
    }

    fn draw_bridges(&mut self, painter: &egui::Painter, rect: Rect) {
        let Some(until) = self.bridges_peek else {
            return;
        };
        let now = Instant::now();
        if now >= until {
            self.bridges_peek = None;
            return;
        }
        painter.ctx().request_repaint_after(until - now);
        let p = crate::theme::pal(painter.ctx());
        // Over any thread color: a dark edge, then the highlight.
        let edge = Color32::from_rgba_unmultiplied(0, 0, 0, 170);
        // (What shows, in the warning's color; what blends in, the accent.)
        let all = self
            .ed.design
            .bridges
            .iter()
            .map(|&(a, b)| (vec![a, b], p.warning))
            .chain(self.ed.design.blends.iter().map(|g| (g.clone(), p.accent)));
        for (way, color) in all {
            let pts: Vec<Pos2> = way.iter().map(|&q| self.ws.view.to_screen(rect, q)).collect();
            let Some((&a, &b)) = pts.first().zip(pts.last()) else {
                continue;
            };
            painter.add(egui::Shape::line(pts.clone(), egui::Stroke::new(5.0, edge)));
            painter.add(egui::Shape::line(pts, egui::Stroke::new(2.5, color)));
            for q in [a, b] {
                painter.circle_filled(q, 4.5, edge);
                painter.circle_filled(q, 3.0, color);
            }
        }
    }

    /// Dim everything outside the entered group.
    fn draw_isolation(&self, painter: &egui::Painter, rect: Rect) {
        let Some(g) = self.scope() else {
            return;
        };
        let members = self.group_members(g);
        let mut b = Bounds::empty();
        for &i in &members {
            let sb = shape_bounds(&self.ed.doc.shapes[i]);
            if !sb.is_empty() {
                b.add(sb.min);
                b.add(sb.max);
            }
        }
        if b.is_empty() {
            return;
        }
        let a = self.ws.view.to_screen(rect, b.min);
        let z = self.ws.view.to_screen(rect, b.max);
        let spot = Rect::from_two_pos(a, z).expand(10.0);
        let desk = crate::theme::pal(painter.ctx()).desk;
        let wash = Color32::from_rgba_unmultiplied(desk.r(), desk.g(), desk.b(), 185);
        for r in [
            Rect::from_min_max(rect.min, egui::pos2(rect.max.x, spot.min.y)),
            Rect::from_min_max(egui::pos2(rect.min.x, spot.max.y), rect.max),
            Rect::from_min_max(
                egui::pos2(rect.min.x, spot.min.y),
                egui::pos2(spot.min.x, spot.max.y),
            ),
            Rect::from_min_max(
                egui::pos2(spot.max.x, spot.min.y),
                egui::pos2(rect.max.x, spot.max.y),
            ),
        ] {
            let r = r.intersect(rect);
            if r.is_positive() {
                painter.rect_filled(r, 0.0, wash);
            }
        }
        painter.rect_stroke(
            spot,
            4.0,
            Stroke::new(1.0, Color32::from_gray(128).gamma_multiply(0.6)),
            egui::StrokeKind::Outside,
        );
    }

    /// The breadcrumb shown while inside a group: Document › flower › petals.
    fn isolation_bar(&mut self, ctx: &egui::Context, id: egui::Id, rect: Rect) {
        // (An object's stitches being edited: its own bar, the groups
        // it's in among its crumbs.)
        if self.stitch_edit_bar(ctx, id, rect) {
            return;
        }
        if self.ed.isolated.is_empty() {
            self.pattern_bar(ctx, rect);
            return;
        }
        let mut go_to: Option<usize> = None;
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(rect.left_top() + Vec2::new(12.0, 10.0))
            .constrain_to(rect)
            .show(ctx, |ui| {
                ui.set_max_width(crate::theme::canvas_bar_width(rect));
                let p = crate::theme::pal_ui(ui);
                egui::Frame::new()
                    .fill(p.toolbar)
                    .stroke(Stroke::new(1.0, p.separator))
                    .corner_radius(7.0)
                    .inner_margin(egui::Margin::symmetric(
                        crate::theme::space::S as i8,
                        crate::theme::space::XS as i8,
                    ))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = crate::theme::space::XS;
                            if ui
                                .add(egui::Button::new(tr("Exit Group")).small())
                                .on_hover_text(tr("Leave this group (Esc)"))
                                .clicked()
                            {
                                go_to = Some(self.ed.isolated.len() - 1);
                            }
                            ui.add_space(crate::theme::space::XS);
                            let n = self.ed.isolated.len();
                            let crumbs: Vec<String> = std::iter::once(tr("Document").to_string())
                                .chain(self.ed.isolated.iter().map(|g| self.group_label(g)))
                                .collect();
                            for (k, name) in crumbs.iter().enumerate() {
                                if k > 0 {
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                                    crate::icons::paint(
                                        ui.painter(),
                                        r,
                                        crate::icons::Icon::ChevronRight,
                                        p.tertiary,
                                    );
                                }
                                let last = k == n;
                                let text = egui::RichText::new(name).size(12.0).color(if last {
                                    p.text
                                } else {
                                    p.secondary
                                });
                                if last {
                                    ui.label(text.strong());
                                } else if ui.add(egui::Button::new(text).frame(false)).clicked() {
                                    go_to = Some(k);
                                }
                            }
                        });
                    });
            });
        if let Some(k) = go_to {
            while self.ed.isolated.len() > k {
                self.exit_group();
            }
        }
    }

    /// Put the floating Agent panel away (its menu's Auto-Hide):
    /// when the canvas is clicked or another tool picked.
    pub(crate) fn auto_hide_agent(&mut self) {
        use crate::dock::{PanelId, Place};
        let p = PanelId::Agent;
        if self.dock.agent_auto_hide
            && self.dock.place_of(p) == Place::Float
            && self.dock.visible(p)
            && !matches!(self.agent.setup.step, crate::agent_setup::Step::SigningIn(_))
        {
            self.dock.toggle(p);
        }
    }

    pub(crate) fn canvas(&mut self, ui: &mut egui::Ui) {
        let (mut resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        // (Two fingers on a touch screen move the view, and the tools see
        // none of it.)
        self.touch_navigate(ui.ctx(), &mut resp);
        // What the tools go by: the pointer on the canvas this frame.
        let mut input = crate::canvas_input::read(&resp, ui.ctx());
        // (The stitch-out bar, clicked, has the arrows alone: Space still
        // pans and plays.)
        input.keyboard_taken = crate::stitch_bar::typing(ui.ctx());
        let outer = resp.rect;
        let rect = self.ruler_canvas(outer);
        input.rect = rect;
        // The gradient's line takes the pointer where it is (once the
        // canvas has been laid out).
        let on_line = self.ws.canvas_rect == rect && self.gradient_line_input(ui);
        let line_pointer = input.hover.or(input.interact).filter(|_| on_line);
        if on_line {
            input.buttons = Default::default();
            (input.drag_started, input.dragged, input.drag_stopped) = (false, false, false);
            (input.hovered, input.hover, input.at, input.down_on) = (false, None, None, false);
        }
        let ruler_pointer = input.hover.or(input.interact);
        self.ruler_input(&resp, &mut input, rect);
        let outer_painter = painter;
        let painter = outer_painter.with_clip_rect(rect);
        // How things look, for what the tools draw; and no hint till one
        // asks for it.
        self.ws.look = canvas::look(ui.ctx());
        self.ws.take_hint();
        // Working on the canvas puts a floating Agent panel away, if that's
        // asked for (not while pinning notes for it).
        if !self.review.annotating && (input.clicked() || input.drag_started()) {
            self.auto_hide_agent();
        }
        // Pinning notes: clicks and drags are for that, not the tools
        // (this sits over the canvas, so the tools' response sees none).
        let notes = self.review.annotating.then(|| {
            let r = ui.interact(
                rect,
                ui.make_persistent_id("pin-notes"),
                Sense::click_and_drag(),
            );
            crate::canvas_input::read(&r, ui.ctx())
        });
        let pointer = input
            .hover_pos()
            .or_else(|| notes.as_ref().and_then(|n| n.hover_pos()))
            .or(line_pointer);
        // (The panels beside the canvas find their widths over the first
        // frame or two: a fit made before then is made again.)
        let settled = self.ws.canvas_rect == rect;
        self.ws.canvas_rect = rect;
        let ctx = ui.ctx().clone();
        let pal = crate::theme::pal(&ctx);
        painter.rect_filled(rect, 0.0, pal.desk);

        let (hw, hh) = self.hoop_dims();
        if self.fit_pending && rect.width() > 10.0 {
            let mut b = self.design_bounds();
            // (Not planned yet, its first plan still with the worker: fitted
            // to the artwork, which is where its stitches will be.)
            if b.is_empty() && !self.ed.doc.shapes.is_empty() {
                let all: Vec<usize> = (0..self.ed.doc.shapes.len()).collect();
                b = self.art_bounds(&all);
            }
            // (A lesson's video of a shape of its own shows only some of
            // the canvas: the design is fitted to that.)
            let zone = self.teach.film_zone(ctx.content_rect(), rect);
            let into = zone.unwrap_or(rect);
            if b.is_empty() {
                // (A pattern still to be drawn: room for one repeat, a few
                // centimetres at most.)
                let (w, h) = if self.is_pattern_tab() { (40.0, 40.0) } else { (hw, hh) };
                self.ws.view.fit(into, P::default(), w, h);
            } else {
                // Show the whole design and the hoop's frame around its
                // sewing field, so where the design sits in the hoop is seen.
                let rim = 2.0 * (zigzag::hoop::FRAME_MM + zigzag::hoop::WALL_MM);
                let x0 = (b.min.x / 10.0).min(-(hw + rim) / 2.0);
                let x1 = (b.max.x / 10.0).max((hw + rim) / 2.0);
                let y0 = (b.min.y / 10.0).min(-(hh + rim) / 2.0);
                let y1 = (b.max.y / 10.0).max((hh + rim) / 2.0);
                self.ws.view.fit(
                    into,
                    P::new((x0 + x1) * 5.0, (y0 + y1) * 5.0),
                    (x1 - x0).max(20.0),
                    (y1 - y0).max(20.0),
                );
            }
            if let Some(zone) = zone {
                let d = zone.center() - rect.center();
                self.ws.view.center = self.ws.view.center - P::new(d.x as f64, d.y as f64) * (10.0 / self.ws.view.scale as f64);
            }
            // (Closer in, for a script's screenshots: ZIGZAG_CAPTURE_ZOOM.)
            if self.capture.is_some()
                && let Some(z) = std::env::var("ZIGZAG_CAPTURE_ZOOM")
                    .ok()
                    .and_then(|v| v.parse::<f32>().ok())
            {
                self.ws.view.scale *= z;
            }
            self.fit_pending = !settled;
            if !settled {
                ctx.request_repaint();
            }
        }

        // Zoom: a mouse's wheel, a pinch, or ⌘ and a scroll. Pan: a
        // trackpad's two-finger scroll (as in Illustrator), the Hand tool,
        // Space and a drag, or a middle or right drag. (Dragging the
        // Selection tool over empty canvas is its selection box.)
        if let Some(hover) = pointer {
            if let Some(wheel) = input.wheel {
                self.wheel = wheel;
            }
            let (scroll, zoom) = (input.scroll, input.zoom);
            let factor = if self.wheel {
                zoom * (scroll.y * 0.0015).exp()
            } else {
                zoom
            };
            if (factor - 1.0).abs() > 1e-4 {
                self.ws.view.zoom_at(rect, hover, factor);
            }
            if !self.wheel && scroll != Vec2::ZERO {
                self.ws.view.center = self.ws.view.center
                    - P::new(scroll.x as f64, scroll.y as f64) * (10.0 / self.ws.view.scale as f64);
            }
        }
        let tol = 6.0 * 10.0 / self.ws.view.scale as f64;
        crate::profile::mark("c:pick");
        let (shift, alt) = (input.mods.shift, input.mods.alt);

        // Space: hold and drag to pan (any tool); tap to play the stitch-out.
        // (Nor while text is being typed on the canvas: there Space is a
        // space, and it neither pans nor plays.)
        let typing = input.keyboard_taken || self.lettering.typing.is_some();
        let space_down = !typing && input.space_held && self.keys_dialog.is_none();
        // (Not while the pen is placing a point: there Space moves the point.)
        if space_down
            && self.ws.space_pan.is_none()
            && self.ws.drag.is_none()
            && self.ws.path_edit.drag.is_none()
            && self.ws.view_tools.pen_press.is_none()
        {
            self.ws.space_pan = Some(false);
        }
        if !space_down {
            if !typing
                && self.ws.space_pan == Some(false)
                && !self.prefs.shortcuts.contains_key("PlayPause")
                && self.action_enabled(crate::commands::Action::PlayPause)
            {
                self.toggle_play();
            }
            self.ws.space_pan = None;
        }
        let space = self.ws.space_pan.is_some();
        if space {
            ctx.set_cursor_icon(if input.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
            if input.dragged_by(Button::Primary) {
                self.ws.space_pan = Some(true);
            }
        }

        let tools_overlay = self.canvas_tools(&ctx, &input, rect, tol, shift, alt, space);
        if self.ws.tool == Tool::Gradient && !space {
            self.gradient_tool(&ctx, &input, rect, tol);
        }

        // (Not when the right-click is the Satin Column tool's: a curve
        // point, or the end of the column.)
        if !self.column_right_click() {
            resp.context_menu(|ui| {
                ui.set_min_width(240.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                if self.stitch_edit_index().is_some() {
                    self.stitch_point_menu(ui);
                } else if self.satin_guide_context_menu(ui) {
                } else if self.has_selection() {
                    self.object_menu_items(ui, None);
                } else {
                    use crate::commands::Action as A;
                    use crate::flyout::RowIcon;
                    use crate::icons::Icon;
                    for (a, label, icon) in [
                        (A::Paste, tr("Paste"), RowIcon::None),
                        (A::SelectAll, tr("Select All"), RowIcon::Icon(Icon::Select)),
                        (A::AddText, tr("Add Text…"), RowIcon::Icon(Icon::Text)),
                        (A::Place, tr("Import…"), RowIcon::Icon(Icon::Plus)),
                        (A::ZoomFit, tr("Zoom to Fit"), RowIcon::Icon(Icon::ZoomFit)),
                    ] {
                        self.action_row(ui, a, label, icon);
                    }
                }
            });
        }

        crate::profile::mark("c:tools");
        // Draw.
        let over = self.design_over_hoop();
        canvas::draw_hoop(
            &painter,
            rect,
            &self.ws.view,
            self.ed.doc.settings.hoop(),
            &self.hoop_label_shown(),
            over,
            crate::cloth_view::Ground::of(&self.ed.doc.settings),
        );
        if self.ws.view_tools.grid {
            crate::view_tools::draw_grid(&painter, rect, &self.ws.view);
        }
        self.paint_images(&painter, rect);
        let opts = DrawOptions {
            show_jumps: self.prefs.show_jumps && self.ws.drag.is_none() && !self.ed.plan_cut,
            limit: self.player.unwrap_or(usize::MAX),
            thread_mm: self.prefs.preview_thread_mm as f32,
            view: self.ws.view_tools.stitch_view.of_stitches(),
            background: self.ed.doc.settings.cloth,
            hidden: self.hidden_text(),
            // (Text being typed needs nothing special: its block's mesh is
            // keyed by its stitches, so a keystroke re-tessellates just
            // that block, once, and the frames between keystrokes reuse it.)
            moving: self.moving_blocks(),
            copy: self.ws.drag.as_ref().is_some_and(|d| d.copy),
            faded: false,
        };
        // While the Skitch sews: the design as sent, faded, and what's
        // sewn so far over it.
        let sewing = self.sewing_view();
        let needle = if let Some((sent, sewn)) = &sewing {
            let d = &sent.design;
            let generation = self
                .machine
                .sent
                .as_ref()
                .map(|s| u64::from_le_bytes(s.uuid[..8].try_into().unwrap_or([0; 8])))
                .unwrap_or(0);
            let full = DrawOptions {
                limit: usize::MAX,
                moving: None,
                hidden: None,
                faded: true,
                ..opts.clone()
            };
            self.paint_stitches(&painter, rect, d, &full, 1, generation);
            let sewn_opts = DrawOptions {
                limit: (*sewn).max(1),
                moving: None,
                hidden: None,
                ..opts.clone()
            };
            self.paint_stitches(&painter, rect, d, &sewn_opts, 1, generation)
        } else if self.shows_shapes() {
            self.draw_shapes(&painter, rect);
            None
        } else {
            self.recolor_preview();
            let (plan, generation) = self.canvas_plan();
            if self.player.is_some() {
                // Part way through the stitch-out: what's still to sew
                // stays in sight, faded, so none of the design looks
                // missing, and what's sewn so far is drawn over it.
                let full = DrawOptions {
                    limit: usize::MAX,
                    faded: true,
                    ..opts.clone()
                };
                self.paint_stitches(&painter, rect, plan, &full, 0, generation);
            }
            self.paint_stitches(&painter, rect, plan, &opts, 0, generation)
        };
        crate::profile::mark("c:stitches");
        // What a Sequence row's command place is about, while it's
        // pointed at (or of several, being set for them all): the way the
        // thread goes on (yellow), or where it's cut (a red point).
        let links = std::mem::take(&mut self.dock_ui.link_shown);
        for link in links.into_iter().filter(|_| self.plan_is_current()) {
            let p = crate::theme::pal(painter.ctx());
            let edge = Color32::from_rgba_unmultiplied(0, 0, 0, 170);
            match link {
                crate::dock::Link::Cut(at) => {
                    let q = self.ws.view.to_screen(rect, at);
                    painter.circle_filled(q, 7.0, edge);
                    painter.circle_filled(q, 5.0, p.error);
                }
                crate::dock::Link::Way(way) => {
                    let pts: Vec<Pos2> = way.iter().map(|&q| self.ws.view.to_screen(rect, q)).collect();
                    if let Some((&a, &b)) = pts.first().zip(pts.last()) {
                        painter.add(egui::Shape::line(pts.clone(), egui::Stroke::new(5.0, edge)));
                        painter.add(egui::Shape::line(pts, egui::Stroke::new(2.5, p.warning)));
                        for q in [a, b] {
                            painter.circle_filled(q, 4.5, edge);
                            painter.circle_filled(q, 3.0, p.warning);
                        }
                    }
                }
            }
        }
        if sewing.is_none() && self.plan_is_current() && self.ws.drag.is_none() {
            self.draw_bridges(&painter, rect);
            self.show_routes(ui, &painter, rect);
        }
        self.light_route_ends();
        self.draw_isolation(&painter, rect);
        self.draw_stitch_edit_wash(&painter, rect);
        if self.ws.view_tools.density {
            self.density_map().draw(&painter, rect, &self.ws.view);
        }
        if self.ws.view_tools.order_labels {
            self.draw_order_labels(&painter, rect);
        }
        if self.ws.view_tools.points {
            crate::view_tools::draw_points(&painter, rect, &self.ws.view, &self.ed.design, opts.limit);
        }
        // The selection: what's hovered and selected, the box being dragged
        // out, the drag's size, the selected paths' points, a fill's angle
        // or a satin's rails (`Workspace::draw_selection`).
        {
            self.tell_ws();
            let mut overlay = zigzag::editor::overlay::Overlay::default();
            self.ws.draw_selection(&mut self.ed, &input, &mut overlay, rect, painter.clip_rect());
            canvas::paint_overlay(&painter, overlay);
        }
        canvas::paint_overlay(&painter, tools_overlay);
        crate::profile::mark("c:selected");
        if self.ai() {
            self.draw_agent_work(&painter, rect);
            if let Some(n) = &notes {
                self.annotate_canvas(&ctx, n, &painter, rect);
            }
            self.draw_notes(&painter, rect, pointer);
        }
        {
            self.tell_ws();
            let mut overlay = zigzag::editor::overlay::Overlay::default();
            self.ws.draw_point_editing(&mut self.ed, &mut overlay, rect);
            canvas::paint_overlay(&painter, overlay);
        }
        if matches!(self.ws.tool, Tool::AddAnchor | Tool::DeleteAnchor) {
            let add = (self.ws.tool == Tool::AddAnchor) != input.mods.alt;
            self.hud(
                &painter,
                rect,
                match (self.sel_index().is_some(), add) {
                    (_, true) => {
                        tr("Click a path's outline to add a point · Option deletes points instead")
                    }
                    (_, false) => tr("Click a point to delete it · Option adds points instead"),
                },
            );
        }
        if self.ws.tool == Tool::Anchor {
            self.hud(
                &painter,
                rect,
                if self.sel_index().is_none() {
                    tr("Click a shape to edit its points")
                } else {
                    tr("Click a smooth point for a corner · drag from a point for smooth handles · drag a handle to move it alone, click its end to take it in · drag a curve to bend it")
                },
            );
        }
        if self.ws.tool == Tool::Direct {
            // (Its guides are drawn with the point editing.)
            // Lettering can't be edited point by point: say so (no hint otherwise).
            if self.sel_index().is_some_and(|i| self.ed.doc.traced_path(i)) {
                self.hud(&painter, rect, live_trace_hint());
            } else if self.sel_index().is_some() && !self.has_editable_path() {
                self.hud(
                    &painter,
                    rect,
                    tr("Lettering is edited with its text settings, not point by point."),
                );
            } else if let Some(why) = self.ws.satin_guides_unused(&self.ed) {
                self.hud(&painter, rect, &satin_guides_unused(why));
            }
        }
        if self.ws.view_tools.grid && outer == rect {
            crate::view_tools::draw_grid_labels(&painter, rect, &self.ws.view);
        }
        self.view_tools_canvas(ui, &input, &painter, rect);
        // The hint a tool in the core left for this frame.
        if let Some(hint) = self.ws.take_hint() {
            self.hud(&painter, rect, &hint);
        }
        if std::mem::take(&mut self.ws.repaint) {
            ctx.request_repaint();
        }
        self.draw_path_brackets(&painter, rect);
        self.draw_markers(&painter, rect);
        // A and B follow the path, so either edge can be on top. Use the
        // planner's rails even when the selected shape is an outline only.
        if let Some(side) = self.dock_ui.satin_edge.take()
            && let [i] = self.stitch_subjects()[..]
            && self.ed.doc.shapes[i].params.stitch_style() == Kind::Satin
        {
            let info = self.ws.satin_info(&self.ed, i);
            let accent = crate::theme::pal_ui(ui).accent;
            for (a, b) in &info.rails {
                let edge = if side == Setting::EdgeA { a } else { b };
                let pts: Vec<_> = edge.iter().map(|&p| self.ws.view.to_screen(rect, p)).collect();
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(4., Color32::WHITE)));
                painter.add(egui::Shape::line(pts, Stroke::new(2., accent)));
            }
        }
        self.draw_gradient_line(&ctx, &painter);
        self.draw_issue_spot(&ctx, &painter, rect);
        self.draw_stitch_number(&painter, rect, &input);
        self.draw_rulers(&outer_painter, outer, rect, ruler_pointer);
        self.draw_snap(&painter, rect);
        self.isolation_bar(&ctx, ui.make_persistent_id("isolation-bar"), rect);
        self.task_bar(&ctx, ui.make_persistent_id("task-bar"), rect);
        // (Over a connection lit to be clicked it's the hand, set below.)
        let lit = self.ws.route_hover.is_some() && self.ws.drag.is_none();
        if space || on_line || lit {
            self.ws.take_cursor();
        } else {
            self.paint_cursor(&ctx, &input);
        }
        // The stitch just sewn, while the stitch-out is stepped or played:
        // brighter than the rest, so each step is seen.
        if sewing.is_none()
            && !self.shows_shapes()
            && let Some(p) = self.player.filter(|&p| p > 0)
            && let Some((at, Some(from))) = crate::stitch_bar::needle_point(&self.ed.design, p - 1)
        {
            let (a, b) = (self.ws.view.to_screen(rect, from), self.ws.view.to_screen(rect, at));
            painter.line_segment([a, b], Stroke::new(4.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140)));
            painter.line_segment([a, b], Stroke::new(2.0, Color32::from_rgb(255, 220, 40)));
        }
        if let crate::stitch_bar::FindStitch::Found(at) = self.find_stitch {
            let at = self.ws.view.to_screen(rect, at);
            crate::stitch_bar::crosshair(&painter, at);
            // (None is the last: see `locate_stitch`.)
            let n = self.player.unwrap_or_else(|| self.ed.design.stitch_count());
            crate::stitch_edit::found_tab(&painter, rect, at, n);
        } else if (self.player.is_some() || sewing.is_some())
            && let Some(n) = needle
        {
            painter.circle_stroke(n, 6.0, Stroke::new(2.0, Color32::from_rgb(255, 60, 60)));
            painter.circle_filled(n, 2.0, Color32::from_rgb(255, 60, 60));
        }
        if self.ws.tool == Tool::Angle && self.ws.borrowed.is_none() {
            let unused;
            let msg = if self.ws.selected_satin_guides(&self.ed).is_some() {
                self.show_tool_bar(&ctx, ui.make_persistent_id("satin-guide-options"), rect);
                if let Some(why) = self.ws.satin_guides_unused(&self.ed) {
                    unused = satin_guides_unused(why);
                    unused.as_str()
                } else if self.ws.satin_guides.slice {
                    tr("Drag a purple join to adjust it · Double-click inside or drag edge to edge to add a division")
                } else {
                    tr("Click the satin to add a line · Drag an end to turn it or the middle to move it · Esc to finish")
                }
            } else if self.selected_fill().is_some() {
                tr("Drag across the fill to set its stitch direction · Click the line to add a point, drag a point to bend it · Shift: 15° steps · Esc to finish")
            } else {
                tr("Select a Fill object, then drag to set its stitch direction")
            };
            self.hud(&painter, rect, msg);
        }
        if self.ws.tool == Tool::Gradient {
            let msg = if self.gradient_line_short(&ctx) {
                tr("Zoom in for the gradient's line, or change it in the thread picker")
            } else if self.has_gradient_selected() {
                tr("Click the line to add a color, drag one to move it · Double-click one for its thread · Drag across the fill to aim it · Esc to finish")
            } else {
                tr("Click a Fill object to give it a gradient, or drag across it to aim one")
            };
            self.hud(&painter, rect, msg);
        }
        // (What was under the pointer when the frame began may be gone by
        // now: a tool has cut it up, or joined it to another.)
        if lit {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_text_at_pointer(tr("Click to reshape how the thread gets here"));
        } else if self.ws.drag.is_none()
            && input.hover_pos().is_some_and(|at| self.over_direction_line(rect, at))
        {
            resp.on_hover_text_at_pointer(tr("Double-click to edit the stitch direction"));
        } else if let Some(i) = self.ws.hovered
            && let Some(shape) = self.ed.doc.shapes.get(i)
            && self.ws.angle_drag.is_none()
            && self.ws.drag.is_none()
        {
            resp.on_hover_text_at_pointer(format!(
                "{} · {}",
                self.ed.names.get(i).cloned().unwrap_or_default(),
                kind_name(zigzag::editor::objects::shown_kind(shape))
            ));
        }
        // Place the hint after the tool bars, including Satin Guides.
        if sewing.is_none() && self.player.is_some() {
            self.exit_preview_label(&painter, rect);
        }
    }

}

/// A connection on the canvas: the way the thread goes, dashed in the
/// routes' green over a dark edge (it lies over any thread colour), with
/// a dot at each end, where the thread leaves one object and begins the
/// next.
pub(crate) fn draw_route(painter: &egui::Painter, pts: &[Pos2]) {
    let mut o = zigzag::editor::overlay::Overlay::default();
    zigzag::editor::draw::draw_route(&mut o, pts);
    crate::canvas::paint_overlay(painter, o);
}

pub(crate) use zigzag::editor::history::{plan_changed, snap_matches, snapshot_of};

pub(crate) use zigzag::editor::objects::give_settings;

/// Whether a satin's column is laid along its line, where its position on
/// the line (see [`Params::satin_position`]) moves it: a stroke or a border,
/// not a filled shape's columns, a column between two rails or one joined
/// from strokes.
pub(crate) fn satin_on_its_line(s: &Shape) -> bool {
    match s.geometry {
        Geometry::Fill { .. } => s.params.is_border(),
        Geometry::Stroke { .. } => s.joined.is_empty() && !crate::canvas::is_two_rails(s),
    }
}

/// History stores documents. A group rename changes one id throughout
/// the same group paths, keeping all objects in the same order.
fn group_rename(before: &Document, after: &Document) -> Option<(String, String)> {
    if before.rev() == after.rev() || before.shapes.len() != after.shapes.len() {
        return None;
    }
    let mut renamed = None;
    for (a, b) in before.shapes.iter().zip(&after.shapes) {
        if a.uid != b.uid || a.groups.len() != b.groups.len() {
            return None;
        }
        for (old, new) in a.groups.iter().zip(&b.groups) {
            if old != new {
                if renamed.is_some_and(|pair| pair != (old, new)) {
                    return None;
                }
                renamed = Some((old, new));
            }
        }
    }
    let (old, new) = renamed?;
    if before.shapes.iter().any(|s| s.groups.contains(new))
        || after.shapes.iter().any(|s| s.groups.contains(old))
    {
        return None;
    }
    Some((old.clone(), new.clone()))
}

/// What's being renamed in the Layers list (see `Studio::renaming`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RenameOf {
    /// An object, by its uid.
    Object(usize),
    /// A group, by its id, on the row over the object with this uid (a
    /// group sewn in runs has a row for each: the field is on that one).
    Group(String, usize),
}

/// A setting of how an object is stitched, as the Stitch panel has it:
/// what's one there can be kept in more than one field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    Angle,
    Spacing,
    Len,
    Pull,
    Repeats,
    ShortStitches,
    Split,
    SplitRandom,
    EdgeA,
    EdgeB,
    RippleRows,
    RippleReverse,
    Lean,
    Even,
    Spiral,
    Follow,
    Rows,
    Bends,
    Rings,
    Sequence,
    From,
    Back,
    Style,
    Colors,
    Sett,
    Cell,
    Fade,
    Stagger,
    Randomness,
    Feather,
    FeatherSide,
    FeatherPosition,
    Underlay,
    UnderlayInset,
    UnderlaySpacing,
    UnderlayLen,
    UnderlayAngle,
    Border,
    Overlap,
    Corners,
    Width,
    Position,
    Brush,
    BrushAngle,
    CornerStyle,
    AppliqueTack,
    AppliqueCover,
    AppliqueMaterial,
    AppliquePlaceTwice,
    Motif,
    Tile,
    Layout,
    OnlyPattern,
    Contrast,
    Sews,
    Background,
    Tolerance,
}

impl Setting {
    pub(crate) const ALL: [Setting; 57] = [
        Setting::Angle,
        Setting::Spacing,
        Setting::Len,
        Setting::Pull,
        Setting::Repeats,
        Setting::ShortStitches,
        Setting::Split,
        Setting::SplitRandom,
        Setting::EdgeA,
        Setting::EdgeB,
        Setting::RippleRows,
        Setting::RippleReverse,
        Setting::Lean,
        Setting::Even,
        Setting::Spiral,
        Setting::Follow,
        Setting::Rows,
        Setting::Bends,
        Setting::Rings,
        Setting::Sequence,
        Setting::From,
        Setting::Back,
        Setting::Style,
        Setting::Colors,
        Setting::Sett,
        Setting::Cell,
        Setting::Fade,
        Setting::Stagger,
        Setting::Randomness,
        Setting::Feather,
        Setting::FeatherSide,
        Setting::FeatherPosition,
        Setting::Underlay,
        Setting::UnderlayInset,
        Setting::UnderlaySpacing,
        Setting::UnderlayLen,
        Setting::UnderlayAngle,
        Setting::Border,
        Setting::Overlap,
        Setting::Corners,
        Setting::Width,
        Setting::Position,
        Setting::Brush,
        Setting::BrushAngle,
        Setting::CornerStyle,
        Setting::AppliqueTack,
        Setting::AppliqueCover,
        Setting::AppliqueMaterial,
        Setting::AppliquePlaceTwice,
        Setting::Motif,
        Setting::Tile,
        Setting::Layout,
        Setting::OnlyPattern,
        Setting::Contrast,
        Setting::Sews,
        Setting::Background,
        Setting::Tolerance,
    ];

    /// Whether `a` and `b`, of one stitch type, are sewn with different
    /// values of it: one that's said and the same one by default aren't,
    /// nor is one that either hasn't got.
    pub(crate) fn differs(self, a: &Shape, b: &Shape, f: &zigzag::params::Fabric) -> bool {
        use zigzag::params::defaults;
        let (p, q) = (&a.params, &b.params);
        let kind = p.kind.unwrap_or(Kind::Fill);
        let filled = |s: &Shape| matches!(s.geometry, Geometry::Fill { .. });
        let both = |has: &dyn Fn(&Shape) -> bool| has(a) && has(b);
        // (A satin's spacing unless it's said goes by how wide it is.)
        let spacing = match kind {
            Kind::Fill | Kind::Tartan => Some(f.fill_spacing),
            Kind::Contour => Some(defaults::CONTOUR_SPACING),
            Kind::Blanket => Some(defaults::BLANKET_SPACING),
            Kind::Meander => Some(defaults::MEANDER_SPACING),
            Kind::Ripple => Some(defaults::RIPPLE_SPACING),
            Kind::Photo => Some(zigzag::photo::FlashOptions::default().spacing_mm),
            _ => None,
        };
        // (A photo's, as it's sewn: what isn't said is as it comes in.)
        let (flash, other) = (zigzag::photo::FlashOptions::of(p), zigzag::photo::FlashOptions::of(q));
        let width = |s: &Shape| {
            s.params.width.unwrap_or(match kind {
                Kind::Blanket => defaults::BLANKET_WIDTH,
                Kind::Applique => defaults::APPLIQUE_WIDTH,
                _ => design::default_satin_width(s),
            })
        };
        let (len, pull) = match kind {
            Kind::Fill => (f.fill_len, f.fill_pull),
            _ => (f.run_len, f.satin_pull),
        };
        // (As it's set: the fabric's and the same passes picked are two
        // settings, but off is off, however it's said.)
        let underlay = |p: &Params| match kind {
            _ if !p.underlay_on() => Some(0),
            Kind::Satin => p.satin_underlay,
            Kind::Fill => p.fill_underlay,
            _ => None,
        };
        match self {
            Setting::Angle => p.fill_angle() != q.fill_angle(),
            // (Couching's, as it's sewn, whatever another stitch type left.)
            Setting::Spacing if kind == Kind::Couching => p.couching_spacing() != q.couching_spacing(),
            Setting::Width if kind == Kind::Couching => p.couching_width() != q.couching_width(),
            Setting::Border if kind == Kind::Couching => {
                both(&filled) && p.couching_fills() != q.couching_fills()
            }
            Setting::Spacing => p.spacing.or(spacing) != q.spacing.or(spacing),
            Setting::Len if kind == Kind::Fill => p.fill_len(f) != q.fill_len(f),
            Setting::Len => p.len.unwrap_or(len) != q.len.unwrap_or(len),
            Setting::Pull => p.pull.unwrap_or(pull) != q.pull.unwrap_or(pull),
            Setting::Repeats => p.run_repeats() != q.run_repeats(),
            Setting::ShortStitches => p.short_stitches_on() != q.short_stitches_on(),
            Setting::Split => p.satin_split() != q.satin_split(),
            Setting::EdgeA => p.satin_edges()[0] != q.satin_edges()[0],
            Setting::EdgeB => p.satin_edges()[1] != q.satin_edges()[1],
            Setting::RippleRows => p.ripple_count() != q.ripple_count(),
            Setting::RippleReverse => p.ripple_reverse.unwrap_or(false) != q.ripple_reverse.unwrap_or(false),
            Setting::SplitRandom => p.satin_split_random() != q.satin_split_random(),
            Setting::Lean => p.satin_lean() != q.satin_lean(),
            Setting::Even => p.satin_even() != q.satin_even(),
            Setting::Spiral => (p.spiral == Some(true)) != (q.spiral == Some(true)),
            // (A contour's rows: as they're sewn, where both have them.)
            Setting::Follow => kind == Kind::Contour && p.contour_follow() != q.contour_follow(),
            Setting::Rows => {
                let shape = |p: &Params| p.contour_follow() == zigzag::stitch::contour::Follow::Shape;
                kind == Kind::Contour && shape(p) && shape(q) && p.contour_flexible() != q.contour_flexible()
            }
            // (Unsaid, it's the shape's: what's said is all there is to go by.)
            Setting::Bends => kind == Kind::Contour && p.bends != q.bends,
            Setting::Rings => {
                kind == Kind::Contour
                    && p.spiral != Some(true)
                    && q.spiral != Some(true)
                    && p.contour_rings() != q.contour_rings()
            }
            Setting::From if kind == Kind::Contour => {
                p.spiral == Some(true)
                    && q.spiral == Some(true)
                    && p.contour_from_center() != q.contour_from_center()
            }
            // (Couching's way of filling a shape: as it's sewn.)
            Setting::Sequence => {
                both(&filled) && p.couching_order().sequence != q.couching_order().sequence
            }
            Setting::From => {
                let (o, r) = (p.couching_order(), q.couching_order());
                both(&filled)
                    && o.sequence == r.sequence
                    && match o.sequence {
                        zigzag::stitch::couching::Sequence::Spiral => {
                            o.start.spiral_from_center() != r.start.spiral_from_center()
                        }
                        zigzag::stitch::couching::Sequence::Zigzag => o.start.corner() != r.start.corner(),
                    }
            }
            Setting::Back => both(&filled) && p.couching_order().back != q.couching_order().back,
            Setting::Style => p.satin_style() != q.satin_style(),
            Setting::Colors => p.colors != q.colors,
            Setting::Sett => {
                kind == Kind::Tartan && p.tartan_sett(a.color) != q.tartan_sett(b.color)
            }
            Setting::Cell => {
                let cell = defaults::CROSS_CELL;
                p.cell.unwrap_or(cell) != q.cell.unwrap_or(cell)
            }
            // (Set in the thread picker, but one that opens up has no underlay.)
            Setting::Fade => p.fill_opens() != q.fill_opens(),
            Setting::Stagger => p.fill_texture().stagger != q.fill_texture().stagger,
            Setting::Randomness => p.fill_texture().randomness != q.fill_texture().randomness,
            Setting::Feather => p.fill_texture().feather_mm != q.fill_texture().feather_mm,
            Setting::FeatherSide => p.fill_texture().side != q.fill_texture().side,
            Setting::FeatherPosition => p.fill_texture().position != q.fill_texture().position,
            Setting::Underlay => underlay(p) != underlay(q),
            Setting::UnderlaySpacing => {
                let default = if kind == Kind::Satin { defaults::ZIGZAG_SPACING_MM } else { f.fill_underlay_spacing };
                p.underlay_spacing_mm(default) != q.underlay_spacing_mm(default)
            }
            Setting::UnderlayInset => p.underlay_inset_mm() != q.underlay_inset_mm(),
            Setting::UnderlayLen => {
                if p.underlay_len.is_none() && q.underlay_len.is_none() {
                    false
                } else if kind == Kind::Fill {
                    let length = |pr: &Params| pr.fill_underlay_len_mm(pr.fill_underlay_for(f));
                    length(p) != length(q)
                } else {
                    let default = defaults::SATIN_UNDERLAY_LEN_MM;
                    p.underlay_len_mm(default) != q.underlay_len_mm(default)
                }
            }
            Setting::UnderlayAngle => p.underlay_angle_deg() != q.underlay_angle_deg(),
            Setting::Border => both(&filled) && p.is_border() != q.is_border(),
            Setting::Overlap => both(&filled) && p.satin_overlap() != q.satin_overlap(),
            Setting::Corners => {
                let cut = |p: &Params| (p.satin_cut(), p.satin_mitred());
                both(&|s| filled(s) && !s.params.is_border() && !s.params.satin_overlap())
                    && cut(p) != cut(q)
            }
            // (A filled satin's columns are as wide as the shape.)
            Setting::Width => {
                both(&|s| kind != Kind::Satin || !filled(s) || s.params.is_border())
                    && width(a) != width(b)
            }
            Setting::Position => {
                (kind == Kind::Applique || kind == Kind::Satin && both(&satin_on_its_line))
                    && p.satin_position_pct() != q.satin_position_pct()
            }
            Setting::Brush => {
                kind == Kind::Satin && both(&satin_on_its_line)
                    && p.satin_brush.unwrap_or_default() != q.satin_brush.unwrap_or_default()
            }
            Setting::AppliqueTack => {
                kind == Kind::Applique
                    && p.applique_tack.unwrap_or_default() != q.applique_tack.unwrap_or_default()
            }
            Setting::AppliqueCover => {
                kind == Kind::Applique && p.applique_cover() != q.applique_cover()
            }
            Setting::AppliqueMaterial => {
                kind == Kind::Applique
                    && p.applique_material.unwrap_or(false) != q.applique_material.unwrap_or(false)
            }
            Setting::AppliquePlaceTwice => {
                kind == Kind::Applique
                    && p.applique_place_twice.unwrap_or(false)
                        != q.applique_place_twice.unwrap_or(false)
            }
            Setting::CornerStyle => {
                kind == Kind::Satin
                    && both(&satin_on_its_line)
                    && p.satin_corner.unwrap_or_default() != q.satin_corner.unwrap_or_default()
            }
            // (Of the same brush: different ones are different brushes.)
            Setting::BrushAngle => {
                kind == Kind::Satin
                    && both(&satin_on_its_line)
                    && p.satin_brush.unwrap_or_default() == q.satin_brush.unwrap_or_default()
                    && match (p.satin_brush_angle(), q.satin_brush_angle()) {
                        (Some(a), Some(b)) => (a - b).abs() > 0.05 && (a - b).abs() < 179.95,
                        _ => false,
                    }
            }
            Setting::Motif => p.motif != q.motif,
            Setting::Tile => both(&|s| s.params.motif.is_some()) && p.tile != q.tile,
            Setting::Layout => {
                both(&|s| s.params.motif.is_some())
                    && p.layout.unwrap_or_default() != q.layout.unwrap_or_default()
            }
            Setting::OnlyPattern => {
                both(&|s| s.params.motif.is_some())
                    && (p.only_pattern == Some(true)) != (q.only_pattern == Some(true))
            }
            Setting::Contrast => flash.contrast != other.contrast,
            Setting::Sews => flash.dark_fabric != other.dark_fabric,
            Setting::Background => flash.remove_background != other.remove_background,
            Setting::Tolerance => {
                flash.remove_background
                    && other.remove_background
                    && flash.background_tolerance != other.background_tolerance
            }
        }
    }
}

/// The settings that several objects of one stitch type have different
/// values of, and the one of those that's being set.
#[derive(Default)]
pub(crate) struct Mixed {
    settings: Vec<Setting>,
    set: std::cell::Cell<Option<Setting>>,
    tile_w_mixed: bool,
    tile_h_mixed: bool,
    tile_axis: std::cell::Cell<Option<u8>>,
    /// One of them is in a group that has stitch settings of its own.
    grouped: bool,
}

impl Mixed {
    /// Of `first` and `rest`. (Each is settled by the first that differs.)
    pub(crate) fn of(first: &Shape, rest: &[&Shape], f: &zigzag::params::Fabric) -> Mixed {
        let settings = Setting::ALL
            .into_iter()
            .filter(|s| rest.iter().any(|other| s.differs(first, other, f)))
            .collect();
        let has_motif = first.params.motif.is_some();
        let tile_w_mixed = has_motif
            && rest.iter().any(|o| {
                o.params.motif.is_some()
                    && first.params.tile.map(|t| t.0) != o.params.tile.map(|t| t.0)
            });
        let tile_h_mixed = has_motif
            && rest.iter().any(|o| {
                o.params.motif.is_some()
                    && first.params.tile.map(|t| t.1) != o.params.tile.map(|t| t.1)
            });
        let grouped = std::iter::once(first).chain(rest.iter().copied()).any(|s| {
            s.groups.iter().any(|id| zigzag::params::Params::parse(id) != zigzag::params::Params::default())
        });
        Mixed {
            settings,
            set: Default::default(),
            tile_w_mixed,
            tile_h_mixed,
            tile_axis: Default::default(),
            grouped,
        }
    }

    /// A setting put back to its default: unset, as it was before it was
    /// changed. In a group that has settings, the default said outright
    /// (`usual`): unset, the group's would be the object's on opening the
    /// design again.
    pub(crate) fn unset(&self, usual: f64) -> Option<f64> {
        self.grouped.then_some(usual)
    }

    pub(crate) fn has(&self, s: Setting) -> bool {
        self.settings.contains(&s)
    }

    pub(crate) fn tile_w_mixed(&self) -> bool {
        self.tile_w_mixed
    }

    pub(crate) fn tile_h_mixed(&self) -> bool {
        self.tile_h_mixed
    }

    pub(crate) fn set_tile_axis(&self, axis: u8) {
        self.tile_axis.set(Some(axis));
        self.set(Setting::Tile, true);
    }

    pub(crate) fn tile_axis(&self) -> Option<u8> {
        self.tile_axis.get()
    }

    /// It's been set, where `it` says: for all of them, the first too
    /// having had that value or not.
    pub(crate) fn set(&self, s: Setting, it: bool) {
        if it && self.has(s) {
            self.set.set(Some(s));
        }
    }

    pub(crate) fn was_set(&self) -> Option<Setting> {
        self.set.get()
    }
}

/// What changed of how an object is stitched, from `was` to `now`, and
/// what was `set` whether or not it changed, made of `shape` too: an
/// object of the same stitch type, whose other settings stay its own. Only
/// settings it has: see the Stitch panel's rows.
#[cfg(test)]
pub(crate) fn share_changes(
    shape: &mut Shape,
    was: &Params,
    now: &Params,
    set: Option<Setting>,
) {
    share_changes_with(shape, was, now, set, None);
}

/// Like [`share_changes`], optionally limiting a `Tile` edit to a single
/// axis (`Some(0)` = width, `Some(1)` = height) so the other axis on each
/// selected object stays its own.
pub(crate) fn share_changes_with(
    shape: &mut Shape,
    was: &Params,
    now: &Params,
    set: Option<Setting>,
    tile_axis: Option<u8>,
) {
    let filled = matches!(shape.geometry, Geometry::Fill { .. });
    let satin = shape.params.kind == Some(Kind::Satin);
    let can_brush = satin && satin_on_its_line(shape);
    let p = &mut shape.params;
    macro_rules! share {
        ($($field:ident: $setting:ident),+) => {
            $(if now.$field != was.$field || set == Some(Setting::$setting) {
                p.$field = now.$field.clone();
            })+
        };
    }
    // (An appliqué's width and spacing are a satin cover's, or how far an E
    // or V stitch's prongs reach and how far apart they are: given another
    // cover it starts over, as the one whose cover was changed does, and
    // neither says anything to a cover of the other sort.)
    let alike = p.kind != Some(Kind::Applique) || {
        let covered =
            now.applique_cover != was.applique_cover || set == Some(Setting::AppliqueCover);
        if covered && p.applique_cover() != now.applique_cover() {
            (p.width, p.spacing) = (None, None);
        }
        !covered && p.applique_cover().tacks() == now.applique_cover().tacks()
    };
    if alike {
        share!(spacing: Spacing);
    }
    share!(
        angle: Angle, len: Len, pull: Pull, underlay_inset: UnderlayInset,
        underlay_spacing: UnderlaySpacing, underlay_len: UnderlayLen, underlay_angle: UnderlayAngle,
        repeats: Repeats,
        short_stitches: ShortStitches, split: Split, split_random: SplitRandom, lean: Lean, even: Even, rows: Rows, rings: Rings,
        edge_a: EdgeA, edge_b: EdgeB, ripple_lines: RippleRows, ripple_reverse: RippleReverse,
        sequence: Sequence, back: Back,
        style: Style, colors: Colors, sett: Sett, cell: Cell, fade: Fade,
        stagger: Stagger, randomness: Randomness, feather: Feather, feather_side: FeatherSide,
        feather_position: FeatherPosition,
        contrast: Contrast, dark: Sews, no_background: Background, tolerance: Tolerance,
        applique_tack: AppliqueTack, applique_cover: AppliqueCover,
        applique_material: AppliqueMaterial, applique_place_twice: AppliquePlaceTwice
    );
    // (Made a spiral or rings, each goes round what it did.)
    if now.spiral != was.spiral || set == Some(Setting::Spiral) {
        p.set_spiral(now.spiral == Some(true));
    } else {
        share!(follow: Follow, from: From);
    }
    // (A line drawn across it for its rows to follow is each one's own;
    // an angle set in its place is all of theirs.)
    if was.guide.is_some() && now.guide.is_none() {
        p.guide = None;
    }
    // Settings kept in more than one field go together: half of one would
    // say something else beside the other half it has.
    // (And only its own stitch type's: what it has for the others stays.)
    let passes = |p: &Params| (p.underlay, p.satin_underlay, p.fill_underlay);
    if passes(now) != passes(was) || set == Some(Setting::Underlay) {
        p.underlay = now.underlay;
        match p.kind.unwrap_or(Kind::Fill) {
            Kind::Satin => p.satin_underlay = now.satin_underlay,
            Kind::Fill => p.fill_underlay = now.fill_underlay,
            _ => {}
        }
    }
    if filled {
        share!(border: Border, overlap: Overlap);
        if !p.is_border()
            && !p.satin_overlap()
            && ((now.cut, now.mitred) != (was.cut, was.mitred) || set == Some(Setting::Corners))
        {
            p.cut = now.cut;
            p.mitred = now.mitred;
        }
    }
    // (A filled satin's columns are as wide as the shape.)
    if !satin || !filled || p.is_border() {
        if alike {
            share!(width: Width);
        }
        share!(satin_position: Position);
    }
    if can_brush {
        // (Another brush is held its own way to begin with, so its turn
        // goes with it: see `Params::set_satin_brush`.)
        let brush = now.satin_brush != was.satin_brush || set == Some(Setting::Brush);
        share!(satin_brush: Brush, satin_brush_turn: BrushAngle);
        if brush {
            p.satin_brush_turn = now.satin_brush_turn;
        }
        share!(satin_corner: CornerStyle);
    }
    if now.motif.is_none() && (was.motif.is_some() || set == Some(Setting::Motif)) {
        p.clear_pattern();
    } else if now.motif != was.motif {
        // Sized, its lines and tile with it: the same motif is, and
        // another's own lines are left as they were drawn.
        if p.motif == was.motif {
            share!(motif: Motif, tile: Tile);
        }
    } else if p.motif.is_some() {
        if let (Some(axis), Some((nw, nh))) = (tile_axis, now.tile) {
            let (cw, ch) = p
                .tile
                .or_else(|| design::shape_motif(p).map(|m| (m.w / 10.0, m.h / 10.0)))
                .unwrap_or((nw, nh));
            p.tile = Some(if axis == 0 { (nw, ch) } else { (cw, nh) });
            share!(layout: Layout);
        } else {
            share!(tile: Tile, layout: Layout);
        }
        share!(only_pattern: OnlyPattern);
    }
}

/// How `shape` is stitched, back to its stitch type's defaults. What else
/// is kept with that stays: its thread, its place in the order, whether
/// it's locked or hidden, a satin's rails, and what its thread does.
pub(crate) fn reset_settings(shape: &mut Shape) {
    let own = shape.params.clone();
    shape.params = Params {
        kind: own.kind,
        thread: own.thread,
        order: own.order,
        rails: own.rails,
        start: own.start,
        end: own.end,
        via: own.via,
        trim: own.trim,
        join: own.join,
        agent_set: own.agent_set,
        letters: own.letters,
        trim_before: own.trim_before,
        hide: own.hide,
        lock: own.lock,
        stop: own.stop,
        keep: own.keep,
        step: own.step,
        ..Params::default()
    };
}

/// How wide the right dock starts (until its edge is dragged: then it's as
/// it was left): just wide enough for eight stitch types in the Stitch
/// panel's row and its "…" (nine 30 point buttons 4 apart, within the
/// panel's margins), with no more room after the "…" than before the first.
pub const RIGHT_DOCK_START: f32 = 329.0;

/// The right dock at its narrowest, and where it starts in the Compact
/// layout: its panels fitted to it (see `theme::narrow`).
pub const RIGHT_DOCK_NARROWEST: f32 = 190.0;

pub use zigzag::editor::objects::shape_bounds;

/// Precise scrolling (a trackpad, its momentum after the fingers lift, a
/// Magic Mouse) moves the content at once, as the system's own apps do.
/// egui eases a step of 8 points or more in over a tenth of a second,
/// which is right for a wheel's big notches but makes a trackpad's quick
/// flicks and its momentum lag and float: those steps are split into
/// pieces under that, which egui applies in the frame they come in. (A
/// wheel's notches, in lines, keep their easing.)
pub(crate) fn immediate_scrolling(events: &mut Vec<egui::Event>) {
    /// Under egui's threshold for easing (8 points).
    const PIECE: f32 = 7.5;
    if !events.iter().any(|e| {
        matches!(e, egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } if delta.length() >= PIECE)
    }) {
        return;
    }
    let mut out = Vec::with_capacity(events.len() + 8);
    for e in events.drain(..) {
        match e {
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                phase: egui::TouchPhase::Move,
                source,
                modifiers,
            } if delta.length() >= PIECE => {
                let n = (delta.length() / PIECE).ceil();
                for _ in 0..n as usize {
                    out.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: delta / n,
                        phase: egui::TouchPhase::Move,
                        source,
                        modifiers,
                    });
                }
            }
            e => out.push(e),
        }
    }
    *events = out;
}

impl Studio {
    /// Answer one of the panel agent's tool calls (see [`Studio::answer_call`]).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn answer_mcp_call(
        &mut self,
        name: &str,
        args: &serde_json::Value,
    ) -> crate::mcp::ToolResult {
        self.answer_call(name, args, true)
    }

    /// Answer one tool call. The panel's agent's (`panel`) go to the
    /// document it's working on, in front or not: the one its prompt was
    /// sent from, or one it has opened or switched to since. An agent
    /// connected from outside works on the one in front.
    pub(crate) fn answer_call(
        &mut self,
        name: &str,
        args: &serde_json::Value,
        panel: bool,
    ) -> crate::mcp::ToolResult {
        use crate::tools::Caller;
        let Some(chat) = self.agent_tab().filter(|_| panel) else {
            return self.answer_as(Caller::Local, |s| s.run_mcp_call(name, args));
        };
        // (The panel's two agents have a tool list each: a call for a tool
        // that isn't its role's is refused, whatever it was listed, and so
        // is a batch step for one.)
        let role = self.agent_role(chat);
        if let Some(no) = crate::tools::role_refuses(role, name) {
            return crate::mcp::ToolResult::error(no);
        }
        let (mut result, looked) =
            self.answer_as(Caller::Panel(role), |s| s.answer_panel(chat, name, args));
        // (Its chat's tab may have moved along, if it opened another.)
        if let Some(i) = self.agent_tab()
            && let Some(note) = self.turn_note(i, name, args, &result, looked)
        {
            result.content.push(crate::mcp::Content::Text(note));
        }
        result
    }

    /// What there is to tell the panel's agent, whose chat is tab `i`'s,
    /// with the answer to this call: that it can't solve what it's on, or
    /// is taking too long (see `agent_turn`).
    fn turn_note(
        &mut self,
        i: usize,
        name: &str,
        args: &serde_json::Value,
        result: &crate::mcp::ToolResult,
        looked: Option<crate::agent_turn::Checked>,
    ) -> Option<String> {
        let (turn, elapsed) = if i == self.tabs.active {
            let elapsed = self.agent.elapsed();
            (&mut self.agent.turn, elapsed)
        } else {
            self.tabs.list[i].chat.turn()
        };
        // (A batch that failed may have made its first changes, unless
        // it's all or nothing, as it is when it doesn't say.)
        let kept_part = name == "batch" && args["atomic"].as_bool() == Some(false);
        if crate::agent_turn::changes(name, args) && (!result.is_error || kept_part) {
            turn.changed();
        }
        let stuck = looked.and_then(|c| turn.checked(c));
        let notes: Vec<String> = stuck.into_iter().chain(turn.time_note(elapsed)).collect();
        (!notes.is_empty()).then(|| format!("Note from ZigZag: {}", notes.join("\n")))
    }

    /// Run a call of the panel's agent in the document in front, and note
    /// the problems it was told of, if it asked.
    fn run_panel_call(
        &mut self,
        name: &str,
        args: &serde_json::Value,
    ) -> (crate::mcp::ToolResult, Option<crate::agent_turn::Checked>) {
        let result = self.run_mcp_call(name, args);
        let looked = crate::agent_turn::checks(name, args)
            .filter(|_| !result.is_error)
            .map(|review| crate::agent_turn::Checked {
                rec: self.session.rec,
                problems: self.named_problems(),
                review,
                version: self.review.turns.iter().any(|t| t.collecting && t.tab == self.session.rec),
            });
        (result, looked)
    }

    /// Answer a call from an agent elsewhere, relayed through zigzag.diy,
    /// that the person allowed `scope`: on the document in front, as an
    /// agent on this computer's are, with only the tools `scope` gives
    /// (see `tools::remote_tool`).
    pub(crate) fn answer_remote_call(
        &mut self,
        scope: crate::tools::Scope,
        name: &str,
        args: &serde_json::Value,
    ) -> crate::mcp::ToolResult {
        // (Refused here too, before anything the window does around a call.)
        if let Some(no) = crate::tools::remote_refuses_call(scope, name, args) {
            return crate::mcp::ToolResult::error(no);
        }
        self.answer_as(crate::tools::Caller::Remote(scope), |s| s.run_mcp_call(name, args))
    }

    /// Run `f` for a call from `caller`: every tool it runs, a batch's
    /// steps included, is refused what `caller` may not use.
    fn answer_as<R>(&mut self, caller: crate::tools::Caller, f: impl FnOnce(&mut Self) -> R) -> R {
        let was = std::mem::replace(&mut self.agent.caller, caller);
        let r = f(self);
        self.agent.caller = was;
        r
    }

    /// Answer a call of the panel's agent, whose chat is tab `chat`'s.
    fn answer_panel(
        &mut self,
        chat: usize,
        name: &str,
        args: &serde_json::Value,
    ) -> (crate::mcp::ToolResult, Option<crate::agent_turn::Checked>) {
        let target = self
            .agent
            .follow
            .and_then(|rec| self.tab_of(rec))
            .unwrap_or(chat);
        // (A lesson is given in the window, on the document in front.)
        if target != self.tabs.active && name == "teach" && args["stop"].as_bool() != Some(true) {
            let no = crate::mcp::ToolResult::error(
                "The person is looking at another document: a lesson is shown on the one in front. Tell them the steps in words, or teach when they're back on this one.",
            );
            return (no, None);
        }
        let moves = changes_tabs(name, args) || name == "teach";
        if target != self.tabs.active && moves {
            let no = crate::mcp::ToolResult::error(
                "The person is looking at another document while you work on this one: open, switch or make documents when they're back on it.",
            );
            return (no, None);
        }
        if !moves {
            return self.visit(target, |s| s.run_panel_call(name, args));
        }
        // It opens, makes or switches documents itself: the one that
        // comes forward is the one it's working on from here (its chat
        // stays with the document it was asked in).
        let (before, asked_in) = (self.session.rec, self.tab_infos()[chat].name.clone());
        let r = self.run_panel_call(name, args);
        if self.session.rec != before {
            self.agent.follow = Some(self.session.rec);
            if !self.agent.running() {
                self.agent.log.push(crate::agent::Entry::Info(tr!(
                    "{agent} is working here, from the chat in “{document}”.",
                    agent = self.agent.kind.name(),
                    document = asked_in
                )));
            }
        }
        r
    }
}

/// A tool call that opens, makes or brings forward a document (in a batch
/// too), which can't be done on one that isn't in front.
fn changes_tabs(name: &str, args: &serde_json::Value) -> bool {
    const TABS: [&str; 3] = ["open_file", "new_document", "switch_document"];
    TABS.contains(&name)
        || (name == "batch"
            && args["steps"].as_array().is_some_and(|steps| {
                steps
                    .iter()
                    .any(|st| st["tool"].as_str().is_some_and(|t| TABS.contains(&t)))
            }))
}

impl Studio {
    /// `Workspace::in_box` (in `zigzag::editor::tools::select`), with the window told and answered.
    pub(crate) fn in_box(&self, a: P, b: P) -> Vec<usize> {
        self.tell_ws();
        self.ws.in_box(&self.ed, a, b)
    }

    /// `Workspace::connector_under` (in `zigzag::editor::tools::select`), with the window told and answered.
    pub(crate) fn connector_under(&mut self, rect: Rect, at: Pos2) -> Option<Connection> {
        self.tell_ws();
        let r = self.ws.connector_under(&mut self.ed, rect, at);
        self.after_ws();
        r
    }

    /// `Workspace::set_route` (in `zigzag::editor::tools::select`), with the window told and answered.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_route(&mut self, uid: usize, via: Vec<zigzag::params::LinePoint>) {
        self.tell_ws();
        self.ws.set_route(&mut self.ed, uid, via);
        self.after_ws();
    }

    /// `Workspace::selected_fill` (in `zigzag::editor::tools::select`), with the window told and answered.
    fn selected_fill(&self) -> Option<usize> {
        self.tell_ws();
        self.ws.selected_fill(&self.ed)
    }

    /// `Workspace::over_direction_line` (in `zigzag::editor::tools::select`), with the window told and answered.
    pub(crate) fn over_direction_line(&self, rect: Rect, at: Pos2) -> bool {
        self.tell_ws();
        self.ws.over_direction_line(&self.ed, rect, at)
    }
}

impl Studio {
    /// `Workspace::canvas_tools` (in `zigzag::editor::tools::select`), with the window told and answered.
    /// Returns the overlay drawn by active tools so it can be painted above the hoop and stitches.
    #[allow(clippy::too_many_arguments)]
    fn canvas_tools(
        &mut self,
        ctx: &egui::Context,
        input: &crate::canvas_input::CanvasInput,
        rect: Rect,
        tol: f64,
        shift: bool,
        alt: bool,
        space: bool,
    ) -> zigzag::editor::overlay::Overlay {
        self.tell_ws();
        let mut overlay = zigzag::editor::overlay::Overlay::default();
        self.ws.canvas_tools(&mut self.ed, input, &mut overlay, rect, tol, shift, alt, space);
        self.after_ws();
        self.apply_ws_cursor(ctx);
        overlay
    }
}

impl Studio {
    /// `Workspace::satin_info_shown` (in `zigzag::editor::tools::select`), with the window told and answered.
    pub fn satin_info_shown(&self, i: usize) -> Option<std::sync::Arc<SatinInfo>> {
        self.tell_ws();
        self.ws.satin_info_shown(&self.ed, i)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[allow(unused_imports)]
    use crate::canvas::{self, DrawOptions};
    #[allow(unused_imports)]
    use crate::canvas_input::Button;
    #[allow(unused_imports)]
    use crate::widgets::*;
    #[allow(unused_imports)]
    use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, Vec2};
    #[allow(unused_imports)]
    use std::path::{Path, PathBuf};
    #[allow(unused_imports)]
    use std::time::Instant;
    #[allow(unused_imports)]
    use zigzag::checks::Level;
    #[allow(unused_imports)]
    use zigzag::design::{self, Design};
    #[allow(unused_imports)]
    use zigzag::document::{Document, Settings};
    #[allow(unused_imports)]
    use zigzag::geom::{Bounds, P};
    #[allow(unused_imports)]
    use zigzag::params::{Kind, Params};
    #[allow(unused_imports)]
    use zigzag::svg::{Geometry, Shape};
    #[allow(unused_imports)]
    use zigzag::{i18n::tr, tr, trn};

    #[test]
    fn a_satins_position_is_offered_where_it_moves_the_column() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
            <path id="line_satin" d="M5 5 L75 5" fill="none" stroke="#000" stroke-width="2"/>
            <path id="rails_satin" d="M5 15 L75 15 M5 20 L75 20" fill="none" stroke="#000" stroke-width="0.3"/>
            <rect id="block_satin" x="5" y="25" width="30" height="4" fill="#000"/>
            <rect id="edge_satin_border" x="45" y="25" width="30" height="10" fill="#000"/>
        </svg>"##;
        let d = Document::from_svg(svg, "t", None).unwrap();
        let on = |id: &str| {
            let s = d.shapes.iter().find(|s| s.id.starts_with(id)).unwrap();
            super::satin_on_its_line(s)
        };
        assert!(on("line"));
        assert!(!on("rails"));
        assert!(!on("block"));
        assert!(on("edge"));
    }

    /// Press at `from`, go to `to` in two moves, and let go there.
    #[cfg(test)]
    fn pull(h: &mut egui_kittest::Harness<'_, Studio>, from: Pos2, to: Pos2) {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + (to - from) * 0.5);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(3);
    }

    /// Run frames until the plan is the document's.
    #[cfg(test)]
    fn planned(h: &mut egui_kittest::Harness<'_, Studio>) {
        for _ in 0..200 {
            h.run_steps(1);
            if h.state().plan_is_current() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(3);
        assert!(h.state().plan_is_current());
    }

    #[test]
    fn a_connection_the_planner_made_is_reshaped_into_a_route_of_its_objects() {
        use serde_json::json;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(
            !s.run_tool("add_svg", &json!({ "svg": svg, "replace": true }))
                .is_error
        );
        // Sewn across the 6 mm between them by the document's Connect.
        assert!(
            !s.run_tool("set_document", &json!({ "connect_mm": 20 }))
                .is_error
        );
        s.set_tool(Tool::Direct);
        s.set_selection(&[]);
        planned(&mut h);
        assert_eq!(h.state().ed.design.bridges.len(), 1);
        let (a, b) = h.state().ed.design.bridges[0];
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        let uid = h.state().ed.doc.shapes[right].uid;
        let screen =
            |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let (cuts, undo) = (h.state().ed.design.trim_count(), h.state().ed.undo.len());
        // (Where it crosses the middle of the cloth between the two.)
        let gap = {
            let s = h.state();
            let left = s.ed.names.iter().position(|n| n == "left").unwrap();
            let x = (shape_bounds(&s.ed.doc.shapes[left]).max.x + shape_bounds(&s.ed.doc.shapes[right]).min.x) / 2.0;
            a.lerp(b, (x - a.x) / (b.x - a.x))
        };
        // With nothing selected it's nobody's to reshape: a drag from the
        // middle of it changes nothing.
        let mid = screen(&h, gap);
        assert_eq!(h.state().ws.route_active, None);
        pull(&mut h, mid, mid + Vec2::new(0.0, 30.0));
        assert!(h.state().ed.doc.shapes[right].params.via.is_none());
        assert_eq!(h.state().ed.undo.len(), undo);
        // The object it leads to selected: its connection is a path among
        // its own, the design as it was.
        h.state_mut().set_selection(&[right]);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_active, Some(uid));
        let slot = h.state().ws.path_edit.route.clone().expect("in the path");
        let path = h.state_mut().editable_path().unwrap();
        assert_eq!(path.len(), slot.at + 1, "the last of its subpaths");
        assert_eq!(path[slot.at].anchors.len(), 2, "straight across");
        assert!(h.state().ed.doc.shapes[right].params.via.is_none(), "not changed yet");
        assert_eq!(h.state().ed.undo.len(), undo);
        // Its ends are the plan's: a drag from one moves nothing.
        let end = screen(&h, path[slot.at].anchors[0].p);
        pull(&mut h, end, end + Vec2::new(0.0, 30.0));
        assert!(h.state().ed.doc.shapes[right].params.via.is_none());
        assert_eq!(h.state().ed.undo.len(), undo);
        // Reshaped (a point pulled out of its middle): the object's own
        // route from here, in one step.
        let mid = screen(&h, gap);
        pull(&mut h, mid, mid + Vec2::new(0.0, 30.0));
        planned(&mut h);
        let s = h.state();
        let right = s.ed.names.iter().position(|n| n == "right").unwrap();
        let via = s.ed.doc.shapes[right].params.via.clone().expect("kept with it");
        assert_eq!(via.len(), 1);
        assert_eq!((via[0].h_in, via[0].h_out), ((0.0, 0.0), (0.0, 0.0)), "a corner");
        assert_eq!(s.ed.undo.len(), undo + 1);
        assert_eq!(s.ed.design.routes.len(), 1);
        assert_eq!(s.ed.design.trim_count(), cuts);
        assert_eq!(s.ws.route_active, Some(uid));
        // Nothing selected: no connection shown.
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        assert_eq!(h.state().ws.route_active, None);
        assert_eq!(h.state().ws.path_edit.route, None);
    }

    /// The Shapes view is the shapes alone: no connection lights up under
    /// the pointer there, or is picked by a click, or shown with its
    /// object selected.
    #[test]
    fn the_shapes_view_shows_no_connections() {
        use serde_json::json;
        use crate::canvas::StitchView;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        assert!(!s.run_tool("set_document", &json!({ "connect_mm": 20 })).is_error);
        s.set_tool(Tool::Select);
        s.set_selection(&[]);
        s.dock.task_bar = false;
        planned(&mut h);
        let (a, b) = h.state().ed.design.bridges[0];
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        let uid = h.state().ed.doc.shapes[right].uid;
        // (Where it crosses the gap between the two, off both of them.)
        let gap = {
            let s = h.state();
            let left = s.ed.names.iter().position(|n| n == "left").unwrap();
            let x = (shape_bounds(&s.ed.doc.shapes[left]).max.x + shape_bounds(&s.ed.doc.shapes[right]).min.x) / 2.0;
            a.lerp(b, (x - a.x) / (b.x - a.x))
        };
        let mid = h.state().ws.view.to_screen(h.state().ws.canvas_rect, gap);
        h.hover_at(mid);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, Some(uid), "among the stitches it lights up");
        h.state_mut().set_stitch_view(StitchView::Shapes);
        h.run_steps(3);
        assert!(h.state().shows_shapes() && h.state().plan_is_current());
        assert_eq!(h.state().ws.route_hover, None);
        let rect = h.state().ws.canvas_rect;
        assert!(h.state_mut().connector_under(rect, mid).is_none());
        press(&mut h, mid);
        assert!(h.state().sel_indices().is_empty());
        assert_eq!(h.state().ws.route_active, None);
        // Nor with its object selected, the connection clicked before.
        h.state_mut().set_stitch_view(StitchView::Thread);
        h.run_steps(3);
        press(&mut h, mid);
        assert_eq!(h.state().sel_indices(), vec![right]);
        assert_eq!(h.state().ws.route_active, Some(uid));
        h.state_mut().set_stitch_view(StitchView::Shapes);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_active, None);
        let q = h.state().ws.view.to_design(h.state().ws.canvas_rect, mid);
        assert!(h.state().on_connection(q, 30.0).is_none());
        // Back among the stitches, it's back.
        h.state_mut().set_stitch_view(StitchView::Thread);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_active, Some(uid));
    }

    #[test]
    fn a_connection_that_isnt_editable_is_drawn_and_the_pointer_goes_through_it() {
        use serde_json::json;
        use crate::commands::Action;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        assert!(!s.run_tool("set_document", &json!({ "connect_mm": 20 })).is_error);
        s.set_tool(Tool::Select);
        s.set_selection(&[]);
        s.dock.task_bar = false;
        planned(&mut h);
        let (a, b) = h.state().ed.design.bridges[0];
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        let uid = h.state().ed.doc.shapes[right].uid;
        let screen =
            |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let gap = {
            let s = h.state();
            let left = s.ed.names.iter().position(|n| n == "left").unwrap();
            let x = (shape_bounds(&s.ed.doc.shapes[left]).max.x + shape_bounds(&s.ed.doc.shapes[right]).min.x) / 2.0;
            a.lerp(b, (x - a.x) / (b.x - a.x))
        };
        let via = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let right = s.ed.names.iter().position(|n| n == "right").unwrap();
            s.ed.doc.shapes[right].params.via.clone()
        };
        // View › Editable Connections off: nothing lights up under the
        // pointer, and a click there is a click on the empty canvas.
        assert_eq!(h.state().action_checked(Action::ToggleEditConnections), Some(true));
        h.state_mut().run_action(Action::ToggleEditConnections);
        assert!(!h.state().prefs.edit_connections);
        assert_eq!(h.state().action_checked(Action::ToggleEditConnections), Some(false));
        let mid = screen(&h, gap);
        h.hover_at(mid);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, None);
        press(&mut h, mid);
        assert!(h.state().sel_indices().is_empty());
        assert_eq!(h.state().ws.route_active, None);
        // On again, it's clicked and pulled into a route of the object's
        // own, as ever.
        h.state_mut().run_action(Action::ToggleEditConnections);
        h.hover_at(mid);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, Some(uid));
        press(&mut h, mid);
        h.run_steps(30);
        pull(&mut h, mid, mid + Vec2::new(0.0, 30.0));
        planned(&mut h);
        let kept = via(&h).expect("kept with it");
        let undo = h.state().ed.undo.len();
        // Off, that route is drawn with its object selected, without the
        // points it turns at: a drag from where one is moves nothing.
        h.state_mut().run_action(Action::ToggleEditConnections);
        h.run_steps(3);
        assert_eq!(h.state().sel_indices(), vec![right]);
        assert_eq!(h.state().ws.route_active, Some(uid), "drawn still");
        {
            use egui_kittest::kittest::Queryable;
            assert!(h.query_by_label("Thread route point 1").is_none());
        }
        let at = screen(&h, P::new(kept[0].x * 10.0, kept[0].y * 10.0));
        pull(&mut h, at, at + Vec2::new(20.0, 0.0));
        planned(&mut h);
        assert_eq!(via(&h).unwrap(), kept);
        assert_eq!(h.state().ed.undo.len(), undo);
        // With Direct Selection it's drawn too, and isn't among the
        // paths the tool edits.
        h.state_mut().set_selection(&[right]);
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(3);
        // (The outline, and the fill's direction line.)
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 2);
        assert_eq!(h.state().ws.path_edit.route, None);
        assert_eq!(h.state().ws.route_active, Some(uid), "drawn still");
        pull(&mut h, at, at + Vec2::new(20.0, 0.0));
        planned(&mut h);
        assert_eq!(via(&h).unwrap(), kept);
        // On, the tool has it again.
        h.state_mut().run_action(Action::ToggleEditConnections);
        h.state_mut().set_selection(&[right]);
        h.run_steps(3);
        assert_eq!(h.state_mut().editable_path().unwrap().len(), 3);
        assert!(h.state().ws.path_edit.route.is_some());
    }

    #[test]
    fn a_connection_is_clicked_and_reshaped_with_the_selection_tool() {
        use serde_json::json;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            // Real frame times, so two clicks make a double-click.
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        assert!(!s.run_tool("set_document", &json!({ "connect_mm": 20 })).is_error);
        s.set_tool(Tool::Select);
        s.set_selection(&[]);
        // (Clicks here land on art the task bar would cover.)
        s.dock.task_bar = false;
        planned(&mut h);
        let (a, b) = h.state().ed.design.bridges[0];
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        let uid = h.state().ed.doc.shapes[right].uid;
        let screen =
            |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let undo = h.state().ed.undo.len();
        let gap = {
            let s = h.state();
            let left = s.ed.names.iter().position(|n| n == "left").unwrap();
            let x = (shape_bounds(&s.ed.doc.shapes[left]).max.x + shape_bounds(&s.ed.doc.shapes[right]).min.x) / 2.0;
            a.lerp(b, (x - a.x) / (b.x - a.x))
        };
        let via = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let right = s.ed.names.iter().position(|n| n == "right").unwrap();
            s.ed.doc.shapes[right].params.via.clone()
        };
        // Under the pointer it lights up; a click on it selects the
        // object it leads to, and its connection stays shown.
        let mid = screen(&h, gap);
        h.hover_at(mid);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, Some(uid));
        {
            use egui_kittest::kittest::Queryable;
            assert!(h.query_by_label("Reshape this connection").is_some(), "named for assistive tools");
            assert!(h.query_by_label("Thread route point 1").is_none());
        }
        press(&mut h, mid);
        assert_eq!(h.state().sel_indices(), vec![right]);
        assert_eq!(h.state().ws.route_active, Some(uid));
        assert_eq!((via(&h), h.state().ed.undo.len()), (None, undo), "nothing changed yet");
        // A stretch of it pulled, with the Selection tool still in hand:
        // a point there, the object's own route from here.
        h.run_steps(30);
        pull(&mut h, mid, mid + Vec2::new(0.0, 30.0));
        planned(&mut h);
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert_eq!(h.state().ws.borrowed, None);
        let now = via(&h).expect("kept with it");
        assert_eq!(now.len(), 1);
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        assert_eq!(h.state().ws.route_active, Some(uid), "shown still");
        {
            use egui_kittest::kittest::Queryable;
            h.get_by_label("Thread route point 1");
        }
        // The point dragged where it is.
        let at = screen(&h, P::new(now[0].x * 10.0, now[0].y * 10.0));
        pull(&mut h, at, at + Vec2::new(20.0, 0.0));
        planned(&mut h);
        let moved = via(&h).unwrap();
        assert_eq!(moved.len(), 1);
        assert!(moved[0].x > now[0].x + 0.5, "{moved:?} from {now:?}");
        assert_eq!(h.state().ed.undo.len(), undo + 2);
        assert_eq!(h.state().ws.tool, Tool::Select);
        // The object itself is moved by a drag from anywhere else on it.
        let on_it = {
            let s = h.state();
            let right = s.ed.names.iter().position(|n| n == "right").unwrap();
            shape_bounds(&s.ed.doc.shapes[right]).center()
        };
        let from = screen(&h, on_it) + Vec2::new(0.0, 14.0);
        pull(&mut h, from, from + Vec2::new(0.0, 20.0));
        planned(&mut h);
        assert_eq!(via(&h), Some(moved.clone()), "its route as it was");
        assert_eq!(h.state().ed.undo.len(), undo + 3);
        // A double-click on the point takes it out: straight across again.
        let at = screen(&h, P::new(moved[0].x * 10.0, moved[0].y * 10.0));
        double_click(&mut h, at);
        assert_eq!(via(&h), Some(Vec::new()));
        assert_eq!(h.state().ed.undo.len(), undo + 4);
        assert_eq!(h.state().ws.tool, Tool::Select);
        // A route that comes in across the object itself: a drag from a
        // stretch of it there moves the object, as a drag anywhere else
        // on it does, and leaves the route alone.
        let centre = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let right = s.ed.names.iter().position(|n| n == "right").unwrap();
            shape_bounds(&s.ed.doc.shapes[right]).center()
        };
        let c = centre(&h);
        let through = vec![zigzag::params::LinePoint::corner(c.x.round() / 10.0, c.y.round() / 10.0)];
        h.state_mut().set_route(uid, through.clone());
        planned(&mut h);
        let way = h.state().route_of(right).expect("its route");
        assert_eq!(way.anchors.len(), 3);
        let inside = way.anchors[0].p.lerp(way.anchors[1].p, 0.85);
        let b = shape_bounds(&h.state().ed.doc.shapes[right]);
        assert!(inside.x > b.min.x + 5.0 && inside.x < b.max.x && inside.y > b.min.y && inside.y < b.max.y, "{inside:?}");
        let from = screen(&h, inside);
        pull(&mut h, from, from + Vec2::new(0.0, 20.0));
        planned(&mut h);
        assert_eq!(via(&h), Some(through), "its route as it was");
        assert!(centre(&h).y > c.y + 1.0, "the object moved: {:?} from {c:?}", centre(&h));
        assert_eq!(h.state().ed.undo.len(), undo + 6);
        assert_eq!(h.state().ws.tool, Tool::Select);
        // A tool taken up while a point of the connection is dragged is
        // kept: it isn't handed back for the Selection tool when the
        // button comes up.
        let at = screen(&h, c);
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.hover_at(at + Vec2::new(10.0, 0.0));
        h.run_steps(2);
        assert_eq!((h.state().ws.tool, h.state().ws.borrowed), (Tool::Direct, Some(Tool::Select)));
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(1);
        h.drop_at(at + Vec2::new(10.0, 0.0));
        h.run_steps(3);
        assert_eq!((h.state().ws.tool, h.state().ws.borrowed), (Tool::Direct, None));
    }

    #[test]
    fn a_connections_middle_points_pull_out_new_turns() {
        use serde_json::json;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        assert!(!s.run_tool("set_document", &json!({ "connect_mm": 20 })).is_error);
        s.set_tool(Tool::Select);
        s.dock.task_bar = false;
        planned(&mut h);
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        let uid = h.state().ed.doc.shapes[right].uid;
        // A route that turns once, below the gap.
        let c = shape_bounds(&h.state().ed.doc.shapes[right]).center();
        let through = vec![zigzag::params::LinePoint::corner(13.0, 16.0)];
        h.state_mut().set_route(uid, through.clone());
        h.state_mut().set_selection(&[right]);
        planned(&mut h);
        let way = h.state().route_of(right).expect("its route");
        assert_eq!(way.anchors.len(), 3);
        let middles = crate::path_edit::route_middles(&way);
        assert_eq!(middles.len(), 2, "one for each straight stretch");
        let (a, m) = middles[1];
        assert_eq!(a, 1);
        let screen = |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let undo = h.state().ed.undo.len();
        // Dragged from the middle of its second stretch: a new turn,
        // pulled out from there.
        let from = screen(&h, m);
        pull(&mut h, from, from + Vec2::new(40.0, 0.0));
        planned(&mut h);
        let via = h.state().ed.doc.shapes[right].params.via.clone().expect("kept with it");
        assert_eq!(via.len(), 2, "{via:?}");
        assert_eq!((via[0].x, via[0].y), (through[0].x, through[0].y), "the first turn stays");
        let got = h.state().ws.view.to_screen(h.state().ws.canvas_rect, P::new(via[1].x * 10.0, via[1].y * 10.0));
        assert!(got.distance(from + Vec2::new(40.0, 0.0)) < 3.0, "{got:?}");
        assert_eq!(shape_bounds(&h.state().ed.doc.shapes[right]).center(), c, "the object stays");
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        assert_eq!(h.state().ws.tool, Tool::Select);
        // With Direct Selection the middles are there too.
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let way = h.state().route_of(right).unwrap();
        let (_, m) = crate::path_edit::route_middles(&way)[0];
        let from = screen(&h, m);
        pull(&mut h, from, from + Vec2::new(0.0, 30.0));
        planned(&mut h);
        let more = h.state().ed.doc.shapes[right].params.via.clone().unwrap();
        assert_eq!(more.len(), 3, "{more:?}");
    }

    #[test]
    fn a_connection_that_curves_is_picked_along_its_curve() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // A route through one point, which it curves into and out of.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="30mm" viewBox="0 0 80 30">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right_via=0:14:-12:0:12:0" x="60" y="0" width="10" height="10" fill="#aa0000"/>
        </svg>"##;
        h.state_mut()
            .set_document(zigzag::document::Document::from_svg(svg, "route", None).unwrap());
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[]);
        h.state_mut().dock.task_bar = false;
        planned(&mut h);
        let uid = h.state().ed.doc.shapes[1].uid;
        let screen =
            |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let points = h.state().ed.design.routes[0].1.clone();
        assert_eq!(points.len(), 3, "its ends and its point");
        let ways = h.state().connections();
        let sewn = &ways.iter().find(|c| c.uid == uid).expect("its connection").way;
        assert!(sewn.len() > 3, "round its curves: {}", sewn.len());
        // Where it's sewn, between the first end and the point: off the
        // straight line from the one to the other.
        let chord = points[0].lerp(points[1], 0.5);
        let (k, off) = sewn
            .iter()
            .map(|q| q.dist(chord))
            .enumerate()
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .unwrap();
        assert!(off > 15.0, "{off}");
        h.hover_at(screen(&h, sewn[k]));
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, Some(uid), "lit where it's sewn");
        // One pointer there, the hand, with Direct Selection too: not its
        // own arrow painted under it.
        let arrow = |h: &Harness<'_, Studio>, at: Pos2| {
            h.output().shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Path(p) if p.closed && p.points.len() == 7 && p.points[0].distance(at) < 0.5),
            )
        };
        h.state_mut().ws.tool = Tool::Direct;
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, Some(uid));
        assert_eq!(h.output().platform_output.cursor_icon, egui::CursorIcon::PointingHand);
        assert!(!arrow(&h, screen(&h, sewn[k])));
        h.hover_at(screen(&h, chord));
        h.run_steps(3);
        assert_eq!(h.output().platform_output.cursor_icon, egui::CursorIcon::None);
        assert!(arrow(&h, screen(&h, chord)), "its own arrow, off the connection");
        h.state_mut().ws.tool = Tool::Select;
        h.hover_at(screen(&h, chord));
        h.run_steps(3);
        assert_eq!(h.state().ws.route_hover, None, "not where it isn't");
    }

    #[test]
    fn a_connection_just_made_the_objects_is_shown_while_its_plan_is_behind() {
        use serde_json::json;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="16" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(!s.run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        assert!(!s.run_tool("set_document", &json!({ "connect_mm": 20 })).is_error);
        s.set_tool(Tool::Select);
        s.dock.task_bar = false;
        planned(&mut h);
        let (a, b) = h.state().ed.design.bridges[0];
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        let uid = h.state().ed.doc.shapes[right].uid;
        // The planner's connection, clicked: shown with its object.
        h.state_mut().set_selection(&[right]);
        h.state_mut().ws.route_taken = Some(uid);
        h.run_steps(3);
        assert_eq!(h.state().ws.route_active, Some(uid));
        // Made the object's own: the plan in hand hasn't its route yet,
        // and it's shown between the ends it had, through its new point.
        let mid = a.lerp(b, 0.5) + P::new(0.0, 40.0);
        h.state_mut().set_route(uid, vec![zigzag::params::LinePoint::corner(mid.x / 10.0, mid.y / 10.0)]);
        assert!(!h.state().plan_is_current());
        assert!(h.state().ed.design.routes.is_empty());
        let way = h.state().route_of(right).expect("shown still");
        assert_eq!(way.anchors.len(), 3);
        assert!(way.anchors[0].p.dist(a) < 1.0 && way.anchors[2].p.dist(b) < 1.0, "{way:?} between {a:?} and {b:?}");
        planned(&mut h);
        assert_eq!(h.state().ed.design.routes.len(), 1);
        assert_eq!(h.state().ws.route_active, Some(uid));
    }

    #[test]
    fn a_double_click_on_a_fills_direction_line_takes_up_the_fill_angle_tool() {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            // Real frame times, so two clicks make a double-click.
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
        h.run_steps(4);
        let sun = index_of(&h, "sun");
        h.state_mut().dock.task_bar = false;
        h.state_mut().select_index(Some(sun));
        h.state_mut().ed.doc.shapes[sun].params.angle = Some(0.0);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, Tool::Select);
        // With the Selection tool a drag from the middle of the fill, where
        // its line's middle is, moves the fill: the line is left alone.
        let c = screen_center(&h, sun);
        let was = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        drag_by(&mut h, c, Vec2::new(30.0, 0.0));
        let s = h.state();
        assert!(shape_bounds(&s.ed.doc.shapes[sun]).center().x > was.x + 1.0, "moved");
        assert_eq!((s.ed.doc.shapes[sun].params.guide.clone(), s.ed.doc.shapes[sun].params.angle), (None, Some(0.0)));
        assert_eq!(s.ws.tool, Tool::Select);
        // A double-click on the line: the Fill Angle tool, the fill still
        // selected, its line a path with a point in its middle.
        let c = screen_center(&h, sun);
        double_click(&mut h, c + Vec2::new(12.0, 0.0));
        assert_eq!(h.state().ws.tool, Tool::Angle);
        assert_eq!(h.state().sel_indices(), vec![sun]);
        let path = h.state_mut().editable_path().expect("the line alone");
        assert_eq!(path[0].anchors.len(), 3);
        // That point pulled aside bends the line.
        drag_by(&mut h, c, Vec2::new(0.0, -30.0));
        let g = h.state().ed.doc.shapes[sun].params.guide.clone().expect("a line of three points");
        assert_eq!(g.len(), 3);
    }

    /// A design with a route from an object in the closed group "pair"
    /// (the last row in Layers) to "right", and a group of more layers
    /// than the list has room for; "right" selected, which shows its
    /// route. The objects it goes from and to.
    #[cfg(test)]
    fn with_a_route_shown(
        float: bool,
        front: crate::dock::PanelId,
    ) -> (egui_kittest::Harness<'static, Studio>, usize, usize) {
        use crate::dock::{PanelId, Place};
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let others: String = (0..40)
            .map(|k| {
                let (x, y) = (k % 10 * 8, 40 + k / 10 * 8);
                format!(r##"<rect id="other{k}" x="{x}" y="{y}" width="5" height="5" fill="#0000aa"/>"##)
            })
            .collect();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80">
            <g id="pair"><rect id="mate" x="0" y="14" width="10" height="10" fill="#aa0000"/>
            <rect id="left_keep=1" x="0" y="0" width="10" height="10" fill="#aa0000"/></g>
            <rect id="right_keep=1_via=0:-20" x="60" y="0" width="10" height="10" fill="#aa0000"/>
            <g id="rest">{others}</g></svg>"##
        );
        let s = h.state_mut();
        s.set_document(zigzag::document::Document::from_svg(&svg, "route", None).unwrap());
        s.layout.expanded.clear();
        s.dock.reveal(PanelId::Objects);
        s.dock.active[PanelId::Objects.index()] = Some(front);
        if float {
            s.dock.move_panel(PanelId::Objects, Place::Float, None);
        }
        s.set_tool(Tool::Select);
        for _ in 0..200 {
            h.run_steps(1);
            if h.state().plan_is_current() && !h.state().ed.design.routes.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(4);
        // Nothing selected: no route shown, nothing marked.
        assert_eq!(h.state().ws.route_active, None);
        assert_eq!(h.state().ws.route_ends, None);
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        h.state_mut().set_selection(&[right]);
        h.run_steps(4);
        let (from, to) = h.state().ws.route_ends.expect("marked with its object selected");
        let from = from.expect("and where it comes from");
        let name = |h: &egui_kittest::Harness<'_, Studio>, uid| {
            let s = h.state();
            let i = s.ed.doc.shapes.iter().position(|x| x.uid == uid).unwrap();
            s.ed.names[i].clone()
        };
        assert_eq!(name(&h, to), "right");
        assert!(["left", "mate"].contains(&name(&h, from).as_str()));
        assert_eq!(h.state().ws.route_active, Some(to));
        (h, from, to)
    }

    /// Press and let go at `at`.
    #[cfg(test)]
    fn press(h: &mut egui_kittest::Harness<'_, Studio>, at: Pos2) {
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
    }

    /// The row in Layers of the object `uid`, if it's in view.
    #[cfg(test)]
    fn row_of(h: &egui_kittest::Harness<'_, Studio>, uid: usize) -> Option<Rect> {
        use egui_kittest::kittest::Queryable;
        let s = h.state();
        let i = s.ed.doc.shapes.iter().position(|x| x.uid == uid)?;
        h.query_all_by_role_and_label(egui::accesskit::Role::ListItem, &s.ed.names[i])
            .map(|n| n.rect())
            .next()
    }

    #[test]
    fn a_selected_objects_connection_stays_while_the_panels_are_used() {
        use crate::dock::PanelId;
        // (The panel over the canvas too, where a press is within it.)
        for float in [false, true] {
            let (mut h, from, to) = with_a_route_shown(float, PanelId::Objects);
            assert!(row_of(&h, from).is_none(), "in a closed group");
            // Its group opened by its arrow, to look for where it comes from.
            let group = egui_kittest::kittest::Queryable::query_all_by_role_and_label(
                &h,
                egui::accesskit::Role::ListItem,
                "pair",
            )
            .map(|n| n.rect())
            .next()
            .expect("the group's row");
            let arrow = crate::dock::group_arrow(&h.ctx, group);
            assert_eq!(h.state().ws.canvas_rect.contains(arrow), float);
            press(&mut h, arrow);
            assert_eq!(h.state().ws.route_active, Some(to), "float: {float}");
            assert_eq!(h.state().ws.route_ends, Some((Some(from), to)));
            assert!(h.state().run_open("pair", 0), "the press was the arrow's");
            assert!(row_of(&h, from).is_some_and(|row| row.top() > group.top()));
            // Another layer selected: it's that one's connection, if it
            // has a route, that shows.
            let other = h.state().ed.names.iter().position(|n| n == "other3").unwrap();
            h.state_mut().set_selection(&[other]);
            h.run_steps(2);
            assert_eq!(h.state().ws.route_active, None);
            assert_eq!(h.state().ws.route_ends, None);
        }
    }

    #[test]
    fn a_connection_shown_is_let_go_with_its_document_and_when_its_gone() {
        use crate::dock::PanelId;
        // Another tab, whose objects have the same uids.
        let (mut h, _, _) = with_a_route_shown(false, PanelId::Objects);
        h.state_mut().new_tab();
        assert_eq!(h.state().ws.route_active, None);
        assert_eq!(h.state().ws.route_ends, None);
        // Another document in this one.
        let (mut h, _, _) = with_a_route_shown(false, PanelId::Sequence);
        let doc = h.state().blank_document();
        h.state_mut().set_document(doc);
        assert_eq!(h.state().ws.route_active, None);
        // Cut, as from its row in Layers: there's no connection to have.
        let (mut h, from, _) = with_a_route_shown(false, PanelId::Objects);
        let i = h
            .state()
            .ed.doc
            .shapes
            .iter()
            .position(|s| s.uid == from)
            .unwrap();
        h.state_mut()
            .structural(|d| {
                d.shapes[i].params.trim = Some(true);
                Ok(())
            })
            .unwrap();
        planned(&mut h);
        assert_eq!(h.state().ws.route_active, None);
        assert_eq!(h.state().ws.route_ends, None);
    }

    #[test]
    fn a_pending_plan_keeps_the_connection_shown() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="30mm" viewBox="0 0 80 30">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right_via=0:20" x="60" y="0" width="10" height="10" fill="#aa0000"/>
        </svg>"##;
        h.state_mut()
            .set_document(zigzag::document::Document::from_svg(svg, "route", None).unwrap());
        h.state_mut().set_tool(Tool::Select);
        h.state_mut().set_selection(&[1]);
        h.run_steps(4);
        let uid = h.state().ed.doc.shapes[1].uid;
        assert_eq!(h.state().ed.design.routes.len(), 1);
        assert_eq!(h.state().ws.route_active, Some(uid));
        let ends = h.state().ws.route_ends;
        assert!(ends.is_some());
        // Hold the pending flag for a frame, independent of worker timing.
        h.state_mut().ed.planner.pending = true;
        h.run_steps(1);
        assert!(!h.state().plan_is_current());
        assert_eq!(h.state().ws.route_active, Some(uid));
        assert_eq!(h.state().ws.route_ends, ends);
    }

    #[test]
    fn a_thread_route_is_reshaped_with_the_path_tools() {
        use serde_json::json;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="20mm" viewBox="0 0 80 20">
            <rect id="left" x="0" y="0" width="10" height="10" fill="#aa0000"/>
            <rect id="right" x="60" y="0" width="10" height="10" fill="#aa0000"/></svg>"##;
        let s = h.state_mut();
        assert!(
            !s.run_tool("add_svg", &json!({ "svg": svg, "replace": true }))
                .is_error
        );
        assert!(
            !s.run_tool(
                "set_object",
                &json!({ "object": "right", "route_mm": [[0.0, 20.0]] })
            )
            .is_error
        );
        s.set_tool(Tool::Direct);
        s.set_selection(&[]);
        planned(&mut h);
        let via = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let i = s.ed.names.iter().position(|n| n == "right").unwrap();
            s.ed.doc.shapes[i].params.via.clone().unwrap()
        };
        let screen =
            |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        // Its object not selected: its point isn't there to take hold of.
        let undo = h.state().ed.undo.len();
        let at = screen(&h, P::new(0.0, 200.0));
        pull(&mut h, at, at + Vec2::new(0.0, 40.0));
        assert_eq!(via(&h), [zigzag::params::LinePoint::corner(0.0, 20.0)]);
        assert_eq!(h.state().ed.undo.len(), undo);
        // Selected: its one point, dragged 10 mm down, and the route goes
        // through there.
        let right = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        h.state_mut().set_selection(&[right]);
        h.run_steps(3);
        let slot = h.state().ws.path_edit.route.clone().expect("its route, in its path");
        let at = screen(&h, P::new(0.0, 200.0));
        let to = screen(&h, P::new(0.0, 300.0));
        pull(&mut h, at, to);
        planned(&mut h);
        let v = via(&h);
        assert_eq!(v.len(), 1);
        assert!((v[0].x).abs() < 0.3 && (v[0].y - 30.0).abs() < 0.3, "{v:?}");
        assert_eq!(h.state().ed.undo.len(), undo + 1, "one step");
        // The outline's own points are still the outline's.
        let path = h.state_mut().editable_path().unwrap();
        assert_eq!(path.len(), slot.at + 1);
        assert_eq!(path[0].anchors.len(), 4);
        // A straight stretch of it, dragged from its middle: a point more.
        let (_, way) = h.state().ed.design.routes[0].clone();
        let mid = screen(&h, way[1].lerp(way[2], 0.5));
        pull(&mut h, mid, mid + Vec2::new(0.0, 40.0));
        planned(&mut h);
        assert_eq!(via(&h).len(), 2, "{:?}", via(&h));
        // The Anchor Point tool, dragged from a point: the thread goes
        // through it in a curve, and is sewn so.
        h.state_mut().set_tool(Tool::Anchor);
        h.run_steps(2);
        let q = via(&h)[0];
        let at = screen(&h, P::new(q.x * 10.0, q.y * 10.0));
        pull(&mut h, at, at + Vec2::new(30.0, 0.0));
        planned(&mut h);
        let v = via(&h);
        assert_eq!(v.len(), 2);
        assert!(v[0].h_out.0 > 0.5 && v[0].h_in.0 < -0.5, "{v:?}");
        assert_eq!((v[0].x, v[0].y), (q.x, q.y), "where it was");
        let name = h.state().ed.names.iter().position(|n| n == "right").unwrap();
        assert!(
            h.state().ed.doc.shapes[name].params.tokens().iter().any(|t| t.starts_with("via=") && t.matches(':').count() >= 6),
            "kept with its handles"
        );
        // A point of it picked and deleted: gone from the route; its ends
        // can't be.
        h.state_mut().set_tool(Tool::Direct);
        h.run_steps(2);
        let q = via(&h)[1];
        let at = screen(&h, P::new(q.x * 10.0, q.y * 10.0));
        press(&mut h, at);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1);
        h.key_press(egui::Key::Delete);
        h.run_steps(3);
        planned(&mut h);
        assert_eq!(via(&h).len(), 1);
        let undo = h.state().ed.undo.len();
        let (_, way) = h.state().ed.design.routes[0].clone();
        h.state_mut().set_tool(Tool::DeleteAnchor);
        h.run_steps(2);
        let end = screen(&h, way[0]);
        press(&mut h, end);
        assert_eq!(via(&h).len(), 1);
        assert_eq!(h.state().ed.undo.len(), undo);
        assert_eq!(h.state().ed.design.routes.len(), 1);
    }
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn a_trackpad_flick_moves_the_content_in_the_frame_it_comes_in() {
        use egui::{Event, MouseWheelSource, MouseWheelUnit, TouchPhase};
        let wheel = |unit, dy: f32| Event::MouseWheel {
            unit,
            delta: egui::vec2(0.0, dy),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        // How far egui scrolls in the frame a flick comes in.
        let first_frame = |events: Vec<Event>| {
            let ctx = egui::Context::default();
            let mut moved = egui::Vec2::ZERO;
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| moved = ui.input(|i| i.smooth_scroll_delta));
            out.textures_delta.clear();
            moved.y
        };
        let flick = vec![wheel(MouseWheelUnit::Point, 30.0)];
        let mut split = flick.clone();
        immediate_scrolling(&mut split);
        assert!(first_frame(flick) < 29.0, "egui on its own eases it in");
        assert!(
            (first_frame(split.clone()) - 30.0).abs() < 1e-3,
            "all of it, at once"
        );
        assert!(split.len() >= 4);
        // A wheel's notch keeps its easing; a small step is left as it is.
        let mut other = vec![
            wheel(MouseWheelUnit::Line, 1.0),
            wheel(MouseWheelUnit::Point, 5.0),
        ];
        immediate_scrolling(&mut other);
        assert_eq!(other.len(), 2);
    }

    pub(crate) fn studio(select: Option<usize>) -> Harness<'static, Studio> {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), select),
            );
        h.run_steps(4);
        h
    }

    fn index_of(h: &Harness<'_, Studio>, name: &str) -> usize {
        h.state()
            .ed.names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{name} not in {:?}", h.state().ed.names))
    }

    fn kind(h: &Harness<'_, Studio>, i: usize) -> Option<Kind> {
        h.state().ed.doc.shapes[i].params.kind
    }

    #[test]
    fn selecting_does_not_create_undo_steps() {
        for sel in 0..4 {
            let h = studio(Some(sel));
            assert!(
                h.state().ed.undo.is_empty(),
                "selecting shape {sel} registered an edit"
            );
            assert!(!h.state().ed.modified);
        }
    }

    #[test]
    fn type_buttons_change_stitch_type_and_undo_restores() {
        let mut h = studio(None);
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.run_steps(2);
        assert_eq!(kind(&h, sun), Some(Kind::Fill));
        let before = h.state().ed.design.stitch_count();

        h.get_by_label("Run").click();
        h.run_steps(3);
        assert_eq!(kind(&h, sun), Some(Kind::Run));
        assert_ne!(
            h.state().ed.design.stitch_count(),
            before,
            "design was re-planned"
        );
        assert!(h.state().ed.modified);

        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(kind(&h, sun), Some(Kind::Fill));
        assert_eq!(h.state().ed.design.stitch_count(), before);

        h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z);
        h.run_steps(3);
        assert_eq!(kind(&h, sun), Some(Kind::Run));

        // An 11 mm disc is too wide for a satin column: it's filled, and the
        // checks say why.
        h.get_by_label("Satin").click();
        h.run_steps(3);
        assert_eq!(kind(&h, sun), Some(Kind::Satin));
        assert!(
            h.state()
                .ed.issues
                .iter()
                .any(|x| x.shape == Some(sun)
                    && x.level == Level::Warning
                    && x.message.starts_with(zigzag::checks::SAID_FILLED))
        );
        // And the panel says so under the stitch types.
        h.get_by_label_contains(zigzag::checks::SAID_FILLED);
    }

    #[test]
    fn a_text_too_wide_for_satin_says_its_filled_once() {
        // Big bold letters, several of them too wide for satin: one warning
        // under the stitch types, which opens to what's said of each.
        use zigzag::checks::SAID_FILLED;
        let mut h = studio(None);
        let _ = h.state_mut().run_tool(
            "add_text",
            &serde_json::json!({ "text": "CAMP", "size_mm": 60.0, "bold": true }),
        );
        let text = h.state().ed.doc.shapes.len() - 1;
        h.state_mut().set_selection(&[text]);
        h.state_mut().set_kind_selected(Kind::Satin);
        h.run_steps(6);
        let said: std::collections::BTreeSet<String> = h
            .state()
            .ed.issues
            .iter()
            .filter(|x| x.shape == Some(text) && x.message.starts_with(SAID_FILLED))
            .map(|x| x.message.clone())
            .collect();
        assert!(said.len() > 1, "{said:?}");
        h.get_by_label(SAID_FILLED).click();
        h.run_steps(4);
        let all = said.iter().map(String::as_str).collect::<Vec<_>>();
        assert!(h.query_by_label(SAID_FILLED).is_none(), "it's open");
        let open = h.query_all_by_label_contains(all[0]);
        assert_eq!(open.count(), 1);
        for s in all {
            h.get_by_label_contains(s);
        }
    }

    #[test]
    fn keyboard_shortcuts_set_type() {
        let mut h = studio(None);
        let swoosh = index_of(&h, "swoosh");
        h.state_mut().select_index(Some(swoosh));
        h.run_steps(1);
        let (undo, stitches) = (h.state().ed.undo.len(), h.state().ed.design.stitch_count());
        h.key_press(Key::R);
        h.run_steps(2);
        assert_eq!(kind(&h, swoosh), Some(Kind::Run));
        // An edit like any other: undoable, unsaved, and re-planned.
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        assert!(h.state().ed.modified);
        assert_ne!(h.state().ed.design.stitch_count(), stitches);
        // Fill isn't offered for open strokes, so F does nothing.
        h.key_press(Key::F);
        h.run_steps(2);
        assert_eq!(kind(&h, swoosh), Some(Kind::Run));
    }

    #[test]
    fn list_and_canvas_clicks_select_objects() {
        let mut h = studio(None);
        h.get_by_label("swoosh").click();
        h.run_steps(2);
        assert_eq!(h.state().sel_index(), Some(index_of(&h, "swoosh")));

        let sun = index_of(&h, "sun");
        let c = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        let at = h.state().ws.view.to_screen(h.state().ws.canvas_rect, c);
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(2);
        assert_eq!(h.state().sel_index(), Some(sun));
    }

    #[test]
    fn fill_angle_delete_stays_on_the_line_for_menu_and_keyboard() {
        for via_menu in [false, true] {
            let mut h = studio(None);
            let i = index_of(&h, "sun");
            let uid = h.state().ed.doc.shapes[i].uid;
            h.state_mut().select_index(Some(i));
            h.state_mut().set_tool(Tool::Angle);
            h.run_steps(3);
            let p = screen_center(&h, i);
            drag_through(&mut h, &[p, p + Vec2::new(0.0, -12.0), p + Vec2::new(0.0, -34.0)]);
            assert!(h.state().ed.doc.shapes[i].params.guide.is_some());
            for _ in 0..2 {
                if via_menu {
                    h.state_mut().run_action(crate::commands::Action::Delete);
                } else {
                    h.key_press(Key::Delete);
                }
                h.run_steps(3);
                assert_eq!(h.state().ed.doc.shapes[i].uid, uid);
                assert!(h.state().ed.doc.shapes[i].params.guide.is_none());
                assert_eq!(h.state().ed.undo.len(), 2);
            }
            assert!(h.state_mut().apply_history(History::Undo));
            h.run_steps(3);
            assert!(h.state().ed.doc.shapes[i].params.guide.is_some());
        }
    }

    #[test]
    fn nudging_the_straight_fill_midpoint_bends_it_as_dragging_does() {
        let mut h = studio(None);
        let i = index_of(&h, "sun");
        h.state_mut().select_index(Some(i));
        h.state_mut().set_tool(Tool::Angle);
        h.run_steps(3);
        let p = screen_center(&h, i);
        drag_through(&mut h, &[p]);
        h.key_press(Key::ArrowUp);
        h.run_steps(3);
        let line = zigzag::design::fill_line_path(&h.state().ed.doc.shapes[i]).unwrap();
        assert_eq!(line.anchors.len(), 3);
        assert!(line.anchors[1].has_handles());
        assert_eq!(h.state().ed.undo.len(), 1);
        assert!(h.state_mut().apply_history(History::Undo));
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes[i].params.guide.is_none());
    }

    #[test]
    fn angle_tool_drag_sets_fill_angle() {
        let mut h = studio(None);
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.state_mut().ws.tool = Tool::Angle;
        h.run_steps(2);
        // (From beside its middle: the line's middle point is there, and
        // a drag from that bends the line.)
        let c = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        let a = h.state().ws.view.to_screen(h.state().ws.canvas_rect, c) + Vec2::new(-30.0, 30.0);
        let steps = [a, a + Vec2::new(20.0, 20.0), a + Vec2::new(60.0, 60.0)];
        h.hover_at(steps[0]);
        h.run_steps(1);
        h.drag_at(steps[0]);
        h.run_steps(1);
        for &p in &steps[1..] {
            h.hover_at(p);
            h.run_steps(1);
        }
        h.drop_at(steps[2]);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[sun].params.angle, Some(45.0));
        assert_eq!(h.state().ed.undo.len(), 1, "one drag = one undo step");
    }

    /// Drag the pointer through `steps`, a frame at each.
    fn drag_through(h: &mut Harness<'_, Studio>, steps: &[Pos2]) {
        h.hover_at(steps[0]);
        h.run_steps(1);
        h.drag_at(steps[0]);
        h.run_steps(1);
        for &p in &steps[1..] {
            h.hover_at(p);
            h.run_steps(1);
        }
        h.drop_at(steps[steps.len() - 1]);
        h.run_steps(3);
    }

    #[test]
    fn the_angle_tools_line_is_a_path_bent_and_given_points() {
        let mut h = studio(None);
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.state_mut().ws.tool = Tool::Angle;
        h.state_mut().ed.doc.shapes[sun].params.angle = Some(0.0);
        h.run_steps(2);
        let on = |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let c = shape_bounds(&h.state().ed.doc.shapes[sun]).center();
        let a = on(&h, c);
        let rows = |h: &Harness<'_, Studio>| zigzag::design::fill_line(&h.state().ed.doc.shapes[sun]);
        assert_eq!(rows(&h), None, "an angle, to begin with");

        // It has a point at each end and one in its middle, there to be
        // pulled. A click on that one picks it: nothing's changed yet.
        let path = h.state_mut().editable_path().expect("the line alone");
        assert_eq!(path[0].anchors.len(), 3);
        assert!(path[0].anchors[1].p.dist(c) < 1e-6, "its middle");
        drag_through(&mut h, &[a]);
        assert_eq!(h.state().ed.doc.shapes[sun].params.guide, None);
        assert_eq!(h.state().ed.undo.len(), 0);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1, "the middle point is picked");
        // (It's only shown, not the fill's yet: taking it out changes
        // nothing, and is no step to undo.)
        h.key_press(Key::Delete);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes[sun].params.guide, None);
        assert_eq!(h.state().ed.undo.len(), 0, "nothing to undo");
        // Dragged to one side: the line bends that way, smoothly, and
        // the rows with it.
        drag_through(&mut h, &[a, a + Vec2::new(0.0, -12.0), a + Vec2::new(0.0, -30.0)]);
        let s = h.state();
        let g = s.ed.doc.shapes[sun].params.guide.clone().expect("a line of three points");
        assert_eq!(g.len(), 3, "{g:?}");
        assert!(g[1].h_in != (0.0, 0.0) && g[1].h_out != (0.0, 0.0), "a smooth point: {g:?}");
        assert_eq!(g[1].h_in.1, 0.0, "it leaves the way the line goes: {g:?}");
        let line = rows(&h).unwrap();
        let top = s.ws.view.to_design(s.ws.canvas_rect, a + Vec2::new(0.0, -30.0));
        let near = line.iter().map(|q| q.dist(top)).fold(f64::MAX, f64::min);
        assert!(near < 3.0, "the line passes under the pointer: {near}");
        assert_eq!(s.ed.doc.shapes[sun].params.angle, Some(0.0), "the way it goes, end to end");
        assert_eq!(s.ed.undo.len(), 1, "the drag: one undo step");
        assert!(s.ed.doc.to_svg().unwrap().contains("guide="), "saved with the fill");
        // A click on the line between two of its points: another point.
        let sp = zigzag::design::fill_line_path(&h.state().ed.doc.shapes[sun]).unwrap();
        let between = on(&h, zigzag::bezier::cubic_at(&sp.cubic(0, 1), 0.5));
        drag_through(&mut h, &[between]);
        assert_eq!(h.state().ed.doc.shapes[sun].params.guide.as_ref().map(Vec::len), Some(4));
        assert_eq!(h.state().ed.undo.len(), 2);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        // (The bent point picked again.)
        let bent = on(&h, top);
        drag_through(&mut h, &[bent]);
        assert_eq!(h.state().ws.path_edit.selected.len(), 1);

        // Delete takes the picked point away: two points, a straight line,
        // an angle again.
        h.key_press(Key::Delete);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes[sun].params.guide, None);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes[sun].params.guide.as_ref().map(Vec::len), Some(3));

        // An end dragged: the line goes there.
        let end = *rows(&h).unwrap().last().unwrap();
        let e = on(&h, end);
        drag_through(&mut h, &[e, e + Vec2::new(4.0, 10.0), e + Vec2::new(8.0, 24.0)]);
        let now = *rows(&h).unwrap().last().unwrap();
        let want = h.state().ws.view.to_design(h.state().ws.canvas_rect, e + Vec2::new(8.0, 24.0));
        assert!(now.dist(want) < 3.0, "{now:?} for {want:?}");

        // A drag away from the line sets the angle, and the line goes
        // round with it, its ends that way.
        let was = zigzag::design::fill_line_path(&h.state().ed.doc.shapes[sun]).unwrap();
        let off = a + Vec2::new(-70.0, 60.0);
        drag_through(&mut h, &[off, off + Vec2::new(20.0, 20.0), off + Vec2::new(60.0, 60.0)]);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[sun].params.angle, Some(45.0));
        let now = zigzag::design::fill_line_path(&s.ed.doc.shapes[sun]).expect("still a line");
        assert_eq!(now.anchors.len(), was.anchors.len());
        let way = now.anchors[now.anchors.len() - 1].p - now.anchors[0].p;
        assert!((way.y.atan2(way.x).to_degrees() - 45.0).abs() < 1.0, "{way:?}");

        // Undo: the line as it was.
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(2);
        assert_eq!(zigzag::design::fill_line_path(&h.state().ed.doc.shapes[sun]).as_ref(), Some(&was));

        // An Arc, the angle dragged: an arc again, laid that way.
        h.state_mut()
            .structural(|d| d.lay_rows(&[sun], zigzag::document::RowShape::Arc).map(|_| ()))
            .unwrap();
        h.run_steps(3);
        drag_through(&mut h, &[off, off + Vec2::new(20.0, -20.0), off + Vec2::new(60.0, -60.0)]);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[sun].params.angle, Some(-45.0));
        assert_eq!(s.ed.doc.row_shape(sun), Some((zigzag::document::RowShape::Arc, false)));
    }

    #[test]
    fn the_angle_tools_line_bends_round_through_a_smooth_point_and_a_peaks_point_stays_one() {
        let mut h = studio(None);
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.state_mut().ws.tool = Tool::Angle;
        h.state_mut().ed.doc.shapes[sun].params.angle = Some(0.0);
        h.run_steps(2);
        let on = |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let line = |h: &Harness<'_, Studio>| zigzag::design::fill_line_path(&h.state().ed.doc.shapes[sun]).unwrap();
        // How far from round: the most the line strays from the circle
        // through its ends and middle point, of that circle's radius.
        let off_round = |sp: &zigzag::bezier::SubPath| {
            let [a, m, b] = [0, 1, 2].map(|k| sp.anchors[k].p);
            let d = 2.0 * (a.x * (m.y - b.y) + m.x * (b.y - a.y) + b.x * (a.y - m.y));
            let (a2, m2, b2) = (a.dot(a), m.dot(m), b.dot(b));
            let c = P::new(
                (a2 * (m.y - b.y) + m2 * (b.y - a.y) + b2 * (a.y - m.y)) / d,
                (a2 * (b.x - m.x) + m2 * (a.x - b.x) + b2 * (m.x - a.x)) / d,
            );
            let r = c.dist(m);
            let pts = zigzag::svg::flatten_bez(&vec![sp.clone()]).pop().unwrap().0;
            pts.iter().map(|q| (q.dist(c) - r).abs()).fold(0.0, f64::max) / r
        };
        // The straight line's middle pulled aside: an arc of a circle,
        // its ends curving into it.
        let c = on(&h, shape_bounds(&h.state().ed.doc.shapes[sun]).center());
        drag_through(&mut h, &[c, c + Vec2::new(0.0, -12.0), c + Vec2::new(0.0, -30.0)]);
        let bent = line(&h);
        assert_eq!(bent.anchors.len(), 3);
        assert!(bent.anchors[0].has_handles() && bent.anchors[2].has_handles(), "{bent:?}");
        assert!(off_round(&bent) < 0.01, "round: {}", off_round(&bent));
        // Pulled further (a smooth point of the fill's line now): only the
        // line through it bends, round still.
        let m = on(&h, bent.anchors[1].p);
        drag_through(&mut h, &[m, m + Vec2::new(0.0, -10.0), m + Vec2::new(0.0, -25.0)]);
        let more = line(&h);
        let rise = |sp: &zigzag::bezier::SubPath| sp.anchors[0].p.y - sp.anchors[1].p.y;
        assert!(rise(&more) > rise(&bent) * 1.4, "{} then {}", rise(&bent), rise(&more));
        assert!(off_round(&more) < 0.03, "round still: {} {more:?}", off_round(&more));
        assert_eq!(h.state().ed.undo.len(), 2);

        // A Peak's point is a corner: dragged, it moves, and the line
        // stays two straight halves.
        h.state_mut()
            .structural(|d| d.lay_rows(&[sun], zigzag::document::RowShape::Peak).map(|_| ()))
            .unwrap();
        h.run_steps(3);
        let peak = line(&h);
        let tip = on(&h, peak.anchors[1].p);
        drag_through(&mut h, &[tip, tip + Vec2::new(0.0, -8.0), tip + Vec2::new(0.0, -20.0)]);
        let now = line(&h);
        assert!(now.anchors.iter().all(|a| !a.has_handles()), "{now:?}");
        assert!(rise(&now) > rise(&peak), "{} then {}", rise(&peak), rise(&now));

        // A Wave's crest dragged higher: it stays smooth, and the line
        // past the middle doesn't move.
        h.state_mut()
            .structural(|d| d.lay_rows(&[sun], zigzag::document::RowShape::Wave).map(|_| ()))
            .unwrap();
        h.run_steps(3);
        let wave = line(&h);
        let crest = on(&h, wave.anchors[1].p);
        drag_through(&mut h, &[crest, crest + Vec2::new(0.0, -8.0), crest + Vec2::new(0.0, -16.0)]);
        let now = line(&h);
        assert_eq!(now.anchors.len(), 5);
        assert!(now.anchors[1].p.y < wave.anchors[1].p.y - 1.0, "{now:?}");
        assert!(now.anchors[1].is_smooth(), "{now:?}");
        assert_eq!(&now.anchors[3..], &wave.anchors[3..], "the trough and the far end stay");
    }

    #[test]
    fn the_angle_tools_straight_line_turns_by_its_ends() {
        let mut h = studio(None);
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.state_mut().ws.tool = Tool::Angle;
        h.state_mut().ed.doc.shapes[sun].params.angle = Some(0.0);
        h.run_steps(2);
        let path = h.state_mut().editable_path().expect("the line alone");
        assert_eq!(path.len(), 1);
        assert_eq!(path[0].anchors.len(), 3, "its ends, and its middle");
        let (from, to) = (path[0].anchors[0].p, path[0].anchors[2].p);
        // Its far end taken a quarter turn round its near one.
        let turned = from + (to - from).perp();
        let on = |h: &Harness<'_, Studio>, q: P| h.state().ws.view.to_screen(h.state().ws.canvas_rect, q);
        let (e, t) = (on(&h, to), on(&h, turned));
        drag_through(&mut h, &[e, e + (t - e) * 0.5, t]);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes[sun].params.guide, None, "still straight: an angle");
        let deg = s.ed.doc.shapes[sun].params.angle.unwrap();
        assert!((deg.abs() - 90.0).abs() < 2.0, "{deg}");
    }

    #[test]
    fn clicks_select_whole_groups_and_command_click_one_object() {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/groups.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        // (Layers in front, as this is about its list.)
        h.state_mut().dock.active[crate::dock::PanelId::Objects.index()] = Some(crate::dock::PanelId::Objects);
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes.len(), 7);
        let petal = 0;
        let flower = h.state().group_members("flower");
        assert_eq!(flower.len(), 5);
        let at = h.state().ws.view.to_screen(
            h.state().ws.canvas_rect,
            shape_bounds(&h.state().ed.doc.shapes[petal]).center(),
        );
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(2);
        let mut sel = h.state().sel_indices();
        sel.sort_unstable();
        assert_eq!(
            sel, flower,
            "a click selects the outermost group, not the whole layer"
        );

        h.key_down(Key::Escape);
        h.run_steps(1);
        h.state_mut().click_select(petal, false, true);
        h.run_steps(1);
        assert_eq!(
            h.state().sel_indices(),
            vec![petal],
            "⌘-click picks one object"
        );

        // The Layers panel lists the groups.
        h.get_by_label("flower");
        h.get_by_label("Group");
    }

    fn groups_studio() -> Harness<'static, Studio> {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/groups.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            // Real frame times, so two clicks make a double-click.
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        h.run_steps(4);
        h
    }

    pub(crate) fn screen_center(h: &Harness<'_, Studio>, i: usize) -> Pos2 {
        h.state().ws.view.to_screen(
            h.state().ws.canvas_rect,
            shape_bounds(&h.state().ed.doc.shapes[i]).center(),
        )
    }

    fn drag_by(h: &mut Harness<'_, Studio>, from: Pos2, by: Vec2) {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for k in 1..=4 {
            h.hover_at(from + by * (k as f32 / 4.0));
            h.run_steps(1);
        }
        h.drop_at(from + by);
        h.run_steps(3);
    }

    pub(crate) fn double_click(h: &mut Harness<'_, Studio>, at: Pos2) {
        h.hover_at(at);
        // Long enough after any earlier click not to make a triple-click.
        h.run_steps(30);
        for _ in 0..2 {
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(1);
        }
        h.run_steps(2);
    }

    fn sorted_sel(h: &Harness<'_, Studio>) -> Vec<usize> {
        let mut v = h.state().sel_indices();
        v.sort_unstable();
        v
    }

    #[test]
    fn dragging_moves_the_whole_group_until_you_go_into_it() {
        let mut h = groups_studio();
        // Clicks here land on art the task bar would cover.
        h.state_mut().dock.task_bar = false;
        let petal = 0;
        let flower = h.state().group_members("flower");
        let petals = h.state().group_members("petals");
        let center_of =
            |h: &Harness<'_, Studio>, i: usize| shape_bounds(&h.state().ed.doc.shapes[i]).center();
        let before: Vec<P> = (0..7).map(|i| center_of(&h, i)).collect();

        // A plain drag on a petal moves the whole flower.
        let at = screen_center(&h, petal);
        drag_by(&mut h, at, Vec2::new(60.0, 0.0));
        assert_eq!(sorted_sel(&h), flower);
        for (i, b) in before.iter().enumerate() {
            let moved = (center_of(&h, i) - *b).len() > 1.0;
            assert_eq!(moved, flower.contains(&i), "object {i}");
        }
        assert_eq!(h.state().ed.undo.len(), 1);

        // Double-click goes into the flower: a click now picks the petals group.
        let at = screen_center(&h, petal);
        double_click(&mut h, at);
        assert_eq!(h.state().ed.isolated, vec!["flower".to_string()]);
        assert_eq!(sorted_sel(&h), petals);
        h.get_by_label("Exit Group");

        // Again: into the petals, and a drag moves one petal.
        let at = screen_center(&h, petal);
        double_click(&mut h, at);
        assert_eq!(
            h.state().ed.isolated,
            vec!["flower".to_string(), "petals".to_string()]
        );
        assert_eq!(sorted_sel(&h), vec![petal]);
        let other = center_of(&h, 1);
        let mine = center_of(&h, petal);
        let at = screen_center(&h, petal);
        drag_by(&mut h, at, Vec2::new(0.0, 50.0));
        assert!((center_of(&h, petal) - mine).len() > 1.0, "the petal moved");
        assert!(
            (center_of(&h, 1) - other).len() < 1e-6,
            "its neighbour didn't"
        );

        // Esc backs out one level at a time, selecting the group it left.
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().ed.isolated, vec!["flower".to_string()]);
        assert_eq!(sorted_sel(&h), petals);
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().ed.isolated.is_empty());
        assert_eq!(sorted_sel(&h), flower);

        // Select All inside a group means the group.
        let at = screen_center(&h, petal);
        double_click(&mut h, at);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
        h.run_steps(2);
        assert_eq!(sorted_sel(&h), flower);

        // Clicking art outside the group leaves it.
        let line = 5;
        assert!(!flower.contains(&line));
        let at = screen_center(&h, line);
        drag_by(&mut h, at, Vec2::ZERO);
        assert!(h.state().ed.isolated.is_empty());
        let lines = h
            .state()
            .group_members(&h.state().ed.doc.shapes[line].groups[0]);
        assert_eq!(sorted_sel(&h), lines);
    }

    /// Every machine format on the Export menu also opens, and places into
    /// another design, with every stitch where the file has it.
    #[test]
    fn machine_files_open_and_place_stitch_for_stitch() {
        use std::collections::HashSet;
        use zigzag::formats::read::read_stitch_file;
        use zigzag::geom::Bounds;
        let dir = std::env::temp_dir().join(format!("tl-machine-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let badge = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut source = Studio::with_file(Some(badge.clone()), None);
        let bounds = |pts: &[P]| {
            let mut b = Bounds::empty();
            pts.iter().for_each(|p| b.add(*p));
            b
        };
        // Every stitch of the file is in the plan, the whole design moved
        // by one shift (a file's origin isn't the hoop's center).
        let same_stitches = |s: &mut Studio, file: &[P], what: &str| {
            s.plan_now();
            let plan: Vec<P> = s
                .ed.design
                .blocks
                .iter()
                .flat_map(|b| b.runs.iter().flat_map(|r| r.pts.iter().copied()))
                .collect();
            let shift = bounds(&plan).min - bounds(file).min;
            let have: HashSet<(i64, i64)> = plan
                .iter()
                .map(|q| {
                    let q = *q - shift;
                    assert!(
                        (q.x - q.x.round()).abs() < 0.01 && (q.y - q.y.round()).abs() < 0.01,
                        "{what}: {q:?} is off the file's 0.1 mm grid"
                    );
                    (q.x.round() as i64, q.y.round() as i64)
                })
                .collect();
            for p in file {
                assert!(
                    have.contains(&(p.x.round() as i64, p.y.round() as i64)),
                    "{what}: the stitch at {p:?} moved or went missing"
                );
            }
        };
        for ext in ["pes", "dst", "exp", "jef", "vp3"] {
            let path = dir.join(format!("badge.{ext}"));
            source.export_to(ext, &path).unwrap();
            let file = read_stitch_file(&std::fs::read(&path).unwrap(), ext).unwrap();
            let runs: usize = file.blocks.iter().map(|b| b.runs.len()).sum();
            let pts: Vec<P> = file
                .blocks
                .iter()
                .flat_map(|b| b.runs.iter().flatten().copied())
                .collect();
            assert!(pts.len() > 1000, "{ext}: {} stitches read", pts.len());
            let size = bounds(&pts);
            let manual = |s: &Studio, idx: &[usize]| {
                idx.iter()
                    .all(|&i| s.ed.doc.shapes[i].params.kind == Some(Kind::Manual))
            };

            // Open.
            let mut s = Studio::with_file(Some(path.clone()), None);
            assert!(s.ws.status.starts_with("Opened"), "{ext}: {}", s.ws.status);
            let all: Vec<usize> = (0..s.ed.doc.shapes.len()).collect();
            assert_eq!(all.len(), runs, "{ext}: an object for each run");
            assert!(manual(&s, &all), "{ext}: opened as manual stitches");
            assert!(s.ed.doc.path.is_none(), "{ext}: never saved over as SVG");
            same_stitches(&mut s, &pts, &format!("open {ext}"));

            // Place, into an empty design: one set to the shortest stitch
            // there is, as an opened file is, takes every stitch where it
            // is; one with the usual shortest sews none shorter than that.
            let mut s = Studio::with_file(None, None);
            s.ed.doc.settings.min_stitch_mm = 0.1;
            s.place_svg(&path);
            assert!(s.ws.status.starts_with("Placed"), "{ext}: {}", s.ws.status);
            let added = s.sel_indices();
            assert_eq!(added.len(), runs, "{ext}: every run placed and selected");
            assert!(manual(&s, &added), "{ext}: placed as manual stitches");
            same_stitches(&mut s, &pts, &format!("place {ext}"));
            let mut s = Studio::with_file(None, None);
            s.place_svg(&path);
            s.plan_now();
            let shortest = s
                .ed.design
                .blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| r.pts.windows(2).map(|w| w[0].dist(w[1])))
                .fold(f64::INFINITY, f64::min);
            assert!(
                shortest >= zigzag::document::DEFAULT_MIN_STITCH_MM * 10.0 - 1e-3,
                "{ext}: a {shortest} stitch placed"
            );

            // Place, beside artwork that's already there: at the size it
            // was digitized, the artwork untouched, one undo step.
            let mut s = Studio::with_file(Some(badge.clone()), None);
            let before = s.ed.doc.shapes.len();
            s.place_svg(&path);
            assert!(s.ws.status.starts_with("Placed"), "{ext}: {}", s.ws.status);
            let added = s.sel_indices();
            assert_eq!(s.ed.doc.shapes.len(), before + runs, "{ext}");
            assert!(added.iter().all(|&i| i >= before), "{ext}: {added:?}");
            assert!(manual(&s, &added), "{ext}");
            assert!(
                !manual(&s, &[0]),
                "{ext}: the artwork keeps its stitch type"
            );
            let b = s.art_bounds(&added);
            // (A manual run's 0.4 mm line: 0.2 mm past its points all round.)
            assert!(
                (b.width() - size.width() - 4.0).abs() < 0.5
                    && (b.height() - size.height() - 4.0).abs() < 0.5,
                "{ext}: placed {}x{}, the file is {}x{}",
                b.width(),
                b.height(),
                size.width(),
                size.height()
            );
            assert_eq!(s.ed.undo.len(), 1, "{ext}");
        }
        // One cut short is placed, and opened, as far as it goes: it says so.
        let drawn = Document::from_svg(r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><path fill="#ff0000" d="M0 0H20V9H0Z"/><path fill="#0000ff" d="M0 11H20V20H0Z"/></svg>"##, "two", None).unwrap();
        let whole = zigzag::formats::write_format_with(&drawn.plan(), "vp3", &Default::default()).unwrap();
        let cut = dir.join("cut.vp3");
        std::fs::write(&cut, &whole[..whole.len() - 4]).unwrap();
        let mut s = Studio::with_file(None, None);
        let before = s.ed.doc.shapes.len();
        s.place_svg(&cut);
        assert!(s.ws.status.contains("cut.vp3 may be damaged"), "{}", s.ws.status);
        assert!(s.ed.doc.shapes.len() > before);
        s.load(&cut);
        assert!(s.ws.status.contains("cut.vp3 may be damaged"), "{}", s.ws.status);
        assert!(!s.ed.doc.shapes.is_empty());
        // A file that isn't what its name says: an error, nothing added.
        let bad = dir.join("bad.vp3");
        std::fs::write(&bad, b"not a vp3").unwrap();
        let mut s = Studio::with_file(None, None);
        let before = s.ed.doc.shapes.len();
        s.place_svg(&bad);
        assert!(s.ws.status.starts_with("Couldn't read"), "{}", s.ws.status);
        assert_eq!(s.ed.doc.shapes.len(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_artwork_is_scaled_to_fit_the_hoop() {
        let dir = std::env::temp_dir().join(format!("tl-fit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.svg");
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="300mm" height="150mm" viewBox="0 0 300 150">
              <rect width="300" height="150" fill="#2f4858"/>
              <circle cx="150" cy="75" r="40" fill="#e76f51"/>
            </svg>"##,
        )
        .unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path.clone()), None),
            );
        h.run_steps(4);
        let all: Vec<usize> = (0..h.state().ed.doc.shapes.len()).collect();
        let b = h.state().art_bounds(&all);
        assert!((b.width() - 960.0).abs() < 2.0, "96 mm wide: {}", b.width());
        assert!(b.center().len() < 1.0, "centered");
        assert!(
            h.state().ws.status.contains("scaled to 32%"),
            "{}",
            h.state().ws.status
        );
        assert!(h.state().sel_indices().is_empty(), "nothing left selected");
        assert!(!h.state().design_over_hoop());
        assert_eq!(h.state().ed.undo.len(), 1);

        // ⌘Z: full size again.
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert!((h.state().art_bounds(&all).width() - 3000.0).abs() < 2.0);

        // Fit to Hoop works on demand, and grows small art too.
        h.state_mut().set_selection(&[1]);
        assert!(h.state_mut().fit_to_hoop(false).is_some());
        h.run_steps(2);
        let c = h.state().art_bounds(&[1]);
        assert!((c.width() - 960.0).abs() < 2.0, "{}", c.width());

        // Artwork that already fits opens as it is.
        let mut h = groups_studio();
        assert!(h.state().ed.undo.is_empty());
        h.run_steps(1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_and_undo() {
        let mut h = studio(None);
        let n = h.state().ed.doc.shapes.len();
        let sun = index_of(&h, "sun");
        h.state_mut().select_index(Some(sun));
        h.run_steps(1);
        h.key_press(Key::Delete);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n - 1);
        assert!(!h.state().ed.names.contains(&"sun".to_string()));
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n);
    }

    #[test]
    fn document_toggles_replan_and_are_undoable() {
        let mut h = studio(None);
        h.state_mut().prefs.advanced = true;
        h.run_steps(2);
        let before = h.state().ed.design.stitch_count();
        h.get_by_label("Remove overlaps").click();
        h.run_steps(3);
        assert!(!h.state().ed.doc.settings.remove_overlaps);
        assert_ne!(
            h.state().ed.design.stitch_count(),
            before,
            "re-planned with the hidden stitches back"
        );
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert!(h.state().ed.doc.settings.remove_overlaps);
        // Group threads isn't there while it's on, even with Advanced.
        assert!(h.query_by_label("Group threads").is_none());
        // Off (by an agent, say): it shows, sewn as listed, and back with undo.
        let blocks = h.state().ed.design.blocks.len();
        assert!(!h.state_mut().run_tool("set_document", &serde_json::json!({ "group_colors": false })).is_error);
        h.run_steps(3);
        assert!(h.query_by_label("Group threads").is_some());
        assert!(!h.state().ed.doc.settings.group_colors);
        assert!(h.state().ed.design.blocks.len() >= blocks);
        // Ticked again, it stays while the pointer's on it; undo turns it off.
        h.get_by_label("Group threads").click();
        h.run_steps(3);
        assert!(h.state().ed.doc.settings.group_colors);
        assert_eq!(h.state().ed.design.blocks.len(), blocks);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert!(!h.state().ed.doc.settings.group_colors);
    }

    /// Three fills, a blanket stitch and an open line, with nothing selected.
    fn mixed_studio() -> Harness<'static, Studio> {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="90mm" height="60mm" viewBox="0 0 90 60">
            <rect id="a_fill_angle=10" x="5" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="b_fill_angle=20_spacing=0.6" x="25" y="5" width="15" height="15" fill="#c00000"/>
            <rect id="c_fill" x="45" y="5" width="15" height="15" fill="#0000c0"/>
            <rect id="d_blanket_spacing=3" x="65" y="5" width="15" height="15" fill="#0000c0"/>
            <path id="e_run" d="M5 40 L60 40" fill="none" stroke="#00c000" stroke-width="0.5"/>
        </svg>"##;
        let doc = Document::from_svg(svg, "t", None).unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.state_mut().set_document(doc);
        h.run_steps(4);
        h
    }

    /// Several appliqués selected and given one cover: how wide and how far
    /// apart are a satin's or a line of prongs', and one's aren't the
    /// other's.
    #[test]
    fn appliques_given_a_cover_dont_keep_the_last_ones_width_and_spacing() {
        use zigzag::params::AppliqueCover;
        let of = |said: &str| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect id="a_applique{said}" x="5" y="5" width="20" height="20" fill="#c00000"/></svg>"##);
            Document::from_svg(&svg, "t", None).unwrap().shapes.remove(0)
        };
        let set = |s: &Shape| (s.params.applique_cover(), s.params.width, s.params.spacing);
        let cover = Some(Setting::AppliqueCover);
        // Satin chosen for a satin one and an E stitch one.
        let satin = of("").params;
        let mut e = of("_cover=e_w=6_spacing=6");
        share_changes_with(&mut e, &satin, &satin, cover, None);
        assert_eq!(set(&e), (AppliqueCover::Satin, None, None));
        // From the E stitch one's side: a satin keeps the width it has.
        let was = of("_cover=e_w=6_spacing=6").params;
        let mut wide = of("_w=5_spacing=0.5");
        share_changes_with(&mut wide, &was, &satin, cover, None);
        assert_eq!(set(&wide), (AppliqueCover::Satin, Some(5.0), Some(0.5)));
        // V chosen for both: each starts at V's own.
        let v = of("_cover=v").params;
        for said in ["_w=5_spacing=0.5", "_cover=e_w=6_spacing=6"] {
            let mut s = of(said);
            share_changes_with(&mut s, &satin, &v, cover, None);
            assert_eq!(set(&s), (AppliqueCover::V, None, None), "{said}");
        }
        // A satin's density says nothing to an E stitch; E's reach does to V.
        let dense = of("_w=4_spacing=0.3").params;
        let mut e = of("_cover=e_w=3_spacing=5");
        share_changes_with(&mut e, &satin, &dense, None, None);
        assert_eq!(set(&e), (AppliqueCover::E, Some(3.0), Some(5.0)));
        let mut other = of("_w=5");
        share_changes_with(&mut other, &satin, &dense, None, None);
        assert_eq!(set(&other), (AppliqueCover::Satin, Some(4.0), Some(0.3)));
        let (was, now) = (of("_cover=e").params, of("_cover=e_w=4_spacing=6").params);
        let mut other = of("_cover=v");
        share_changes_with(&mut other, &was, &now, None, None);
        assert_eq!(set(&other), (AppliqueCover::V, Some(4.0), Some(6.0)));
    }

    /// Drag the Stitch panel's `label` slider part of the way along.
    fn drag_slider(h: &mut Harness<'_, Studio>, label: &str, to: f32) {
        use egui::accesskit::Role;
        use egui_kittest::kittest::NodeT;
        let r = h
            .query_all_by_label(label)
            .find(|n| {
                let n = n.accesskit_node();
                n.role() == Role::Slider
            })
            .unwrap_or_else(|| panic!("no {label} slider"))
            .rect();
        let at = |t: f32| Pos2::new(r.left() + r.width() * t, r.center().y);
        h.hover_at(at(0.5));
        h.run_steps(1);
        h.drag_at(at(0.5));
        h.run_steps(1);
        for k in 1..=4 {
            h.hover_at(at(0.5 + (to - 0.5) * k as f32 / 4.0));
            h.run_steps(1);
        }
        h.drop_at(at(to));
        h.run_steps(3);
    }

    #[test]
    fn a_setting_changes_for_every_selected_object_of_its_type() {
        let mut h = mixed_studio();
        let all: Vec<Params> = h.state().ed.doc.shapes.iter().map(|s| s.params.clone()).collect();
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(3);
        assert!(h.state().ed.undo.is_empty(), "showing them changes nothing");
        drag_slider(&mut h, "Angle", 0.8);
        let now = |h: &Harness<'_, Studio>, i: usize| h.state().ed.doc.shapes[i].params.clone();
        let angle = now(&h, 0).angle;
        assert_ne!(angle, all[0].angle);
        assert_eq!(now(&h, 1).angle, angle);
        // Only that: its spacing is still its own.
        assert_eq!(now(&h, 1).spacing, Some(0.6));
        assert_eq!(now(&h, 2), all[2], "not selected");
        assert_eq!(now(&h, 3), all[3], "not selected");
        assert_eq!(now(&h, 4), all[4], "not selected");
        assert_eq!(h.state().ed.undo.len(), 1, "one drag = one undo step");

        // (Nor a blanket stitch's, which isn't between rows.)
        drag_slider(&mut h, "Spacing", 0.9);
        let spacing = now(&h, 0).spacing;
        assert!(spacing.is_some() && spacing != Some(0.6));
        assert_eq!(now(&h, 1).spacing, spacing);
        assert_eq!(now(&h, 3).spacing, Some(3.0));

        for _ in 0..2 {
            h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
            h.run_steps(3);
        }
        for (i, was) in all.iter().enumerate() {
            assert_eq!(&now(&h, i), was, "undone");
        }
    }

    /// A slider of a mixed setting goes on being dragged once it's set by
    /// the first of it.
    #[test]
    fn a_mixed_slider_is_dragged_in_one_go() {
        let mut h = mixed_studio();
        // (The same spacing, but for the second.)
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(3);
        let angles = |h: &Harness<'_, Studio>| {
            let s = &h.state().ed.doc.shapes;
            (s[0].params.angle, s[1].params.angle)
        };
        assert_eq!(angles(&h), (Some(10.0), Some(20.0)));
        drag_slider(&mut h, "Angle", 0.95);
        let (a, b) = angles(&h);
        assert!(a == b && a.unwrap() > 60.0, "all the way: {a:?} {b:?}");
        assert_eq!(h.state().ed.undo.len(), 1);
    }

    #[test]
    fn a_shapes_settings_arent_its_own_outlines() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="patch" x="5" y="5" width="20" height="15" fill="#c00000" stroke="#000000" stroke-width="1"/>
            <rect id="other_fill" x="30" y="5" width="20" height="15" fill="#c00000"/>
        </svg>"##;
        let mut h = mixed_studio();
        h.state_mut()
            .set_document(Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(4);
        let part = |h: &Harness<'_, Studio>, want: zigzag::svg::Part| {
            let shapes = &h.state().ed.doc.shapes;
            shapes.iter().position(|s| s.id == "patch" && s.part == want).unwrap()
        };
        let fill = part(&h, zigzag::svg::Part::Fill);
        let outline = part(&h, zigzag::svg::Part::Stroke);
        let other = index_of(&h, "other");
        // (Even sewn the same way, as a list of objects goes.)
        h.state_mut().set_selection(&[fill, outline, other]);
        h.run_steps(2);
        let was = h.state().ed.doc.shapes[outline].params.clone();
        assert_eq!(h.state().sewn_alike(fill), [other]);
        drag_slider(&mut h, "Angle", 0.8);
        let s = &h.state().ed.doc.shapes;
        assert_eq!(s[other].params.angle, s[fill].params.angle);
        assert!(s[fill].params.angle.is_some());
        assert_eq!(s[outline].params, was);
    }

    #[test]
    fn reset_puts_back_how_the_selection_is_stitched_and_no_more() {
        let mut h = mixed_studio();
        for i in [0, 1] {
            let p = &mut h.state_mut().ed.doc.shapes[i].params;
            p.lock = Some(true);
            p.thread = Some([1, 2, 3]);
            p.trim = Some(true);
            p.keep = Some(true);
        }
        h.state_mut().set_selection(&[0, 1]);
        h.run_steps(3);
        h.get_by_label("Reset to Defaults").scroll_to_me();
        h.run_steps(6);
        let undo = h.state().ed.undo.len();
        h.get_by_label("Reset to Defaults").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.undo.len(), undo + 1, "one undo step");
        let s = &h.state().ed.doc.shapes;
        for i in [0, 1] {
            let p = &s[i].params;
            assert_eq!((p.kind, p.angle, p.spacing), (Some(Kind::Fill), None, None));
            assert_eq!((p.lock, p.keep), (Some(true), Some(true)));
            assert_eq!(p.thread, Some([1, 2, 3]));
        }
        // (Their Sewing is shown, and goes back with the rest.)
        assert_eq!(s[0].params.trim, None);
        assert_eq!(s[1].params.trim, None);
        assert_eq!(s[3].params.spacing, Some(3.0), "not selected");
    }

    #[test]
    fn the_angle_tool_turns_the_selected_fills_and_no_others() {
        let mut h = mixed_studio();
        let drag = |h: &mut Harness<'_, Studio>, i: usize| {
            let c = shape_bounds(&h.state().ed.doc.shapes[i]).center();
            let a = h.state().ws.view.to_screen(h.state().ws.canvas_rect, c) + Vec2::new(-12.0, 12.0);
            h.hover_at(a);
            h.run_steps(2);
            h.drag_at(a);
            h.run_steps(1);
            for d in [20.0, 60.0] {
                h.hover_at(a + Vec2::splat(d));
                h.run_steps(1);
            }
            h.drop_at(a + Vec2::splat(60.0));
            h.run_steps(3);
        };
        let angles = |h: &Harness<'_, Studio>| -> Vec<Option<f64>> {
            h.state().ed.doc.shapes.iter().map(|s| s.params.angle).collect()
        };
        h.state_mut().set_selection(&[0, 1, 3]);
        h.state_mut().ws.tool = Tool::Angle;
        h.run_steps(2);
        drag(&mut h, 0);
        assert_eq!(angles(&h), [Some(45.0), Some(45.0), None, None, None]);
        assert_eq!(h.state().ed.undo.len(), 1, "one drag = one undo step");

        // Begun on a fill that isn't selected, with no fill shown: that one
        // alone, not what was selected before.
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        h.state_mut().set_selection(&[4, 0]);
        h.state_mut().ws.tool = Tool::Angle;
        h.run_steps(2);
        drag(&mut h, 2);
        assert_eq!(angles(&h), [Some(10.0), Some(20.0), Some(45.0), None, None]);
        assert_eq!(h.state().sel_indices(), [2]);
    }

    #[test]
    fn only_what_changed_is_shared_and_only_where_it_means_something() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="f_satin" x="5" y="5" width="20" height="3" fill="#c00000"/>
            <path id="l_satin" d="M5 20 L40 20" fill="none" stroke="#c00000" stroke-width="2"/>
        </svg>"##;
        let doc = Document::from_svg(svg, "t", None).unwrap();
        let (filled, line) = (&doc.shapes[0], &doc.shapes[1]);
        let with = |s: &Shape, own: &Params, was: &Params, now: &Params| {
            let mut s = s.clone();
            s.params = own.clone();
            share_changes(&mut s, was, now, None);
            s.params
        };
        let satin = Params {
            kind: Some(Kind::Satin),
            ..Params::default()
        };
        // A border is for a filled shape; a width, for a border or a line.
        let border = Params { border: Some(true), ..satin.clone() };
        assert!(with(filled, &satin, &satin, &border).is_border());
        assert_eq!(with(line, &satin, &satin, &border), satin);
        let wide = Params { width: Some(4.0), ..satin.clone() };
        assert_eq!(with(filled, &satin, &satin, &wide), satin);
        assert_eq!(with(filled, &border, &satin, &wide).width, Some(4.0));
        assert_eq!(with(line, &satin, &satin, &wide).width, Some(4.0));
        // Corners, from Auto to Cut: a mitred one is cut too.
        let auto = Params { cut: Some(false), ..satin.clone() };
        let mitred = Params { mitred: Some(true), ..auto.clone() };
        assert!(mitred.satin_mitred());
        assert!(with(filled, &mitred, &auto, &satin).satin_cut());
        // Underlay turned on, where it was turned off whole.
        let off = Params { underlay: Some(false), ..satin.clone() };
        let center = Params { satin_underlay: Some(1), ..satin.clone() };
        assert_eq!(with(filled, &off, &off, &center), center);
        // One stitch type's passes, and not what it keeps for the other.
        let own = Params { fill_underlay: Some(1), ..off.clone() };
        let shared = with(filled, &own, &off, &Params { fill_underlay: Some(2), ..center.clone() });
        assert_eq!((shared.satin_underlay, shared.fill_underlay), (Some(1), Some(1)));

        // Motifs: sized where it's the same one, never drawn over another;
        // taken off, all of them.
        let motif = |x: f64| Params {
            kind: Some(Kind::Fill),
            motif: Some(vec![vec![(0.0, 0.0), (x, 2.0)]]),
            ..Params::default()
        };
        let (small, big, other) = (motif(2.0), motif(4.0), motif(3.0));
        assert_eq!(with(filled, &small, &small, &big), big);
        assert_eq!(with(filled, &other, &small, &big), other);
        let plain = Params { motif: None, ..small.clone() };
        assert_eq!(with(filled, &other, &small, &plain), plain);
        let tiled = Params { tile: Some((5.0, 5.0)), ..small.clone() };
        assert_eq!(with(filled, &other, &small, &tiled).tile, Some((5.0, 5.0)));
        assert_eq!(with(filled, &plain, &small, &tiled), plain);
        // And what's its own stays so.
        let own = Params { start: Some(0.5), lock: Some(true), ..Params::default() };
        assert_eq!(with(filled, &Params::default(), &Params::default(), &own), Params::default());
    }

    /// Each setting that can be mixed: set, to the first object's own value,
    /// it's the others' too, and nothing else of them changes.
    #[test]
    fn a_mixed_setting_is_set_for_all_and_alone() {
        use zigzag::stitch::contour::{Follow, RingJoin, Rows};
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="one" x="5" y="5" width="20" height="3" fill="#c00000"/>
        </svg>"##;
        let doc = Document::from_svg(svg, "t", None).unwrap();
        let f = doc.settings.fabric();
        let shape = |p: &Params| Shape { params: p.clone(), ..doc.shapes[0].clone() };
        let of = |kind: Kind| Params { kind: Some(kind), ..Params::default() };
        let line = Some(vec![vec![(0.0, 0.0), (2.0, 2.0)]]);
        let motif = Params { motif: line.clone(), ..of(Kind::Fill) };
        let (fill, satin) = (of(Kind::Fill), of(Kind::Satin));
        let border = Params { border: Some(true), ..satin.clone() };
        let flat = Params { satin_brush: Some(zigzag::stitch::satin::SatinBrush::Flat), ..border.clone() };
        use Setting as S;
        let cases = [
            (S::Angle, &fill, Params { angle: Some(30.0), ..fill.clone() }),
            (S::Spacing, &fill, Params { spacing: Some(0.7), ..fill.clone() }),
            (S::Spacing, &satin, Params { spacing: Some(f.satin_spacing), ..satin.clone() }),
            (S::Len, &fill, Params { len: Some(2.2), ..fill.clone() }),
            (S::Pull, &fill, Params { pull: Some(0.55), ..fill.clone() }),
            (S::Fade, &fill, Params { fade: Some(50.0), ..fill.clone() }),
            (S::Stagger, &fill, Params { stagger: Some(6), ..fill.clone() }),
            (S::Randomness, &fill, Params { randomness: Some(55.0), ..fill.clone() }),
            (S::Feather, &fill, Params { feather: Some(1.5), ..fill.clone() }),
            (S::FeatherSide, &fill, Params {
                feather_side: Some(zigzag::stitch::fill::FeatherSide::End), ..fill.clone()
            }),
            (S::FeatherPosition, &fill, Params {
                feather_position: Some(zigzag::stitch::fill::FeatherPosition::Outside), ..fill.clone()
            }),
            (S::UnderlaySpacing, &fill, Params { underlay_spacing: Some(3.5), ..fill.clone() }),
            (S::UnderlayLen, &fill, Params { underlay_len: Some(4.5), ..fill.clone() }),
            (S::UnderlayAngle, &fill, Params { underlay_angle: Some(45.0), ..fill.clone() }),
            (S::Underlay, &fill, Params { underlay: Some(false), ..fill.clone() }),
            (S::Underlay, &fill, Params { fill_underlay: Some(1), ..fill.clone() }),
            (S::Underlay, &fill, Params { fill_underlay: Some(0), ..fill.clone() }),
            (S::Underlay, &satin, Params { satin_underlay: Some(1), ..satin.clone() }),
            (S::Underlay, &satin, Params { underlay: Some(false), ..satin.clone() }),
            (S::Motif, &fill, motif.clone()),
            (S::Tile, &motif, Params { tile: Some((5.0, 5.0)), ..motif.clone() }),
            (S::Border, &satin, border.clone()),
            (S::Width, &border, Params { width: Some(5.5), ..border.clone() }),
            (S::Brush, &border, Params {
                satin_brush: Some(zigzag::stitch::satin::SatinBrush::Oval), ..border.clone()
            }),
            (S::BrushAngle, &flat, Params { satin_brush_turn: Some(-15.0), ..flat.clone() }),
            (S::Overlap, &satin, Params { overlap: Some(true), ..satin.clone() }),
            (S::Corners, &satin, Params { cut: Some(false), ..satin.clone() }),
            (S::Split, &satin, Params { split: Some(0.0), ..satin.clone() }),
            (S::SplitRandom, &satin, Params { split_random: Some(25.0), ..satin.clone() }),
            (S::Lean, &satin, Params { lean: Some(9.0), ..satin.clone() }),
            (S::Even, &satin, Params { even: Some(!satin.satin_even()), ..satin.clone() }),
            (
                S::ShortStitches,
                &satin,
                Params { short_stitches: Some(!satin.short_stitches_on()), ..satin.clone() },
            ),
            (S::Colors, &satin, Params { colors: Some(vec![[1; 3], [2; 3]]), ..satin.clone() }),
            (
                S::Spiral,
                &of(Kind::Contour),
                Params { spiral: Some(true), follow: Some(Follow::Shape), ..of(Kind::Contour) },
            ),
            (S::Follow, &of(Kind::Contour), Params { follow: Some(Follow::Circle), ..of(Kind::Contour) }),
            (S::Rows, &of(Kind::Contour), Params { rows: Some(Rows::Flexible), ..of(Kind::Contour) }),
            (S::Rings, &of(Kind::Contour), Params { rings: Some(RingJoin::Cut), ..of(Kind::Contour) }),
            (S::Repeats, &of(Kind::Run), Params { repeats: Some(3), ..of(Kind::Run) }),
            (S::Cell, &of(Kind::Cross), Params { cell: Some(4.5), ..of(Kind::Cross) }),
            (
                S::Sett,
                &of(Kind::Tartan),
                Params { sett: Some(vec![([9; 3], 3.0)]), ..of(Kind::Tartan) },
            ),
        ];
        for (s, p, q) in &cases {
            for (first, other) in [(*p, q), (q, *p)] {
                // (Another motif can't be set, only none: see its rows.)
                if *s == S::Motif && first.motif.is_some() {
                    continue;
                }
                // (With a lock and a trim of its own, to be left.)
                let mut b = shape(other);
                b.params.lock = Some(true);
                b.params.trim = Some(true);
                let a = shape(first);
                let mixed = Mixed::of(&a, &[&a, &b], &f);
                assert_eq!(mixed.settings, [*s], "{s:?}: that one, alone");
                mixed.set(*s, false);
                assert_eq!(mixed.was_set(), None);
                mixed.set(*s, true);
                assert_eq!(mixed.was_set(), Some(*s));
                let untouched = b.params.clone();
                share_changes(&mut b, first, first, None);
                assert_eq!(b.params, untouched, "{s:?}: not until it's set");
                share_changes(&mut b, first, first, mixed.was_set());
                assert!(Mixed::of(&a, &[&b], &f).settings.is_empty(), "{s:?}: it's the same now");
                assert_eq!((b.params.lock, b.params.trim), (Some(true), Some(true)));
                // Matching, there's nothing to say was set.
                let same = Mixed::of(&a, &[&b], &f);
                same.set(*s, true);
                assert_eq!(same.was_set(), None);
            }
        }
        let off = Params { underlay: Some(false), ..fill.clone() };
        // Said, and the same by default, aren't different.
        for (p, q) in [
            (&fill, Params { spacing: Some(f.fill_spacing), angle: Some(0.0), ..fill.clone() }),
            (&fill, Params { pull: Some(f.fill_pull), len: Some(f.fill_len), ..fill.clone() }),
            (&satin, Params { short_stitches: Some(satin.short_stitches_on()), ..satin.clone() }),
            (&off, Params { underlay: None, fill_underlay: Some(0), ..off.clone() }),
            (&of(Kind::Run), Params { repeats: Some(1), len: Some(f.run_len), ..of(Kind::Run) }),
        ] {
            assert!(Mixed::of(&shape(p), &[&shape(&q)], &f).settings.is_empty(), "{q:?}");
        }
        let walk = Params {
            fill_underlay: Some(zigzag::params::fill_underlay::WALK),
            ..fill.clone()
        };
        assert!(
            Mixed::of(
                &shape(&walk),
                &[&shape(&Params { underlay_len: Some(2.0), ..walk.clone() })],
                &f,
            )
            .settings
            .is_empty(),
            "automatic Edge walk matches explicit 2 mm length"
        );
        assert_eq!(
            Mixed::of(
                &shape(&walk),
                &[&shape(&Params { underlay_len: Some(3.0), ..walk.clone() })],
                &f,
            )
            .settings,
            [S::UnderlayLen],
            "automatic Edge walk differs from explicit 3 mm length"
        );
        let both = Params::parse("fill_fu=walk+rows");
        for len in [2., 3.] {
            let explicit = Params { underlay_len: Some(len), ..both.clone() };
            for (a, b) in [(&both, &explicit), (&explicit, &both)] {
                assert_eq!(Mixed::of(&shape(a), &[&shape(b)], &f).settings, [S::UnderlayLen]);
            }
        }
        assert!(!S::UnderlayLen.differs(&shape(&walk), &shape(&both), &f));
    }

    #[test]
    fn angles_normalize_to_half_turn() {
        assert_eq!(normalize_angle(135.0), -45.0);
        assert_eq!(normalize_angle(-135.0), 45.0);
        assert_eq!(normalize_angle(90.0), 90.0);
        assert_eq!(normalize_angle(-90.0), 90.0);
        // (However far round: an agent can send anything.)
        assert_eq!(normalize_angle(1e300).abs() <= 90.0, true);
        assert_eq!(normalize_angle(360.0 + 30.0), 30.0);
    }
}

/// Why a trace is selected whole, and what to do to have its parts.
pub(crate) fn live_trace_hint() -> &'static str {
    tr("This artwork is still linked to its picture. Convert it to stitches to select and edit each part.")
}

/// Whether `path` is a file kept in the cloud whose contents aren't on
/// this disk (macOS's "dataless" files, of iCloud and other providers):
/// reading it downloads it, which can take minutes.
pub(crate) fn not_downloaded(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        // (`SF_DATALESS`, from `sys/stat.h`.)
        const SF_DATALESS: u32 = 0x4000_0000;
        std::fs::metadata(path).is_ok_and(|m| m.st_flags() & SF_DATALESS != 0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}
/// Said on the canvas while the selected satin isn't sewn along its
/// directions (see `Workspace::satin_guides_unused`).
fn satin_guides_unused(why: &str) -> String {
    tr!("Not all of these lines are used yet. {reason}", reason = why)
}
