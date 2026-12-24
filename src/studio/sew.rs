//! Shared machine session window and Skitch controls: sewing a design, the way a slicer's device page
//! follows a print. Before sending it's the send sheet: the machine (with
//! pairing help), the design, the threads to have ready, options and a
//! checklist. Once the design is on the machine it's the monitor: the
//! design with what's sewn so far and where the needle is, a timeline of
//! its threads to scrub the needle along while paused, progress and time
//! left, Start / Pause / Stop, which thread is on and which comes next,
//! and what to do at each point on the machine (Accept, Start, rethread)
//! or about an error.

use crate::app::Studio;
use crate::canvas::{self, DrawOptions, View};
use crate::icons::{self, Icon};
use crate::machine::{Cmd, Link, Snapshot, has_progress};
use crate::theme::{caption, icon_button, pal_ui, space};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use zigzag::design::Design;
use zigzag::machine::protocol::{self, Status};
use zigzag::{
    i18n::{tr, trc},
    tr, trn,
};

/// Shared presentation. Each adapter owns its own connection and commands.
#[derive(Clone, Copy)]
pub(crate) enum Session<'a> {
    Skitch(&'a Snapshot),
    Simulation(&'a str),
    Wifi(&'a str),
}

impl Session<'_> {
    /// Only show steps that this connection can actually perform.
    fn steps(self) -> &'static [Step] {
        use Step::*;
        match self {
            Self::Skitch(_) => &[Connect, Home, Send, Trace, Sew, Done],
            Self::Simulation(_) => &[Connect, Send, Trace, Sew, Done],
            Self::Wifi(_) => &[Connect, Send, Done],
        }
    }
}

pub(crate) struct Preview<'a> {
    pub design: &'a Design,
    pub bounds: zigzag::geom::Bounds,
    pub hoop: (f64, f64),
    pub centered: bool,
    pub cloth: [u8; 3],
    pub generation: u64,
    pub sewn: Option<usize>,
    pub show_needle: bool,
    pub zoom: bool,
    pub trial: Option<f32>,
    pub upload: Option<f32>,
}

#[derive(Default)]
pub(crate) struct ThreadProgress {
    pub current: Option<usize>,
    pub started: bool,
    pub complete: bool,
}

/// What this session can do now. The view returns an intent, not a device command.
pub(crate) struct Controls {
    pub start_label: &'static str,
    pub can_start: bool,
    pub can_pause: bool,
    pub can_stop: bool,
    pub can_trace: bool,
    pub first_trial: bool,
    pub local: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Playback {
    Start,
    Pause,
    Stop,
    Trace,
}

/// State needed by the status bar, independent of the machine transport.
pub(crate) struct SessionChip {
    pub label: &'static str,
    pub text: Option<String>,
    pub ink: Color32,
    pub frac: Option<f32>,
    pub connected: bool,
    pub attention: bool,
    pub working: bool,
    pub rate: Option<f32>,
    pub window_open: bool,
    pub open: f32,
}

/// Where in the job things are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Connect,
    Home,
    Send,
    Trace,
    Sew,
    Done,
}

const STEPS: [(Step, &str); 6] = [
    (Step::Connect, "Connect"),
    (Step::Home, "Home"),
    (Step::Send, "Send"),
    (Step::Trace, "Trial"),
    (Step::Sew, "Sew"),
    (Step::Done, "Done"),
];

/// A step's name, in English (what agents are told; [`step_label`] is
/// the window's).
pub fn step_name(at: Step) -> &'static str {
    STEPS
        .iter()
        .find(|(s, _)| *s == at)
        .map(|(_, n)| *n)
        .unwrap_or("")
}

/// A step's name, as the window shows it.
fn step_label(at: Step) -> &'static str {
    match at {
        Step::Connect => tr("Connect"),
        Step::Home => trc("step", "Home"),
        Step::Send => tr("Send"),
        Step::Trace => tr("Trial"),
        Step::Sew => tr("Sew"),
        Step::Done => tr("Done"),
    }
}

/// "Sending 40%", for how far a design has gone to the machine.
fn sending_percent(f: f32) -> String {
    tr!("Sending {percent}%", percent = format!("{:.0}", f * 100.0))
}

/// The step a snapshot is at (`ours`: the machine has the design we sent).
pub fn step(s: &Snapshot, ours: bool) -> Step {
    if s.link != Link::Connected {
        return Step::Connect;
    }
    let Some(st) = s.status else {
        return Step::Connect;
    };
    if st == Status::Initial || s.error == 0x72 {
        return Step::Home;
    }
    if !ours || s.upload.is_some() {
        return Step::Send;
    }
    match st {
        Status::Idle | Status::WaitingForMaskTrace | Status::MaskTracing => Step::Trace,
        Status::Complete => Step::Done,
        Status::MaskTraceComplete
        | Status::ReadyToSew
        | Status::Sewing
        | Status::WaitingForColorChange
        | Status::Paused
        | Status::Stopped
        | Status::Interrupted => Step::Sew,
        _ => Step::Trace,
    }
}

/// The Send card's column of row names.
const SEND_LABEL_W: f32 = 68.0;

/// Green for done.
pub(crate) const GOOD: Color32 = Color32::from_rgb(52, 168, 83);

/// A button filled with the accent color.
pub(crate) fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let accent = pal_ui(ui).accent;
    ui.add(
        egui::Button::new(RichText::new(text).color(crate::theme::on_color(accent)))
            .fill(accent)
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

/// The line under the picture: a figure, a detail, and (right) a time.
fn stats(ui: &mut egui::Ui, big: &str, detail: &str, right: &str) {
    let p = pal_ui(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        ui.label(RichText::new(big).size(13.0).strong());
        if !detail.is_empty() {
            ui.label(RichText::new(detail).size(12.0).color(p.secondary));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !right.is_empty() {
                ui.label(RichText::new(right).size(12.0).color(p.secondary));
            }
        });
    });
}

/// A section's heading, with a note at the right.
pub(crate) fn section_label(ui: &mut egui::Ui, text: &str, note: &str) {
    let p = pal_ui(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(12.5).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !note.is_empty() {
                ui.label(RichText::new(note).size(12.0).color(p.secondary));
            }
        });
    });
}

/// A transport button: icon and label, filled with the accent when it's
/// the thing to do.
fn transport(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    enabled: bool,
    main: bool,
) -> egui::Response {
    let p = pal_ui(ui);
    let ink = match (enabled, main) {
        (false, _) => p.tertiary,
        (true, true) => p.on_accent(),
        (true, false) => p.text,
    };
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), ink);
    let size = Vec2::new(galley.size().x + 40.0, 30.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (r, resp) = ui.allocate_exact_size(size, sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let fill = match (enabled, main) {
        (true, true) if resp.hovered() => p.accent.gamma_multiply(0.85),
        (true, true) => p.accent,
        (true, false) if resp.hovered() => p.pressed,
        _ => p.hover,
    };
    ui.painter().rect_filled(r, 7.0, fill);
    icons::paint(
        ui.painter(),
        Rect::from_center_size(Pos2::new(r.left() + 17.0, r.center().y), Vec2::splat(12.0)),
        icon,
        ink,
    );
    ui.painter().galley(
        Pos2::new(r.left() + 29.0, r.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    resp
}

/// The side of a step's number badge.
pub(crate) const BADGE: f32 = 18.0;

/// A step's number in a small round badge.
pub(crate) fn step_badge(ui: &mut egui::Ui, k: usize) {
    let p = pal_ui(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(BADGE), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), BADGE / 2.0, p.text.gamma_multiply(0.12));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        k.to_string(),
        egui::FontId::proportional(11.0),
        p.text,
    );
}

/// One step: its badge, then what to do, wrapped beside it.
pub(crate) fn step_line(ui: &mut egui::Ui, k: usize, text: &str, size: f32) {
    let p = pal_ui(ui);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        step_badge(ui, k);
        ui.vertical(|ui| {
            // The first line sits level with the badge's number.
            ui.add_space(((BADGE - size * 1.3) / 2.0).max(0.0));
            ui.add(egui::Label::new(RichText::new(text).size(size).color(p.text)).wrap());
        });
    });
}

/// Numbered steps, each with its badge, wrapped.
pub(crate) fn numbered<S: AsRef<str>>(ui: &mut egui::Ui, items: &[S]) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S + 2.0;
        for (k, t) in items.iter().enumerate() {
            step_line(ui, k + 1, t.as_ref(), 12.5);
        }
    });
}

/// A card: a heading and what to do.
pub(crate) fn card(ui: &mut egui::Ui, tint: Option<Color32>, add: impl FnOnce(&mut egui::Ui)) {
    let p = pal_ui(ui);
    let fill = match tint {
        Some(c) => c.gamma_multiply(if p.dark { 0.16 } else { 0.10 }),
        None => p.hover,
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(8)
        .inner_margin(egui::Margin::same(space::S as i8 + 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::XS + 2.0;
            add(ui);
        });
}

pub(crate) fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(14.0).strong());
}

/// Thousands with commas.
pub(crate) fn n(v: usize) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Minutes and seconds.
pub(crate) fn clock(secs: usize) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// The thread to use for a color: the nearest in the chosen chart.
pub struct Thread {
    pub color: [u8; 3],
    pub name: String,
}

/// What the machine is doing, as one heading, for the status line.
/// Whether the needle can be moved along the design: the machine has it
/// and isn't moving. (A Skitch paused with its own Start/Stop button says
/// it's ready to sew, the same as before the first stitch: not paused.)
fn needle_movable(st: Status) -> bool {
    matches!(
        st,
        Status::Paused | Status::Interrupted | Status::Stopped | Status::ReadyToSew
    )
}

/// How a thread is started, from Brother's manual for the Skitch
/// ("Embroidering a Pattern"): a loose end isn't always caught by the
/// bobbin thread, and the machine then stops for a thread that came out.
fn hold_the_thread() -> &'static str {
    tr(
        "Hold the thread's end lightly as it starts. After 5 or 6 stitches press Start/Stop, trim the end, and press Start again.",
    )
}

/// How long the status bar says a connection was lost, or that the machine
/// isn't paired (seconds).
const LOST_S: f64 = 30.0;

/// How long it says what a connected machine that's at rest is waiting
/// for (seconds): that it needs homing, or is ready.
const REST_S: f64 = 10.0;

/// How long what it says takes to close (seconds).
const CLOSE_S: f64 = 0.25;

/// What to call a connected machine. A Skitch gives its model as Brother's
/// product code ("888R0050201"), which beside "Paused" or over an error
/// reads as an error code: it's "Skitch" here, with the code under Machine
/// details. A model that reads as a name (the simulated machine's) is kept.
fn machine_name(model: &str) -> String {
    let model = model.trim();
    if model.is_empty() || model.chars().all(|c| c.is_ascii_alphanumeric()) {
        "Skitch".into()
    } else {
        model.into()
    }
}

fn headline(s: &Snapshot) -> String {
    match &s.link {
        Link::Connected => {
            let model = s
                .info
                .as_ref()
                .map(|i| machine_name(&i.model))
                .unwrap_or_else(|| "Skitch".into());
            match (s.upload, s.status) {
                (Some(f), _) => format!("{model} · {}", sending_percent(f)),
                (_, Some(st)) => format!("{model} · {}", tr(st.label())),
                _ => model,
            }
        }
        Link::Searching => tr("Looking for the Skitch…").into(),
        Link::Lost(_) => tr("Connection lost").into(),
        Link::NotPaired => tr("Not paired").into(),
        _ => tr("Not connected").into(),
    }
}

impl Studio {
    pub(crate) fn thread(&self, c: [u8; 3]) -> Thread {
        Thread {
            color: c,
            name: self.thread_full_name(c),
        }
    }

    /// The thread to put on: a big swatch, its name and a caption.
    pub(crate) fn thread_row(&self, ui: &mut egui::Ui, t: &Thread, note: &str) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            ui.painter().rect_filled(
                r,
                5.0,
                Color32::from_rgb(t.color[0], t.color[1], t.color[2]),
            );
            ui.painter().rect_stroke(
                r,
                5.0,
                Stroke::new(1.0, Color32::from_black_alpha(50)),
                egui::StrokeKind::Inside,
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(&t.name).size(13.0).strong());
                caption(ui, note);
            });
        });
    }

    /// The threads in sewing order: of what was sent, else of the design.
    fn job_threads(&self, s: &Snapshot) -> Vec<([u8; 3], usize)> {
        match self.machine.ours(s) {
            Some(sent) => sent
                .pen
                .blocks
                .iter()
                .map(|b| {
                    let c = sent
                        .design
                        .blocks
                        .get(b.block)
                        .map(|k| k.color)
                        .unwrap_or([0; 3]);
                    (c, b.end - b.start)
                })
                .collect(),
            None => Self::session_threads(&self.ed.design),
        }
    }

    fn session_threads(design: &Design) -> Vec<([u8; 3], usize)> {
        design.blocks.iter()
            .map(|b| (b.color, b.runs.iter().map(|r| r.pts.len()).sum()))
            .filter(|b| b.1 > 0)
            .collect()
    }

    /// Which thread (color block) the machine is on: while it waits for a
    /// thread change, the one to change to.
    fn thread_index(&self, s: &Snapshot) -> Option<usize> {
        let sent = self.machine.ours(s)?;
        let k = s.progress.map(|p| p.current_stitch as usize).unwrap_or(0);
        sent.pen
            .thread_at(k, s.status == Some(Status::WaitingForColorChange))
    }

    /// The machine's stitch (a record of what was sent).
    fn at_stitch(&self, s: &Snapshot) -> usize {
        let total = self.machine.ours(s).map(|x| x.pen.stitches).unwrap_or(0);
        if s.status == Some(Status::Complete) {
            total
        } else {
            s.progress
                .map(|p| p.current_stitch as usize)
                .unwrap_or(0)
                .min(total)
        }
    }

    /// Open (or close) the Skitch window; opening connects if it isn't.
    pub fn toggle_machine_window(&mut self) {
        if self.machine.open {
            self.machine.open = false;
            return;
        }
        self.machine.open = true;
        let s = self.machine.snapshot();
        if matches!(s.link, Link::Off | Link::NotFound | Link::Lost(_)) && cfg!(feature = "ble") {
            let ctx = self.egui_ctx.clone().unwrap_or_default();
            // The simulated machine, once it's the one in use; else the Skitch.
            let sim = self.machine.sim.is_some();
            self.machine.connect(sim, &ctx);
        }
    }

    /// The Skitch window.
    pub fn machine_window(&mut self, ctx: &egui::Context) {
        if !self.machine.open {
            return;
        }
        let s = self.machine.snapshot();
        self.session_window(ctx, Session::Skitch(&s));
    }

    pub(crate) fn session_window(&mut self, ctx: &egui::Context, session: Session<'_>) {
        let mut open = true;
        let screen = ctx.content_rect();
        let (name, id) = match session {
            Session::Skitch(_) => ("Skitch", "skitch-window"),
            Session::Simulation(name) | Session::Wifi(name) => (name, "file-machine"),
        };
        let title_frame = crate::theme::title_frame(ctx);
        let shown = egui::Window::new(name)
            .id(egui::Id::unique(id))
            .title_frame(title_frame)
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([780.0, 590.0])
            .min_width(620.0)
            .max_width(1100.0)
            .default_pos(Pos2::new(screen.right() - 800.0, 70.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = space::S;
                self.machine_header(ui, session);
                crate::theme::hline(ui);
                ui.add_space(space::XS);
                ui.horizontal_top(|ui| {
                    let w = (ui.available_width() * 0.5).clamp(260.0, 420.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(w, ui.available_height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(w);
                            self.preview_column(ui, session);
                        },
                    );
                    ui.add_space(space::M);
                    let side = ui.available_width();
                    ui.allocate_ui_with_layout(
                        Vec2::new(side, ui.available_height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(side);
                            egui::ScrollArea::vertical()
                                .id_salt("skitch-side")
                                .auto_shrink([false, true])
                                .max_height(ui.available_height().max(380.0))
                                .show(ui, |ui| {
                                    // Clear of the scroll bar.
                                    egui::Frame::NONE
                                        .inner_margin(egui::Margin {
                                            right: 12,
                                            ..Default::default()
                                        })
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing.y = space::M;
                                            self.side_column(ui, session);
                                        });
                                });
                        },
                    );
                });
            });
        if !open {
            self.minimize_session(session);
        } else if let Some(window) = shown {
            // The close cell sits one heading height inside the title frame.
            // Keep all three buttons on the window's own layer so another
            // popup can cover them and dragging still works between buttons.
            let bar = window.response.rect.shrink(title_frame.stroke.width) - title_frame.inner_margin;
            let heading = egui::TextStyle::Heading.resolve(&ctx.global_style());
            let cell = ctx.fonts_mut(|f| f.row_height(&heading));
            let close = bar.right_top() + Vec2::new(-cell, cell) * 0.5;
            let size = cell.max(22.);
            let gap = space::XS;
            let bounds = Rect::from_center_size(
                close - Vec2::X * (1.5 * (size + gap)),
                Vec2::new(2. * size + gap, size),
            );
            let mut bar_ui = egui::Ui::new(
                ctx.clone(),
                egui::Id::unique((id, "title-actions")),
                egui::UiBuilder::new()
                    .layer_id(window.response.layer_id)
                    .max_rect(bounds)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            bar_ui.spacing_mut().item_spacing.x = gap;
            self.session_actions(&mut bar_ui, session, size);
        }
    }

    fn minimize_session(&mut self, session: Session<'_>) {
        match session {
            Session::Skitch(_) => self.machine.open = false,
            _ => self.rehearsal.open = false,
        }
    }

    /// Keep the steps against the right edge regardless of status length.
    fn machine_header(&mut self, ui: &mut egui::Ui, session: Session<'_>) {
        let p = pal_ui(ui);
        let (label, dot, busy, at) = match session {
            Session::Skitch(s) => {
                let dot = match (&s.link, s.status) {
                    (Link::Connected, Some(Status::Stopped)) => p.error,
                    (
                        Link::Connected,
                        Some(Status::WaitingForColorChange | Status::Paused | Status::Interrupted),
                    ) => p.warning,
                    (Link::Connected, _) => GOOD,
                    (Link::Searching, _) => p.warning,
                    (Link::Lost(_), _) => p.error,
                    _ => p.tertiary,
                };
                (
                    headline(s),
                    dot,
                    s.link == Link::Searching || s.doing.is_some(),
                    step(s, self.machine.ours(s).is_some()),
                )
            }
            Session::Simulation(_) | Session::Wifi(_) => {
                let (status, step, busy) = self.rehearsal.session_status();
                let dot = if self.rehearsal.needs_attention() {
                    p.warning
                } else if step == Step::Connect {
                    p.tertiary
                } else {
                    GOOD
                };
                (status.to_owned(), dot, busy, step)
            }
        };
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.), Sense::hover());
        let mut status = row;
        status.max.x = stepper(ui, row, at, session.steps()).left() - space::S;
        let mut ui = ui.new_child(egui::UiBuilder::new()
            .max_rect(status)
            .layout(egui::Layout::left_to_right(egui::Align::Center)));
        ui.set_clip_rect(ui.clip_rect().intersect(status));
        let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, dot);
        if busy {
            ui.add(egui::Spinner::new().size(12.0));
        }
        ui.add(egui::Label::new(RichText::new(label).size(12.5)).truncate());
    }

    fn session_actions(&mut self, ui: &mut egui::Ui, session: Session<'_>, size: f32) {
        let menu = if matches!(session, Session::Skitch(_)) {
            tr("Skitch Menu")
        } else {
            tr("More")
        };
        let more = icon_button(ui, Icon::Menu, menu, false, size);
        if crate::theme::icon_control(ui, Icon::Minus, tr("Minimize"), false, size)
            .on_hover_text(tr("Minimize: it carries on, and the status bar shows how it's doing"))
            .clicked()
        {
            self.minimize_session(session);
        }
        egui::Popup::menu(&more).show(|ui| {
            ui.set_min_width(220.0);
            let Session::Skitch(s) = session else {
                self.file_session_menu(ui, session);
                return;
            };
            let ours = self.machine.ours(s).is_some();
            if s.link == Link::Connected {
                if ui.button(tr("Disconnect")).clicked() {
                    self.machine.ask(Cmd::Disconnect, ui.ctx());
                }
            } else if s.link != Link::Searching && ui.button(tr("Connect")).clicked() {
                self.machine.connect(false, ui.ctx());
            }
            if ui
                .button(tr("Connect to a Simulated Machine"))
                .on_hover_text(tr(
                    "Try it without a Skitch: the simulated one does each step on the machine by itself",
                ))
                .clicked()
            {
                self.machine.connect(true, ui.ctx());
            }
            ui.separator();
            ui.add(egui::Checkbox::new(
                &mut self.machine.follow,
                tr("Show progress on the canvas"),
            ));
            ui.add(egui::Checkbox::new(
                &mut self.machine.trace_first,
                tr("Trial run after sending"),
            ));
            ui.add(egui::Checkbox::new(
                &mut self.machine.auto_show,
                tr("Show this when the machine needs you"),
            ));
            if ours && s.link == Link::Connected {
                ui.separator();
                if ui.button(tr("Send Again")).clicked() {
                    let ctx = ui.ctx().clone();
                    self.send_design(&ctx);
                }
            }
            ui.separator();
            if ui
                .button(tr("Skitch How-To Videos"))
                .on_hover_text(tr("Brother's videos: threading, the bobbin, the frame, a thread break, tension, cleaning"))
                .clicked()
            {
                open_url(HOW_TO);
            }
        });
    }

    /// Left: the design, what's sewn, where the needle is; the threads'
    /// timeline under it.
    fn preview_column(&mut self, ui: &mut egui::Ui, session: Session<'_>) {
        let (preview, sent) = match session {
            Session::Simulation(_) | Session::Wifi(_) => (self.rehearsal_preview(), None),
            Session::Skitch(s) => {
                let sent = self.machine.ours(s).cloned();
                let hoop = s
                    .info
                    .as_ref()
                    .map(|i| i.max_width.min(i.max_height) as f64 / 10.0)
                    .unwrap_or(100.0);
                let at = self.machine.picking.unwrap_or(self.at_stitch(s));
                let playing = self
                    .machine
                    .ours(s)
                    .filter(|_| s.status.is_some_and(has_progress));
                let preview = Preview {
                    design: self.machine.ours(s).map_or(&self.ed.design, |j| &j.design),
                    bounds: sent.as_ref().map_or_else(|| self.design_bounds(), |j| j.bounds),
                    hoop: (hoop, hoop),
                    centered: sent.as_ref().map_or(self.machine.centered, |j| j.centered),
                    cloth: self.ed.doc.settings.cloth,
                    generation: sent
                        .as_ref()
                        .map(|j| u64::from_le_bytes(j.uuid[..8].try_into().unwrap_or([0; 8])))
                        .unwrap_or(self.ed.replans ^ 0x5eed),
                    sewn: playing.map(|j| sewn_of(j, at)),
                    show_needle: playing.is_some_and(|j| at < j.pen.stitches),
                    zoom: playing.is_some(),
                    trial: None,
                    upload: s.upload,
                };
                (preview, sent)
            }
        };
        let Preview {
            design,
            bounds: b,
            hoop,
            centered,
            cloth,
            generation,
            sewn,
            show_needle,
            zoom,
            trial,
            upload,
        } = preview;
        let p = pal_ui(ui);
        let w = ui.available_width();
        let height = (w * 0.86).min((ui.available_height() - 78.).max(160.));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
        ui.painter().rect_filled(rect, 8.0, canvas::color32(cloth));
        let inner = rect.shrink(16.0);
        let mut view = View::default();
        let mid = b.center();
        let painter = ui.painter_at(rect);
        if zoom {
            // Sewing: close in on the design.
            if !b.is_empty() {
                view.fit(inner, mid, b.width() / 10.0, b.height() / 10.0);
            }
        } else {
            // Before: the hoop, and where in it the design will sew.
            let c = if centered && !b.is_empty() {
                mid
            } else {
                zigzag::geom::P::default()
            };
            view.fit(inner, c, hoop.0, hoop.1);
            let half = zigzag::geom::P::new(hoop.0 * 5.0, hoop.1 * 5.0);
            let frame =
                Rect::from_two_pos(view.to_screen(rect, c - half), view.to_screen(rect, c + half));
            let ink = if cloth.into_iter().map(u16::from).sum::<u16>() > 380 {
                Color32::from_black_alpha(90)
            } else {
                Color32::from_white_alpha(145)
            };
            painter.rect_stroke(frame, 6.0, Stroke::new(1.0, ink), egui::StrokeKind::Middle);
            // The frame's center marks.
            for (a, d) in [
                (frame.center_top(), Vec2::Y),
                (frame.center_bottom(), -Vec2::Y),
                (frame.left_center(), Vec2::X),
                (frame.right_center(), -Vec2::X),
            ] {
                painter.line_segment([a, a + d * 7.0], Stroke::new(1.0, ink));
            }
        }
        let opts = DrawOptions {
            show_jumps: false,
            limit: usize::MAX,
            thread_mm: self.prefs.preview_thread_mm as f32,
            view: self.ws.view_tools.stitch_view.of_stitches(),
            background: cloth,
            moving: None,
            copy: false,
            hidden: None,
            faded: false,
        };
        canvas::draw_design_cached(
            &painter,
            rect,
            &view,
            design,
            &opts,
            generation,
            &mut self.preview_mesh.borrow_mut(),
        );
        let marker = Color32::from_rgb(255, 60, 60);
        if let Some(t) = trial {
            let r = Rect::from_two_pos(view.to_screen(rect, b.min), view.to_screen(rect, b.max));
            painter.rect_stroke(r, 0., Stroke::new(1., marker), egui::StrokeKind::Middle);
            let corners = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            let k = ((t * 4.) as usize).min(3);
            let at = corners[k].lerp(corners[k + 1], (t * 4.).fract());
            painter.circle_stroke(at, 7., Stroke::new(2., marker));
            painter.circle_filled(at, 2.5, marker);
        }
        if let Some(sewn) = sewn {
            // What's still to sew, faded; what's sewn over it.
            let c = cloth;
            painter.rect_filled(rect, 8.0, Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 190));
            let needle = canvas::draw_design_cached(
                &painter,
                rect,
                &view,
                design,
                &DrawOptions {
                    limit: sewn.max(1),
                    ..opts.clone()
                },
                generation,
                &mut self.preview_sewn_mesh.borrow_mut(),
            );
            if let Some(n) = needle
                && sewn > 0
                && show_needle
            {
                painter.circle_stroke(n, 7.0, Stroke::new(2.0, marker));
                painter.circle_filled(n, 2.5, marker);
            }
        }
        if design.blocks.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr("Nothing to sew yet"),
                egui::FontId::proportional(13.0),
                p.secondary,
            );
        }
        match (session, upload, sent.as_ref()) {
            (_, Some(f), _) => {
                // Sending: the one bar fills as it goes.
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 14.0), Sense::hover());
                let bar = Rect::from_center_size(r.center(), Vec2::new(w, 6.0));
                ui.painter().rect_filled(bar, 3.0, p.hover);
                let done =
                    Rect::from_min_max(bar.min, Pos2::new(bar.left() + bar.width() * f, bar.bottom()));
                ui.painter().rect_filled(done, 3.0, p.accent);
                stats(ui, &sending_percent(f), "", "");
            }
            (Session::Skitch(s), None, Some(sent)) => self.timeline(ui, s, sent),
            (Session::Simulation(_), None, _) if self.rehearsal.has_job() => {
                self.rehearsal_timeline(ui)
            }
            (_, None, _) => {
                let total = design.stitch_count();
                let count = n(total);
                stats(
                    ui,
                    &crate::units::fmt_size(b.width(), b.height()),
                    &trn!("{count} stitch", "{count} stitches", n = total, count = count),
                    &tr!(
                        "about {minutes} min",
                        minutes = format!("{:.0}", (total as f64 / 400.0).ceil())
                    ),
                );
            }
        }
    }

    /// The design's threads end to end, the needle's place on them; while
    /// paused, drag along it to move the needle.
    fn timeline(&mut self, ui: &mut egui::Ui, s: &Snapshot, sent: &crate::machine::Sent) {
        let at = self.at_stitch(s);
        let speed = s.pattern.map(|p| p.speed).filter(|v| *v > 0).unwrap_or(400) as f64;
        let blocks = sent.pen.blocks.iter().map(|b| {
            let color = sent.design.blocks.get(b.block).map(|k| k.color).unwrap_or([0; 3]);
            (b.start, b.end, color)
        });
        if let Some(k) = Self::stitch_timeline(
            ui,
            blocks,
            sent.pen.stitches,
            at,
            s.status.is_some_and(needle_movable),
            &mut self.machine.picking,
            speed,
        ) {
            self.machine
                .ask(Cmd::SetStitch(k.min(u16::MAX as usize) as u16), ui.ctx());
        }
    }

    /// Both players draw in their native stitch counts. A drag previews locally
    /// until release, then the caller applies the requested position.
    pub(crate) fn stitch_timeline(
        ui: &mut egui::Ui,
        blocks: impl Iterator<Item = (usize, usize, [u8; 3])>,
        total: usize,
        at: usize,
        movable: bool,
        picking: &mut Option<usize>,
        speed: f64,
    ) -> Option<usize> {
        let total = total.max(1);
        let p = pal_ui(ui);
        let mut seek = None;
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(
            Vec2::new(w, 14.0),
            if movable {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, movable, tr("Stitch timeline"))
        });
        let bar = Rect::from_center_size(r.center(), Vec2::new(w, 6.0));
        let x_of = |k: usize| bar.left() + bar.width() * k as f32 / total as f32;
        let painter = ui.painter_at(bar);
        // Each thread its own color, faint where it's still to sew.
        let shown = picking.unwrap_or(at);
        ui.painter().rect_filled(bar, 3.0, p.hover);
        for (start, end, c) in blocks {
            let c = canvas::color32(c);
            let split = shown.clamp(start, end);
            let sewn = Rect::from_x_y_ranges(x_of(start)..=x_of(split), bar.y_range());
            let rest = Rect::from_x_y_ranges(x_of(split)..=x_of(end), bar.y_range());
            painter.rect_filled(sewn, 0.0, c);
            painter.rect_filled(rest, 0.0, c.gamma_multiply(0.3));
        }
        // Round the ends.
        ui.painter().rect_stroke(
            bar.expand(1.0),
            4.0,
            Stroke::new(2.0, p.dock),
            egui::StrokeKind::Inside,
        );
        let x = x_of(shown).clamp(bar.left() + 1.0, bar.right() - 1.0);
        ui.painter().line_segment(
            [Pos2::new(x, r.top()), Pos2::new(x, r.bottom())],
            Stroke::new(2.0, p.text),
        );
        let pick = |pos: Pos2| {
            (((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * total as f32).round() as usize
        };
        if movable {
            if let Some(pos) = resp.interact_pointer_pos()
                && (resp.dragged() || resp.clicked())
            {
                *picking = Some(pick(pos));
            }
            if (resp.drag_stopped() || resp.clicked())
                && let Some(k) = picking.take()
            {
                seek = Some(k);
            }
            if let Some(pos) = resp.hover_pos() {
                resp.clone()
                    .on_hover_text(tr!("Move the needle to stitch {stitch}", stitch = n(pick(pos))));
            }
        }
        let left = ((total - shown.min(total)) as f64 * 60.0 / speed).ceil() as usize;
        stats(
            ui,
            &format!("{:.0}%", shown as f32 / total as f32 * 100.0),
            &tr!("{done} / {total} stitches", done = n(shown), total = n(total)),
            &if shown < total {
                tr!("{time} left", time = clock(left))
            } else {
                String::new()
            },
        );
        seek
    }

    /// Right: what to do now, progress, controls, the threads.
    fn side_column(&mut self, ui: &mut egui::Ui, session: Session<'_>) {
        // The device owns the current action. The thread list, checklist
        // and folded details always follow it in the same order.
        match session {
            Session::Skitch(s) => self.skitch_action(ui, s),
            Session::Simulation(_) => self.simulation_action(ui),
            Session::Wifi(_) => self.wifi_action(ui),
        }
        let (threads, progress, check) = match session {
            Session::Skitch(s) => {
                let ours = self.machine.ours(s).is_some();
                let at = step(s, ours);
                let started = self.at_stitch(s) > 0 || s.status == Some(Status::Sewing);
                let progress = (ours && matches!(at, Step::Sew | Step::Done)).then(|| ThreadProgress {
                    current: self.thread_index(s),
                    started,
                    complete: s.status == Some(Status::Complete),
                });
                let check = matches!(at, Step::Send | Step::Trace) || (at == Step::Sew && !started);
                (self.job_threads(s), progress, check)
            }
            _ => (
                Self::session_threads(self.rehearsal_preview().design),
                self.rehearsal.thread_progress(),
                self.rehearsal.show_checklist(),
            ),
        };
        self.thread_order(ui, &threads, progress);
        if check {
            let first = threads.first()
                .map(|t| tr!("Threaded with {thread}", thread = self.thread(t.0).name))
                .unwrap_or_else(|| tr("Threaded with the first color").into());
            let checked = if matches!(session, Session::Skitch(_)) {
                &mut self.machine.checked
            } else {
                &mut self.rehearsal.checked
            };
            Self::before_sewing(ui, &mut self.prefs, checked, first);
        }
        match session {
            Session::Skitch(s) if s.link == Link::Connected => self.details(ui, s),
            Session::Wifi(_) => {
                self.wifi_details(ui);
                if ui.link(tr("Use ZigZag Connect")).clicked() {
                    self.rehearsal.open = false;
                    self.wlan.open = true;
                    self.wlan.page = crate::wlan::Page::Connect;
                }
            }
            _ => {}
        }
    }

    fn skitch_action(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let ours = self.machine.ours(s).is_some();
        let at = step(s, ours);
        // What went wrong comes first: it's what to sort out on the machine.
        if s.link == Link::Connected
            && let Some(help) = protocol::error_help(s.error)
            && !help.informational
        {
            error_card(ui, s.error, &help);
        }
        match at {
            Step::Connect => self.connect_card(ui, s),
            Step::Home => home_card(ui),
            Step::Send => self.send_card(ui, s),
            Step::Trace | Step::Sew | Step::Done => {
                self.guide_card(ui, s);
                self.controls(ui, s);
            }
        }
        if let Some(problem) = &s.problem {
            crate::theme::callout(ui, pal_ui(ui).error, Icon::Warning, problem);
        }
    }

    fn connect_card(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let p = pal_ui(ui);
        let ctx = ui.ctx().clone();
        let mut connect = false;
        let mut sim = false;
        let ble = cfg!(feature = "ble");
        match &s.link {
            Link::Searching => card(ui, None, |ui| {
                title(ui, tr("Looking for the Skitch…"));
            }),
            Link::NotPaired => card(ui, Some(p.warning), |ui| {
                title(ui, tr("Pair the Skitch with this computer"));
                numbered(
                    ui,
                    &[
                        tr("Hold the Skitch's Bluetooth button until it beeps."),
                        tr("Click Try Again straight away. If your computer asks to pair, click Connect or Pair."),
                    ],
                );
                ui.horizontal(|ui| {
                    connect = primary(ui, tr("Try Again")).clicked();
                    if cfg!(target_os = "macos")
                        && ui
                            .button(tr("Bluetooth Permission"))
                            .on_hover_text(tr("Check ZigZag is allowed to use Bluetooth"))
                            .clicked()
                    {
                        open_bluetooth_settings();
                    }
                });
                if cfg!(target_os = "macos") {
                    caption(
                        ui,
                        tr("It won't show up in the Mac's Bluetooth settings: it pairs from here."),
                    );
                }
            }),
            Link::NotFound => card(ui, Some(p.warning), |ui| {
                title(ui, tr("No Skitch found"));
                numbered(
                    ui,
                    &[
                        tr("Check it's on and close by."),
                        tr("Close Artspira: the Skitch talks to one app at a time."),
                        tr("First time? Hold its Bluetooth button until it beeps, then Try Again."),
                    ],
                );
                ui.horizontal(|ui| {
                    connect = primary(ui, tr("Try Again")).clicked();
                    if cfg!(target_os = "macos")
                        && ui
                            .button(tr("Bluetooth Permission"))
                            .on_hover_text(tr("Check ZigZag is allowed to use Bluetooth"))
                            .clicked()
                    {
                        open_bluetooth_settings();
                    }
                });
            }),
            Link::Failed(msg) => card(ui, Some(p.error), |ui| {
                title(ui, tr("Couldn't connect"));
                caption(ui, msg);
                ui.horizontal(|ui| {
                    connect = primary(ui, tr("Try Again")).clicked();
                    if !ble {
                        sim = ui.button(tr("Use a Simulated Machine")).clicked();
                    }
                });
            }),
            Link::Lost(_) => card(ui, Some(p.error), |ui| {
                title(ui, tr("Lost the connection"));
                caption(ui, tr("It keeps sewing; reconnect to follow it."));
                connect = primary(ui, tr("Reconnect")).clicked();
            }),
            Link::Off | Link::Connected => card(ui, None, |ui| {
                title(ui, tr("Connect to your Skitch"));
                numbered(
                    ui,
                    &[
                        tr("Turn the machine on."),
                        tr("Close Artspira: the Skitch talks to one app at a time."),
                    ],
                );
                ui.horizontal(|ui| {
                    connect = primary(ui, tr("Connect")).clicked();
                    if !ble {
                        sim = ui.button(tr("Use a Simulated Machine")).clicked();
                    }
                });
            }),
        }
        if connect {
            let again_sim = s.sim && matches!(s.link, Link::Lost(_) | Link::Failed(_));
            self.machine.connect(again_sim || !ble, &ctx);
        }
        if sim {
            self.machine.connect(true, &ctx);
        }
    }

    /// Check the actual stitch bounds, even if a hoop warning was
    /// ignored. The card and every send path use the same placement.
    fn send_problem(&self, s: &Snapshot) -> Option<String> {
        // (A plan only on its way isn't a problem: sending waits for it.)
        if self.ed.planner.failed
            && let Some(reason) = self.plan_problem()
        {
            return Some(reason);
        }
        let b = self.design_bounds();
        if b.is_empty() || self.ed.design.stitch_count() == 0 {
            return Some(tr("There's nothing to sew yet.").into());
        }
        let machine = s.info.as_ref().map(|i| (i.max_width as f64, i.max_height as f64));
        if let Some((w, h)) = machine
            && (b.width() > w || b.height() > h)
        {
            return Some(tr!(
                "Too big for this machine: it sews up to {size}.",
                size = crate::units::fmt_size(w, h)
            ));
        }
        // (The hoop's real shape: round or rounded corners cut the corners
        // of the sewing field off. Checked against the stitches, not the
        // bounding box's empty corners.)
        let hoop = self.ed.doc.settings.hoop();
        let pts = self.ed.design.reach_in(&hoop);
        // Centering can push an asymmetric design out of a curved field.
        // Only require the centered placement when it will actually be used.
        let outside_hoop = hoop.room_over(&pts) < -zigzag::hoop::SLACK;
        if (self.machine.centered || outside_hoop) && !hoop.holds(&pts, 0.0, false) {
            return Some(tr("Too big for the hoop.").into());
        }
        let outside = |(w, h): (f64, f64)| {
            b.min.x < -w / 2.0 || b.max.x > w / 2.0 || b.min.y < -h / 2.0 || b.max.y > h / 2.0
        };
        if !self.machine.centered
            && (outside_hoop || machine.is_some_and(outside))
        {
            return Some(tr("Part of it is outside the hoop: move it in, or choose Centered.").into());
        }
        None
    }

    /// Before sending: the design, the size check, options, Send.
    fn send_card(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let problem = self.send_problem(s);
        if Self::send_form(
            ui,
            s.upload.is_some(),
            problem.as_deref(),
            &mut self.machine.centered,
            Some(&mut self.machine.trace_first),
        ) {
            self.send_design(ui.ctx());
        }
    }

    pub(crate) fn send_form(
        ui: &mut egui::Ui,
        uploading: bool,
        problem: Option<&str>,
        centered: &mut bool,
        trace_first: Option<&mut bool>,
    ) -> bool {
        let p = pal_ui(ui);
        let mut send = false;
        card(ui, None, |ui| {
            title(
                ui,
                if uploading {
                    tr("Sending…")
                } else {
                    tr("Send the design")
                },
            );
            if uploading {
                return;
            }
            if let Some(reason) = problem {
                crate::theme::callout(ui, p.error, Icon::Warning, reason);
            }
            // The available choices as rows of a form (their names in one
            // column, as in the panels), then the one thing to do, the
            // card's width.
            ui.add_space(space::XS);
            let row = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    ui.allocate_ui_with_layout(
                        Vec2::new(SEND_LABEL_W, crate::theme::ROW_H),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(SEND_LABEL_W);
                            // (Shortened, whole on hover, if a language's word is longer.)
                            ui.add(
                                egui::Label::new(RichText::new(label).size(12.5).color(p.secondary))
                                    .truncate(),
                            );
                        },
                    );
                    add(ui);
                });
            };
            row(ui, tr("Placement"), &mut |ui| {
                crate::theme::segmented(
                    ui,
                    "skitch-placement",
                    centered,
                    &[(false, tr("As Placed")), (true, tr("Centered"))],
                );
            });
            if let Some(trace_first) = trace_first {
                row(ui, tr("Trial run"), &mut |ui| {
                    ui.checkbox(trace_first, tr("Trace the outline first"))
                        .on_hover_text(tr(
                            "After sending, the needle goes around the design's outline without sewing, so you can check where it lands",
                        ));
                });
            }
            ui.add_space(space::XS);
            ui.add_enabled_ui(problem.is_none(), |ui| {
                send = ui
                    .add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(RichText::new(tr("Send Design")).color(p.on_accent()))
                            .fill(p.accent),
                    )
                    .clicked();
            });
        });
        send
    }

    /// Encode the design and send it.
    pub fn send_design(&mut self, ctx: &egui::Context) {
        if let Err(reason) = self.try_send_design(ctx) {
            self.ws.status = reason;
        }
    }

    pub(crate) fn try_send_design(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.plan_now();
        if let Some(reason) = self.plan_problem().or_else(|| self.send_problem(&self.machine.snapshot())) {
            return Err(reason);
        }
        let pen = zigzag::formats::pen::encode(&self.ed.design);
        self.machine.send(&self.ed.design, pen, ctx);
        self.keep_sent();
        Ok(())
    }

    /// What the machine is doing and what to do about it.
    fn guide_card(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let p = pal_ui(ui);
        let threads = self.job_threads(s);
        let total = threads.len();
        let k = self.thread_index(s).unwrap_or(0);
        let started = self.at_stitch(s) > 0;
        let st = s.status.unwrap_or(Status::Idle);
        let note = |k: usize| tr!("Thread {k} of {total}", k = k + 1, total = total);
        let thread = |k: usize| threads.get(k).map(|t| self.thread(t.0));
        match st {
            Status::Idle => card(ui, None, |ui| {
                title(ui, tr("Do a trial run"));
                caption(
                    ui,
                    tr("The needle goes around the outline without sewing, to check where it lands."),
                );
            }),
            Status::WaitingForMaskTrace => card(ui, Some(p.accent), |ui| {
                title(ui, tr("Press Accept on the machine"));
                caption(ui, tr("To start the trial run."));
            }),
            Status::MaskTracing => card(ui, None, |ui| {
                title(ui, tr("Trial run…"));
                caption(
                    ui,
                    tr("Check the needle clears the frame's magnets, seams and the brim."),
                );
            }),
            Status::MaskTraceComplete if !started => card(ui, None, |ui| {
                title(ui, tr("Put on the first thread"));
                if let Some(t) = thread(0) {
                    self.thread_row(ui, &t, &note(0));
                }
            }),
            Status::ReadyToSew => card(ui, Some(p.accent), |ui| {
                title(ui, tr("Press Start on the machine"));
                if started {
                    caption(ui, tr("To go back first, drag the bar or use Needle below."));
                } else {
                    caption(ui, hold_the_thread());
                }
                if let Some(t) = thread(k) {
                    self.thread_row(ui, &t, &note(k));
                }
            }),
            Status::WaitingForColorChange
                if k > 0 && threads.get(k).map(|t| t.0) == threads.get(k - 1).map(|t| t.0) =>
            {
                card(ui, Some(p.warning), |ui| {
                    title(ui, tr("Same thread again"));
                    if let Some(t) = thread(k) {
                        self.thread_row(ui, &t, &note(k));
                    }
                    caption(ui, tr("Press Start on the machine."));
                })
            }
            Status::WaitingForColorChange => card(ui, Some(p.warning), |ui| {
                title(ui, tr("Change the thread"));
                if let Some(t) = thread(k) {
                    self.thread_row(ui, &t, &note(k));
                }
                numbered(
                    ui,
                    &[
                        tr("Cut and pull out the old thread."),
                        tr("Thread this one, needle too."),
                        tr("Press Start on the machine."),
                    ],
                );
                caption(ui, hold_the_thread());
            }),
            Status::Sewing => self.running_card(ui, thread(k).as_ref(), thread(k + 1).as_ref(), &note(k)),
            Status::Stopped => card(ui, Some(p.error), |ui| {
                title(ui, tr("Stopped"));
                caption(ui, tr("Clear the problem on the machine."));
            }),
            Status::Complete => card(ui, Some(GOOD), |ui| {
                title(ui, tr("Finished"));
                numbered(
                    ui,
                    &[
                        tr("Take the hoop off and trim the jump threads."),
                        tr("Press Accept on the machine."),
                    ],
                );
            }),
            _ => card(ui, Some(p.warning), |ui| {
                // Paused or interrupted part-way.
                title(ui, tr("Paused"));
                caption(ui, tr("Drag the bar to move the needle, then Resume."));
                if let Some((code, back)) = s.rolled_back
                    && let Some(h) = protocol::error_help(code)
                {
                    // (Lower case in English, mid-sentence; a translation
                    // keeps its own case: German nouns are capitalized.)
                    let why = tr(h.title);
                    let why = if why == h.title {
                        why.to_lowercase()
                    } else {
                        why.to_string()
                    };
                    caption(
                        ui,
                        trn!(
                            "Moved back {n} stitch ({why}).",
                            "Moved back {n} stitches ({why}).",
                            n = back,
                            why = why
                        ),
                    );
                }
                if let Some(t) = thread(k) {
                    self.thread_row(ui, &t, &note(k));
                }
            }),
        }
    }

    pub(crate) fn running_card(
        &self,
        ui: &mut egui::Ui,
        current: Option<&Thread>,
        next: Option<&Thread>,
        note: &str,
    ) {
        card(ui, None, |ui| {
            if let Some(t) = current {
                self.thread_row(ui, t, note);
            }
            if let Some(t) = next {
                caption(ui, tr!("Next: {thread}", thread = t.name));
            }
        });
    }

    /// Start / Resume, Pause, Stop, Trace: what the machine allows now.
    fn controls(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let ctx = ui.ctx().clone();
        let st = s.status.unwrap_or(Status::Idle);
        let started = self.at_stitch(s) > 0;
        let busy = s.doing.is_some();
        let can_start = matches!(
            st,
            Status::MaskTraceComplete | Status::Paused | Status::Interrupted | Status::Complete
        ) && !busy;
        let start_label = match st {
            Status::Paused | Status::Interrupted => tr("Resume"),
            Status::Complete => tr("Sew Again"),
            _ => tr("Start"),
        };
        let can_trace = matches!(st, Status::Idle | Status::MaskTraceComplete)
            || (st == Status::ReadyToSew && !started);
        let can_stop =
            !matches!(st, Status::Sewing | Status::MaskTracing | Status::ReceivingData) && !busy;
        let action = Self::playback_bar(
            ui,
            Controls {
                start_label,
                can_start,
                can_stop,
                can_pause: false,
                can_trace,
                first_trial: st == Status::Idle,
                local: false,
            },
        );
        let mut ask = match action {
            Some(Playback::Start) => Some(Cmd::Sew),
            Some(Playback::Trace) => Some(Cmd::Trace),
            _ => None,
        };
        if needle_movable(st)
            && let Some(sent) = self.machine.ours(s)
        {
            let at = self.at_stitch(s);
            let start = sent.pen.block_at(at).map(|b| sent.pen.blocks[b].start);
            if let Some(k) = Self::needle_controls(ui, at, sent.pen.stitches, start) {
                ask = Some(Cmd::SetStitch(k.min(u16::MAX as usize) as u16));
            }
        }
        if let Some(c) = ask {
            self.machine.ask(c, &ctx);
        }
        if action == Some(Playback::Stop) {
            self.machine.ask(Cmd::Delete, &ctx);
            self.machine.sent = None;
            self.forget_sent();
        }
    }

    pub(crate) fn playback_bar(ui: &mut egui::Ui, controls: Controls) -> Option<Playback> {
        let Controls {
            start_label,
            can_start,
            can_pause,
            can_trace,
            can_stop,
            first_trial,
            local,
        } = controls;
        let mut action = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS + 2.0;
            let play = transport(ui, Icon::Play, start_label, can_start, can_start);
            if play.clicked() {
                action = Some(Playback::Start);
            }
            let pause = transport(ui, Icon::Pause, tr("Pause"), can_pause, can_pause);
            if can_pause && pause.clicked() {
                action = Some(Playback::Pause);
            }
            let stop_btn = transport(ui, Icon::Stop, tr("Stop"), can_stop, false);
            if !local {
                play.on_hover_text(tr("Readies the machine: then press Start on it"));
                pause.on_hover_text(tr(
                    "Pause with the Start/Stop button on the Skitch: it can't be paused over Bluetooth.",
                ));
            }
            let stop_btn = if local {
                stop_btn.on_hover_text(tr("End Job"))
            } else if can_stop {
                stop_btn.on_hover_text(tr("End the job: the design comes off the machine"))
            } else {
                stop_btn.on_hover_text(tr("Pause it with the Start/Stop button on the Skitch first."))
            };
            egui::Popup::from_toggle_button_response(&stop_btn)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(220.0);
                    ui.label(RichText::new(tr("End this job?")).strong());
                    if !local {
                        caption(
                            ui,
                            tr("The design comes off the machine. Send it again to start over."),
                        );
                    }
                    if ui.button(tr("End Job")).clicked() {
                        action = Some(Playback::Stop);
                        ui.close();
                    }
                });
            if can_trace
                && transport(
                    ui,
                    Icon::Target,
                    if first_trial {
                        tr("Trial Run")
                    } else {
                        tr("Trial Again")
                    },
                    true,
                    first_trial,
                )
                .clicked()
            {
                action = Some(Playback::Trace);
            }
        });
        action
    }

    pub(crate) fn needle_controls(
        ui: &mut egui::Ui,
        at: usize,
        max: usize,
        start: Option<usize>,
    ) -> Option<usize> {
        let mut seek = None;
        let at = at as i64;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            caption(ui, tr("Needle"));
            for (icon, label, d) in [
                (Icon::ChevronsLeft, tr("Back 100 stitches"), -100),
                (Icon::ChevronLeft, tr("Back 10 stitches"), -10),
                (Icon::Minus, tr("Back 1 stitch"), -1),
                (Icon::Plus, tr("On 1 stitch"), 1),
                (Icon::ChevronRight, tr("On 10 stitches"), 10),
                (Icon::ChevronsRight, tr("On 100 stitches"), 100),
            ] {
                if crate::theme::icon_control(ui, icon, label, false, 24.0)
                    .on_hover_text(label)
                    .clicked()
                {
                    seek = Some((at + d).clamp(0, max as i64) as usize);
                }
            }
            if let Some(k) = start
                && ui
                    .small_button(tr("Thread Start"))
                    .on_hover_text(tr("Back to where this thread began"))
                    .clicked()
            {
                seek = Some(k);
            }
        });
        seek
    }

    /// The threads in sewing order, like a printer's filament slots: done,
    /// on now, to come; before sending, the ones to have ready.
    fn thread_order(
        &self,
        ui: &mut egui::Ui,
        threads: &[([u8; 3], usize)],
        progress: Option<ThreadProgress>,
    ) {
        if threads.is_empty() {
            return;
        }
        let sewing = progress.is_some();
        let ThreadProgress { current: cur, started, complete } = progress.unwrap_or_default();
        let p = pal_ui(ui);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::XS + 2.0;
            section_label(
                ui,
                if sewing {
                    tr("Threads")
                } else {
                    tr("Threads to have ready")
                },
                "",
            );
            for (k, &(c, count)) in threads.iter().enumerate() {
                let done = complete || (started && cur.is_some_and(|cur| k < cur));
                let now = sewing && cur == Some(k) && !complete;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XS + 2.0;
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    if done {
                        icons::paint(ui.painter(), r, Icon::Check, GOOD);
                    } else if now {
                        ui.painter().circle_filled(r.center(), 4.0, p.accent);
                    } else {
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", k + 1),
                            egui::FontId::proportional(11.0),
                            p.secondary,
                        );
                    }
                    crate::threads::swatch(ui, c, 14.0, false);
                    let t = self.thread(c);
                    let text = RichText::new(t.name).size(12.0);
                    ui.label(if now {
                        text.strong()
                    } else if done {
                        text.color(p.secondary)
                    } else {
                        text
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        caption(ui, n(count));
                    });
                });
            }
        });
    }

    /// The "before you sew" checklist.
    fn before_sewing(
        ui: &mut egui::Ui,
        prefs: &mut crate::settings::Prefs,
        checked: &mut [bool; 5],
        first: String,
    ) {
        let items = [
            tr("Bobbin wound and in").to_string(),
            first,
            tr("Fabric hooped smooth and tight").into(),
            tr("Hoop on the machine").into(),
            tr("Needle up").into(),
        ];
        // Open for a first stitch-out; folded by someone who knows the
        // drill, it stays folded (as every section that folds does).
        let open = prefs.fold_open("before-you-sew", true);
        if crate::theme::fold_header(ui, tr("Before you sew"), open).clicked() {
            prefs.set_fold("before-you-sew", !open);
        }
        if open {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::XS + 2.0;
                for (k, t) in items.iter().enumerate() {
                    ui.checkbox(&mut checked[k], RichText::new(t).size(12.0));
                }
            });
        }
    }

    fn details(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let Some(i) = &s.info else { return };
        Self::machine_details(ui, &mut self.prefs, |row| {
            row(tr("Model"), i.model.trim().to_string());
            row(tr("Serial"), i.serial.clone());
            row(tr("Firmware"), i.software_version.clone());
            row(
                tr("Sewing area"),
                crate::units::fmt_size(i.max_width as f64, i.max_height as f64),
            );
            if let Some((since, ever)) = s.counts {
                row(tr("Stitches sewn"), n(ever as usize));
                row(tr("Since service"), n(since as usize));
            }
        });
    }

    pub(crate) fn machine_details(
        ui: &mut egui::Ui,
        prefs: &mut crate::settings::Prefs,
        fields: impl FnOnce(&mut dyn FnMut(&str, String)),
    ) {
        let open = prefs.fold_open("machine-details", false);
        if crate::theme::fold_header(ui, tr("Machine details"), open).clicked() {
            prefs.set_fold("machine-details", !open);
        }
        if open {
            crate::theme::form(ui, "machine-details-form", |f| {
                fields(&mut |label, value| {
                    f.row(label, |ui, _| {
                        ui.label(RichText::new(value).size(12.0));
                    });
                });
            });
        }
    }

    /// The machine at the right of the status bar, there whenever the
    /// document's machine is one ZigZag sends to: its icon, and (connected)
    /// what it's doing and how far, with a small bar. Click for the Skitch
    /// window (or, for a machine on Wi-Fi, see [`Studio::wlan_chip`]). While the window's minimized this is how you
    /// follow it; a thread change, an error or the end bring the window
    /// back.
    pub fn machine_chip(&mut self, ui: &mut egui::Ui) {
        if self.rehearsal_profile().is_some() {
            return self.rehearsal_chip(ui);
        }
        // A USB stick takes a machine file even when the machine has no
        // direct cable protocol. Skitch keeps its own live controls.
        if self.direct_link() != Some("skitch") {
            if self.sends_by_window() || self.offers_connect() {
                self.wlan_chip(ui);
            }
            return;
        }
        let s = self.machine.snapshot();
        self.machine_attention(&s);
        let p = pal_ui(ui);
        let needed = matches!(
            s.status,
            Some(
                Status::WaitingForColorChange
                    | Status::Paused
                    | Status::Interrupted
                    | Status::Stopped
                    | Status::WaitingForMaskTrace
                    | Status::ReadyToSew
            )
        ) || protocol::error_help(s.error).is_some_and(|h| !h.informational);
        let open = self.said_open(ui, &s, needed);
        let lost = matches!(s.link, Link::Lost(_) | Link::NotPaired);
        let lost_shown = lost && open > 0.0;
        // (Not from what was last heard, once it's as if never connected.)
        let attention = needed && (lost_shown || !lost);
        let (ink, text, frac) = match &s.link {
            Link::Connected => {
                let frac = self.machine.ours(&s).and_then(|sent| {
                    let st = s.status?;
                    if st == Status::Complete {
                        return Some(1.0);
                    }
                    let at = s.progress?.current_stitch as f32;
                    has_progress(st).then(|| at / sent.pen.stitches.max(1) as f32)
                });
                let ink = match s.status {
                    Some(Status::Stopped) => p.error,
                    _ if attention => p.warning,
                    Some(Status::Sewing | Status::MaskTracing) => p.accent,
                    // Connected and idle, or done: green.
                    _ => GOOD,
                };
                let text = match (s.upload, s.status) {
                    (Some(f), _) => sending_percent(f),
                    (_, Some(Status::WaitingForColorChange)) => {
                        let next = self
                            .thread_index(&s)
                            .and_then(|k| self.job_threads(&s).get(k).map(|t| t.0))
                            .map(|c| self.thread(c).name)
                            .unwrap_or_default();
                        tr!("Change thread: {thread}", thread = next.trim_start_matches("Brother "))
                    }
                    (_, Some(st)) => match frac {
                        Some(f) if st != Status::Complete => {
                            format!("{} {:.0}%", tr(st.label()), f * 100.0)
                        }
                        _ => tr(st.label()).to_string(),
                    },
                    _ => tr("Connected").into(),
                };
                (ink, Some(text), frac.or(s.upload))
            }
            Link::Searching => (p.secondary, Some(tr("Connecting…").to_string()), None),
            Link::Lost(_) if lost_shown => {
                (p.error, Some(tr("Connection lost").to_string()), None)
            }
            Link::NotPaired if lost_shown => {
                (p.warning, Some(tr("Not paired").to_string()), None)
            }
            _ => (p.secondary, None, None),
        };
        // (Closed, it's in the tooltip.)
        let closed = text.clone().filter(|_| open == 0.0);
        let working = s.link == Link::Connected
            && (s.upload.is_some()
                || matches!(s.status, Some(Status::Sewing | Status::MaskTracing)));
        let rate =
            (working && s.upload.is_none()).then_some(if s.status == Some(Status::MaskTracing) {
                1.2
            } else {
                2.6
            });
        let resp = Self::session_chip(ui, SessionChip {
            label: tr("Skitch status"),
            text, ink, frac, attention, working, rate, open,
            window_open: self.machine.open,
            connected: s.link == Link::Connected,
        });
        let tip = match &s.link {
            Link::Off => tr("Skitch: not connected. Click to connect."),
            _ if self.machine.open => tr("Minimize the Skitch window"),
            Link::Lost(_) | Link::NotPaired if !lost_shown => {
                tr("Skitch: not connected. Click to connect.")
            }
            _ => tr("Show the Skitch window"),
        };
        let tip = match closed {
            Some(said) => format!("{said}\n{tip}"),
            None => tip.to_string(),
        };
        if resp.on_hover_text(tip).clicked() {
            self.toggle_machine_window();
        }
    }

    pub(crate) fn session_chip(ui: &mut egui::Ui, chip: SessionChip) -> egui::Response {
        let SessionChip { label, text, ink, frac, attention, working, rate, open, window_open, connected } = chip;
        let p = pal_ui(ui);
        let galley = text.filter(|_| open > 0.0).map(|t| {
            ui.painter()
                .layout_no_wrap(t, egui::FontId::proportional(11.5), ink)
        });
        let bar_w = if frac.is_some() { 40.0 } else { 0.0 };
        // Connected: a green dot after the icon, like the MCP chip.
        let dot_w = if connected { 8.0 } else { 0.0 };
        let w = 26.0
            + dot_w
            + galley.as_ref().map_or(0.0, |g| (g.size().x + 6.0) * open)
            + if bar_w > 0.0 { bar_w + 8.0 } else { 0.0 };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        if resp.hovered() || window_open {
            ui.painter().rect_filled(r, 5.0, p.hover);
        }
        // Waiting on you: a slow pulse behind it.
        if attention && !window_open {
            let t = ui.input(|i| i.time) as f32;
            let a = 0.10 + 0.10 * (t * 3.0).sin().abs();
            ui.painter()
                .rect_filled(r, 5.0, p.warning.gamma_multiply(a));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Working: the needle goes up and down (and the bar shimmers), so
        // it reads as running at a glance.
        let t = ui.input(|i| i.time) as f32;
        let icon_r = Rect::from_center_size(
            Pos2::new(r.left() + 13.0, r.center().y),
            Vec2::splat(crate::theme::STATUS_ICON),
        );
        paint_machine(ui.painter(), icon_r, ink, rate, t);
        if working {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        if dot_w > 0.0 {
            ui.painter()
                .circle_filled(Pos2::new(r.left() + 27.0, r.center().y), 3.0, GOOD);
        }
        let mut x = r.left() + 26.0 + dot_w;
        if let Some(g) = galley {
            let gw = g.size().x;
            let at = Pos2::new(x, r.center().y - g.size().y / 2.0);
            if open < 1.0 {
                // Closing: cut off at the edge that's coming in, and fading.
                let mut p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                p.multiply_opacity(open);
                p.galley(at, g, ink);
            } else {
                ui.painter().galley(at, g, ink);
            }
            x += gw + 8.0;
        }
        if let Some(f) = frac {
            let bar = Rect::from_min_size(Pos2::new(x, r.center().y - 2.0), Vec2::new(bar_w, 4.0));
            ui.painter().rect_filled(bar, 2.0, p.separator);
            let done = Rect::from_min_size(bar.min, Vec2::new(bar_w * f.clamp(0.0, 1.0), 4.0));
            ui.painter().rect_filled(done, 2.0, ink);
            if working && done.width() > 2.0 {
                // A soft highlight sliding along what's done.
                let u = (t * 0.8).fract();
                let cx = done.left() + done.width() * u;
                let glow = Rect::from_center_size(
                    Pos2::new(cx, done.center().y),
                    Vec2::new(8.0_f32.min(done.width()), 4.0),
                )
                .intersect(done);
                ui.painter()
                    .rect_filled(glow, 2.0, Color32::from_white_alpha(110));
            }
        }
        resp
    }

    /// How far open what the status bar says of the machine is, 1 to 0.
    /// A connected machine that's at rest is said to be for `REST_S`, and a
    /// lost connection, or a machine that isn't paired, for `LOST_S`; then
    /// it closes, to the icon of a machine that's not connected (the window
    /// still says). Anything else stays, and so does what needs you
    /// (`needed`), and a connection lost partway through a job, until
    /// there's another try at it: the machine can be sewing with nothing
    /// following it.
    fn said_open(&mut self, ui: &egui::Ui, s: &Snapshot, needed: bool) -> f32 {
        let (what, shown_for) = match &s.link {
            Link::Lost(_) if !s.status.is_some_and(crate::machine::mid_job) => {
                ((true, None), LOST_S)
            }
            // (Told apart from a lost one by a status no lost one has.)
            Link::NotPaired => ((true, Some(Status::Initial)), LOST_S),
            Link::Connected
                if !needed
                    && s.upload.is_none()
                    && matches!(s.status, None | Some(Status::Initial | Status::Idle)) =>
            {
                ((false, s.status), REST_S)
            }
            _ => {
                self.machine.said = None;
                return 1.0;
            }
        };
        let now = ui.input(|i| i.time);
        let since = match self.machine.said {
            Some((same, since)) if same == what => since,
            _ => now,
        };
        self.machine.said = Some((what, since));
        let left = shown_for - (now - since);
        if left > 0.0 {
            // (Nothing else need draw a frame when it's time.)
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left));
            return 1.0;
        }
        let closing = (-left / CLOSE_S).min(1.0) as f32;
        if closing < 1.0 {
            ui.ctx().request_repaint();
        }
        1.0 - egui::emath::easing::cubic_out(closing)
    }

    /// Bring the window back when the machine starts needing you.
    fn machine_attention(&mut self, s: &Snapshot) {
        let st = s.status;
        let before = self.machine.last_status;
        self.machine.last_status = st;
        if before == st || !self.machine.auto_show || self.machine.open {
            return;
        }
        if self.machine.ours(s).is_some()
            && matches!(
                st,
                Some(
                    Status::WaitingForColorChange
                        | Status::Interrupted
                        | Status::Stopped
                        | Status::Complete
                )
            )
        {
            self.machine.open = true;
        }
    }

    /// The sent design and how many of its stitches are sewn, when the
    /// canvas should show the machine's progress.
    pub fn sewing_view(&self) -> Option<(crate::machine::Sent, usize)> {
        // Minimized, the canvas is yours to work on.
        if !self.machine.follow || !self.machine.open {
            return None;
        }
        let s = self.machine.snapshot();
        let sent = self.machine.ours(&s)?;
        let st = s.status?;
        if s.link != Link::Connected || !has_progress(st) {
            return None;
        }
        let at = self.machine.picking.unwrap_or(self.at_stitch(&s));
        Some((sent.clone(), sewn_of(sent, at)))
    }
}

/// Design stitches sewn once the machine is at record `k`.
fn sewn_of(sent: &crate::machine::Sent, k: usize) -> usize {
    if k >= sent.pen.stitches {
        return sent.design.stitch_count();
    }
    if k == 0 {
        return 0;
    }
    sent.pen
        .design_at
        .get(k.min(sent.pen.design_at.len()) - 1)
        .copied()
        .unwrap_or(0) as usize
}

/// The steps, small: done ones quiet, this one marked, the rest faint.
fn stepper(ui: &mut egui::Ui, row: Rect, at: Step, steps: &[Step]) -> Rect {
    let p = pal_ui(ui);
    let here = steps.iter().position(|s| *s == at).unwrap_or(0);
    let font = egui::FontId::proportional(11.0);
    let galleys: Vec<_> = steps
        .iter()
        .enumerate()
        .map(|(k, step)| {
            let c = match k.cmp(&here) {
                std::cmp::Ordering::Less => p.secondary,
                std::cmp::Ordering::Equal => p.text,
                std::cmp::Ordering::Greater => p.tertiary,
            };
            ui.painter()
                .layout_no_wrap(step_label(*step).to_string(), font.clone(), c)
        })
        .collect();
    const GAP: f32 = 18.0;
    const DOT: f32 = 10.0;
    let w: f32 =
        galleys.iter().map(|g| g.size().x).sum::<f32>() + GAP * (steps.len() - 1) as f32 + DOT;
    let r = Rect::from_center_size(row.right_center() - Vec2::X * (w / 2.), Vec2::new(w, 16.));
    let resp = ui.interact(r, ui.scope_id().with("session-steps"), Sense::hover());
    resp.widget_info(|| {
        let labels = steps.iter().map(|s| step_label(*s)).collect::<Vec<_>>();
        egui::WidgetInfo::labeled(egui::Role::Label, true, labels.join(" · "))
    });
    let mut x = r.left();
    for (k, g) in galleys.into_iter().enumerate() {
        let y = r.center().y;
        if k == here {
            ui.painter()
                .circle_filled(Pos2::new(x + 3.0, y), 3.0, p.accent);
            x += DOT;
        }
        let gw = g.size().x;
        ui.painter()
            .galley(Pos2::new(x, y - g.size().y / 2.0), g, p.text);
        x += gw;
        if k + 1 < steps.len() {
            ui.painter().hline(
                (x + 5.0)..=(x + GAP - 5.0),
                y,
                Stroke::new(1.0, if k < here { p.secondary } else { p.separator }),
            );
            x += GAP;
        }
    }
    r
}

fn home_card(ui: &mut egui::Ui) {
    let help = protocol::error_help(0x72).expect("homing help");
    card(ui, None, |ui| {
        title(ui, tr("Home the machine"));
        numbered(ui, &help.steps.iter().map(|s| tr(s)).collect::<Vec<_>>());
    });
}

fn error_card(ui: &mut egui::Ui, code: u8, help: &protocol::ErrorHelp) {
    let p = pal_ui(ui);
    card(ui, Some(p.error), |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, p.error);
            title(ui, tr(help.title));
        });
        caption(
            ui,
            tr!(
                "{description} (error {code})",
                description = tr(help.description),
                code = format!("0x{code:02X}")
            ),
        );
        numbered(ui, &help.steps.iter().map(|s| tr(s)).collect::<Vec<_>>());
    });
}

/// The machine's icon in `r`. With a `rate` (times a second) its needle
/// goes up and down, from under the arm to (almost) the bed and back: the
/// machine at work, or being reached. (The caller keeps repainting.)
pub(crate) fn paint_machine(
    painter: &egui::Painter,
    r: Rect,
    ink: Color32,
    rate: Option<f32>,
    t: f32,
) {
    let Some(rate) = rate else {
        icons::paint(painter, r, Icon::Machine, ink);
        return;
    };
    icons::paint(painter, r, Icon::MachineFrame, ink);
    let dip = 0.5 + 0.5 * (t * rate * std::f32::consts::TAU).sin();
    let at = |y: f32| r.left_top() + Vec2::new(0.18, y) * r.width();
    painter.line_segment(
        [at(0.5), at(0.58 + 0.26 * dip)],
        Stroke::new(
            icons::line_width(r.width(), painter.pixels_per_point()),
            ink,
        ),
    );
}

/// The machine's icon in `r` in `base`, with a stretch of its outline in
/// `ink` going round and round it: the machine being looked for. (The
/// caller keeps repainting.)
pub(crate) fn paint_machine_trace(
    painter: &egui::Painter,
    r: Rect,
    base: Color32,
    ink: Color32,
    t: f32,
) {
    icons::paint(painter, r, Icon::Machine, base);
    // The outline of the arm, pillar and bed, as `Icon::Machine` draws it.
    const OUTLINE: [(f32, f32); 9] = [
        (0.1, 0.2),
        (0.88, 0.2),
        (0.88, 0.78),
        (0.66, 0.78),
        (0.66, 0.4),
        (0.26, 0.4),
        (0.26, 0.5),
        (0.1, 0.5),
        (0.1, 0.2),
    ];
    let side = r.width().min(r.height());
    let o = r.center() - Vec2::splat(side / 2.0);
    let pts: Vec<Pos2> = OUTLINE
        .iter()
        .map(|&(x, y)| o + Vec2::new(x, y) * side)
        .collect();
    let lens: Vec<f32> = pts.windows(2).map(|w| (w[1] - w[0]).length()).collect();
    let total: f32 = lens.iter().sum();
    // A third of the way round, a lap every 1.6 s.
    let start = (t / 1.6).fract() * total;
    let run = total / 3.0;
    // The point `d` along the outline (wrapping round).
    let at = |d: f32| {
        let mut d = d.rem_euclid(total);
        for (k, &l) in lens.iter().enumerate() {
            if d <= l {
                return pts[k] + (pts[k + 1] - pts[k]) * (d / l.max(1e-6));
            }
            d -= l;
        }
        pts[pts.len() - 1]
    };
    // From the start, by each corner it passes (this lap or the next),
    // to the end.
    let mut line = vec![at(start)];
    for lap in [0.0, total] {
        let mut d = 0.0;
        for (k, &l) in lens.iter().enumerate() {
            d += l;
            let c = d + lap;
            if c > start && c < start + run {
                line.push(pts[k + 1]);
            }
        }
    }
    line.push(at(start + run));
    painter.add(egui::Shape::line(
        line,
        Stroke::new(icons::line_width(side, painter.pixels_per_point()), ink),
    ));
}

/// Brother's how-to videos for the Skitch.
const HOW_TO: &str =
    "https://sewingcraft.brother.eu/en/inspiration-and-events/video-gallery/sewing-videos/pp1";

/// Open a web page in the browser.
pub(crate) fn open_url(url: &str) {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(cmd).arg(url).spawn();
}

/// The Mac's Bluetooth privacy settings, where ZigZag is allowed (or
/// not) to use Bluetooth. (A BLE machine like the Skitch never shows in the
/// Bluetooth device list; it pairs when an app connects to it.)
fn open_bluetooth_settings() {
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth")
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use zigzag::machine::sim::{Sim, SimConfig};

    /// A lost connection is said in the status bar for a while, then the
    /// machine's as any that isn't connected; but not partway through a
    /// job, and afresh each time.
    /// A Skitch's model is Brother's product code, which over an error
    /// card was taken for an error code.
    #[test]
    fn a_product_code_is_not_the_machines_name() {
        assert_eq!(machine_name("888R0050201"), "Skitch");
        assert_eq!(machine_name("  "), "Skitch");
        assert_eq!(machine_name("PP1 (sim)  "), "PP1 (sim)");
    }

    #[test]
    fn a_lost_connection_is_said_for_a_while() {
        let (mut h, _sim) = studio(SimConfig::default());
        let width = |h: &Harness<'_, Studio>| h.get_by_label("Skitch status").rect().width();
        let set = |h: &mut Harness<'_, Studio>, link: Link, status: Option<Status>| {
            {
                let mut s = h.state().machine.shared.lock().unwrap();
                s.link = link;
                s.status = status;
            }
            h.run_steps(2);
        };
        // (A quarter of a second a step.)
        let wait = |h: &mut Harness<'_, Studio>, s: f64| h.run_steps((s * 4.0) as usize);
        let lost = || Link::Lost("gone".into());
        let icon = width(&h);
        for _ in 0..2 {
            set(&mut h, lost(), Some(Status::Idle));
            assert!(width(&h) > icon + 40.0, "it's said");
            wait(&mut h, LOST_S - 5.0);
            assert!(width(&h) > icon + 40.0, "for a while");
            wait(&mut h, 10.0);
            assert_eq!(width(&h), icon, "then it's just the icon");
            // The window still has it, to reconnect.
            assert!(matches!(h.state().machine.snapshot().link, Link::Lost(_)));
            set(&mut h, Link::Connected, Some(Status::Idle));
        }
        // Not paired: the same, whatever was last heard of the machine.
        for st in [None, Some(Status::Sewing)] {
            set(&mut h, Link::NotPaired, st);
            assert!(width(&h) > icon + 40.0, "it's said");
            wait(&mut h, LOST_S - 5.0);
            assert!(width(&h) > icon + 40.0, "for a while");
            wait(&mut h, 10.0);
            assert_eq!(width(&h), icon, "then it's just the icon");
            set(&mut h, Link::Off, None);
        }
        for st in [Status::Sewing, Status::WaitingForColorChange, Status::MaskTracing] {
            set(&mut h, lost(), Some(st));
            wait(&mut h, LOST_S + 10.0);
            assert!(width(&h) > icon + 40.0, "{st:?}: it may be sewing still");
            set(&mut h, Link::Off, None);
            assert_eq!(width(&h), icon);
        }
    }

    /// A machine at rest says so for a while, then closes to its icon and
    /// dot, narrower bit by bit; afresh when it's in another state. What's
    /// going on, or needs you, stays.
    #[test]
    fn a_machine_at_rest_says_so_for_a_while() {
        let (mut h, _sim) = studio(SimConfig::default());
        let width = |h: &Harness<'_, Studio>| h.get_by_label("Skitch status").rect().width();
        let set = |h: &mut Harness<'_, Studio>, status: Option<Status>, error: u8| {
            {
                let mut s = h.state().machine.shared.lock().unwrap();
                s.link = Link::Connected;
                s.status = status;
                s.error = error;
            }
            h.run_steps(2);
        };
        let wait = |h: &mut Harness<'_, Studio>, s: f64| h.run_steps((s * 4.0) as usize);
        let none = protocol::NO_ERROR;
        // (With the dot that says it's connected.)
        let icon = width(&h) + 8.0;
        for st in [Some(Status::Initial), Some(Status::Idle), None, Some(Status::Initial)] {
            set(&mut h, st, none);
            let said = width(&h);
            assert!(said > icon + 20.0, "{st:?}: it's said");
            wait(&mut h, REST_S - 2.0);
            assert_eq!(width(&h), said, "{st:?}: for a while");
            wait(&mut h, 4.0);
            assert_eq!(width(&h), icon, "{st:?}: then it's just the icon");
        }
        // Partway closed.
        set(&mut h, Some(Status::Idle), none);
        let said = width(&h);
        let now = h.ctx.input(|i| i.time);
        h.state_mut().machine.said.as_mut().unwrap().1 = now - REST_S + 0.15;
        h.run_steps(1);
        let closing = width(&h);
        assert!(closing > icon && closing < said, "{icon} < {closing} < {said}");
        for st in [
            Status::Sewing,
            Status::Paused,
            Status::ReadyToSew,
            Status::WaitingForColorChange,
            Status::Complete,
        ] {
            set(&mut h, Some(st), none);
            wait(&mut h, REST_S + 5.0);
            assert!(width(&h) > icon + 20.0, "{st:?}: stays");
        }
        // (At rest, but for a fault.)
        set(&mut h, Some(Status::Idle), 0x00);
        wait(&mut h, REST_S + 5.0);
        assert!(width(&h) > icon + 20.0, "a fault stays");
    }

    #[test]
    fn session_steps_and_send_options_follow_the_connection() {
        use Step::*;
        let snapshot = Snapshot::default();
        assert_eq!(Session::Skitch(&snapshot).steps(), [Connect, Home, Send, Trace, Sew, Done]);
        assert_eq!(Session::Simulation("test").steps(), [Connect, Send, Trace, Sew, Done]);
        assert_eq!(Session::Wifi("test").steps(), [Connect, Send, Done]);

        let mut centered = false;
        let mut h = Harness::builder().with_size(Vec2::new(380., 360.)).build_ui(|ui| {
            Studio::send_form(ui, false, None, &mut centered, None);
        });
        h.run_steps(2);
        assert!(h.query_by_label("Trace the outline first").is_none());
        assert!(h.query_by_label("As Placed").is_some());
        assert!(h.query_by_label("Send Design").is_some());
        h.get_by_label("Centered").click();
        h.run_steps(2);
        drop(h);
        assert!(centered);
    }

    fn studio(sim: SimConfig) -> (Harness<'static, Studio>, Sim) {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(egui::Vec2::new(1400.0, 1300.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        let sim = Sim::new(sim);
        h.state_mut().machine.sim = Some(sim.clone());
        // (The document's machine: with none chosen there's no Send.)
        h.state_mut().choose_machine(Some("brother-skitch"));
        h.run_steps(3);
        (h, sim)
    }

    #[test]
    fn title_buttons_line_up_and_steps_end_on_the_right_for_each_connection() {
        let (mut h, _) = studio(fast());
        h.state_mut().machine.open = true;
        for (machine, menu, steps) in [
            ("brother-skitch", "Skitch Menu", "Connect · Home · Send · Trial · Sew · Done"),
            ("necchi-nch05ax", "More", "Connect · Send · Done"),
        ] {
            if machine != "brother-skitch" {
                h.state_mut().choose_machine(Some(machine));
                h.run_steps(3);
                h.state_mut().send_action();
            }
            h.run_steps(6);
            let a = h.get_by_label(menu).rect().center();
            let b = h.get_by_label("Minimize").rect().center();
            let c = h.get_by_label("Close window").rect().center();
            assert!((a.y - c.y).abs() <= 0.6 && (b.y - c.y).abs() <= 0.6,
                "{machine} {a:?} {b:?} {c:?}");
            assert!(((b.x - a.x) - (c.x - b.x)).abs() <= 1.);
            let track = h.get_by_label(steps).rect();
            let title = h.get_by_label(if machine == "brother-skitch" {
                "Skitch"
            } else {
                "Necchi Logica NCH05AX"
            }).rect();
            assert!((0.0..=18.).contains(&(title.right() - track.right())),
                "{machine} {track:?} {title:?}");
            h.get_by_label("Minimize").click();
            h.run_steps(4);
            assert!(!h.state().machine.open && !h.state().rehearsal.open);
        }
    }

    fn fast() -> SimConfig {
        SimConfig {
            stitches_per_s: 2500.0,
            person_s: 0.15,
            needs_homing: true,
        }
    }

    /// Run frames until `f` holds of the machine.
    fn until(h: &mut Harness<'_, Studio>, what: &str, f: impl Fn(&Snapshot) -> bool) {
        for _ in 0..1500 {
            h.run_steps(1);
            if f(&h.state().machine.snapshot()) {
                h.run_steps(2);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        panic!("never got to: {what} ({:?})", h.state().machine.snapshot());
    }

    fn status(st: Status) -> impl Fn(&Snapshot) -> bool {
        move |s| s.status == Some(st)
    }

    #[test]
    fn the_window_walks_through_a_whole_job_with_the_threads_to_use() {
        let (mut h, _sim) = studio(fast());
        h.state_mut().send_action();
        h.run_steps(2);
        assert!(h.state().machine.open, "Send opens the Skitch window");
        if cfg!(feature = "ble") {
            // (With Bluetooth built in the window offers no simulator; it
            // connects to the one set up here.)
            assert!(h.query_by_label("Use a Simulated Machine").is_none());
            let ctx = h.ctx.clone();
            h.state_mut().machine.connect(true, &ctx);
        } else {
            h.get_by_label("Use a Simulated Machine").click();
        }
        until(&mut h, "connected", |s| s.link == Link::Connected);
        // A machine just turned on wants homing first.
        until(&mut h, "homing", status(Status::Initial));
        assert!(h.query_by_label("Home the machine").is_some());
        until(&mut h, "homed", status(Status::Idle));
        // What to have ready, before sending.
        assert!(h.query_by_label("Threads to have ready").is_some());
        // The checklist for a first stitch-out is open until it's closed,
        // and then stays closed (it's kept with the settings).
        assert!(h.state().prefs.fold_open("before-you-sew", true));
        assert!(h.query_by_label("Bobbin wound and in").is_some());
        h.get_by_label("Before you sew").click();
        h.run_steps(8);
        assert!(h.query_by_label("Bobbin wound and in").is_none());
        assert!(!h.state().prefs.fold_open("before-you-sew", true));
        assert!(h.query_by_label("Before you sew").is_some());
        h.get_by_label("Send Design").click();
        // Sent, then the outline traced (after Accept on the machine).
        until(&mut h, "sent", |s| s.uuid.is_some() && s.upload.is_none());
        until(&mut h, "traced", status(Status::MaskTraceComplete));
        // Which thread to put on first.
        assert!(h.query_by_label("Put on the first thread").is_some());
        assert!(h.query_all_by_label("Brother Ultramarine (406)").count() > 0);
        h.get_by_label("Start").click();
        until(&mut h, "start on the machine", status(Status::ReadyToSew));
        assert!(h.query_by_label("Press Start on the machine").is_some());
        // A new thread's end is held while it starts, as Brother's manual has it.
        assert!(h.query_by_label_contains("Hold the thread's end lightly").is_some());
        until(&mut h, "sewing", status(Status::Sewing));
        // Pause is the machine's own button.
        assert!(h.query_by_label("Pause").is_some());
        // The thread change: which one to put on.
        until(
            &mut h,
            "thread change",
            status(Status::WaitingForColorChange),
        );
        assert!(h.query_by_label("Change the thread").is_some());
        assert!(h.query_by_label_contains("Hold the thread's end lightly").is_some());
        assert!(h.query_by_label("Thread 2 of 3").is_some(), "the badge: one block a thread");
        assert!(h.query_all_by_label("Brother Pumpkin (126)").count() > 0);
        // The canvas shows what's sewn: the first thread, all of it.
        let (sent, sewn) = h.state().sewing_view().expect("following the machine");
        let first: usize = sent.design.blocks[0].runs.iter().map(|r| r.pts.len()).sum();
        assert!(sewn >= first - 2 && sewn <= first, "{sewn} vs {first}");
        assert!(
            h.query_by_label("Skitch status").is_some(),
            "the status bar chip"
        );
        assert!(h.query_by_label("Stitch timeline").is_some());
        until(&mut h, "finished", status(Status::Complete));
        assert!(h.query_by_label("Finished").is_some());
        assert_eq!(
            h.state().sewing_view().map(|v| v.1),
            Some(
                h.state()
                    .machine
                    .sent
                    .as_ref()
                    .unwrap()
                    .design
                    .stitch_count()
            )
        );
    }

    #[test]
    fn a_thread_break_goes_back_over_the_gap_and_says_what_to_do() {
        let (mut h, sim) = studio(SimConfig {
            stitches_per_s: 150.0,
            person_s: 0.05,
            needs_homing: false,
        });
        let ctx = h.ctx.clone();
        h.state_mut().machine.open = true;
        h.state_mut().machine.connect(true, &ctx);
        until(&mut h, "connected", |s| {
            s.link == Link::Connected && s.status.is_some()
        });
        h.state_mut().send_design(&ctx);
        until(&mut h, "sent", |s| s.uuid.is_some() && s.upload.is_none());
        until(&mut h, "traced", status(Status::MaskTraceComplete));
        h.state_mut().machine.ask(crate::machine::Cmd::Sew, &ctx);
        until(&mut h, "sewing", |s| {
            s.status == Some(Status::Sewing) && s.progress.is_some_and(|p| p.current_stitch > 60)
        });
        sim.fail(0x60);
        until(&mut h, "rolled back", |s| s.rolled_back == Some((0x60, 6)));
        assert!(h.query_by_label("Upper thread").is_some());
        assert!(h.query_by_label("Rethread the top thread.").is_some());
        assert!(
            h.query_by_label("Moved back 6 stitches (upper thread).")
                .is_some()
        );
        // The needle went back six.
        let at = h
            .state()
            .machine
            .snapshot()
            .progress
            .unwrap()
            .current_stitch as usize;
        assert_eq!(at, sim.stitch());
        // Fixed on the machine: sew on.
        // Dragging along the timeline moves the needle.
        let bar = h.get_by_label("Stitch timeline").rect();
        let to = bar.left() + bar.width() * 0.05;
        let at = egui::pos2(to, bar.center().y);
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        until(&mut h, "needle moved", |_| sim.stitch() < 200);
        sim.clear_error();
        h.get_by_label("Resume").click();
        until(&mut h, "sewing again", status(Status::Sewing));
    }

    #[test]
    fn paused_with_the_machines_own_button_the_needle_can_go_back() {
        let (mut h, sim) = studio(SimConfig {
            stitches_per_s: 150.0,
            person_s: 0.05,
            needs_homing: false,
        });
        let ctx = h.ctx.clone();
        h.state_mut().machine.open = true;
        h.state_mut().machine.connect(true, &ctx);
        until(&mut h, "connected", |s| {
            s.link == Link::Connected && s.status.is_some()
        });
        h.state_mut().send_design(&ctx);
        until(&mut h, "sent", |s| s.uuid.is_some() && s.upload.is_none());
        until(&mut h, "traced", status(Status::MaskTraceComplete));
        h.state_mut().machine.ask(crate::machine::Cmd::Sew, &ctx);
        until(&mut h, "sewing", |s| {
            s.status == Some(Status::Sewing) && s.progress.is_some_and(|p| p.current_stitch > 60)
        });
        // Nothing to move the needle with while it sews.
        assert!(h.query_by_label("Back 10 stitches").is_none());
        // Start/Stop on the machine: a Skitch says it's ready to sew, not
        // paused, part-way through the design.
        sim.press_start_stop();
        let at = sim.stitch();
        until(&mut h, "stopped where it was", |s| {
            s.status == Some(Status::ReadyToSew)
                && s.progress.is_some_and(|p| p.current_stitch as usize == at)
        });
        assert!(h.query_by_label("Press Start on the machine").is_some());
        // Part-way through there's no loose end to hold.
        assert!(h.query_by_label_contains("Hold the thread's end lightly").is_none());
        h.get_by_label("Back 10 stitches").click();
        until(&mut h, "needle back ten", |_| sim.stitch() == at - 10);
        // The bar moves it too.
        let bar = h.get_by_label("Stitch timeline").rect();
        let to = egui::pos2(bar.left() + bar.width() * 0.01, bar.center().y);
        h.hover_at(to);
        h.run_steps(1);
        h.drag_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(3);
        until(&mut h, "needle moved along the bar", |_| sim.stitch() < 60);
        // Start on the machine again: it sews on from there.
        sim.press_start_stop();
        until(&mut h, "sewing again", status(Status::Sewing));
    }

    #[test]
    fn an_unpaired_machine_gets_pairing_steps() {
        let (mut h, _) = studio(fast());
        h.state_mut().machine.open = true;
        h.state().machine.shared.lock().unwrap().link = Link::NotPaired;
        h.run_steps(2);
        assert!(
            h.query_by_label("Pair the Skitch with this computer")
                .is_some()
        );
        assert!(h.query_by_label("Try Again").is_some());
        h.state().machine.shared.lock().unwrap().link = Link::NotFound;
        h.run_steps(2);
        assert!(h.query_by_label("No Skitch found").is_some());
    }

    #[test]
    fn a_triangle_can_fit_as_placed_but_not_centered() {
        use zigzag::hoop::{Hoop, HoopShape};
        let mut s = Studio::with_file(None, None);
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="-50 -50 100 100" data-zigzag-hoop-origin="0 0">
            <path id="triangle_manual" d="M0 45L-39 -22.5L39 -22.5Z" fill="none" stroke="red"/></svg>"#;
        s.ed.doc = zigzag::document::Document::from_svg(svg, "triangle", None).unwrap();
        s.ed.doc.settings.set_hoop(Hoop::new(100., 100., HoopShape::Round), None);
        s.replan();
        let hoop = s.ed.doc.settings.hoop();
        let pts = s.ed.design.reach_in(&hoop);
        assert!(hoop.room_over(&pts) > 4.9 && !hoop.holds(&pts, 0.0, false));
        let machine = s.machine.snapshot();
        s.machine.centered = false;
        assert_eq!(s.send_problem(&machine), None);
        s.machine.centered = true;
        assert_eq!(s.send_problem(&machine).as_deref(), Some("Too big for the hoop."));
    }

    #[test]
    fn placement_issues_block_sending_until_the_design_fits() {
        let (mut h, _) = studio(fast());
        let ctx = h.ctx.clone();
        let s = h.state_mut();
        let machine = s.machine.snapshot();
        let b = s.design_bounds();
        s.ed.doc.settings.hoop = (b.width() / 10.0 + 2.0, b.height() / 10.0 + 2.0);
        let all = (0..s.ed.doc.shapes.len()).collect::<Vec<_>>();
        s.structural(|d| {
            d.transform(
                &all,
                zigzag::geom::translation(zigzag::geom::P::new(50.0, 0.0)),
            )
        })
        .unwrap();
        s.plan_now();
        s.machine.centered = false;
        assert!(s.send_problem(&machine).unwrap().contains("outside"));
        assert!(s.try_send_design(&ctx).unwrap_err().contains("outside"));
        s.machine.centered = true;
        assert!(s.send_problem(&machine).is_none());
        s.ed.doc.settings.hoop = (10.0, 10.0);
        s.replan();
        s.ed.issues.clear();
        assert!(s.send_problem(&machine).unwrap().contains("Too big"));
        // A plan still being made is no reason not to send (sending waits
        // for it), so the card doesn't show an error after every edit.
        s.ed.doc.settings.hoop = (b.width() / 10.0 + 2.0, b.height() / 10.0 + 2.0);
        s.replan();
        s.ed.planner.pending = true;
        assert_eq!(s.send_problem(&machine), None);
        s.ed.planner.pending = false;
        s.ed.planner.failed = true;
        assert!(s.send_problem(&machine).unwrap().contains("Couldn't update"));
        assert!(s.try_send_design(&ctx).unwrap_err().contains("Couldn't update"));
    }

    #[test]
    fn agents_can_send_and_follow_the_machine() {
        let (mut h, _) = studio(SimConfig {
            needs_homing: false,
            ..fast()
        });
        let r = h
            .state_mut()
            .run_tool("send_to_skitch", &serde_json::json!({}));
        assert!(r.is_error, "not connected yet");
        let ctx = h.ctx.clone();
        h.state_mut().machine.connect(true, &ctx);
        until(&mut h, "connected", |s| {
            s.link == Link::Connected && s.status.is_some()
        });
        let hoop = h.state().hoop_dims();
        h.state_mut().ed.doc.settings.hoop = (1.0, 1.0);
        let refused = h.state_mut().run_tool("send_to_skitch", &serde_json::json!({}));
        assert!(refused.is_error);
        assert!(h.state().machine.snapshot().upload.is_none());
        h.state_mut().ed.doc.settings.hoop = hoop;
        let r = h
            .state_mut()
            .run_tool("send_to_skitch", &serde_json::json!({}));
        assert!(!r.is_error);
        until(&mut h, "sent", |s| s.uuid.is_some() && s.upload.is_none());
        let v = h.state().machine_json();
        assert_eq!(v["connection"], "connected");
        assert_eq!(v["has_our_design"], true);
        assert_eq!(v["step"], "Trial", "the trial run next");
        assert_eq!(v["progress"]["threads"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn minimized_it_carries_on_and_comes_back_for_a_thread_change() {
        let (mut h, _) = studio(SimConfig {
            stitches_per_s: 1500.0,
            needs_homing: false,
            ..fast()
        });
        // The machine's icon is in the status bar for a machine ZigZag
        // sends to; it opens the window.
        h.get_by_label("Skitch status").click();
        h.run_steps(2);
        assert!(h.state().machine.open);
        let ctx = h.ctx.clone();
        h.state_mut().machine.connect(true, &ctx);
        until(&mut h, "connected", |s| {
            s.link == Link::Connected && s.status.is_some()
        });
        h.state_mut().send_design(&ctx);
        until(&mut h, "traced", status(Status::MaskTraceComplete));
        h.get_by_label("Start").click();
        until(&mut h, "sewing", status(Status::Sewing));
        // Minimize: the canvas is the design again, to work on.
        assert!(h.state().sewing_view().is_some());
        h.get_by_label("Minimize").click();
        h.run_steps(2);
        assert!(!h.state().machine.open);
        assert!(h.state().sewing_view().is_none());
        // It needs a new thread: back it comes.
        until(
            &mut h,
            "thread change",
            status(Status::WaitingForColorChange),
        );
        h.run_steps(2);
        assert!(h.state().machine.open, "shown again for the thread change");
        assert!(h.query_by_label("Change the thread").is_some());
    }

    #[test]
    fn it_sews_where_the_design_sits_in_the_hoop_or_centered() {
        let (mut h, sim) = studio(SimConfig {
            needs_homing: false,
            ..fast()
        });
        let ctx = h.ctx.clone();
        h.state_mut().machine.open = true;
        h.state_mut().machine.trace_first = false;
        h.state_mut().machine.connect(true, &ctx);
        until(&mut h, "connected", |s| {
            s.link == Link::Connected && s.status.is_some()
        });
        // Off to the right of the hoop's middle.
        for b in &mut h.state_mut().ed.design.blocks {
            for r in &mut b.runs {
                for p in &mut r.pts {
                    p.x += 200.0;
                }
            }
        }
        let pen = zigzag::formats::pen::encode(&h.state().ed.design);
        let (l, t, r, b) = pen.bounds;
        let mid = (((l + r) / 2) as i16, ((t + b) / 2) as i16);
        // As placed: no move, its center where it is.
        h.state_mut().send_design(&ctx);
        until(&mut h, "sent", |s| s.uuid.is_some() && s.upload.is_none());
        let ((mx, my), c) = sim.layout_move().unwrap();
        assert_eq!((mx, my), (0, 0));
        assert!((c.0 - mid.0).abs() <= 1 && (c.1 - mid.1).abs() <= 1);
        // Centered: moved to the middle.
        h.state_mut().machine.centered = true;
        h.state_mut().send_design(&ctx);
        until(&mut h, "sent again", |s| {
            s.upload.is_none() && sim.layout_move().is_some_and(|m| m.1 == (0, 0))
        });
        let ((mx, my), _) = sim.layout_move().unwrap();
        assert!((mx + mid.0).abs() <= 1 && (my + mid.1).abs() <= 1);
        // No trial run asked for: still idle, Trial Run offered.
        assert_eq!(h.state().machine.snapshot().status, Some(Status::Idle));
    }

    #[test]
    fn settings_reads_mark_the_bytes_that_changed() {
        let (mut h, sim) = studio(SimConfig {
            needs_homing: false,
            ..fast()
        });
        let ctx = h.ctx.clone();
        h.state_mut().machine.open = true;
        h.state_mut().machine.connect(true, &ctx);
        until(&mut h, "connected", |s| {
            s.link == Link::Connected && s.status.is_some()
        });
        h.state_mut()
            .machine
            .ask(Cmd::ReadSettings("before".into()), &ctx);
        until(&mut h, "read", |s| s.settings.len() == 1);
        sim.set_setting(2, 0x06);
        h.state_mut()
            .machine
            .ask(Cmd::ReadSettings("tension +1".into()), &ctx);
        until(&mut h, "read again", |s| s.settings.len() == 2);
        let s = h.state().machine.snapshot();
        assert_eq!(
            zigzag::machine::capture::changed(&s.settings[0].1, &s.settings[1].1),
            vec![2]
        );
        // (Not in the window: it's for working out what the bytes mean,
        // not for sewing.)
        assert!(h.query_by_label("Settings bytes").is_none());
    }
}
