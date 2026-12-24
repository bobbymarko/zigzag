//! File › Export, for your machine: its first row is the document's
//! machine with the file it reads ("JEF (Janome Memory Craft 550E)…",
//! ⌘E), so nobody has to know which format a machine takes. And Export's
//! save panel opens in the folder the last export went to: a USB stick
//! chosen once is where the next file goes, with a Return.
//!
//! (The Share and Export panel's list puts the machine first the same
//! way: see `chrome::export_list`.)
//!
//! A design too big for the machine is asked about before it's exported:
//! the machine may not open the file, and doesn't always say why.

use std::path::{Path, PathBuf};

use crate::app::Studio;
use eframe::egui;
use zigzag::hoop::{Hoop, HoopShape};
use zigzag::i18n::tr;
use zigzag::tr;

/// An export waiting for its answer (see [`Studio::export_prompt`]): the
/// format, the tab it's of, and why it's asked about.
pub(crate) struct Held {
    ext: &'static str,
    tab: u32,
    why: String,
}

impl Studio {
    /// File › Export › a format, wherever it's chosen: where to save it,
    /// after asking about a design that's too big for the machine.
    pub(crate) fn export_dialog(&mut self, ext: &'static str) {
        // (A worksheet is read, not sewn.)
        if ext != "html" {
            // (By the stitches that would be written, not those from
            // before an edit.)
            self.plan_now();
            if let Some(why) = self.too_big_to_export() {
                self.export_held = Some(Held { ext, tab: self.session.rec, why });
                return;
            }
        }
        self.export_panel(ext);
    }

    /// Why the machine may not open the design's file, if it's too big: it
    /// fits none of the machine's hoops, either way round, or the
    /// document's own hoop when there's no machine.
    fn too_big_to_export(&self) -> Option<String> {
        let b = self.design_bounds();
        if b.is_empty() {
            return None;
        }
        // (To the 0.1 mm a file is written in, and the size is shown in.)
        let (w, h) = (b.width().round(), b.height().round());
        let machine = self.machine().filter(|p| !p.hoops.is_empty());
        let hoops: Vec<Hoop> = machine.map_or_else(|| vec![self.ed.doc.settings.hoop()], |p| p.all_hoops().collect());
        // (In one with a shape, the stitches themselves: a round badge fits
        // a round hoop its box's corners don't.)
        let fits = |k: &Hoop| {
            k.fits_size(w / 10.0, h / 10.0, true)
                || (k.shape != HoopShape::Rect && k.holds(&self.ed.design.reach_in(k), 0.0, true))
        };
        if hoops.iter().any(fits) {
            return None;
        }
        let most = hoops.iter().max_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))?.size();
        let size = crate::units::fmt_size(w, h);
        let hoop = crate::units::fmt_size(most.0 * 10.0, most.1 * 10.0);
        Some(match machine {
            Some(p) => tr!(
                "It's {size}. {machine} sews up to {hoop}, so it may not open the file.",
                size = size,
                machine = p.name,
                hoop = hoop
            ),
            None => tr!(
                "It's {size}. The hoop is {hoop}, so your machine may not open the file.",
                size = size,
                hoop = hoop
            ),
        })
    }

    /// "This design is too big for the hoop." before it's exported. Enter
    /// is Cancel, so that ⌘E and Return out of habit don't go past it.
    pub(crate) fn export_prompt(&mut self, ctx: &egui::Context) {
        use crate::dialog;
        let rec = self.session.rec;
        let Some(held) = self.export_held.take_if(|h| h.tab == rec) else {
            // (Another document came in front: it was about the one before.)
            self.export_held = None;
            return;
        };
        let (mut go, mut cancel) = (false, false);
        let modal = dialog::show(
            ctx,
            egui::Id::unique("export-too-big-prompt"),
            dialog::Place::Center,
            |ui| {
                dialog::heading(ui, tr("This design is too big for the hoop."));
                dialog::body(ui, &held.why);
                dialog::buttons(ui, |ui| {
                    cancel = dialog::primary(ui, tr("Cancel"), true).clicked() || dialog::enter(ui);
                    dialog::apart(ui, |ui| {
                        go = dialog::secondary(ui, tr("Export Anyway")).clicked();
                    });
                });
            },
        );
        if go {
            self.export_panel(held.ext);
        } else if !cancel && !modal.should_close() {
            self.export_held = Some(held);
        }
    }

    /// The file the document's machine reads (or, for a document set up
    /// for none, the machine new documents start on): None with no machine,
    /// or one whose file isn't known, or the Skitch's raw stream (Send's).
    pub(crate) fn machine_format(&self) -> Option<&'static str> {
        let id = self
            .ed
            .doc
            .settings
            .machine
            .as_deref()
            .or(self.ws.machines.current.as_deref())?;
        self.ws.machines.find(id)?.format.filter(|f| *f != "pen")
    }

    /// Export's first row: the machine's file and the machine
    /// ("JEF (Janome Memory Craft 550E)…"); None when there's no such row.
    pub(crate) fn machine_export_label(&self) -> Option<String> {
        let ext = self.machine_format()?;
        let id = self
            .ed
            .doc
            .settings
            .machine
            .as_deref()
            .or(self.ws.machines.current.as_deref())?;
        let name = self.ws.machines.find(id)?.name.clone();
        Some(tr!("{format} ({machine})…", format = ext.to_uppercase(), machine = name))
    }

    /// Where Export's save panel opens: the folder the last export went
    /// to, while it's there (a stick plugged in); else the design's.
    pub(crate) fn export_dir(&self) -> Option<PathBuf> {
        self.prefs
            .export_folder
            .clone()
            .filter(|d| d.is_dir())
            .or_else(|| self.doc_dir())
    }

    /// An export was saved at `path`: its folder is where the next opens.
    pub(crate) fn remember_export_folder(&mut self, path: &Path) {
        let Some(dir) = path.parent().filter(|d| d.is_absolute()) else {
            return;
        };
        if self.prefs.export_folder.as_deref() != Some(dir) {
            self.prefs.export_folder = Some(dir.to_path_buf());
            self.prefs.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Action;
    use crate::file_dialog::Then;
    use serde_json::json;

    fn studio() -> Studio {
        let mut s = Studio::with_file(None, None);
        s.ed.doc.name = "Rose".into();
        let r = s.run_tool(
            "add_svg",
            &json!({ "svg": "<svg xmlns='http://www.w3.org/2000/svg'><rect x='-150' y='-100' width='300' height='200' fill='#c81e3c'/></svg>" }),
        );
        assert!(!r.is_error, "{r:?}");
        s.choose_machine(Some("janome-550e"));
        s
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zigzag-machine-first-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The row names the machine and its file, follows the machine, and
    /// isn't there without one whose file is known.
    #[test]
    fn the_row_is_the_machine_and_its_file() {
        let mut s = studio();
        assert_eq!(s.machine_format(), Some("jef"));
        assert_eq!(s.machine_export_label().as_deref(), Some("JEF (Janome Memory Craft 550E)…"));
        assert!(s.action_enabled(Action::ExportForMachine));
        s.choose_machine(Some("melco-summit"));
        assert!(s.machine_export_label().unwrap().starts_with("EXP ("));
        s.choose_machine(Some("viking-jade-35"));
        s.ws.machines.current = None;
        assert_eq!(s.machine_export_label(), None);
        assert!(!s.action_enabled(Action::ExportForMachine));
        // (⌘E is the row's, in the list every shortcut is found in.)
        assert!(crate::commands::all_actions().iter().any(|(a, _, sc)| {
            *a == Action::ExportForMachine && sc.is_some_and(|sc| sc.cmd && sc.key == eframe::egui::Key::E)
        }));
    }

    /// An export's folder is where the next one's panel opens, while it's
    /// there; a stick that's been pulled out falls back to the design's.
    #[test]
    fn the_panel_opens_where_the_last_export_went() {
        let mut s = studio();
        s.prefs.export_folder = None;
        assert_eq!(s.export_dir(), s.doc_dir());
        let stick = scratch("stick").join("NO NAME");
        std::fs::create_dir_all(&stick).unwrap();
        s.file_chosen(Then::Export("jef"), Some(stick.join("Rose.jef")), None);
        assert!(stick.join("Rose.jef").is_file(), "{}", s.ws.status);
        assert_eq!(s.prefs.export_folder.as_deref(), Some(stick.as_path()));
        assert_eq!(s.export_dir().as_deref(), Some(stick.as_path()));
        std::fs::remove_dir_all(&stick).unwrap();
        assert_eq!(s.export_dir(), s.doc_dir());
        let _ = std::fs::remove_dir_all(stick.parent().unwrap());
    }

    /// The window's own File menu (Windows, Linux) shows the row first in
    /// Export, with a line under it.
    #[test]
    fn the_drawn_menu_has_the_row() {
        use eframe::egui::Vec2;
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(Vec2::new(900.0, 700.0))
            .build_ui_state(|ui, s: &mut Studio| s.menu_bar(ui), studio());
        h.get_by_label("File").click();
        h.run_steps(4);
        h.get_by_label("Export").click();
        h.run_steps(4);
        use egui_kittest::kittest::NodeT;
        let labels: Vec<String> = h
            .query_all_by_role(eframe::egui::accesskit::Role::Button)
            .filter_map(|n| n.accesskit_node().label())
            .filter(|l| l.contains("JEF"))
            .collect();
        assert_eq!(labels.first().map(String::as_str), Some("JEF (Janome Memory Craft 550E)… Ctrl+E"), "{labels:?}");
    }

    /// The Skitch's stream is sent to it, and no machine opens it as a
    /// file: neither list has it, for a Skitch either. A machine whose
    /// file is known still comes first in the panel.
    #[test]
    fn pen_isnt_offered_as_a_file() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::{NodeT, Queryable};
        assert!(!crate::commands::all_actions().iter().any(|(a, ..)| *a == Action::Export("pen")));
        assert!(crate::commands::all_actions().iter().any(|(a, ..)| *a == Action::Export("pes")));
        for (machine, first) in [("brother-skitch", "PES "), ("janome-550e", "JEF Janome Memory Craft 550E")] {
            let mut s = studio();
            s.choose_machine(Some(machine));
            let mut h = Harness::builder()
                .with_size(egui::Vec2::new(420.0, 700.0))
                .build_ui_state(|ui, s: &mut Studio| { s.export_list(ui); }, s);
            h.run_steps(3);
            let rows: Vec<String> = h
                .query_all_by_role(egui::accesskit::Role::Button)
                .filter_map(|n| n.accesskit_node().label())
                .collect();
            assert!(rows[0].starts_with(first), "{machine}: {rows:?}");
            assert!(!rows.iter().any(|r| r.starts_with("PEN")), "{machine}: {rows:?}");
            assert_eq!(h.query_by_label("Your machine").is_some(), machine != "brother-skitch");
        }
    }

    /// A design `w` × `h` mm on `machine`.
    fn sized(machine: Option<&str>, w: f64, h: f64) -> Studio {
        let mut s = Studio::with_file(None, None);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="#0a55a3"/></svg>"##
        );
        s.set_document(zigzag::document::Document::from_svg(&svg, "Rose", None).unwrap());
        s.choose_machine(machine);
        s
    }

    #[test]
    fn only_a_design_no_hoop_of_the_machine_takes_is_asked_about() {
        let why = |machine, w, h| {
            let mut s = sized(machine, w, h);
            s.plan_now();
            s.too_big_to_export()
        };
        let said = why(Some("brother-4x4"), 120.0, 60.0).unwrap();
        assert!(said.contains("Brother 4×4 (PE545, SE600 class) sews up to 100 × 100 mm"), "{said}");
        assert_eq!(why(Some("brother-4x4"), 90.0, 90.0), None);
        // In another of its hoops, or turned on the machine, it fits.
        assert_eq!(why(Some("brother-5x7"), 120.0, 60.0), None);
        assert_eq!(why(Some("brother-5x7"), 170.0, 90.0), None);
        assert!(why(Some("brother-5x7"), 170.0, 150.0).unwrap().contains("130 × 180 mm"));
        // With no machine, the document's hoop.
        let mut s = sized(None, 120.0, 60.0);
        s.ed.doc.settings.hoop = (100.0, 100.0);
        s.plan_now();
        assert!(s.too_big_to_export().unwrap().contains("The hoop is 100 × 100 mm"));
        s.ed.doc.settings.hoop = (130.0, 180.0);
        assert_eq!(s.too_big_to_export(), None);
    }

    /// Asked before the save panel: Enter and Cancel write nothing, Export
    /// Anyway goes on to it. (`teach.file` stands in for the system's
    /// panel: the file it would have chosen.)
    #[test]
    fn a_design_too_big_is_exported_only_when_told_to() {
        use eframe::egui::{Key, Vec2};
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        const ASKED: &str = "This design is too big for the hoop.";
        let dir = scratch("too-big");
        let file = dir.join("Rose.pes");
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), sized(Some("brother-4x4"), 120.0, 60.0));
        h.run_steps(5);
        h.state_mut().teach.file = Some(file.clone());
        for by_key in [true, false] {
            h.state_mut().run_action(Action::Export("pes"));
            h.run_steps(3);
            assert!(h.query_by_label(ASKED).is_some() && h.state().asking());
            if by_key {
                h.key_press(Key::Enter);
            } else {
                h.get_by_label("Cancel").click();
            }
            h.run_steps(3);
            assert!(h.query_by_label(ASKED).is_none() && !h.state().asking());
            assert!(!file.exists() && h.state().teach.file.is_some(), "nothing was written");
        }
        h.state_mut().run_action(Action::Export("pes"));
        h.run_steps(3);
        h.get_by_label("Export Anyway").click();
        h.run_steps(3);
        assert!(h.query_by_label(ASKED).is_none());
        assert!(file.is_file(), "{}", h.state().ws.status);
        // Made to fit, it goes straight to the panel: by its new stitches,
        // though no frame has been drawn since.
        let small = dir.join("Small.pes");
        let s = h.state_mut();
        s.run_action(Action::SelectAll);
        s.run_action(Action::FitToHoop);
        assert!(!s.plan_is_current(), "still the stitches from before");
        s.teach.file = Some(small.clone());
        s.run_action(Action::Export("pes"));
        assert!(s.export_held.is_none() && small.is_file(), "{}", s.ws.status);
        let _ = std::fs::remove_dir_all(dir);
    }
}
