//! File › Export › Export All Formats…: the design as every machine file
//! ZigZag writes, in a folder or a `.zip` named after it, with a README
//! saying which machines read which, the worksheet and a preview picture
//! (see [`zigzag::formats::bundle`]). The menu's is encoded and written off
//! the UI thread; the agent's `export` with `"all"` waits for it.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use zigzag::formats::bundle;
use zigzag::i18n::tr;
use zigzag::{tr, trn};

use crate::app::Studio;

/// An Export All Formats being written: where, and its answer to come.
pub(crate) struct Writing {
    path: PathBuf,
    answer: mpsc::Receiver<Result<Exported, String>>,
}

/// What a [`Job`] wrote.
pub(crate) type Exported = (usize, Vec<&'static str>);

/// Everything the bundle is made from, taken from the studio: made into
/// files and written on any thread.
struct Job {
    design: zigzag::design::Design,
    stem: String,
    options: zigzag::formats::ExportOptions,
    worksheet: Option<zigzag::formats::worksheet::WorksheetInfo>,
    fabric: [u8; 3],
}

impl Job {
    /// Return the file count and the machine formats actually written.
    fn run(self, path: &Path) -> anyhow::Result<Exported> {
        let extras = match self.worksheet {
            Some(info) => bundle::Extras {
                worksheet_html: Some(zigzag::formats::worksheet::html(&self.design, &info)?),
                preview_png: Some(zigzag::formats::preview::render_png(
                    &self.design,
                    &bundle::preview_options(self.fabric),
                    bundle::PREVIEW_PX,
                )?),
            },
            None => bundle::Extras::default(),
        };
        let files = bundle::files(&self.design, &self.stem, &self.options, extras)?;
        bundle::write(path, &files)?;
        Ok((files.len(), bundle::formats_in(&files)))
    }
}

impl Studio {
    /// The bundle's files' name: the document's.
    pub(crate) fn bundle_stem(&self) -> String {
        bundle::file_stem(&self.ed.doc.name)
    }

    /// The save panel for Export All Formats: a zip named after the design
    /// (or, with `.zip` taken off the name, a folder).
    pub(crate) fn export_all_dialog(&mut self) {
        let req = crate::file_dialog::Request::save()
            .file_name(format!("{}.zip", self.bundle_stem()))
            .directory(self.export_dir());
        self.file_dialog(req, crate::file_dialog::Then::Export("all"));
    }

    fn bundle_job(&mut self, extras: bool) -> anyhow::Result<Job> {
        self.teach_own_design();
        self.require_plan()?;
        if self.ed.design.blocks.is_empty() {
            anyhow::bail!("there are no stitches to export");
        }
        let worksheet = if extras {
            Some(self.worksheet_info())
        } else {
            None
        };
        Ok(Job {
            design: self.ed.design.clone(),
            stem: self.bundle_stem(),
            options: self.ed.doc.settings.export_options(),
            worksheet,
            fabric: self.ed.doc.settings.cloth,
        })
    }

    /// Write the bundle at `path` now (the agent's `export`, which answers
    /// with what was written).
    pub(crate) fn export_all_to(&mut self, path: &Path, extras: bool) -> anyhow::Result<Exported> {
        self.bundle_job(extras)?.run(path)
    }

    /// Write the bundle at `path` off the UI thread (the menu's); the status
    /// line says when it's done.
    pub(crate) fn export_all_in_background(&mut self, path: PathBuf) {
        let job = match self.bundle_job(true) {
            Ok(job) => job,
            Err(e) => {
                self.ws.status = tr!("Couldn't export {file}: {error}", file = path.display(), error = e);
                return;
            }
        };
        let (tx, answer) = mpsc::channel();
        let (to, ctx) = (path.clone(), self.egui_ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job.run(&to).map_err(|e| format!("{e:#}")));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.ws.status = tr!("Exporting every format to {file}…", file = path.display());
        self.export_all_writing = Some(Writing { path, answer });
    }

    /// Say how a bundle being written went, once it has.
    pub(crate) fn poll_export_all(&mut self) {
        let Some(w) = &self.export_all_writing else {
            return;
        };
        let done = match w.answer.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(tr("it stopped before it was done").to_string()),
        };
        let file = w.path.display().to_string();
        self.ws.status = match done {
            Ok((n, formats)) => {
                let mut said = trn!("Exported {n} file to {file}", "Exported {n} files to {file}", n = n, file = file);
                let omitted = bundle::omitted(&formats);
                if !omitted.is_empty() {
                    let why = skipped_formats(&omitted);
                    said = format!("{said}. {why}");
                }
                said
            }
            Err(e) => tr!("Couldn't export {file}: {error}", file = file, error = e),
        };
        self.export_all_writing = None;
    }
}

pub(crate) fn skipped_formats(omitted: &str) -> String {
    tr!("Skipped {formats}. See README.txt for format limits.", formats = omitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn studio() -> Studio {
        let mut s = Studio::with_file(None, None);
        s.ed.doc.name = "Rose".into();
        let r = s.run_tool(
            "add_svg",
            &json!({ "svg": "<svg xmlns='http://www.w3.org/2000/svg'><rect x='-150' y='-100' width='300' height='200' fill='#c81e3c'/><circle r='60' fill='#1e7838'/></svg>" }),
        );
        assert!(!r.is_error, "{r:?}");
        s
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zigzag-export-all-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every file is written, and each machine file opens again.
    fn check(dir: &Path) {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for ext in bundle::FORMATS {
            let p = dir.join(format!("Rose.{ext}"));
            let bytes = std::fs::read(&p).unwrap_or_else(|_| panic!("no {} in {names:?}", p.display()));
            let f = zigzag::formats::read::read_stitch_file(&bytes, ext).unwrap();
            assert!(!f.blocks.is_empty(), "{ext}");
        }
        for n in ["Rose.inf", "README.txt", "Rose worksheet.html", "Rose.png"] {
            assert!(names.iter().any(|x| x == n), "no {n} in {names:?}");
        }
    }

    /// The menu's: written off the UI thread, said in the status line.
    #[test]
    fn the_menu_writes_a_folder_in_the_background() {
        let mut s = studio();
        let dir = scratch("menu").join("Rose");
        s.file_chosen(crate::file_dialog::Then::Export("all"), Some(dir.clone()), None);
        assert!(s.export_all_writing.is_some());
        let t = std::time::Instant::now();
        while s.export_all_writing.is_some() && t.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            s.poll_export_all();
        }
        assert!(s.ws.status.contains("Exported 10 files"), "{}", s.ws.status);
        check(&dir);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The agent's `export` with `"all"`: a zip, or a folder.
    #[test]
    fn the_agent_exports_all() {
        let mut s = studio();
        let dir = scratch("tool");
        let zip = dir.join("Rose.zip");
        let r = s.run_tool("export", &json!({ "format": "all", "path": zip.to_str().unwrap() }));
        assert!(!r.is_error, "{r:?}");
        assert!(zip.is_file());
        let folder = dir.join("Rose files");
        let r = s.run_tool("export", &json!({ "format": "all", "path": folder.to_str().unwrap() }));
        assert!(!r.is_error, "{r:?}");
        check(&folder);
        // Without the worksheet and picture.
        let bare = dir.join("bare");
        let r = s.run_tool("export", &json!({ "format": "all", "path": bare.to_str().unwrap(), "extras": false }));
        assert!(!r.is_error, "{r:?}");
        assert!(!bare.join("Rose.png").exists() && bare.join("Rose.pes").exists());
        // A name alone goes in the exports folder.
        s.prefs.exports_folder = Some(dir.join("exports"));
        let r = s.run_tool("export", &json!({ "format": "all", "path": "Rose.zip" }));
        assert!(!r.is_error, "{r:?}");
        assert!(dir.join("exports").join("Rose.zip").is_file());
        assert!(s.run_tool("export", &json!({ "format": "all", "path": "../Rose.zip" })).is_error);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
