//! Lessons kept once they're over, for the person to open again from the
//! card the Agent panel's chat has for each (see `Entry::Lesson`).
//!
//! A lesson the panel's agent gives gets a card in the chat as it starts.
//! When it's over, its steps and the design as it was before its first step
//! are kept: in memory, and in ZigZag's settings folder (`lessons/<id>/`,
//! beside `chats/`, so the card still opens it after a restart). Writing
//! is done on a thread of its own; only the most recent [`MOST`] are kept.
//!
//! Opened again, it goes where it can without touching the person's work:
//! - their design is as it was before the lesson: played from its first
//!   step, on it, as it was given;
//! - it's as the lesson left it: open at its end, Replay (or Play it
//!   again) showing it all from the start;
//! - anything else: in a tab of its own, on the design it began from,
//!   theirs left as it is.

use super::*;
use serde_json::json;
use std::path::{Path, PathBuf};

/// Lessons kept on disk; older ones go.
pub(crate) const MOST: usize = 50;
const LESSON: &str = "lesson.json";
const START: &str = "start.svg";
const PICTURE: &str = "picture.png";
/// How wide a card's picture is made (pixels).
const PICTURE_PX: u32 = 640;

/// A lesson that's over, as it's kept.
pub(crate) struct Kept {
    pub(crate) id: String,
    /// What the agent gave: its title, video title and steps, as given.
    lesson: Value,
    pub(crate) steps: usize,
    /// The design before its first step.
    start: Before,
    /// The design as the lesson left it (none where it ended beside the
    /// person's own: what it left was on the copy).
    end: Option<u64>,
}

/// The lesson as given, as [`Lesson::read`] reads it.
fn given(l: &Lesson) -> Value {
    json!({
        "title": l.title,
        "practice": l.practice,
        "video_title": l.video_title,
        "steps": l.steps.iter().map(|s| s.given.clone()).collect::<Vec<_>>(),
    })
}

/// Where lessons are kept: ZigZag's settings folder (nowhere in a
/// rehearsal's copy, nor in tests, which say where if they want one).
fn usual_dir() -> Option<PathBuf> {
    if cfg!(test) || rehearse::on() { None } else { crate::dock::config_file("lessons") }
}

impl Teach {
    fn kept_dir(&self) -> Option<PathBuf> {
        #[cfg(test)]
        if let Some(d) = &self.kept_at {
            return Some(d.clone());
        }
        usual_dir()
    }

    /// How many steps the lesson of a card has, if it's still kept (none:
    /// it's gone, or was never kept). Looked for once per card.
    pub(crate) fn kept_steps(&mut self, id: &str) -> Option<usize> {
        if let Some(k) = self.kept.iter().find(|k| k.id == id) {
            return Some(k.steps);
        }
        if let Some(n) = self.kept_seen.get(id) {
            return *n;
        }
        let n = self.kept_dir().and_then(|d| {
            let v: Value = serde_json::from_slice(&std::fs::read(d.join(id).join(LESSON)).ok()?).ok()?;
            v["lesson"]["steps"].as_array().map(Vec::len)
        });
        self.kept_seen.insert(id.to_string(), n);
        n
    }

    /// The picture on a card: what its lesson made (none until it's been
    /// made, or where there's none). Its texture is made once.
    pub(crate) fn kept_picture(&mut self, ctx: &egui::Context, id: &str) -> Option<(egui::TextureHandle, Color32)> {
        if let Some(t) = self.picture_tex.get(id) {
            return t.clone();
        }
        let made = self.pictures.lock().ok().and_then(|m| m.get(id).cloned());
        let png = match made {
            Some(png) => png,
            // (Being made: looked for again next frame.)
            None if self.picture_due.as_deref() == Some(id) || self.pictures_making.lock().is_ok_and(|m| m.contains(id)) => {
                return None;
            }
            None => match self.kept_dir().and_then(|d| std::fs::read(d.join(id).join(PICTURE)).ok()) {
                Some(png) => png,
                None => {
                    self.picture_tex.insert(id.to_string(), None);
                    return None;
                }
            },
        };
        // (With its fabric's colour, from its corner, for the room round it.)
        let t = zigzag::trace::Image::decode(&png).ok().map(|img| {
            let small = crate::trace_ui::thumbnail(&img, Vec2::splat(PICTURE_PX as f32 / 2.0));
            let ground = small.pixels.first().copied().unwrap_or(Color32::WHITE);
            (ctx.load_texture(format!("lesson-picture-{id}"), small, egui::TextureOptions::LINEAR), ground)
        });
        self.picture_tex.insert(id.to_string(), t.clone());
        t
    }

    /// The card of the lesson that's open, if it has one.
    pub(crate) fn open_card(&self) -> Option<&str> {
        self.open.as_ref()?.card.as_deref()
    }
}

impl Studio {
    /// A lesson the Agent panel's agent began gets its card in the chat,
    /// once (not one opened again from its card, which has one).
    pub(crate) fn teach_card(&mut self) {
        if self.teach.rehearsing {
            return;
        }
        let Some(run) = &mut self.teach.open else { return };
        if !run.from_panel || run.card.is_some() {
            return;
        }
        let id = crate::history::new_id();
        let title = [&run.lesson.title, &run.lesson.video_title]
            .into_iter()
            .find(|t| !t.trim().is_empty())
            .map(|t| t.trim().to_string())
            .unwrap_or_else(|| tr("Lesson").to_string());
        run.card = Some(id.clone());
        // What was asked for it: the last thing the person wrote.
        let prompt = self
            .agent
            .log
            .iter()
            .rev()
            .find_map(|e| match e {
                crate::agent::Entry::You(t) => Some(t.trim().chars().take(300).collect()),
                _ => None,
            })
            .unwrap_or_default();
        self.agent.log.push(crate::agent::Entry::Lesson { id, title, prompt });
        // Kept from the start, as well as when it's been shown through
        // and when it's over: the card is in the chat from now, and the
        // app may be quit before the lesson ends.
        self.teach_keep();
    }

    /// Keep the open lesson as it is now, for its card to open again: as
    /// its card is made, as steps join it or replace some of it, when it's
    /// been shown through, and when it's over.
    pub(crate) fn teach_keep(&mut self) {
        let Some(run) = &self.teach.open else { return };
        let (Some(id), Some(start)) = (run.card.clone(), run.start.clone()) else { return };
        // Where it ended is the design in front only when that's the
        // lesson's: with another tab in front (its own closed from behind,
        // or steps joining it meanwhile), the end kept before stays.
        let here = !self.teach.away && run.rec == self.session.rec;
        let end = if !here {
            self.teach.kept.iter().find(|k| k.id == id).and_then(|k| k.end)
        } else {
            self.teach.split.is_none().then(|| lesson_key(&self.ed.doc))
        };
        let lesson = given(&run.lesson);
        let steps = run.lesson.steps.len();
        if self.teach.kept.iter().any(|k| k.id == id && k.steps == steps && k.end == end && k.lesson == lesson) {
            return;
        }
        if let Some(dir) = self.teach.kept_dir() {
            let doc = start.doc.clone();
            let file = json!({
                "lesson": lesson, "end": end.map(|k| k.to_string()),
                "controls": start.controls, "selection": start.indices(),
                "tool": crate::glossary::tool(start.tool).name,
            });
            let id = id.clone();
            // Serialize disk writes and pruning on a single worker so rapid
            // updates for the same lesson never race on `lesson.json.part`.
            let tx = self.teach.kept_writer.get_or_insert_with(|| {
                let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, String, Document, Value)>();
                let _ = std::thread::Builder::new().name("zigzag-kept".into()).spawn(move || {
                    for (dir, id, doc, file) in rx {
                        write(&dir, &id, &doc, &file);
                    }
                });
                tx
            });
            let _ = tx.send((dir, id, doc, file));
        }
        self.teach.kept.retain(|k| k.id != id);
        self.teach.kept_seen.remove(&id);
        self.teach.kept.push(Kept { id, lesson, steps, start, end });
        if self.teach.kept.len() > MOST {
            self.teach.kept.remove(0);
        }
    }

    /// The lesson of a card, opened again (see the module's note). `play`:
    /// played on; else it waits (for a video of it).
    /// False where it isn't kept any more.
    pub(crate) fn teach_reopen(&mut self, id: &str, play: bool) -> bool {
        if self.teach.film.is_some() || self.teach.making.is_some() || self.teach.away {
            return false;
        }
        if self.teach.open_card() == Some(id) {
            return true;
        }
        // (Another lesson opened from its card is over: what it set is put
        // back before this one sets its own.)
        if let Some((own, set)) = self.teach.open.as_mut().and_then(|r| r.own_controls.take()) {
            self.lesson_controls_back(&own, &set);
        }
        let kept = match self.teach.kept.iter().position(|k| k.id == id) {
            Some(i) => self.teach.kept.remove(i),
            None => match self.teach.kept_dir().and_then(|d| read(&d, id, self.ws.tool)) {
                Some(k) => k,
                None => {
                    self.teach.kept_seen.insert(id.to_string(), None);
                    return false;
                }
            },
        };
        let Ok(mut lesson) = Lesson::read(&kept.lesson, &self.prefs.shortcuts) else {
            self.teach.kept_seen.insert(id.to_string(), None);
            return false;
        };
        lesson.more = false;
        let n = lesson.steps.len();
        let now = lesson_key(&self.ed.doc);
        let start = kept.start.clone();
        let end = kept.end;
        let at_end = end == Some(now) && n > 0 && now != start.key;
        // Their design is neither where the lesson began nor where it
        // ended: the lesson opens on where it began, in a tab of its own,
        // theirs left as it is.
        if now != start.key && !at_end {
            let mut doc = start.doc.clone();
            doc.path = None;
            doc.name = if lesson.title.trim().is_empty() { tr("Lesson").to_string() } else { lesson.title.trim().to_string() };
            self.make_room_for_document();
            self.set_document(doc);
        }
        // A lesson of its own, not more of the one that's open.
        self.teach.asked_anew = true;
        // (How the person has the window, before the lesson's own tool and
        // view controls are taken: theirs again at its end.)
        let own = self.lesson_controls();
        if self.teach.was.is_none() {
            self.teach.was = Some(Was {
                tool: self.ws.tool,
                dock: self.dock.clone(),
                folds: self.prefs.folds.clone(),
            });
        }
        if !at_end {
            self.teach_restore(&start);
        }
        self.teach_start(lesson);
        self.teach.kept.push(kept);
        let Some(run) = &mut self.teach.open else { return false };
        run.card = Some(id.to_string());
        run.own_controls = Some((own, start.controls.clone()));
        run.start = Some(start.clone());
        run.before = vec![(0, start.clone())];
        if at_end {
            // As the lesson left it: open at its end, to play again.
            run.at = n;
            run.state = State::Done;
            run.playing = false;
        } else {
            // Where it began (their design, or its own tab): played on it.
            run.playing = play && !self.teach.start_paused;
        }
        true
    }

    /// The card's Video…: the lesson opened again, waiting, and saved as a
    /// video.
    pub(crate) fn teach_reopen_film(&mut self, id: &str) {
        if self.teach_reopen(id, false) {
            // (Paused before its first step: a video is played from the
            // start, and can't be begun while a step is being shown.)
            self.teach_play(false);
            self.teach_film_ask();
        }
    }
}

/// A kept lesson written to `dir/id/`, and the oldest beyond [`MOST`] let
/// go. (On a thread of its own.)
fn write(dir: &Path, id: &str, doc: &Document, file: &Value) {
    let here = dir.join(id);
    if std::fs::create_dir_all(&here).is_err() {
        return;
    }
    if crate::session::write_copy(doc, &here.join(START)).is_err() {
        return;
    }
    let part = here.join(format!("{LESSON}.part"));
    if std::fs::write(&part, file.to_string()).and_then(|()| std::fs::rename(&part, here.join(LESSON))).is_err() {
        return;
    }
    let Ok(all) = std::fs::read_dir(dir) else { return };
    let mut all: Vec<(std::time::SystemTime, PathBuf)> = all
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path()))
        .collect();
    if all.len() > MOST {
        all.sort();
        for (_, p) in &all[..all.len() - MOST] {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

/// A kept lesson read back from `dir/id/`.
fn read(dir: &Path, id: &str, tool: Tool) -> Option<Kept> {
    let here = dir.join(id);
    let v: Value = serde_json::from_slice(&std::fs::read(here.join(LESSON)).ok()?).ok()?;
    let doc = crate::session::read_copy(&here.join(START), "lesson").ok()?;
    let lesson = v["lesson"].clone();
    let steps = lesson["steps"].as_array()?.len();
    let end = v["end"].as_str().and_then(|s| s.parse().ok());
    let key = lesson_key(&doc);
    let tool = v["tool"].as_str().and_then(tool_named).unwrap_or(tool);
    let selected = v["selection"].as_array().into_iter().flatten()
        .filter_map(|i| doc.shapes.get(i.as_u64()? as usize).map(|s| s.uid)).collect();
    let start = Before { doc, key, tool, selected, controls: v["controls"].clone() };
    Some(Kept { id: id.to_string(), lesson, steps, start, end })
}

impl Studio {
    /// The open lesson has been shown through: a picture of what it made
    /// is due for its card, once its stitches are planned.
    pub(crate) fn teach_picture_due(&mut self) {
        if let Some(id) = self.teach.open_card() {
            self.teach.picture_due = Some(id.to_string());
        }
    }

    /// Each frame: a picture that's due, made once the stitches are
    /// planned (of the stitches); or at once, of the shapes as drawn,
    /// where the lesson is closing before they are.
    pub(crate) fn teach_picture_tick(&mut self, closing: bool) {
        let Some(id) = self.teach.picture_due.clone() else { return };
        if self.teach.open_card() != Some(id.as_str()) {
            self.teach.picture_due = None;
            return;
        }
        // (Of the lesson's design only: with another in front, it waits
        // for its own; closing from behind, there's none to take.)
        let here = !self.teach.away && self.teach.open.as_ref().is_some_and(|r| r.rec == self.session.rec);
        if !here {
            if closing {
                self.teach.picture_due = None;
            }
            return;
        }
        let stitches = self.plan_is_current();
        if !stitches && !closing {
            return;
        }
        self.teach.picture_due = None;
        let opt = zigzag::formats::preview::PreviewOptions {
            hoop_mm: None,
            hoop_shape: self.ed.doc.settings.hoop().shape,
            background: self.ed.doc.settings.cloth,
            show_jumps: false,
            thread_mm: self.prefs.preview_thread_mm,
            marks: Vec::new(),
            region: None,
            art: (!stitches).then(|| self.artwork()),
        };
        let design = self.ed.design.clone();
        let dir = self.teach.kept_dir();
        let ctx = self.egui_ctx.clone();
        let (made, making) = (self.teach.pictures.clone(), self.teach.pictures_making.clone());
        self.teach.picture_tex.remove(&id);
        if let Ok(mut m) = making.lock() {
            m.insert(id.clone());
        }
        std::thread::spawn(move || {
            if let Ok(png) = zigzag::formats::preview::render_png(&design, &opt, PICTURE_PX) {
                if let Some(dir) = dir {
                    let here = dir.join(&id);
                    let part = here.join(format!("{PICTURE}.part"));
                    let _ = std::fs::create_dir_all(&here)
                        .and_then(|()| std::fs::write(&part, &png))
                        .and_then(|()| std::fs::rename(&part, here.join(PICTURE)));
                }
                if let Ok(mut m) = made.lock() {
                    m.insert(id.clone(), png);
                }
            }
            if let Ok(mut m) = making.lock() {
                m.remove(&id);
            }
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }
}
