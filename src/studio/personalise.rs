//! File › Export Names…: one machine file for each name on a list, the
//! design's text set to each in turn (see `zigzag::document::personalise`
//! for how a name is set, checked and written).
//!
//! The window takes a list (pasted, or a CSV opened, such as an Etsy
//! orders export), which text to put the names in when there are several,
//! the format, a worksheet or not, and a folder. Each name is set and
//! measured as soon as the list changes, so a name too wide for the hoop
//! or with letters too small to read is marked before anything's written;
//! the widest is previewed, stitched. All of it, and the export, runs on
//! worker threads (each name on a core of its own): the window keeps
//! drawing, and only the rows on screen are drawn, however long the list.

use crate::app::Studio;
use crate::theme::{caption, pal_ui};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use zigzag::design::Design;
use zigzag::document::personalise::{self, Batch, Fit, Outcome};
use zigzag::document::Document;
use zigzag::{i18n::tr, tr, trn};

/// How long after the list was last typed in that it's set and measured,
/// seconds.
const SETTLE_S: f64 = 0.3;

/// Formats offered: the machine files (not PEN, which is the Skitch's
/// stream, sent rather than kept).
pub(crate) fn formats() -> impl Iterator<Item = &'static str> {
    zigzag::formats::MACHINE_FORMATS
        .iter()
        .map(|(ext, _)| *ext)
        .filter(|e| *e != "pen")
}

/// Work out on a worker, and how to hear of it.
pub(crate) struct Job<T> {
    pub(crate) rx: Receiver<T>,
    pub(crate) stop: Arc<AtomicBool>,
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Run `work` on a thread of its own; what it sends comes back to `rx`,
/// and the window is woken for it.
pub(crate) fn spawn<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce(&(dyn Fn(T) + Sync), &AtomicBool) + Send + 'static,
) -> Job<T> {
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let (ctx, halt) = (ctx.clone(), stop.clone());
    std::thread::Builder::new()
        .name("export".into())
        .spawn(move || {
            {
                let send = |t: T| {
                    let _ = tx.send(t);
                    ctx.request_repaint();
                };
                work(&send, &halt);
            }
            // Drop `tx` before requesting the final repaint so the UI sees
            // `TryRecvError::Disconnected` immediately when work finishes or stops.
            drop(tx);
            ctx.request_repaint();
        })
        .ok();
    Job { rx, stop }
}

/// The Export Names window.
pub struct NamesWindow {
    /// The list as typed or opened.
    pub list: String,
    /// The names in it (read again when it changes).
    pub names: Vec<String>,
    /// Their file names, without the extension.
    stems: Vec<String>,
    /// The text objects names can go in, and the one they go in.
    texts: Vec<usize>,
    pub text: usize,
    pub format: &'static str,
    pub worksheet: bool,
    pub folder: Option<PathBuf>,
    /// The files that are in the folder already, by their names in
    /// lowercase (case doesn't tell files apart on most disks), and which
    /// folder that is; and the look being taken at one. (Or why it
    /// couldn't be read. One that isn't made yet has nothing in it.)
    there: Option<(PathBuf, Listing)>,
    looking: Option<(PathBuf, Job<Listing>)>,
    /// The design as it was when the window opened (it's modal: nothing
    /// changes it meanwhile), shared with the workers.
    doc: Arc<Document>,
    hoop: (f64, f64),
    /// When the list was last changed, by the window's clock: it's
    /// measured once it's been left alone for [`SETTLE_S`].
    changed: Option<f64>,
    /// Each name measured, as the workers finish them.
    pub fits: Vec<Option<Result<Fit, String>>>,
    fitting: Option<Job<(usize, Result<Fit, String>)>>,
    /// The name previewed and its stitches.
    preview: Option<(String, Result<Design, String>)>,
    previewing: Option<(String, Job<Result<Design, String>>)>,
    /// Each name's file, as the export goes.
    pub done: Vec<Option<Outcome>>,
    exporting: Option<Job<(usize, Outcome)>>,
    /// What the export came to (shown under the list once it's over).
    pub summary: Option<String>,
}

/// The names of the files in a folder, lowercase, or why they can't be read.
type Listing = Result<HashSet<String>, String>;

fn list_folder(dir: &Path) -> Listing {
    let files = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
        files => files.map_err(|e| e.to_string())?,
    };
    files.map(|f| f.map(|f| f.file_name().to_string_lossy().to_lowercase()).map_err(|e| e.to_string())).collect()
}

impl NamesWindow {
    fn new(doc: Document, text: usize, format: &'static str, folder: Option<PathBuf>) -> Self {
        let hoop = doc.settings.hoop;
        NamesWindow {
            list: String::new(),
            names: Vec::new(),
            stems: Vec::new(),
            texts: doc.text_objects(),
            text,
            format,
            worksheet: false,
            folder,
            there: None,
            looking: None,
            doc: Arc::new(doc),
            hoop,
            changed: None,
            fits: Vec::new(),
            fitting: None,
            preview: None,
            previewing: None,
            done: Vec::new(),
            exporting: None,
            summary: None,
        }
    }

    /// Exporting now.
    pub fn busy(&self) -> bool {
        self.exporting.is_some()
    }

    /// The list (or the text it goes in) changed: read it again, measure
    /// it once typing stops.
    pub fn set_list(&mut self, list: String, now: f64) {
        self.list = list;
        self.relist(now);
    }

    fn relist(&mut self, now: f64) {
        self.names = personalise::read_names(&self.list);
        self.stems = personalise::file_stems(&self.names);
        self.fits = vec![None; self.names.len()];
        self.fitting = None;
        self.previewing = None;
        if self.names.is_empty() {
            self.preview = None;
        }
        self.forget_export();
        self.changed = Some(now);
    }

    /// What the last export came to isn't what the next will: the rows and
    /// the line under them say what that would do (what it replaces, say).
    fn forget_export(&mut self) {
        self.done.clear();
        self.summary = None;
    }

    /// The folder's been looked in: what exporting would replace is known,
    /// or that it can't be.
    fn looked(&self) -> bool {
        self.folder.is_some() && self.folder.as_ref() == self.there.as_ref().map(|t| &t.0)
    }

    /// Each frame: take in what the workers have done, start what's due.
    fn tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if let Some(at) = self.changed {
            if now - at >= SETTLE_S {
                self.changed = None;
                self.measure(ctx);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(SETTLE_S - (now - at)));
            }
        }
        if let Some(job) = &self.fitting {
            let mut over = false;
            loop {
                match job.rx.try_recv() {
                    Ok((i, fit)) => {
                        if let Some(f) = self.fits.get_mut(i) {
                            *f = Some(fit);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        over = true;
                        break;
                    }
                }
            }
            if over {
                self.fitting = None;
            }
        }
        // The preview: the widest name, by its measure once that's in
        // (until then, by its letters), started once typing settles so
        // every keystroke doesn't flood CPU cores with full-design plans.
        let widest = self.widest();
        if self.changed.is_none()
            && let Some(name) = widest.map(|i| self.names[i].clone())
            && self.preview.as_ref().is_none_or(|p| p.0 != name)
            && self.previewing.as_ref().is_none_or(|p| p.0 != name)
        {
            let (doc, text, n) = (self.doc.clone(), self.text, name.clone());
            let job = spawn(ctx, move |send, stop| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let r = zigzag::design::caught(|| {
                    personalise::plan_name(&doc, text, &n).map_err(|e| format!("{e:#}"))
                })
                .unwrap_or_else(|e| Err(crate::planner::panic_text(&e)));
                if !stop.load(Ordering::Relaxed) {
                    send(r);
                }
            });
            self.previewing = Some((name, job));
        }
        if let Some((name, job)) = &self.previewing {
            match job.rx.try_recv() {
                Ok(r) => {
                    self.preview = Some((name.clone(), r));
                    self.previewing = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.previewing = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // What's in the folder, looked at again when it's another one, or
        // has been written to.
        if !self.busy()
            && let Some(folder) = &self.folder
            && self.there.as_ref().is_none_or(|t| t.0 != *folder)
            && self.looking.as_ref().is_none_or(|l| l.0 != *folder)
        {
            let dir = folder.clone();
            let job = spawn(ctx, move |send, _| {
                send(list_folder(&dir));
            });
            self.looking = Some((folder.clone(), job));
        }
        if let Some((folder, job)) = &self.looking {
            match job.rx.try_recv() {
                Ok(files) => {
                    self.there = Some((folder.clone(), files));
                    self.looking = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.looking = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(job) = &self.exporting {
            let mut over = false;
            loop {
                match job.rx.try_recv() {
                    Ok((i, o)) => {
                        if let Some(f) = self.fits.get_mut(i) {
                            *f = o.fit.clone().map(Ok);
                        }
                        if let Some(d) = self.done.get_mut(i) {
                            *d = Some(o);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        over = true;
                        break;
                    }
                }
            }
            if over {
                self.exporting = None;
                self.there = None;
                self.summary = Some(self.summarise());
            }
        }
    }

    /// Whether exporting now would replace a file that's in the folder with
    /// name `i`'s: from an earlier list, or this one exported before.
    fn replaces(&self, i: usize) -> bool {
        let Some((folder, Ok(files))) = &self.there else { return false };
        if files.is_empty() || self.folder.as_ref() != Some(folder) {
            return false;
        }
        let stem = self.stems[i].to_lowercase();
        files.contains(&format!("{stem}.{}", self.format))
            || (self.worksheet && files.contains(&format!("{stem}.html")))
    }

    /// The name that's widest: measured, else guessed from its letters.
    fn widest(&self) -> Option<usize> {
        let measured = self
            .fits
            .iter()
            .enumerate()
            .filter_map(|(i, f)| Some((i, f.as_ref()?.as_ref().ok()?.text_w_mm)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let all = self.fits.iter().all(Option::is_some);
        match measured {
            Some((i, _)) if all => Some(i),
            _ => personalise::widest_guess(&self.names),
        }
    }

    /// Set and measure every name, on the workers.
    fn measure(&mut self, ctx: &egui::Context) {
        if self.names.is_empty() {
            return;
        }
        let (doc, text, names, hoop) = (self.doc.clone(), self.text, self.names.clone(), self.hoop);
        self.fitting = Some(spawn(ctx, move |send, stop| {
            personalise::fit_names(&doc, text, &names, hoop, stop, &|i, f| send((i, f.clone())));
        }));
    }

    /// Write every name's file, on the workers.
    fn export(&mut self, ctx: &egui::Context, worksheet: Option<zigzag::formats::worksheet::WorksheetInfo>) {
        let Some(folder) = self.folder.clone() else { return };
        if self.names.is_empty() || self.busy() {
            return;
        }
        self.summary = None;
        self.done = vec![None; self.names.len()];
        let batch = Batch {
            text: self.text,
            format: self.format.to_string(),
            folder,
            hoop_mm: self.hoop,
            worksheet: if self.worksheet { worksheet } else { None },
        };
        let (doc, names) = (self.doc.clone(), self.names.clone());
        self.exporting = Some(spawn(ctx, move |send, stop| {
            if let Err(e) = personalise::ready_folder(&batch.folder) {
                let e = format!("{e:#}");
                for (i, name) in names.iter().enumerate() {
                    send((i, Outcome { name: name.clone(), files: vec![], stitches: 0, fit: None, replaced: false, error: Some(e.clone()) }));
                }
                return;
            }
            personalise::export_names(&doc, &names, &batch, stop, &|i, o| send((i, o.clone())));
        }));
    }

    /// What the export came to, in a line.
    fn summarise(&self) -> String {
        let written = self.done.iter().flatten().filter(|o| o.error.is_none()).count();
        let replaced = self.done.iter().flatten().filter(|o| o.replaced).count();
        let failed = self.done.iter().flatten().filter(|o| o.error.is_some()).count();
        let warned = self.warned();
        let mut s = trn!("Wrote {n} file", "Wrote {n} files", n = written);
        if written < self.names.len() && failed == 0 {
            s = tr!("{done} (stopped)", done = s);
        }
        if replaced > 0 {
            s.push_str(" · ");
            s.push_str(&trn!("{n} replaced", "{n} replaced", n = replaced));
        }
        if failed > 0 {
            s.push_str(" · ");
            s.push_str(&trn!("{n} couldn't be written", "{n} couldn't be written", n = failed));
        }
        if warned > 0 {
            s.push_str(" · ");
            s.push_str(&trn!("{n} to look at", "{n} to look at", n = warned));
        }
        s
    }

    /// How many names have something to look at.
    fn warned(&self) -> usize {
        self.fits
            .iter()
            .filter(|f| matches!(f, Some(Ok(fit)) if !fit.warnings.is_empty()) || matches!(f, Some(Err(_))))
            .count()
    }
}

/// A warning in the studio's language.
fn warning_text(w: &personalise::Warning) -> String {
    use personalise::Warning::*;
    let mm = crate::units::fmt_mm;
    match w {
        WiderThanHoop { width_mm, hoop_mm } => {
            tr!("{size} wide: wider than the hoop ({hoop})", size = mm(*width_mm), hoop = mm(*hoop_mm))
        }
        TallerThanHoop { height_mm, hoop_mm } => {
            tr!("{size} tall: taller than the hoop ({hoop})", size = mm(*height_mm), hoop = mm(*hoop_mm))
        }
        SmallLetters { mm: v } => tr!(
            "Letters {size} tall: under {least}, hard to read",
            size = mm(*v),
            least = mm(personalise::LEGIBLE_MM)
        ),
        LettersLeftOut(n) => trn!(
            "{n} letter left out: the path is too short for the name",
            "{n} letters left out: the path is too short for the name",
            n = *n
        ),
        MissingLetters(cs) => tr!(
            "The font has no {letters}",
            letters = cs.iter().map(|c| format!("\u{201c}{c}\u{201d}")).collect::<Vec<_>>().join(" ")
        ),
    }
}

impl Studio {
    /// Open File › Export Names…: for a design with a text in it (the one
    /// selected, if one is, else the first).
    pub fn open_names_window(&mut self) {
        let texts = self.ed.doc.text_objects();
        let Some(&first) = texts.first() else {
            self.ws.status = tr("Export Names needs a text in the design to put the names in.").into();
            return;
        };
        let selected = self.sel_indices();
        let text = texts
            .iter()
            .copied()
            .find(|&t| selected.iter().any(|&s| self.ed.doc.shapes.get(s).is_some_and(|x| x.id == self.ed.doc.shapes[t].id)))
            .unwrap_or(first);
        let format = self
            .machine()
            .and_then(|p| p.format)
            .and_then(|f| formats().find(|e| *e == f))
            .unwrap_or("pes");
        // The design's folder, in a folder named after it.
        let folder = self.doc_dir().map(|d| {
            d.join(format!(
                "{} names",
                if self.ed.doc.name.is_empty() { "design" } else { &self.ed.doc.name }
            ))
        });
        self.names_window = Some(NamesWindow::new(self.ed.doc.clone(), text, format, folder));
    }

    /// The Export Names window, while it's open.
    pub fn names_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.names_window.take() else {
            return;
        };
        w.tick(ctx);
        let now = ctx.input(|i| i.time);
        let (mut close, mut export, mut choose, mut open_list, mut stop) = (false, false, false, false, false);
        let object_names = if w.texts.len() > 1 {
            self.ed.names.clone()
        } else {
            Vec::new()
        };
        use crate::dialog;
        let modal = dialog::show_with(ctx, egui::Id::unique("export-names"), dialog::Place::Top, 22, |ui| {
            ui.set_width(520.0);
            dialog::heading(ui, tr("Export Names"));
            dialog::body(
                ui,
                tr("One machine file for each name, set in the design's text in its font, size and stitches. Paste the names, one a line, or open a CSV (an Etsy orders export works: its personalisation column is used)."),
            );
            ui.add_space(8.0);
            let busy = w.busy();
            ui.add_enabled_ui(!busy, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut w.list)
                        .hint_text("Emma\nOliver\nAda Lovelace")
                        .desired_rows(5)
                        .desired_width(f32::INFINITY),
                );
                if r.changed() {
                    w.relist(now);
                }
                crate::theme::form(ui, "export-names-form", |fm| {
                    fm.row(tr("Names"), |ui, _| {
                        if ui.button(tr("Open CSV…")).clicked() {
                            open_list = true;
                        }
                        caption(ui, trn!("{n} name", "{n} names", n = w.names.len()));
                    });
                    if w.texts.len() > 1 {
                        fm.row(tr("Text"), |ui, lid| {
                            let label = |i: usize| {
                                let spec = w.doc.lettering(i).map(|s| s.text.replace('\n', " ")).unwrap_or_default();
                                format!("{} \u{2013} {spec}", object_names.get(i).cloned().unwrap_or_default())
                            };
                            let was = w.text;
                            egui::ComboBox::from_id_salt("export-names-text")
                                .selected_text(label(w.text))
                                .show_ui(ui, |ui| {
                                    for &t in &w.texts.clone() {
                                        ui.selectable_value(&mut w.text, t, label(t));
                                    }
                                })
                                .response
                                .labelled_by(lid);
                            if w.text != was {
                                w.preview = None;
                                w.relist(now);
                            }
                        });
                    }
                    fm.row(tr("Format"), |ui, lid| {
                        let was = (w.format, w.worksheet);
                        egui::ComboBox::from_id_salt("export-names-format")
                            .selected_text(w.format.to_uppercase())
                            .show_ui(ui, |ui| {
                                for f in formats() {
                                    ui.selectable_value(&mut w.format, f, f.to_uppercase());
                                }
                            })
                            .response
                            .labelled_by(lid);
                        ui.checkbox(&mut w.worksheet, tr("Worksheet for each"))
                            .on_hover_text(tr("A production worksheet (HTML) beside each file, with the name as its title"));
                        if (w.format, w.worksheet) != was {
                            w.forget_export();
                        }
                    });
                    fm.row(tr("Folder"), |ui, _| {
                        if ui.button(tr("Choose…")).clicked() {
                            choose = true;
                        }
                        let shown = w
                            .folder
                            .as_ref()
                            .map_or_else(|| tr("None chosen").to_string(), |f| f.display().to_string());
                        ui.add(egui::Label::new(egui::RichText::new(shown).size(12.0)).truncate())
                            .on_hover_text(tr("The files go here, each named after its name"));
                    });
                });
            });
            ui.add_space(6.0);
            preview(ui, &w);
            ui.add_space(6.0);
            rows(ui, &w);
            if let Some(s) = &w.summary {
                ui.add_space(4.0);
                caption(ui, s.clone());
            } else if busy {
                let n = w.done.iter().flatten().count();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(12.0));
                    caption(ui, tr!("Exported {n} of {total}", n = n, total = w.names.len()));
                });
            } else if let Some((folder, Err(e))) = w.there.as_ref().filter(|_| w.looked()) {
                ui.add_space(4.0);
                caption(ui, tr!("Couldn't read {file}: {error}", file = folder.display(), error = e));
            } else {
                let n = (0..w.names.len()).filter(|&i| w.replaces(i)).count();
                if n > 0 {
                    ui.add_space(4.0);
                    caption(ui, trn!("{n} file in the folder will be replaced", "{n} files in the folder will be replaced", n = n));
                }
            }
            dialog::buttons(ui, |ui| {
                let can = !busy && !w.names.is_empty() && w.looked();
                if busy {
                    if dialog::secondary(ui, tr("Stop")).clicked() {
                        stop = true;
                    }
                } else {
                    if dialog::primary(ui, tr("Export"), can).clicked() && can {
                        export = true;
                    }
                    if dialog::secondary(ui, tr("Close")).clicked() {
                        close = true;
                    }
                }
            });
        });
        if modal.should_close() && !w.busy() {
            close = true;
        }
        if export {
            w.export(ctx, Some(self.worksheet_info()));
        }
        if stop && let Some(job) = &w.exporting {
            job.stop.store(true, Ordering::Relaxed);
        }
        if choose {
            let req = crate::file_dialog::Request::folder().directory(w.folder.clone().or_else(|| self.doc_dir()));
            self.names_window = Some(w);
            self.file_dialog(req, crate::file_dialog::Then::NamesFolder);
            return;
        }
        if open_list {
            let req = crate::file_dialog::Request::open()
                .filter(tr("Names (CSV or text)"), &["csv", "txt", "tsv"])
                .directory(self.doc_dir());
            self.names_window = Some(w);
            self.file_dialog(req, crate::file_dialog::Then::NamesList);
            return;
        }
        if !close {
            self.names_window = Some(w);
        } else if let Some(s) = &w.summary {
            self.ws.status = s.clone();
        }
    }

    /// The folder chosen for Export Names.
    pub(crate) fn names_folder_chosen(&mut self, path: PathBuf) {
        if let Some(w) = &mut self.names_window {
            if w.folder.as_ref() != Some(&path) {
                w.forget_export();
            }
            w.folder = Some(path);
        }
    }

    /// A list of names opened for Export Names.
    pub(crate) fn names_list_chosen(&mut self, path: PathBuf, now: f64) {
        let read = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
        match (read, &mut self.names_window) {
            (Ok(text), Some(w)) => w.set_list(text, now - SETTLE_S),
            (Err(e), _) => self.ws.status = tr!("Couldn't read {file}: {error}", file = path.display(), error = e),
            _ => {}
        }
    }
}

/// The widest name, stitched, fitted into a strip; its name and size
/// beside it.
fn preview(ui: &mut egui::Ui, w: &NamesWindow) {
    let p = pal_ui(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, Color32::WHITE);
    let Some((name, r)) = &w.preview else {
        if !w.names.is_empty() {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, tr("Stitching the preview…"), egui::FontId::proportional(12.0), Color32::GRAY);
        } else {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, tr("The widest name shows here"), egui::FontId::proportional(12.0), Color32::GRAY);
        }
        return;
    };
    let design = match r {
        Ok(d) => d,
        Err(e) => {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, tr!("Couldn't stitch \u{201c}{name}\u{201d}: {error}", name = name, error = e), egui::FontId::proportional(12.0), p.error);
            return;
        }
    };
    // The hoop's sewing field too (around the design's origin, its
    // middle), so a name that's too wide shows going over it.
    let mut b = design.bounds();
    if b.is_empty() {
        return;
    }
    let half = zigzag::geom::P::new(w.hoop.0 * 5.0, w.hoop.1 * 5.0);
    b.add(zigzag::geom::P::new(0.0, 0.0) - half);
    b.add(half);
    let inner = rect.shrink2(Vec2::new(10.0, 18.0)).translate(Vec2::new(0.0, 6.0));
    let k = (inner.width() as f64 / b.width().max(1.0)).min(inner.height() as f64 / b.height().max(1.0));
    let c = b.center();
    let at = |q: zigzag::geom::P| {
        Pos2::new(
            inner.center().x + ((q.x - c.x) * k) as f32,
            inner.center().y + ((q.y - c.y) * k) as f32,
        )
    };
    let width = (0.4 * k as f32).clamp(0.5, 1.5);
    painter.rect_stroke(
        Rect::from_two_pos(at(zigzag::geom::P::new(0.0, 0.0) - half), at(half)),
        4.0,
        Stroke::new(1.0, Color32::from_gray(200)),
        egui::StrokeKind::Middle,
    );
    for blk in &design.blocks {
        let col = Color32::from_rgb(blk.color[0], blk.color[1], blk.color[2]);
        for run in &blk.runs {
            let pts: Vec<Pos2> = run.pts.iter().map(|&q| at(q)).collect();
            if pts.len() > 1 {
                painter.add(egui::Shape::line(pts, Stroke::new(width, col)));
            }
        }
    }
    let fit = w
        .names
        .iter()
        .position(|n| n == name)
        .and_then(|i| w.fits.get(i)?.as_ref()?.as_ref().ok());
    let label = match fit {
        Some(f) => format!("{} \u{b7} {}", name.replace('\n', " "), crate::units::fmt_size(f.width_mm * 10.0, f.height_mm * 10.0)),
        None => name.replace('\n', " "),
    };
    painter.text(rect.left_top() + Vec2::new(8.0, 6.0), egui::Align2::LEFT_TOP, tr!("Widest: {name}", name = label), egui::FontId::proportional(11.0), Color32::DARK_GRAY);
}

/// The list: each name, its file, and how it went or what to look at.
/// Only the rows in view are drawn.
fn rows(ui: &mut egui::Ui, w: &NamesWindow) {
    let p = pal_ui(ui);
    let h = 20.0;
    let ext = w.format;
    egui::ScrollArea::vertical()
        .id_salt("export-names-list")
        .max_height(180.0)
        .auto_shrink([false, true])
        .show_rows(ui, h, w.names.len(), |ui, range| {
            for i in range {
                let name = w.names[i].replace('\n', " ");
                let file = format!("{}.{ext}", w.stems[i]);
                let (said, warn) = row_status(w, i);
                ui.allocate_ui(Vec2::new(ui.available_width(), h), |ui| {
                    ui.horizontal(|ui| {
                        let col = |ui: &mut egui::Ui, wd: f32, text: egui::RichText| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(wd, h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(wd);
                                    ui.add(egui::Label::new(text).truncate());
                                },
                            );
                        };
                        col(ui, 140.0, egui::RichText::new(&name).size(12.0));
                        col(ui, 150.0, egui::RichText::new(file).size(11.0).color(p.secondary));
                        let text = egui::RichText::new(said.clone()).size(11.0);
                        let text = if warn { text.color(p.warning) } else { text.color(p.secondary) };
                        let r = ui.add(egui::Label::new(text).truncate());
                        if warn {
                            r.on_hover_text(said);
                        }
                    });
                });
            }
        });
}

/// What a row says after its name and file: what went wrong, what to
/// look at, or (all's well) its stitches once written, its size before.
fn row_status(w: &NamesWindow, i: usize) -> (String, bool) {
    let done = w.done.get(i).and_then(Option::as_ref);
    let fit = w.fits.get(i).and_then(Option::as_ref);
    if let Some(e) = done.and_then(|o| o.error.as_ref()) {
        return (tr!("Not written: {error}", error = e), true);
    }
    // (The count as the rest of the studio writes it: 21,917.)
    let stitches = |o: &Outcome| {
        trn!("{n} stitch", "{n} stitches", n = o.stitches)
            .replacen(&o.stitches.to_string(), &crate::widgets::fmt_int(o.stitches), 1)
    };
    match fit {
        Some(Err(e)) => (e.clone(), true),
        Some(Ok(f)) if !f.warnings.is_empty() => {
            let mut s = f.warnings.iter().map(warning_text).collect::<Vec<_>>().join("; ");
            if let Some(o) = done {
                s = format!("{s} \u{b7} {}", stitches(o));
            } else if w.replaces(i) {
                s = format!("{s} \u{b7} {}", tr("replaces a file"));
            }
            (s, true)
        }
        _ if done.is_some() => (stitches(done.unwrap()), false),
        Some(Ok(f)) => {
            let mut s = crate::units::fmt_size(f.text_w_mm * 10.0, f.text_h_mm * 10.0);
            if w.replaces(i) {
                s = format!("{s} \u{b7} {}", tr("replaces a file"));
            }
            (s, false)
        }
        None => ("\u{2026}".into(), false),
    }
}

impl Studio {
    /// The agent's `export_names`: every name written (or, `dry_run`,
    /// only checked) here and now, on all the cores; the answer lists each
    /// name's file, size and warnings.
    pub(crate) fn tool_export_names(&mut self, args: &serde_json::Value) -> Result<crate::mcp::ToolResult, String> {
        use serde_json::{Value, json};
        let mut names: Vec<String> = Vec::new();
        if let Some(list) = args.get("names").and_then(Value::as_array) {
            names.extend(list.iter().filter_map(Value::as_str).map(str::to_string));
        }
        if let Some(t) = args.get("text").and_then(Value::as_str) {
            names.extend(personalise::read_names(t));
        }
        if let Some(p) = args.get("csv_path").and_then(Value::as_str) {
            let p = PathBuf::from(p);
            if !p.is_absolute() {
                return Err("csv_path must be absolute".into());
            }
            let bytes = std::fs::read(&p).map_err(|e| format!("couldn't read {}: {e}", p.display()))?;
            names.extend(personalise::read_names(&String::from_utf8_lossy(&bytes)));
        }
        let names = personalise::tidy_names(names);
        if names.is_empty() {
            return Err("no names: give names, text or csv_path".into());
        }
        let texts = self.ed.doc.text_objects();
        if texts.is_empty() {
            return Err("the design has no text to put the names in: add one with add_text first".into());
        }
        let text = match args.get("object") {
            Some(v) => {
                let i = self.resolve(Some(v))?;
                *texts
                    .iter()
                    .find(|&&t| self.ed.doc.shapes[t].id == self.ed.doc.shapes[i].id)
                    .ok_or_else(|| format!("{} isn't text", self.ed.names[i]))?
            }
            None => {
                let sel = self.sel_indices();
                texts
                    .iter()
                    .copied()
                    .find(|&t| sel.iter().any(|&s| self.ed.doc.shapes.get(s).is_some_and(|x| x.id == self.ed.doc.shapes[t].id)))
                    .unwrap_or(texts[0])
            }
        };
        let format = match args.get("format").and_then(Value::as_str) {
            Some(f) => formats().find(|e| *e == f).ok_or_else(|| format!("format must be one of {}", formats().collect::<Vec<_>>().join(", ")))?,
            None => self.machine().and_then(|p| p.format).and_then(|f| formats().find(|e| *e == f)).unwrap_or("pes"),
        };
        let hoop = self.ed.doc.settings.hoop;
        let stems = personalise::file_stems(&names);
        let stop = AtomicBool::new(false);
        let warnings = |f: &Fit| f.warnings.iter().map(personalise::Warning::message).collect::<Vec<_>>();
        let folder = args.get("folder").and_then(Value::as_str);
        let worksheet = args.get("worksheet").and_then(Value::as_bool) == Some(true);
        if args.get("dry_run").and_then(Value::as_bool) == Some(true) {
            let folder = folder.and_then(|p| Some(self.resolve_agent_path(p).ok()?.0));
            let there = |stem: &String| {
                folder.as_ref().is_some_and(|d| {
                    let is = |ext: &str| d.join(format!("{stem}.{ext}")).exists();
                    is(format) || (worksheet && is("html"))
                })
            };
            let fits = personalise::fit_names(&self.ed.doc, text, &names, hoop, &stop, &|_, _| {});
            let rows: Vec<Value> = names.iter().zip(&stems).zip(fits).map(|((n, stem), f)| match f {
                Some(Ok(f)) => {
                    let mut r = json!({ "name": n, "file": format!("{stem}.{format}"), "text_mm": [round1(f.text_w_mm), round1(f.text_h_mm)], "design_mm": [round1(f.width_mm), round1(f.height_mm)], "warnings": warnings(&f) });
                    if there(stem) {
                        r["replaces"] = json!(true);
                    }
                    r
                }
                Some(Err(e)) => json!({ "name": n, "error": e }),
                None => json!({ "name": n, "error": "not checked" }),
            }).collect();
            let warned = rows.iter().filter(|r| r.get("error").is_some() || r["warnings"].as_array().is_some_and(|w| !w.is_empty())).count();
            return Ok(crate::mcp::ToolResult::json(&json!({ "names": names.len(), "with_warnings": warned, "hoop_mm": [hoop.0, hoop.1], "results": rows })));
        }
        let folder = match folder {
            Some(p) => self.agent_path(p)?,
            None => return Err("folder is required (or dry_run)".into()),
        };
        personalise::ready_folder(&folder).map_err(|e| format!("{e:#}"))?;
        let batch = Batch {
            text,
            format: format.to_string(),
            folder: folder.clone(),
            hoop_mm: hoop,
            worksheet: worksheet.then(|| self.worksheet_info()),
        };
        let out = personalise::export_names(&self.ed.doc, &names, &batch, &stop, &|_, _| {});
        let rows: Vec<Value> = out.iter().flatten().map(|o| {
            let mut r = json!({ "name": o.name, "files": o.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(), "stitches": o.stitches });
            if let Some(f) = &o.fit {
                r["design_mm"] = json!([round1(f.width_mm), round1(f.height_mm)]);
                r["warnings"] = json!(warnings(f));
            }
            if o.replaced {
                r["replaced"] = json!(true);
            }
            if let Some(e) = &o.error {
                r["error"] = json!(e);
            }
            r
        }).collect();
        let written = out.iter().flatten().filter(|o| o.error.is_none()).count();
        self.ws.status = trn!("Exported {n} name to {folder}", "Exported {n} names to {folder}", n = written, folder = folder.display());
        let replaced = out.iter().flatten().filter(|o| o.replaced).count();
        if replaced > 0 {
            self.ws.status.push_str(" · ");
            self.ws.status.push_str(&trn!("{n} replaced", "{n} replaced", n = replaced));
        }
        Ok(crate::mcp::ToolResult::json(&json!({ "written": written, "replaced": replaced, "of": names.len(), "folder": folder.display().to_string(), "results": rows })))
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Action;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::{Value, json};

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zigzag-export-names-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn text(r: &crate::mcp::ToolResult) -> String {
        r.content
            .iter()
            .filter_map(|c| match c {
                crate::mcp::Content::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    /// A badge: a patch, and a name on it.
    fn badge(s: &mut Studio) {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30"><rect id="patch" width="60" height="30" rx="6" fill="#336699"/></svg>"##;
        let r = s.run_tool("add_svg", &json!({ "svg": svg, "width_mm": 60.0, "replace": true }));
        assert!(!r.is_error, "{}", text(&r));
        let r = s.run_tool("add_text", &json!({ "text": "NAME", "font": "Bebas Neue", "size_mm": 10, "color": "#ffffff" }));
        assert!(!r.is_error, "{}", text(&r));
        s.ed.doc.settings.hoop = (100.0, 100.0);
    }

    #[test]
    fn the_agent_writes_a_file_for_each_name_and_says_whats_wrong() {
        let mut s = Studio::with_file(None, None);
        // No text: nothing to put the names in.
        let r = s.run_tool("export_names", &json!({ "names": ["Ava"], "dry_run": true }));
        assert!(r.is_error && text(&r).contains("no text"), "{}", text(&r));
        badge(&mut s);
        let before = s.ed.doc.xml.clone();

        // Checked only: sizes and warnings, nothing written.
        let r = s.run_tool(
            "export_names",
            &json!({ "text": "Ava\nZoë\nBARTHOLOMEW-ALEXANDER MONTGOMERY\nAva\n", "dry_run": true }),
        );
        assert!(!r.is_error, "{}", text(&r));
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(v["names"], 3, "{v}");
        assert_eq!(v["with_warnings"], 1, "{v}");
        assert_eq!(v["results"][1]["file"], "Zoe.pes");
        assert!(v["results"][2]["warnings"][0].as_str().unwrap().contains("wider than the hoop"), "{v}");

        // Written: a file each, and a worksheet each.
        let dir = scratch("tool");
        let r = s.run_tool(
            "export_names",
            &json!({ "names": ["Ava", " Leo ", ""], "folder": dir.to_str().unwrap(), "format": "dst", "worksheet": true }),
        );
        assert!(!r.is_error, "{}", text(&r));
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!((v["written"].as_u64(), v["of"].as_u64()), (Some(2), Some(2)), "{v}");
        for f in ["Ava.dst", "Ava.html", "Leo.dst", "Leo.html"] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        assert!(std::fs::read_to_string(dir.join("Leo.html")).unwrap().contains("Leo"));
        // Again, with another name: what's replaced is said, before and after.
        assert!(!text(&r).contains("\"replaced\":true") && v["replaced"] == 0, "{v}");
        let again = json!({ "names": ["Ava", "Maja"], "folder": dir.to_str().unwrap(), "format": "dst" });
        let mut dry = again.clone();
        dry["dry_run"] = json!(true);
        let v: Value = serde_json::from_str(&text(&s.run_tool("export_names", &dry))).unwrap();
        assert!(v["results"][0]["replaces"] == true && v["results"][1].get("replaces").is_none(), "{v}");
        let v: Value = serde_json::from_str(&text(&s.run_tool("export_names", &again))).unwrap();
        assert!(v["results"][0]["replaced"] == true && v["results"][1].get("replaced").is_none(), "{v}");
        assert_eq!((v["written"].as_u64(), v["replaced"].as_u64()), (Some(2), Some(1)), "{v}");
        assert!(s.ws.status.contains("1 replaced"), "{}", s.ws.status);
        // The open design is as it was.
        assert_eq!(s.ed.doc.xml, before);
        // Mistakes are said.
        // A folder name alone is made in the exports folder.
        s.prefs.exports_folder = Some(dir.join("exports"));
        let r = s.run_tool("export_names", &json!({ "names": ["Ava"], "folder": "Order 12", "format": "dst" }));
        assert!(!r.is_error && dir.join("exports").join("Order 12").join("Ava.dst").is_file(), "{}", text(&r));
        let r = s.run_tool("export_names", &json!({ "names": ["Ava"], "folder": "../up" }));
        assert!(r.is_error && text(&r).contains("absolute"));
        let r = s.run_tool("export_names", &json!({ "names": ["Ava"], "folder": dir.to_str().unwrap(), "format": "pen" }));
        assert!(r.is_error && text(&r).contains("format must be"));
        let r = s.run_tool("export_names", &json!({ "names": ["Ava"], "object": "patch", "dry_run": true }));
        assert!(r.is_error && text(&r).contains("isn't text"), "{}", text(&r));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_window_checks_previews_and_exports_off_the_ui_thread() {
        let mut h = Harness::builder()
            .with_size(egui::Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        // Not offered without a text.
        assert!(!h.state().action_enabled(Action::ExportNames));
        badge(h.state_mut());
        h.run_steps(2);
        assert!(h.state().action_enabled(Action::ExportNames));
        h.state_mut().run_action(Action::ExportNames);
        h.run_steps(1);
        let dir = scratch("window");
        {
            let w = h.state_mut().names_window.as_mut().expect("open");
            assert_eq!(w.format, "pes");
            w.folder = Some(dir.clone());
            w.set_list("Name,Order\nAva,1\nMAXIMILIANA THEODORA,2\n".into(), 0.0);
            assert_eq!(w.names, ["Ava", "MAXIMILIANA THEODORA"]);
        }
        // Measured and previewed by the workers, the window drawing on.
        let settled = |h: &Harness<'_, Studio>| {
            let w = h.state().names_window.as_ref().unwrap();
            w.fits.iter().all(Option::is_some) && w.preview.is_some()
        };
        for _ in 0..600 {
            if settled(&h) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            h.run_steps(1);
        }
        assert!(settled(&h), "never measured");
        {
            let w = h.state().names_window.as_ref().unwrap();
            let (name, r) = w.preview.as_ref().unwrap();
            assert_eq!(name, "MAXIMILIANA THEODORA", "the widest is previewed");
            assert!(r.as_ref().is_ok_and(|d| d.stitch_count() > 100));
            let wide = w.fits[1].as_ref().unwrap().as_ref().unwrap();
            assert!(matches!(wide.warnings[..], [personalise::Warning::WiderThanHoop { .. }]), "{:?}", wide.warnings);
            let (said, warn) = row_status(w, 1);
            assert!(warn && said.contains("wider than the hoop"), "{said}");
        }
        // Export: written on the workers; the window says how it went.
        h.get_by_label("Export").click();
        h.run_steps(1);
        for _ in 0..600 {
            if h.state().names_window.as_ref().unwrap().summary.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            h.run_steps(1);
        }
        let w = h.state().names_window.as_ref().unwrap();
        let summary = w.summary.clone().expect("finished");
        assert!(summary.contains("Wrote 2 files") && summary.contains("1 to look at"), "{summary}");
        assert!(dir.join("Ava.pes").is_file() && dir.join("MAXIMILIANA_THEODORA.pes").is_file());
        assert!(!summary.contains("replaced"), "{summary}");
        // Another list with one of the names in it: before it's exported,
        // its row and the line under the list say a file will be replaced.
        h.state_mut().names_window.as_mut().unwrap().set_list("Ava\nMaja\n".into(), 0.0);
        for _ in 0..600 {
            if settled(&h) && h.state().names_window.as_ref().unwrap().there.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            h.run_steps(1);
        }
        let w = h.state().names_window.as_ref().unwrap();
        assert!(row_status(w, 0).0.contains("replaces a file"), "{}", row_status(w, 0).0);
        assert!(!row_status(w, 1).0.contains("replaces"), "{}", row_status(w, 1).0);
        h.run_steps(1);
        h.get_by_label("1 file in the folder will be replaced");
        h.get_by_label("Export").click();
        h.run_steps(1);
        for _ in 0..600 {
            if h.state().names_window.as_ref().unwrap().summary.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            h.run_steps(1);
        }
        let summary = h.state().names_window.as_ref().unwrap().summary.clone().expect("finished");
        assert_eq!(summary, "Wrote 2 files \u{b7} 1 replaced");
        // Close: the summary stays in the status line.
        h.get_by_label("Close").click();
        h.run_steps(2);
        assert!(h.state().names_window.is_none());
        assert!(h.state().ws.status.contains("Wrote 2 files"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_folder_says_what_it_would_replace_after_an_export() {
        let mut h = Harness::builder()
            .with_size(egui::Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        badge(h.state_mut());
        h.run_steps(2);
        h.state_mut().run_action(Action::ExportNames);
        h.run_steps(1);
        fn until(h: &mut Harness<'_, Studio>, what: &str, done: impl Fn(&NamesWindow) -> bool) {
            for _ in 0..600 {
                if done(h.state().names_window.as_ref().unwrap()) {
                    h.run_steps(2);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                h.run_steps(1);
            }
            panic!("never {what}");
        }
        let (first, second) = (scratch("folder-one"), scratch("folder-two"));
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("Ava.pes"), "theirs").unwrap();
        let w = h.state_mut().names_window.as_mut().unwrap();
        w.folder = Some(first.clone());
        w.set_list("Ava".into(), 0.0);
        // (Not before the folder's been looked in.)
        assert!(!w.looked());
        until(&mut h, "measured", |w| w.looked() && w.fits.iter().all(Option::is_some));
        h.get_by_label("Export").click();
        h.run_steps(1);
        until(&mut h, "exported", |w| w.summary.is_some());
        assert!(first.join("Ava.pes").is_file());
        h.state_mut().names_folder_chosen(second.clone());
        until(&mut h, "looked", |w| w.looked());
        let w = h.state().names_window.as_ref().unwrap();
        assert!(w.summary.is_none() && row_status(w, 0).0.contains("replaces a file"), "{}", row_status(w, 0).0);
        h.get_by_label("1 file in the folder will be replaced");
        // One that can't be looked in says so.
        let not_a_folder = second.join("Ava.pes");
        h.state_mut().names_folder_chosen(not_a_folder);
        until(&mut h, "looked", |w| w.looked());
        assert!(h.query_all_by_label_contains("Couldn't read").next().is_some());
        assert_eq!(std::fs::read_to_string(second.join("Ava.pes")).unwrap(), "theirs");
        for dir in [first, second] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
