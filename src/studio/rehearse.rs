//! MyPatterns machine window. It shares the Skitch presentation, never its
//! transport, unit assumptions, homing sequence or hardware commands.
mod encode;
mod live;

use crate::{
    app::Studio,
    machines::hoop_name,
    sew::{
        self, Controls, Playback, Preview, Session, Step, Thread, card, n, primary, section_label,
        title,
    },
    theme::{caption, pal_ui},
};
use anyhow::{Result, ensure};
use eframe::egui;
use zigzag::{
    design::Design,
    geom::Bounds,
    i18n::tr,
    machine::{
        mypatterns::{self, Upload},
        profile::Profile,
    },
    tr,
};

fn notice() -> &'static str {
    tr("Simulation only. Nothing is sent to your machine.")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Sending,
    Ready,
    Trial,
    Sewing,
    Paused,
    Change,
    Done,
}

struct Job {
    design: Design,
    threads: Vec<Thread>,
    ends: Vec<usize>,
    bounds: Bounds,
    hoop: (f64, f64),
    cloth: [u8; 3],
    upload: Option<Upload>,
    bytes: usize,
    phase: Phase,
    at: usize,
    fraction: f32,
    trace_first: bool,
    traced: bool,
}

impl Job {
    fn monitoring(&self) -> bool {
        matches!(
            self.phase,
            Phase::Sewing | Phase::Paused | Phase::Change | Phase::Done
        )
    }
    fn total(&self) -> usize {
        *self.ends.last().unwrap()
    }
    fn thread(&self) -> usize {
        self.ends
            .partition_point(|&end| end <= self.at)
            .min(self.ends.len() - 1)
    }
    fn seek(&mut self, to: usize) {
        self.at = to.min(self.total() - 1);
        self.fraction = 0.;
        self.phase = Phase::Paused;
    }
    fn tick(&mut self, dt: f32, speed: f32) -> Result<()> {
        match self.phase {
            Phase::Sending => {
                let upload = self.upload.as_mut().unwrap();
                // Bound the work on each UI frame, even on a large design.
                for _ in 0..self.bytes.div_ceil(256 * 36) {
                    if let Some(bytes) = upload.advance()? {
                        encode::verify(bytes, &self.design)?;
                        self.upload = None;
                        self.phase = if self.trace_first {
                            Phase::Trial
                        } else {
                            Phase::Ready
                        };
                        break;
                    }
                }
            }
            Phase::Trial => {
                self.fraction += dt / 3.;
                if self.fraction >= 1. {
                    self.traced = true;
                    self.phase = Phase::Ready;
                    self.fraction = 0.;
                }
            }
            Phase::Sewing => {
                let end = self.ends[self.thread()];
                self.fraction += dt * speed;
                self.at = (self.at + self.fraction as usize).min(end);
                self.fraction = self.fraction.fract();
                if self.at == end {
                    self.fraction = 0.;
                    self.phase = if end == self.total() {
                        Phase::Done
                    } else {
                        Phase::Change
                    };
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Rehearsal {
    pub(crate) open: bool,
    hardware: live::Hardware,
    machine: String,
    connected: bool,
    centered: bool,
    whole_hoop: bool,
    picking: Option<usize>,
    trace_first: bool,
    pub(crate) checked: [bool; 5],
    job: Option<Job>,
    error: Option<String>,
    speed: usize,
    generation: u64,
}

impl Rehearsal {
    pub(crate) fn session_status(&self) -> (&'static str, Step, bool) {
        (self.status(), self.step(), self.hardware.busy())
    }

    pub(crate) fn thread_progress(&self) -> Option<sew::ThreadProgress> {
        let job = self.job.as_ref()?;
        (job.phase == Phase::Ready || job.monitoring()).then(|| sew::ThreadProgress {
            current: Some(job.thread()),
            started: job.at > 0,
            complete: job.phase == Phase::Done,
        })
    }

    pub(crate) fn show_checklist(&self) -> bool {
        if self.hardware.active {
            return self.hardware.show_checklist();
        }
        self.connected
            && self
                .job
                .as_ref()
                .is_none_or(|j| matches!(j.phase, Phase::Ready | Phase::Trial))
    }

    pub(crate) fn needs_attention(&self) -> bool {
        self.hardware.failed()
            || self.error.is_some()
            || self
                .job
                .as_ref()
                .is_some_and(|j| matches!(j.phase, Phase::Change | Phase::Paused))
    }

    pub(crate) fn has_job(&self) -> bool {
        self.job.is_some()
    }
    fn status(&self) -> &'static str {
        if self.hardware.active {
            return self.hardware.status();
        }
        match self.job.as_ref().map(|j| j.phase) {
            None if !self.connected => tr("Not connected"),
            None => tr("Connected"),
            Some(Phase::Sending) => tr("Sending…"),
            Some(Phase::Ready) => tr("Ready to sew"),
            Some(Phase::Trial) => tr("Trial run…"),
            Some(Phase::Sewing) => tr("Sewing"),
            Some(Phase::Paused) => tr("Paused"),
            Some(Phase::Change) => tr("Waiting for a thread change"),
            Some(Phase::Done) => tr("Finished"),
        }
    }

    fn step(&self) -> Step {
        if self.hardware.active {
            return self.hardware.step();
        }
        match self.job.as_ref().map(|j| j.phase) {
            None if !self.connected => Step::Connect,
            None | Some(Phase::Sending) => Step::Send,
            Some(Phase::Trial) => Step::Trace,
            Some(Phase::Done) => Step::Done,
            _ => Step::Sew,
        }
    }
}

// Playback rates, not machine speeds.
const RATES: [usize; 4] = [500, 10, 100, 2000];

impl Studio {
    pub(crate) fn rehearsal_profile(&self) -> Option<&Profile> {
        match self.send_target()? {
            crate::machines::SendTarget::MyPatterns(profile) => Some(profile),
            _ => None,
        }
    }

    pub(crate) fn toggle_rehearsal(&mut self) {
        let Some(p) = self.rehearsal_profile() else {
            return;
        };
        if self.rehearsal.machine != p.id {
            self.rehearsal = Rehearsal {
                machine: p.id.clone(),
                centered: true,
                ..Default::default()
            };
        }
        self.rehearsal.open = !self.rehearsal.open;
    }

    pub(crate) fn rehearsal_chip(&mut self, ui: &mut egui::Ui) {
        let sim = &self.rehearsal;
        let phase = sim.job.as_ref().map(|j| j.phase);
        let frac = sim.job.as_ref().map(|j| {
            let (a, b) = j
                .upload
                .as_ref()
                .map_or((j.at, j.total()), Upload::progress);
            a as f32 / b as f32
        });
        let frac = frac.or_else(|| sim.hardware.fraction());
        let rate = match phase {
            Some(Phase::Trial) => Some(1.2),
            Some(Phase::Sewing) => Some(2.6),
            _ => None,
        };
        let working = sim.hardware.busy() || rate.is_some() || phase == Some(Phase::Sending);
        let attention = sim.needs_attention();
        let p = pal_ui(ui);
        let ink = if attention {
            p.warning
        } else if working {
            p.accent
        } else if sim.connected || sim.hardware.tested() {
            sew::GOOD
        } else {
            p.secondary
        };
        let label = if sim.connected {
            tr("Simulation")
        } else {
            "MyPatterns"
        };
        let text = frac.map_or_else(
            || label.to_string(),
            |f| format!("{label} {:.0}%", f * 100.),
        );
        let response = Self::session_chip(
            ui,
            sew::SessionChip {
                label,
                text: Some(text),
                ink,
                frac,
                connected: sim.connected || sim.hardware.tested(),
                attention,
                working,
                rate,
                window_open: sim.open,
                open: 1.,
            },
        );
        if response
            .on_hover_text(if !sim.connected {
                sim.status().to_string()
            } else {
                format!("{}\n{}", sim.status(), notice())
            })
            .clicked()
        {
            self.toggle_rehearsal();
        }
    }

    fn rehearsal_problem(&self, p: &Profile) -> Option<String> {
        if self.ed.planner.failed
            && let Some(reason) = self.plan_problem()
        {
            return Some(reason);
        }
        let b = self.design_bounds();
        if b.is_empty() || self.ed.design.stitch_count() == 0 {
            return Some(tr("There's nothing to sew yet.").into());
        }
        let (w, h) = self.hoop_dims();
        if !p.has_hoop((w, h)) {
            return Some(format!(
                "{} · {}",
                tr("Choose a hoop for this machine."),
                p.all_hoops()
                    .map(crate::machines::shaped_hoop_name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if b.width() > 10. * w || b.height() > 10. * h {
            return Some(tr("Too big for the hoop.").into());
        }
        if !self.rehearsal.centered
            && (b.min.x < -5. * w || b.max.x > 5. * w || b.min.y < -5. * h || b.max.y > 5. * h)
        {
            return Some(
                tr("Part of it is outside the hoop: move it in, or choose Centered.").into(),
            );
        }
        None
    }

    /// The needle points to send: the design's, tied in and off and with
    /// long stitches split, as in every other machine file.
    fn transfer_design(&self) -> Design {
        let mut design = self.ed.design.clone();
        if self.rehearsal.centered {
            design.center();
        }
        encode::as_sewn(&design, &self.ed.doc.settings.export_options())
    }

    fn prepare_rehearsal(&mut self) -> Result<Job> {
        self.plan_now();
        let p = self
            .rehearsal_profile()
            .ok_or_else(|| anyhow::anyhow!(tr("Not connected")))?;
        ensure!(
            self.rehearsal.connected && p.id == self.rehearsal.machine,
            "{}",
            tr("Not connected")
        );
        if let Some(problem) = self.plan_problem().or_else(|| self.rehearsal_problem(p)) {
            anyhow::bail!(problem);
        }
        let hoop = self.hoop_dims();
        let design = self.transfer_design();
        let data = encode::zhs(&design, hoop)?;
        let bytes = data.len();
        let upload = Upload::new(data)?;
        let bounds = design.bounds();
        ensure!(
            design.stitch_count() > 0,
            "{}",
            tr("There's nothing to sew yet.")
        );
        let mut total = 0;
        let ends = design
            .blocks
            .iter()
            .map(|b| {
                total += b.runs.iter().map(|r| r.pts.len()).sum::<usize>();
                total
            })
            .collect();
        let threads = design.blocks.iter().map(|b| self.thread(b.color)).collect();
        Ok(Job {
            design,
            threads,
            ends,
            bounds,
            hoop,
            cloth: self.ed.doc.settings.cloth,
            upload: Some(upload),
            bytes,
            phase: Phase::Sending,
            at: 0,
            fraction: 0.,
            trace_first: self.rehearsal.trace_first,
            traced: false,
        })
    }

    pub(crate) fn rehearsal_window(&mut self, ctx: &egui::Context) {
        if self.rehearsal.machine.is_empty() {
            return;
        }
        let Some(p) = self
            .rehearsal_profile()
            .filter(|p| p.id == self.rehearsal.machine)
        else {
            self.rehearsal = Rehearsal::default();
            return;
        };
        let name = p.name.clone();
        let sim = &mut self.rehearsal;
        if sim.hardware.poll(ctx) {
            sim.open = true;
        }
        if let Some(job) = &mut sim.job
            && matches!(job.phase, Phase::Sending | Phase::Trial | Phase::Sewing)
        {
            let dt = ctx.input(|i| i.unstable_dt.min(0.15));
            if let Err(err) = job.tick(dt, RATES[sim.speed] as f32) {
                sim.error = Some(err.to_string());
                sim.job = None;
                sim.open = true;
            } else if matches!(job.phase, Phase::Change | Phase::Done) {
                sim.open = true;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(25));
        }
        if !sim.open {
            return;
        }
        let simulation;
        let session = if sim.connected {
            simulation = format!("{} · {}", tr("Simulation"), name);
            Session::Simulation(&simulation)
        } else {
            Session::Wifi(&name)
        };
        self.session_window(ctx, session);
    }

    pub(crate) fn rehearsal_preview(&self) -> Preview<'_> {
        let sim = &self.rehearsal;
        if let Some(f) = sim.hardware.preview(sim.generation) {
            return f;
        }
        if let Some(j) = &sim.job {
            let at = sim.picking.unwrap_or(j.at);
            Preview {
                design: &j.design,
                bounds: j.bounds,
                hoop: j.hoop,
                cloth: j.cloth,
                centered: false,
                generation: sim.generation,
                sewn: j.monitoring().then_some(at),
                show_needle: at < j.total(),
                zoom: j.monitoring() && !sim.whole_hoop,
                trial: (j.phase == Phase::Trial).then_some(j.fraction),
                upload: j.upload.as_ref().map(|u| {
                    let (got, total) = u.progress();
                    got as f32 / total as f32
                }),
            }
        } else {
            Preview {
                design: &self.ed.design,
                bounds: self.design_bounds(),
                hoop: self.hoop_dims(),
                cloth: self.ed.doc.settings.cloth,
                centered: sim.centered,
                generation: self.ed.replans,
                sewn: None,
                show_needle: false,
                zoom: false,
                trial: None,
                upload: None,
            }
        }
    }

    pub(crate) fn rehearsal_timeline(&mut self, ui: &mut egui::Ui) {
        let sim = &mut self.rehearsal;
        let Some(j) = &mut sim.job else { return };
        let mut start = 0;
        let blocks = j.ends.iter().zip(&j.threads).map(|(&end, t)| {
            let b = (start, end, t.color);
            start = end;
            b
        });
        let movable = matches!(j.phase, Phase::Paused | Phase::Change);
        if let Some(k) = Self::stitch_timeline(
            ui,
            blocks,
            j.total(),
            j.at,
            movable,
            &mut sim.picking,
            RATES[sim.speed] as f64 * 60.,
        ) {
            j.seek(k);
        }
    }

    fn connect_simulation(&mut self) {
        if self.rehearsal_profile().is_none() {
            return;
        }
        let sim = &mut self.rehearsal;
        if sim.job.is_some() || sim.hardware.busy() || sim.hardware.reviewing() {
            return;
        }
        sim.hardware = live::Hardware::default();
        sim.checked = [false; 5];
        let result = mypatterns::connect();
        sim.connected = result.is_ok();
        sim.error = result.err().map(|e| e.to_string());
    }

    // Same overflow menu position as the Skitch. Nothing here can turn
    // a preview or a running simulation into a physical transfer.
    pub(crate) fn file_session_menu(&mut self, ui: &mut egui::Ui, session: Session<'_>) {
        let sim = &mut self.rehearsal;
        if matches!(session, Session::Simulation(_)) {
            if sim.job.is_none() && ui.button(tr("Disconnect")).clicked() {
                sim.connected = false;
                sim.error = None;
                sim.checked = [false; 5];
                ui.close();
                return;
            }
            caption(ui, tr("Playback speed"));
            ui.horizontal(|ui| {
                for (i, label) in [(1, "1×"), (2, "10×"), (0, "50×"), (3, "200×")] {
                    ui.selectable_value(&mut sim.speed, i, label);
                }
            });
            if sim.job.as_ref().is_some_and(Job::monitoring) {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut sim.whole_hoop, false, tr("Design"));
                    ui.selectable_value(&mut sim.whole_hoop, true, tr("Hoop"));
                });
            }
            return;
        }
        if matches!(session, Session::Wifi(_)) && sim.hardware.active {
            sim.hardware.menu(ui);
            if sim.hardware.busy() || sim.hardware.reviewing() {
                return;
            }
            ui.separator();
        }
        if ui
            .button(tr("Connect to a Simulated Machine"))
            .on_hover_text(notice())
            .clicked()
        {
            self.connect_simulation();
            ui.close();
            return;
        }
        if matches!(session, Session::Wifi(_))
            && ui
                .button(tr("Export PES…"))
                .on_hover_text(tr("Import the PES file in MyPatterns."))
                .clicked()
        {
            self.export_dialog("pes");
            ui.close();
        }
    }

    pub(crate) fn simulation_action(&mut self, ui: &mut egui::Ui) {
        if self.rehearsal.job.is_some() {
            self.rehearsal_playback(ui);
            return;
        }
        let problem = self
            .rehearsal_profile()
            .and_then(|profile| self.rehearsal_problem(profile));
        let sim = &mut self.rehearsal;
        if Self::send_form(
            ui,
            false,
            problem.as_deref(),
            &mut sim.centered,
            Some(&mut sim.trace_first),
        ) {
            match self.prepare_rehearsal() {
                Ok(job) => {
                    let sim = &mut self.rehearsal;
                    sim.generation = sim.generation.wrapping_add(1) | (1 << 63);
                    sim.picking = None;
                    self.preview_mesh.take();
                    self.preview_sewn_mesh.take();
                    sim.error = None;
                    sim.job = Some(job);
                }
                Err(e) => self.rehearsal.error = Some(e.to_string()),
            }
        }
        if let Some(error) = &self.rehearsal.error {
            crate::theme::callout(ui, pal_ui(ui).error, crate::icons::Icon::Warning, error);
        }
    }

    fn rehearsal_playback(&mut self, ui: &mut egui::Ui) {
        let p = pal_ui(ui);
        let j = self.rehearsal.job.as_ref().unwrap();
        let phase = j.phase;
        let k = j.thread();
        let note = tr!("Thread {k} of {total}", k = k + 1, total = j.threads.len());
        if phase == Phase::Sewing {
            self.running_card(ui, j.threads.get(k), j.threads.get(k + 1), &note);
        } else {
            let tint = match phase {
                Phase::Change | Phase::Paused => Some(p.warning),
                Phase::Done => Some(sew::GOOD),
                Phase::Ready => Some(p.accent),
                _ => None,
            };
            card(ui, tint, |ui| {
                title(ui, self.rehearsal.status());
                if let Some(upload) = &j.upload {
                    let (sent, total) = upload.progress();
                    caption(ui, format!("{} / {} B", n(sent), n(total)));
                } else if phase == Phase::Trial {
                    caption(
                        ui,
                        tr(
                            "The needle goes around the outline without sewing, to check where it lands.",
                        ),
                    );
                } else if phase != Phase::Done {
                    self.thread_row(ui, &j.threads[k], &note);
                    if phase == Phase::Paused {
                        caption(ui, tr("Drag the bar to move the needle, then Resume."));
                    }
                }
            });
        }
        let label = match phase {
            Phase::Paused => tr("Resume"),
            Phase::Change => tr("Continue"),
            Phase::Done => tr("Sew Again"),
            _ => tr("Start"),
        };
        let action = Self::playback_bar(
            ui,
            Controls {
                start_label: label,
                can_start: matches!(
                    phase,
                    Phase::Ready | Phase::Paused | Phase::Change | Phase::Done
                ),
                can_pause: phase == Phase::Sewing,
                can_stop: true,
                can_trace: phase == Phase::Ready,
                first_trial: !j.traced,
                local: true,
            },
        );
        let sim = &mut self.rehearsal;
        let j = sim.job.as_mut().unwrap();
        if matches!(phase, Phase::Paused | Phase::Change) {
            let start = if k == 0 { 0 } else { j.ends[k - 1] };
            if let Some(at) = Self::needle_controls(ui, j.at, j.total() - 1, Some(start)) {
                j.seek(at);
            }
        }
        match action {
            Some(Playback::Start) => {
                if phase == Phase::Done {
                    j.seek(0);
                }
                j.phase = Phase::Sewing;
            }
            Some(Playback::Trace) => {
                j.fraction = 0.;
                j.phase = Phase::Trial;
            }
            Some(Playback::Pause) => j.phase = Phase::Paused,
            Some(Playback::Stop) => {
                sim.job = None;
                sim.picking = None;
                sim.checked = [false; 5];
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;
    use egui_kittest::{Harness, kittest::Queryable};
    use zigzag::{
        design::{Block, Run},
        formats::read::read_stitch_file,
        geom::P,
    };

    fn studio(id: &str) -> Harness<'static, Studio> {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1360., 900.))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        h.state_mut().choose_machine(Some(id));
        h.run_steps(3);
        h
    }

    fn click(h: &mut Harness<'_, Studio>, label: &str) {
        h.get_by_label(label).click();
        h.run_steps(4);
    }

    fn simulate(h: &mut Harness<'_, Studio>) {
        click(h, "More");
        click(h, "Connect to a Simulated Machine");
        assert!(h.state().rehearsal.connected);
        assert!(!h.state().rehearsal.hardware.active);
    }

    #[test]
    fn hardware_selection_is_explicit_and_changing_machines_closes_the_session() {
        let mut h = studio("necchi-nch05ax");
        h.state_mut().send_action();
        h.run_steps(4);
        assert!(!h.state().rehearsal.hardware.active);
        click(&mut h, "Wi-Fi (experimental)");
        h.run_steps(6);
        assert!(h.state().rehearsal.hardware.active);
        for control in [
            "Start",
            "Trial Run",
            "Needle",
            "200×",
            "Send Design",
            "Export PES…",
        ] {
            assert!(h.query_by_label(control).is_none(), "{control}");
        }
        assert!(!h.state().machine.open && !h.state().wlan.open);
        simulate(&mut h);
        h.state_mut().choose_machine(Some("necchi-c2000"));
        h.run_steps(4);
        assert!(!h.state().rehearsal.open && !h.state().rehearsal.connected);
        assert!(h.state().rehearsal.machine.is_empty());
        for control in [
            "Wi-Fi (experimental)",
            "Connect to a Simulated Machine",
            "Minimize",
            "Stitch timeline",
            "Search",
            "As Placed",
            "Send Design",
            "Trace the outline first",
            "Start",
        ] {
            assert!(h.query_by_label(control).is_none(), "{control}");
        }
        assert!(!h.state().rehearsal.hardware.busy());
        assert!(h.query_by_label("Export PES…").is_some());
    }

    #[test]
    fn toolbar_to_thread_change_to_finish() {
        let mut h = studio("necchi-nch05ax");
        assert!(!h.state().sends_direct());
        assert!(
            h.state()
                .action_enabled(crate::commands::Action::SendToMachine)
        );
        click(&mut h, "Send to Machine…");
        assert!(h.state().rehearsal.open);
        assert!(!h.state().machine.open && !h.state().wlan.open);
        simulate(&mut h);
        assert!(h.query_by_label("As Placed").is_some());
        assert!(h.query_by_label("Trace the outline first").is_some());
        assert!(h.query_by_label("Before you sew").is_some());
        click(&mut h, "Send Design");
        h.run_steps(42);
        let s = &h.state().rehearsal;
        assert!(s.error.is_none(), "{:?}", s.error);
        assert_eq!(s.job.as_ref().unwrap().phase, Phase::Ready);
        click(&mut h, "Trial Run");
        let job = h.state_mut().rehearsal.job.as_mut().unwrap();
        assert_eq!(job.phase, Phase::Trial);
        job.tick(3., 0.).unwrap();
        assert_eq!(job.at, 0);
        h.run_steps(3);
        click(&mut h, "Start");
        click(&mut h, "Pause");
        for control in [
            "200×",
            "Export PES…",
            "Disconnect",
            "Wi-Fi (experimental)",
            "Search",
            "Copy diagnostics",
        ] {
            assert!(h.query_by_label(control).is_none(), "{control}");
        }
        assert!(h.query_by_label("Stitch timeline").is_some());
        click(&mut h, "More");
        assert!(h.query_by_label("200×").is_some());
        assert!(h.query_by_label("Copy diagnostics").is_none());
        click(&mut h, "More");
        click(&mut h, "Thread Start");
        assert_eq!(h.state().rehearsal.job.as_ref().unwrap().at, 0);
        click(&mut h, "On 10 stitches");
        assert_eq!(h.state().rehearsal.job.as_ref().unwrap().at, 10);
        click(&mut h, "Back 1 stitch");
        assert_eq!(h.state().rehearsal.job.as_ref().unwrap().at, 9);
        let job = h.state_mut().rehearsal.job.as_mut().unwrap();
        assert_eq!(job.phase, Phase::Paused);
        job.seek(0);
        job.tick(2., 100.).unwrap();
        assert_eq!(job.at, 0);
        assert!(job.ends.len() > 1);
        click(&mut h, "Resume");
        click(&mut h, "Minimize");
        let job = h.state_mut().rehearsal.job.as_mut().unwrap();
        job.at = job.ends[0] - 1;
        h.run_steps(5);
        assert!(h.state().rehearsal.open);
        let job = h.state().rehearsal.job.as_ref().unwrap();
        assert_eq!(job.phase, Phase::Change);
        assert_eq!(job.thread(), 1);
        assert_eq!(job.at, job.ends[0]);
        click(&mut h, "Continue");
        let job = h.state_mut().rehearsal.job.as_mut().unwrap();
        job.seek(job.total() - 1);
        h.run_steps(2);
        click(&mut h, "Resume");
        h.run_steps(4);
        let job = h.state().rehearsal.job.as_ref().unwrap();
        assert_eq!(job.phase, Phase::Done);
        assert_eq!(job.at, job.total());
        click(&mut h, "Stop");
        click(&mut h, "End Job");
        assert!(h.state().rehearsal.job.is_none());
        assert!(!h.state().machine.open && !h.state().wlan.open);
    }

    #[test]
    fn only_the_nch05ax_keeps_a_player_and_its_frozen_job() {
        let mut h = studio("necchi-nch05ax");
        let s = h.state_mut();
        s.send_action();
        assert!(s.prepare_rehearsal().is_err());
        s.connect_simulation();
        let job = s.prepare_rehearsal().unwrap();
        assert!(job.upload.is_some() && job.bytes > 0 && job.total() > 0);
        let old = job.total();
        s.rehearsal.job = Some(job);
        let last = s.ed.design.blocks.pop().unwrap();
        assert_eq!(s.rehearsal.job.as_ref().unwrap().total(), old);
        s.ed.design.blocks.push(last);

        s.rehearsal.open = false;
        s.choose_machine(Some("necchi-c2000"));
        assert!(s.prepare_rehearsal().is_err());
        h.run_steps(3);
        assert!(h.state().rehearsal.job.is_none());
        h.state_mut().choose_machine(Some("necchi-nch01ax"));
        h.run_steps(3);
        assert!(h.state().send_target().is_none());
        assert!(
            !h.state()
                .action_enabled(crate::commands::Action::SendToMachine)
        );
        h.state_mut().send_action();
        assert!(!h.state().machine.open && !h.state().rehearsal.open);
    }

    #[test]
    fn file_only_send_writes_readable_pes_without_a_player_or_connection() {
        use crate::commands::Action;
        let mut h = studio("necchi-c2000");
        let dir = std::env::temp_dir().join(format!("zigzag-pes-send-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for id in ["necchi-c2000", "veritas-isabelle", "veritas-florence"] {
            h.state_mut().choose_machine(Some(id));
            h.run_steps(3);
            let s = h.state_mut();
            assert!(s.rehearsal_profile().is_none());
            assert!(!s.sends_direct() && !s.sends_wifi() && s.usb_format().is_none());
            assert!(s.action_enabled(Action::SendToMachine));
            assert!(s.action_enabled_with(Action::SendToMachine, &s.menu_state()));
            s.toggle_rehearsal();
            s.connect_simulation();
            assert!(!s.rehearsal.open && !s.rehearsal.connected);
            assert!(s.prepare_rehearsal().is_err());

            // Supply the save panel's answer without opening an OS dialog.
            let path = dir.join(format!("{id}.pes"));
            s.teach.file = Some(path.clone());
            if id == "necchi-c2000" {
                click(&mut h, "Export PES…");
            } else {
                s.run_action(Action::SendToMachine);
                h.run_steps(3);
            }
            let s = h.state();
            assert!(s.teach.file.is_none(), "{id}");
            assert!(!s.machine.open && !s.wlan.open && !s.rehearsal.open);
            assert!(!s.rehearsal.hardware.active && s.rehearsal.job.is_none());
            let data =
                std::fs::read(&path).unwrap_or_else(|e| panic!("{id}: {e}, {}", s.ws.status));
            assert!(data.starts_with(b"#PES"));
            assert!(!read_stitch_file(&data, "pes").unwrap().blocks.is_empty());
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn check_placement_again_at_send() {
        let mut h = studio("necchi-nch05ax");
        let s = h.state_mut();
        s.send_action();
        s.rehearsal.connected = true;
        let all = (0..s.ed.doc.shapes.len()).collect::<Vec<_>>();
        s.structural(|d| d.transform(&all, zigzag::geom::translation(P::new(1500., 0.))))
            .unwrap();
        s.rehearsal.centered = false;
        assert!(
            s.prepare_rehearsal()
                .err()
                .unwrap()
                .to_string()
                .contains("outside")
        );
        s.rehearsal.centered = true;
        let job = s.prepare_rehearsal().unwrap();
        assert!(job.bounds.center().x.abs() < 0.01);
        s.ed.doc.settings.hoop = (1., 1.);
        assert!(s.prepare_rehearsal().is_err());
    }

    #[test]
    fn native_loopback_rounds_coordinates_and_preserves_repeated_colors_and_jumps() {
        let mut d = Design::default();
        for color in [[120, 20, 170], [4, 9, 15], [120, 20, 170]] {
            let run = |x: f64| Run {
                pts: (0..170)
                    .map(|i| P::new(x + i as f64 * 0.7, (-i as f64) + 0.2))
                    .collect(),
                trim_before: false,
            };
            d.blocks.push(Block {
                color,
                runs: vec![run(-530.), run(200.)],
            });
        }
        let data = encode::zhs(&d, (120., 180.)).unwrap();
        assert_eq!(&data[44..48], &[0xb0, 4, 8, 7]);
        let mut sim = Upload::new(data).unwrap();
        loop {
            if let Some(bytes) = sim.advance().unwrap() {
                encode::verify(bytes, &d).unwrap();
                let mut damaged = bytes.to_vec();
                *damaged.last_mut().unwrap() ^= 1;
                assert!(encode::verify(&damaged, &d).is_err());
                break;
            }
        }
        d.blocks[0].runs[0].pts[1].x = 500.;
        assert!(encode::zhs(&d, (120., 180.)).is_err());
    }
}
