//! File › Export › Export Sizes…: the design at the size of each hoop ticked, its
//! stitches worked out again for each, in one `.zip` (see
//! `zigzag::document::sizes` for how a size is made and written).
//!
//! The window lists the hoops (the document's machine's, then the standard
//! ones) with how big the design will be in each and what to look at:
//! that's worked out from one look at the design when the window opens.
//! Making the files is planning the design once a size, on worker threads:
//! the window keeps drawing, and each row says when its size is done.

use crate::app::Studio;
use crate::personalise::{Job, formats, spawn};
use crate::theme::{caption, pal_ui};
use eframe::egui::{self, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use zigzag::document::sizes::{self, Batch, Fit, Measure, Outcome};
use zigzag::document::{Document, format_hoop};
use zigzag::machine::profile::same_hoop;
use zigzag::{i18n::tr, tr, trn};

/// The hoops ticked when the window opens: the sizes most home machines
/// have between them, what an embroidery file is usually sold in.
const USUAL: [(f64, f64); 4] = [(100.0, 100.0), (130.0, 180.0), (160.0, 260.0), (200.0, 200.0)];

/// A hoop in the list.
struct Row {
    hoop: (f64, f64),
    name: String,
    on: bool,
    /// What the design will be in it (`None`: nothing to sew).
    fit: Option<Fit>,
    /// What came of making it.
    done: Option<Outcome>,
}

/// What the worker says as it goes.
enum Told {
    /// The size at this place in the list exported.
    Size(usize, Outcome),
    /// All of it: the zip's written, or why not.
    End(Result<(), String>),
}

/// The Export Sizes window.
pub struct SizesWindow {
    rows: Vec<Row>,
    /// A machine format, or every one.
    pub format: Option<&'static str>,
    pub worksheet: bool,
    /// The design as it was when the window opened (it's modal: nothing
    /// changes it meanwhile), shared with the worker.
    doc: Arc<Document>,
    /// Where to write, chosen: exporting starts as the window's next drawn.
    to: Option<PathBuf>,
    /// The rows being exported, and the work.
    exporting: Option<(Vec<usize>, Job<Told>)>,
    /// What the export came to.
    pub summary: Option<String>,
}

impl SizesWindow {
    fn new(doc: Document, hoops: Vec<((f64, f64), String)>, format: &'static str) -> Self {
        let measure: Measure = doc.measure_for_sizes();
        let rows = hoops
            .into_iter()
            .map(|(hoop, name)| Row {
                hoop,
                name,
                on: USUAL.iter().any(|&u| same_hoop(u, hoop)),
                fit: measure.fit(hoop),
                done: None,
            })
            .collect();
        SizesWindow {
            rows,
            format: Some(format),
            worksheet: false,
            doc: Arc::new(doc),
            to: None,
            exporting: None,
            summary: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.exporting.is_some()
    }

    /// Hoops ticked that the design can be made for.
    fn chosen(&self) -> Vec<usize> {
        (0..self.rows.len()).filter(|&i| self.rows[i].on && self.rows[i].fit.is_some()).collect()
    }

    /// What the last export came to isn't what the next will.
    fn forget_export(&mut self) {
        self.rows.iter_mut().for_each(|r| r.done = None);
        self.summary = None;
    }

    /// Each frame: take in what the worker has done.
    fn tick(&mut self) {
        let Some((order, job)) = &self.exporting else {
            return;
        };
        loop {
            match job.rx.try_recv() {
                Ok(Told::Size(k, o)) => {
                    if let Some(row) = order.get(k).and_then(|&i| self.rows.get_mut(i)) {
                        row.done = Some(o);
                    }
                }
                Ok(Told::End(r)) => {
                    // (Stop pressed as the zip was being written is too
                    // late: it's there.)
                    let stopped = r.is_err() && job.stop.load(Ordering::Relaxed);
                    self.summary = Some(self.summarise(r, stopped));
                    self.exporting = None;
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.summary = Some(tr("it stopped before it was done").to_string());
                    self.exporting = None;
                    return;
                }
            }
        }
    }

    fn summarise(&self, r: Result<(), String>, stopped: bool) -> String {
        if stopped {
            return tr("Stopped: nothing was written").to_string();
        }
        if let Err(e) = r {
            return tr!("Not written: {error}", error = e);
        }
        let made = self.rows.iter().filter(|r| r.done.as_ref().is_some_and(|o| o.error.is_none())).count();
        let failed = self.rows.iter().filter(|r| r.done.as_ref().is_some_and(|o| o.error.is_some())).count();
        let mut s = trn!("Exported {n} size", "Exported {n} sizes", n = made);
        if failed > 0 {
            s.push_str(" · ");
            s.push_str(&trn!("{n} couldn't be written", "{n} couldn't be written", n = failed));
        }
        s
    }

    /// Make the sizes ticked and write them to `path`, on a worker.
    fn export(&mut self, ctx: &egui::Context, path: PathBuf, info: zigzag::formats::worksheet::WorksheetInfo) {
        let order = self.chosen();
        if order.is_empty() || self.busy() {
            return;
        }
        self.forget_export();
        let batch = Batch {
            format: self.format.map(str::to_string),
            worksheet: self.worksheet.then_some(info),
        };
        let hoops: Vec<(f64, f64)> = order.iter().map(|&i| self.rows[i].hoop).collect();
        let doc = self.doc.clone();
        let job = spawn(ctx, move |send, stop| {
            let said = |i: usize, o: &Outcome| send(Told::Size(i, o.said()));
            let r = zigzag::design::caught(|| {
                sizes::export_sizes(&doc, &hoops, &batch, &path, stop, &said)
                    .map_err(|e| format!("{e:#}"))
                    .and_then(|made| match made.iter().find_map(|o| o.error.clone()) {
                        // (None of them could be made: no zip.)
                        Some(e) if made.iter().all(|o| o.error.is_some()) => Err(e),
                        _ => Ok(()),
                    })
            })
            .unwrap_or_else(|e| Err(crate::planner::panic_text(&e)));
            send(Told::End(r));
        });
        self.exporting = Some((order, job));
    }
}

/// A warning in the studio's language.
fn warning_text(w: &sizes::Warning) -> String {
    match w {
        sizes::Warning::OmittedFormat(ext) => crate::export_all::skipped_formats(&ext.to_uppercase()),
        sizes::Warning::SmallLetters { mm } => tr!(
            "Letters {size} tall: under {least}, hard to read",
            size = crate::units::fmt_mm(*mm),
            least = crate::units::fmt_mm(zigzag::document::personalise::LEGIBLE_MM)
        ),
        sizes::Warning::KeptStitches(n) => trn!(
            "{n} object keeps its own stitches: they're stretched, not worked out again",
            "{n} objects keep their own stitches: they're stretched, not worked out again",
            n = *n
        ),
    }
}

/// What a row says after its hoop and size, and whether it's something to
/// look at.
fn row_status(row: &Row) -> (String, bool) {
    if let Some(e) = row.done.as_ref().and_then(|o| o.error.as_ref()) {
        return (tr!("Not written: {error}", error = e), true);
    }
    let fit = row.done.as_ref().and_then(|o| o.fit.as_ref()).or(row.fit.as_ref());
    if let Some(f) = fit.filter(|f| !f.warnings.is_empty()) {
        return (f.warnings.iter().map(warning_text).collect::<Vec<_>>().join(" · "), true);
    }
    match (&row.done, fit) {
        (Some(o), _) => (
            trn!("{n} stitch", "{n} stitches", n = o.stitches)
                .replacen(&o.stitches.to_string(), &crate::widgets::fmt_int(o.stitches), 1),
            false,
        ),
        (None, Some(f)) => (format!("{:.0}%", f.scale * 100.0), false),
        (None, None) => (String::new(), false),
    }
}

impl Studio {
    /// Open File › Export › Export Sizes….
    pub fn open_sizes_window(&mut self) {
        // Sizes are keyed by dimensions. The current hoop takes precedence
        // over a rectangular menu entry of the same size.
        let here = self.ed.doc.settings.hoop();
        let mut hoops: Vec<((f64, f64), String)> = self.hoop_menu()
            .into_iter()
            .filter(|(h, ..)| h.shape == zigzag::hoop::HoopShape::Rect && !same_hoop(h.size(), here.size()))
            .map(|(h, name, _)| (h.size(), name))
            .collect();
        hoops.push((here.size(), crate::machines::shaped_hoop_name(here)));
        hoops.sort_by(|a, b| (a.0.0 * a.0.1).total_cmp(&(b.0.0 * b.0.1)));
        let format = self
            .machine()
            .and_then(|p| p.format)
            .and_then(|f| formats().find(|e| *e == f))
            .unwrap_or("pes");
        self.sizes_window = Some(SizesWindow::new(self.ed.doc.clone(), hoops, format));
    }

    /// The Export Sizes window, while it's open.
    pub fn sizes_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.sizes_window.take() else {
            return;
        };
        w.tick();
        if let Some(path) = w.to.take() {
            w.export(ctx, path, self.worksheet_info());
        }
        let (mut close, mut export) = (false, false);
        use crate::dialog;
        let modal = dialog::show_with(ctx, egui::Id::unique("export-sizes"), dialog::Place::Top, 22, |ui| {
            ui.set_width(520.0);
            dialog::heading(ui, tr("Export Sizes"));
            dialog::body(
                ui,
                tr("The design made to fill each hoop you tick, all in one .zip. Its stitches are worked out again for each size, not stretched."),
            );
            ui.add_space(8.0);
            let busy = w.busy();
            ui.add_enabled_ui(!busy, |ui| {
                if rows(ui, &mut w) {
                    w.forget_export();
                }
                ui.add_space(6.0);
                crate::theme::form(ui, "export-sizes-form", |fm| {
                    fm.row(tr("Format"), |ui, lid| {
                        let was = (w.format, w.worksheet);
                        let label = |f: Option<&str>| f.map_or_else(|| tr("All Formats").to_string(), str::to_uppercase);
                        egui::ComboBox::from_id_salt("export-sizes-format")
                            .selected_text(label(w.format))
                            .show_ui(ui, |ui| {
                                for f in formats().map(Some).chain([None]) {
                                    ui.selectable_value(&mut w.format, f, label(f));
                                }
                            })
                            .response
                            .labelled_by(lid);
                        ui.checkbox(&mut w.worksheet, tr("Worksheet for each"));
                        if (w.format, w.worksheet) != was {
                            w.forget_export();
                        }
                    });
                });
            });
            if let Some(s) = &w.summary {
                ui.add_space(4.0);
                caption(ui, s.clone());
            } else if let Some((order, _)) = &w.exporting {
                let n = order.iter().filter(|&&i| w.rows[i].done.is_some()).count();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(12.0));
                    caption(ui, tr!("Exported {n} of {total}", n = n, total = order.len()));
                });
            }
            dialog::buttons(ui, |ui| {
                if busy {
                    if dialog::secondary(ui, tr("Stop")).clicked()
                        && let Some((_, job)) = &w.exporting
                    {
                        job.stop.store(true, Ordering::Relaxed);
                    }
                } else {
                    let can = !w.chosen().is_empty();
                    if dialog::primary(ui, tr("Export…"), can).clicked() && can {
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
        if close {
            if let Some(s) = &w.summary {
                self.ws.status = s.clone();
            }
            return;
        }
        self.sizes_window = Some(w);
        if export {
            let req = crate::file_dialog::Request::save()
                .filter("ZIP", &["zip"])
                .file_name(format!("{} sizes.zip", self.bundle_stem()))
                .directory(self.export_dir());
            self.file_dialog(req, crate::file_dialog::Then::SizesZip);
        }
    }

    /// Where Export Sizes writes, chosen.
    pub(crate) fn sizes_zip_chosen(&mut self, path: &Path) {
        let mut path = path.to_path_buf();
        if !zigzag::formats::bundle::is_zip(&path) {
            path.as_mut_os_string().push(".zip");
            // (The save dialog asked about the name as it was typed, not
            // about this one.)
            if path.exists() {
                if let Some(w) = &mut self.sizes_window {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    w.forget_export();
                    w.summary = Some(tr!("{name} is already there: export again and choose it to replace it", name = name));
                }
                return;
            }
        }
        self.remember_export_folder(&path);
        if let Some(w) = &mut self.sizes_window {
            w.to = Some(path);
        }
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    /// The agent's `export_sizes`.
    pub(crate) fn tool_export_sizes(&mut self, args: &serde_json::Value) -> Result<crate::mcp::ToolResult, String> {
        use serde_json::{Value, json};
        let hoops: Vec<(f64, f64)> = match args.get("hoops").and_then(Value::as_array) {
            Some(list) => list
                .iter()
                .map(|h| {
                    h.as_str()
                        .and_then(zigzag::document::parse_hoop)
                        .ok_or_else(|| format!("{h} isn't a hoop: use WIDTHxHEIGHT in mm, e.g. \"130x180\", each side 10 to 1000"))
                })
                .collect::<Result<_, _>>()?,
            None => USUAL.to_vec(),
        };
        let hoops = sizes::tidy_hoops(&hoops);
        if hoops.is_empty() {
            return Err("no hoops: name at least one, e.g. [\"100x100\", \"130x180\"]".into());
        }
        let format = match args.get("format").and_then(Value::as_str) {
            Some("all") => None,
            Some(f) => Some(
                formats()
                    .find(|e| *e == f)
                    .ok_or_else(|| format!("format must be all or one of {}", formats().collect::<Vec<_>>().join(", ")))?,
            ),
            None => Some(self.machine().and_then(|p| p.format).and_then(|f| formats().find(|e| *e == f)).unwrap_or("pes")),
        };
        let row = |hoop: (f64, f64), fit: Option<&Fit>| {
            let mut r = json!({ "hoop": format_hoop(hoop) });
            if let Some(f) = fit {
                r["hoop_shape"] = json!(f.hoop.shape.id());
                r["design_mm"] = json!([(f.width_mm * 10.0).round() / 10.0, (f.height_mm * 10.0).round() / 10.0]);
                r["scale"] = json!((f.scale * 1000.0).round() / 1000.0);
                r["warnings"] = json!(f.warnings.iter().map(sizes::Warning::message).collect::<Vec<_>>());
            }
            r
        };
        if args.get("dry_run").and_then(Value::as_bool) == Some(true) {
            let m = self.ed.doc.measure_for_sizes();
            let rows: Vec<Value> = hoops
                .iter()
                .map(|&h| {
                    let fit = m.fit(h);
                    let mut r = row(h, fit.as_ref());
                    if fit.is_none() {
                        r["error"] = json!("there's nothing to fit in the hoop");
                    }
                    r
                })
                .collect();
            return Ok(crate::mcp::ToolResult::json(&json!({ "sizes": rows })));
        }
        let path = args.get("path").and_then(Value::as_str).ok_or("path is required (or dry_run)")?;
        let path = self.agent_path(path)?;
        let batch = Batch {
            format: format.map(str::to_string),
            worksheet: (args.get("worksheet").and_then(Value::as_bool) == Some(true)).then(|| self.worksheet_info()),
        };
        let made = sizes::export_sizes(&self.ed.doc, &hoops, &batch, &path, &AtomicBool::new(false), &|_, _| {})
            .map_err(|e| format!("{e:#}"))?;
        let written = made.iter().filter(|o| o.error.is_none()).count();
        let rows: Vec<Value> = made
            .iter()
            .map(|o| {
                let mut r = row(o.hoop_mm, o.fit.as_ref());
                r["stitches"] = json!(o.stitches);
                if let Some(e) = &o.error {
                    r["error"] = json!(e);
                }
                r
            })
            .collect();
        if written == 0 {
            return Err(format!("none of the sizes could be made: {}", made[0].error.as_deref().unwrap_or("nothing to sew")));
        }
        self.ws.status = trn!("Exported {n} size", "Exported {n} sizes", n = written);
        Ok(crate::mcp::ToolResult::json(&json!({ "written": written, "of": made.len(), "path": path.display().to_string(), "sizes": rows })))
    }
}

/// The hoops: a box to tick, how big the design will be, and its scale or
/// what to look at. Whether a tick changed.
fn rows(ui: &mut egui::Ui, w: &mut SizesWindow) -> bool {
    let p = pal_ui(ui);
    let h = 22.0;
    let mut changed = false;
    egui::ScrollArea::vertical()
        .id_salt("export-sizes-list")
        // (Every standard hoop, without scrolling.)
        .max_height(12.0 * (h + ui.spacing().item_spacing.y))
        .auto_shrink([false, true])
        .show_rows(ui, h, w.rows.len(), |ui, range| {
            for row in &mut w.rows[range] {
                let (said, warn) = row_status(row);
                ui.allocate_ui(Vec2::new(ui.available_width(), h), |ui| {
                    ui.horizontal(|ui| {
                        let col = |ui: &mut egui::Ui, wd: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                            ui.allocate_ui_with_layout(Vec2::new(wd, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.set_width(wd);
                                add(ui);
                            });
                        };
                        let can = row.fit.is_some();
                        col(ui, 235.0, &mut |ui| {
                            changed |= ui.add_enabled(can, egui::Checkbox::new(&mut row.on, row.name.as_str())).changed();
                        });
                        let fit = row.done.as_ref().and_then(|o| o.fit.as_ref()).or(row.fit.as_ref());
                        let size = fit.map_or(String::new(), |f| {
                            // (To the millimeter: its stitches decide the rest.)
                            crate::units::fmt_size(f.width_mm.round() * 10.0, f.height_mm.round() * 10.0)
                        });
                        col(ui, 95.0, &mut |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&size).size(12.0).color(p.secondary)).truncate());
                        });
                        let text = egui::RichText::new(said.clone()).size(11.0);
                        // (Something to look at is only worth saying of a
                        // size that's wanted.)
                        let warn = warn && row.on;
                        let text = if warn { text.color(p.warning) } else { text.color(p.secondary) };
                        let r = ui.add(egui::Label::new(text).truncate());
                        if warn {
                            r.on_hover_text(said);
                        }
                    });
                });
            }
        });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Action;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    fn harness() -> Harness<'static, Studio> {
        Harness::builder()
            .with_size(egui::Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None))
    }

    fn patch(s: &mut Studio) {
        s.ed.doc.name = "Rose".into();
        let r = s.run_tool(
            "add_svg",
            &json!({ "svg": "<svg xmlns='http://www.w3.org/2000/svg'><rect x='-150' y='-100' width='300' height='200' fill='#c81e3c'/></svg>" }),
        );
        assert!(!r.is_error, "{r:?}");
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zigzag-sizes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_round_current_hoop_replaces_the_same_size_square() {
        let mut s = Studio::with_file(None, None);
        patch(&mut s);
        let hoop = zigzag::hoop::Hoop::new(100., 100., zigzag::hoop::HoopShape::Round);
        s.ed.doc.settings.set_hoop(hoop, None);
        s.open_sizes_window();
        let w = s.sizes_window.as_ref().unwrap();
        let mut matches = w.rows.iter().filter(|r| same_hoop(r.hoop, hoop.size()));
        let row = matches.next().unwrap();
        assert_eq!(row.name, crate::machines::shaped_hoop_name(hoop));
        assert_eq!(row.fit.as_ref().unwrap().hoop, hoop);
        assert!(matches.next().is_none());
    }

    #[test]
    fn the_window_lists_hoops_and_exports_off_the_ui_thread() {
        let mut h = harness();
        h.run_steps(2);
        assert!(!h.state().action_enabled(Action::ExportSizes), "nothing to export yet");
        patch(h.state_mut());
        h.run_steps(2);
        assert!(h.state().action_enabled(Action::ExportSizes));
        h.state_mut().run_action(Action::ExportSizes);
        h.run_steps(2);
        {
            let w = h.state().sizes_window.as_ref().expect("open");
            assert_eq!((w.chosen().len(), w.format), (USUAL.len(), Some("pes")));
            let areas: Vec<f64> = w.rows.iter().map(|r| r.hoop.0 * r.hoop.1).collect();
            assert!(areas.is_sorted(), "smallest first: {areas:?}");
        }
        // Two of them: the others unticked.
        for r in &mut h.state_mut().sizes_window.as_mut().unwrap().rows {
            r.on = r.hoop == (100.0, 100.0) || r.hoop == (130.0, 180.0);
        }
        h.run_steps(1);
        let before = h.state().ed.doc.xml.clone();
        let dir = scratch("window");
        // (A name typed without .zip is given one.)
        h.state_mut().sizes_zip_chosen(&dir.join("Rose sizes"));
        for _ in 0..3000 {
            if h.state().sizes_window.as_ref().unwrap().summary.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            h.run_steps(1);
        }
        let w = h.state().sizes_window.as_ref().unwrap();
        assert_eq!(w.summary.as_deref(), Some("Exported 2 sizes"));
        let zip = std::fs::read(dir.join("Rose sizes.zip")).unwrap();
        for n in ["Rose_100x100.pes", "Rose_130x180.pes", "README.txt"] {
            assert!(zip.windows(n.len()).any(|b| b == n.as_bytes()), "{n}");
        }
        assert_eq!(h.state().ed.doc.xml, before, "the open design is left as it was");
        // The same name without .zip again: the file there isn't written
        // over, since nobody was asked.
        std::fs::write(dir.join("Rose sizes.zip"), "theirs").unwrap();
        h.state_mut().sizes_zip_chosen(&dir.join("Rose sizes"));
        let w = h.state().sizes_window.as_ref().unwrap();
        assert!(!w.busy() && w.to.is_none() && w.summary.as_deref().is_some_and(|s| s.contains("already there")), "{:?}", w.summary);
        assert_eq!(std::fs::read(dir.join("Rose sizes.zip")).unwrap(), b"theirs");
        h.state_mut().sizes_window.as_mut().unwrap().summary = Some("Exported 2 sizes".into());
        h.get_by_label("Close").click();
        h.run_steps(2);
        assert!(h.state().sizes_window.is_none());
        assert!(h.state().ws.status.contains("Exported 2 sizes"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_agent_exports_sizes_and_can_ask_first() {
        let mut s = Studio::with_file(None, None);
        patch(&mut s);
        let text = |r: &crate::mcp::ToolResult| format!("{r:?}");
        let r = s.run_tool("export_sizes", &json!({ "hoops": ["130x180", "100x100"], "dry_run": true }));
        assert!(!r.is_error && text(&r).contains("130x180"), "{r:?}");
        let r = s.run_tool("export_sizes", &json!({ "hoops": ["big"], "dry_run": true }));
        assert!(r.is_error && text(&r).contains("isn't a hoop"), "{r:?}");
        let dir = scratch("agent");
        let path = dir.join("Rose.zip");
        let r = s.run_tool("export_sizes", &json!({ "hoops": ["100x100"], "format": "all", "path": path.to_str().unwrap() }));
        assert!(!r.is_error && path.is_file(), "{r:?}");
        let r = s.run_tool("export_sizes", &json!({ "hoops": ["100x100"], "path": dir.join("Rose.pes").to_str().unwrap() }));
        assert!(r.is_error && text(&r).contains(".zip"), "{r:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
