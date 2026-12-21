//! ZigZag studio: visual stitch editor (egui, OpenGL via glow) with an
//! MCP server so agents can work on the same canvas.

// A window app on Windows, so opening ZigZag.exe doesn't also open a console
// window. `attach_console` gives a launch from a terminal its output back.
#![cfg_attr(windows, windows_subsystem = "windows")]

use zigzag_matte as matte;
use zigzag_studio_ui::{canvas_input, icons, theme, units, widgets};

mod about;
mod account;
mod add_fonts;
mod agent;
mod agent_setup;
mod agent_log;
mod agent_turn;
mod ai;
mod app;
mod app_icon;
mod attach;
mod brands;
mod browse;
mod backing;
mod brush;
mod build_tools;
mod canvas;
mod check_limits;
mod capture;
mod chrome;
mod cloth_view;
mod commands;
mod convert_review;
mod crash;
mod crop_box;
mod cursors;
#[cfg(target_os = "macos")]
mod mac_cursor;
mod color_stops;
mod column;
mod stitch_edit;
mod applique_steps;
mod curvature;
mod density;
mod dialog;
mod distort;
mod dock;
mod drop_point;
mod eyedropper;
mod export_all;
mod file_dialog;
mod film;
mod flyout;
mod font_explorer;
mod fonts;
// (Read by the agent's guide to the window, its tests and, through
// docs/glossary.json, the website.)
#[allow(dead_code)]
mod glossary;
mod gpu;
mod guide;
mod history;
mod instance;
mod kits;
mod lasso;
mod layout;
mod lettering;
mod library;
mod lights;
mod link;
mod machine;
mod machine_export;
mod machines;
mod mcp;
mod mcp_chip;
mod native_menu;
mod notify;
mod open_documents;
mod palettes;
mod path_edit;
mod path_text;
mod path_tools;
mod pen;
mod perf_bench;
mod personalise;
mod test_region;
mod plan_keep;
mod planner;
mod platform;
mod popup_order;
mod profile;
#[cfg(test)]
mod questions;
mod preview_zoom;
mod recent;
mod remote;
mod reference_images;
mod render_bench;
mod review;
mod patterns;
mod rulers;
mod rotate;
mod satin_guides;
mod session;
mod language;
mod settings;
mod shortcuts;
mod rehearse;
mod sew;
mod recolor_artwork;
mod shapes;
mod shapes_view;
mod thumbs;
mod share;
mod sizes;
mod support;
mod simplify;
mod slash;
mod snap;
mod stitch_bar;
mod swatches;
mod sync;
mod tabs;
mod taskbar;
mod teach;
mod theme_preview;
mod themes;
mod thread_match;
mod thread_parts;
mod threads;
mod tool_options;
mod tools;
mod touch;
mod template_ui;
mod trace_ui;
mod ui_scale;
mod update;
#[cfg(all(target_os = "macos", feature = "mac-app-store"))]
mod mac_store;
mod on_disk;
mod view_tools;
mod issue_spot;
mod zoom;
mod wlan;

/// Runs `cmd` without a console window of its own. ZigZag is a window app
/// on Windows (above), so a console program it starts (curl, claude, codex)
/// would otherwise open a console window for as long as it runs. Elsewhere
/// it does nothing.
pub(crate) fn no_console(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Windows starts a window app without a console, so `--help`, crash
/// messages and logs printed from a terminal would go nowhere. Use the
/// console of the terminal that started ZigZag, if any (as Alacritty and
/// WezTerm do). Output that is already piped somewhere (an agent's
/// `--mcp-stdio`, a script reading `--help`) stays where it goes.
#[cfg(windows)]
fn attach_console() {
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    // SAFETY: takes a constant and touches no memory of ours; fails
    // harmlessly when there is no parent console.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

const USAGE: &str = "usage: zigzag-studio [design.svg | zigzag://open?url=… ...] [--select N] [--new-window] [--mcp-port PORT | --no-mcp | --mcp-stdio]\n\n  --mcp-stdio   no window: serve the MCP tools over stdin/stdout (headless, for agents)
  --new-window  a window of its own, even with ZigZag running already (also ZIGZAG_NEW_WINDOW=1)

With ZigZag running already, the files open as tabs in its window instead.";

fn main() -> eframe::Result {
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|a| a == update::windows::HELPER) {
        std::process::exit(update::windows::finish());
    }
    // An updater asking whether this copy runs at all, before it's put in
    // the place of one that does (see `update::self_check`). Before
    // anything that touches the settings folder or a running ZigZag.
    if std::env::args_os().nth(1).is_some_and(|a| a == update::SELF_CHECK) {
        std::process::exit(update::self_check());
    }
    if platform::MAC_APP_STORE {
        for arg in std::env::args_os().skip(1) {
            match arg.to_str() {
                Some("--mcp-port" | "--mcp-stdio") => {
                    eprintln!("External agents are unavailable in the Mac App Store build.");
                    std::process::exit(2);
                }
                Some("-h" | "--help") => {
                    println!("usage: zigzag-studio [design.svg | zigzag://open?url=… ...] [--select N] [--new-window]");
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    // A lesson rehearsed out of sight for a ZigZag that's running (see
    // `teach::rehearse`): no window, nothing kept, nothing of the person's
    // settings touched. Before anything reads the settings folder.
    {
        let mut args = std::env::args_os().skip(1);
        let flag = args.next();
        if flag.as_ref().is_some_and(|a| a == teach::rehearse::FLAG) {
            let dir = args.next().map(std::path::PathBuf::from);
            std::process::exit(dir.map_or(2, |d| teach::rehearse::run(&d)));
        }
        // A lesson's video made out of sight, the same way (see
        // `teach::unseen`).
        if flag.as_ref().is_some_and(|a| a == teach::unseen::FLAG) {
            let dir = args.next().map(std::path::PathBuf::from);
            std::process::exit(dir.map_or(2, |d| teach::unseen::run(&d)));
        }
    }
    gpu::bench::start();
    attach_console();
    // A failure that stops ZigZag leaves a log to report (see `crash`).
    crash::install();
    // (To see the crash log and the report offer work: this fails on
    // purpose, as a real failure would.)
    if std::env::var_os("ZIGZAG_CRASH_TEST").is_some() {
        panic!("a crash made on purpose, to test the crash log");
    }
    let mut paths = Vec::new();
    // `zigzag://` links (Windows and Linux; macOS sends an Apple Event).
    let mut links = Vec::new();
    let mut select = None;
    // The agent server's port: as the command line says, else the
    // environment, else Settings (which can also turn it off).
    let mut mcp_port = std::env::var("ZIGZAG_MCP_PORT")
        .or_else(|_| std::env::var("THREADLINE_MCP_PORT"))
        .ok()
        .and_then(|v| v.parse().ok())
        .map(Some)
        .unwrap_or_else(|| settings::Prefs::load().agent_port());
    let mut headless = false;
    let mut new_window = std::env::var_os("ZIGZAG_NEW_WINDOW").is_some();
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--mcp-stdio") => headless = true,
            Some("--new-window") => new_window = true,
            Some("--select") => {
                select = args.next().and_then(|v| v.to_str()?.parse::<usize>().ok())
            }
            Some("--mcp-port") => mcp_port = args.next().and_then(|v| v.to_str()?.parse().ok()),
            Some("--no-mcp") => mcp_port = None,
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return Ok(());
            }
            // Finder can pass a process serial number when launching the .app.
            Some(s) if s.starts_with("-psn_") => {}
            Some(s) if link::is_link(s) => links.push(s.to_string()),
            Some(s) if s.starts_with("file://") => {
                paths.push(decode_file_uri(s));
            }
            _ => paths.push(std::path::PathBuf::from(a)),
        }
    }
    // (No agent server where no program could call it.)
    if !platform::PROGRAMS {
        mcp_port = None;
    }
    // Only one window: with ZigZag running already, it opens these files
    // and this launch is done (see `instance`). Not without a window, nor
    // for a capture run (a recording, or a script taking pictures), which
    // wants a window of its own, nor when asked for a window of its own
    // (a dev build next to the installed app, say).
    let capture = [
        "ZIGZAG_CAPTURE",
        "ZIGZAG_CAPTURE_STILL",
        "ZIGZAG_CAPTURE_SHOW",
    ]
    .iter()
    .any(|v| std::env::var_os(v).is_some());
    let mut inbox = None;
    if !headless && !capture && !new_window {
        let request = instance::Request {
            // (The one running may have been started somewhere else.)
            files: paths
                .iter()
                .map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()))
                .collect(),
            select,
            links: links.clone(),
        };
        match instance::claim_in_config(&request) {
            instance::Start::First(i) => inbox = Some(i),
            instance::Start::HandedOver => {
                #[cfg(windows)]
                update::windows::handed_over();
                #[cfg(target_os = "linux")]
                update::handed_over();
                return Ok(());
            }
            instance::Start::Alone => {}
        }
    }
    // Keep restored file grants until the desktop event loop returns.
    #[cfg(all(target_os = "macos", feature = "mac-app-store"))]
    let _access = mac_store::restore_access();
    // The fonts downloaded before, for lettering from the start.
    fonts::use_kept_fonts();
    // Scan the system fonts in the background: a design without text opens
    // without waiting on them, and they're ready by the first lettering.
    std::thread::spawn(|| {
        zigzag::svg::fontdb();
    });
    if headless {
        let prefs = settings::Prefs::load();
        if !prefs.ai {
            eprintln!("{}", ai::OFF);
            std::process::exit(1);
        }
        let mut studio = app::Studio::with_file(None, None);
        studio.prefs = prefs;
        studio.load_machines();
        studio.start_headless(paths.into_iter().next(), select);
        studio.apply_agent_log();
        let instructions = format!(
            "{} Headless: no one is watching this document and nothing is kept unless you save or export it.",
            tools::INSTRUCTIONS
        );
        mcp::serve_stdio(&tools::tool_specs(), &instructions, |name, args| {
            let at = std::time::Instant::now();
            let result = studio.run_tool_caught(name, args);
            studio.log_call(name, args, at, &result);
            result
        });
        return Ok(());
    }
    // macOS: files from the Finder come as an event, not on the command
    // line, also the ones this launch is for (see `open_documents`).
    open_documents::install();
    // Links this launch was started with download now, and open when the
    // window is up; on macOS, links arrive as Apple Events from here on.
    link::register_scheme();
    for l in &links {
        link::open(l);
    }
    #[cfg(target_os = "macos")]
    link::listen_for_apple_events();
    let prefs = settings::Prefs::load();
    // The interface's language, before anything is said in it (the first
    // status line, a restored session's): Settings', the installer's, or
    // the system's. (Not headless, above: everything there is for agents.)
    language::apply(prefs.language.as_deref());
    // wgpu or OpenGL, as chosen in Settings (or by ZIGZAG_RENDERER).
    let renderer = gpu::launch_renderer(prefs.renderer);
    let mut options = eframe::NativeOptions {
        renderer: renderer.eframe(),
        viewport: {
            // Room for the layout at the interface size in Settings.
            let (first, min) = ui_scale::first_window(prefs.ui_size);
            let v = eframe::egui::ViewportBuilder::default()
                .with_title("ZigZag")
                .with_app_id("zigzag-studio")
                .with_inner_size(first)
                .with_min_inner_size(min)
                .with_drag_and_drop(true);
            // macOS: content runs under a transparent title bar, so the toolbar
            // and traffic lights share one strip (a unified toolbar).
            if cfg!(target_os = "macos") {
                v.with_fullsize_content_view(true)
                    .with_titlebar_shown(false)
                    .with_title_shown(false)
            } else {
                // ZigZag's icon on the window and in the taskbar, not
                // eframe's egui logo. (A Mac has its bundle's, which
                // app_icon.rs turns with the theme.)
                match eframe::icon_data::from_png_bytes(include_bytes!("AppIcon-256.png")) {
                    Ok(icon) => v.with_icon(icon),
                    Err(_) => v,
                }
            }
        },
        ..Default::default()
    };
    // The render bench measures frames as fast as they come, not the
    // display's refresh rate.
    if render_bench::unpaced() {
        options.glow_options.vsync = false;
        #[cfg(feature = "wgpu")]
        {
            options.wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
        }
    }
    // Frames wgpu may queue ahead (eframe's default is 1, low latency).
    #[cfg(feature = "wgpu")]
    if let Some(n) = std::env::var("ZIGZAG_WGPU_LATENCY")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        options.wgpu_options.surface.desired_maximum_frame_latency = Some(n);
    }
    let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let up = started.clone();
    let result = eframe::run_native(
        "ZigZag",
        options,
        Box::new(move |cc| {
            up.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(Box::new(app::Studio::new(
                cc, paths, select, mcp_port, inbox,
            )))
        }),
    );
    // The renderer couldn't make its device or context, so the window
    // never opened: ZigZag starts again with the other one (a process can
    // make only one event loop), saying why in the status bar. Once only.
    if let Err(e) = &result
        && !started.load(std::sync::atomic::Ordering::SeqCst)
        && std::env::var_os(gpu::FALLBACK_ENV).is_none()
        && gpu::HAS_WGPU
        && let Ok(exe) = std::env::current_exe()
    {
        let other = renderer.other();
        eprintln!(
            "{} couldn't start ({e}); trying {}.",
            gpu::label(renderer),
            gpu::label(other)
        );
        let status = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            // (Files the Finder asked to open came as an event to this
            // process, not as arguments: handed on as arguments.)
            .args(open_documents::take())
            .env("ZIGZAG_RENDERER", other.id())
            .env(
                gpu::FALLBACK_ENV,
                format!(
                    "Drawn with {}: {} couldn't start ({e}).",
                    gpu::label(other),
                    gpu::label(renderer)
                ),
            )
            .status();
        if let Ok(s) = status {
            std::process::exit(s.code().unwrap_or(1));
        }
    }
    result
}

/// Decode a `file://` URI (as Linux `.desktop` `%u`/`%U` passes) into a path.
fn decode_file_uri(uri: &str) -> std::path::PathBuf {
    let rest = uri.strip_prefix("file://").unwrap_or(uri);
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        std::path::PathBuf::from(std::ffi::OsString::from_vec(out))
    }
    #[cfg(not(unix))]
    {
        let s = String::from_utf8_lossy(&out);
        let s = s
            .strip_prefix('/')
            .filter(|t| t.as_bytes().get(1) == Some(&b':'))
            .unwrap_or(&s);
        std::path::PathBuf::from(s)
    }
}

/// The renderer Settings' Automatic comes to on each system (`os` as
/// `std::env::consts::OS`), from comparing the two on the same machine
/// (`render_bench`).
pub fn automatic_renderer(os: &str) -> gpu::Renderer {
    match os {
        // No OpenGL there.
        "ios" => gpu::Renderer::Wgpu,
        // On Apple Silicon (2026-11-27) the stitches take the same GPU
        // time either way, but wgpu's frames take 2-3 ms more CPU and it
        // starts about 0.25 s later: OpenGL stays.
        "macos" => gpu::Renderer::OpenGl,
        // Not measured: OpenGL, as before.
        _ => gpu::Renderer::OpenGl,
    }
}

#[cfg(test)]
mod renderer_tests {
    use super::*;
    use settings::RendererChoice;

    #[test]
    fn automatic_picks_a_renderer_for_each_system() {
        assert_eq!(automatic_renderer("macos"), gpu::Renderer::OpenGl);
        assert_eq!(automatic_renderer("ios"), gpu::Renderer::Wgpu);
        assert_eq!(automatic_renderer("windows"), gpu::Renderer::OpenGl);
        assert_eq!(automatic_renderer("linux"), gpu::Renderer::OpenGl);
        assert_eq!(automatic_renderer("freebsd"), gpu::Renderer::OpenGl);
        // A choice made in Settings stands; Automatic is this system's.
        let here = automatic_renderer(std::env::consts::OS);
        let has = |r| {
            if gpu::HAS_WGPU {
                r
            } else {
                gpu::Renderer::OpenGl
            }
        };
        assert_eq!(gpu::resolve(RendererChoice::Automatic), has(here));
        assert_eq!(gpu::resolve(RendererChoice::OpenGl), gpu::Renderer::OpenGl);
        assert_eq!(gpu::resolve(RendererChoice::Wgpu), has(gpu::Renderer::Wgpu));
    }
}
