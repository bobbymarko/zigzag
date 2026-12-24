//! Machines: the ones ZigZag comes with and the ones you add, kept in a
//! file between launches. Which machine a document is set up for picks
//! its hoop, file format, shortest stitch and lock stitches.

use crate::document::{DEFAULT_MIN_STITCH_MM, Settings};
use crate::formats::Lock;
use crate::limits::{self, Limits};
use crate::hoop::{Hoop, HoopShape};
use crate::machine::accessory;
use crate::machine::profile::{self, Profile};
use super::Editor;
use super::workspace::Workspace;
use crate::i18n::{tr, trc};
use std::path::PathBuf;

/// The brand your own machines are listed under.
pub const YOURS: &str = "Your machines";

#[derive(Clone, Debug, Default)]
pub struct Machines {
    /// Machines you've made, or changed from one of ZigZag's: yours.
    pub mine: Vec<Profile>,
    /// ZigZag's machines that you have (their ids, as added): yours too,
    /// as they come (see [`Machines::yours`]).
    pub added: Vec<String>,
    /// The app's machine (an id), if any: every tab's, and new documents'
    /// (see `Studio::follow_app_machine`).
    pub current: Option<String>,
    /// The machine ZigZag starts on (an id), chosen in Settings ›
    /// Machines; none for Automatic (see [`Machines::default_machine`]).
    pub default: Option<String>,
    path: Option<PathBuf>,
    /// Called on every save (the studio's, to sync them).
    pub on_save: Option<fn()>,
}

impl Machines {
    /// Use the machine format's longest stitch while retaining the
    /// person's other check limits, including the room around the hoop.
    pub fn check_limits(&self, settings: &Settings, mut limits: Limits) -> Limits {
        limits.longest_stitch = settings.machine.as_deref()
            .and_then(|id| self.find(id))
            .and_then(|p| p.format)
            .and_then(crate::formats::longest_stitch_mm)
            .unwrap_or(limits::LONGEST_STITCH_MM);
        limits
    }

    /// Read the same profiles from disk and sync. If a custom machine now
    /// has a built-in id, keep the built-in version among the user's machines.
    fn load_mine(&mut self, v: &serde_json::Value) -> Vec<String> {
        let (taken, mut mine): (Vec<Profile>, Vec<Profile>) = profile::parse_list(v)
            .into_iter()
            .partition(|p| profile::builtin().iter().any(|b| b.id == p.id));
        // Older profiles can inherit their model's speed. Keep explicit overrides.
        for p in &mut mine {
            if p.spm.is_none() {
                p.spm = self.model_of(p).and_then(|model| model.spm);
            }
            // (And the shapes of its hoops, known since 0.1.28.)
            if let Some(model) = self.model_of(p).cloned() {
                p.take_shapes(&model);
            }
        }
        self.mine = mine;
        taken.into_iter().map(|p| p.id).collect()
    }

    /// The machines kept in `path` (none yet: ZigZag's first).
    pub fn load_from(path: Option<PathBuf>) -> Machines {
        let mut m = Machines {
            path: path.clone(),
            ..Default::default()
        };
        let Some(v) = path
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            // Nothing kept yet (a new install): new documents start on the
            // first of ZigZag's machines, the Skitch, until another is
            // chosen.
            m.current = profile::builtin().first().map(|p| p.id.clone());
            m.added = m.current.iter().cloned().collect();
            return m;
        };
        let taken = m.load_mine(&v);
        m.current = v["current"]
            .as_str()
            .filter(|id| m.find(id).is_some())
            .map(str::to_string);
        m.default = v["default"]
            .as_str()
            .filter(|id| m.find(id).is_some())
            .map(str::to_string);
        m.added = match v["added"].as_array() {
            Some(list) => list
                .iter()
                .filter_map(|id| id.as_str())
                .filter(|id| profile::builtin().iter().any(|b| b.id == *id))
                .fold(Vec::new(), |mut v, id| {
                    if !v.iter().any(|x| x == id) {
                        v.push(id.to_string());
                    }
                    v
                }),
            // (Kept before there was a list of yours: the machines of
            // ZigZag's it was set to start on, and was using.)
            None => [&m.default, &m.current]
                .into_iter()
                .flatten()
                .filter(|id| !m.is_mine(id))
                .cloned()
                .fold(Vec::new(), |mut v, id| {
                    if !v.contains(&id) {
                        v.push(id);
                    }
                    v
                }),
        };
        for id in taken {
            if !m.added.contains(&id) {
                m.added.push(id);
            }
        }
        // Starting on the default, where there is one. (On Automatic, not
        // over Any machine: chosen, it was kept as no machine, and stays.)
        let any_machine = v.get("current").is_some_and(|c| c.is_null());
        if (m.default.is_some() || !any_machine)
            && let Some(d) = m.default_machine()
        {
            m.current = Some(d.to_string());
        }
        m
    }

    /// The machine ZigZag starts on: the one chosen in Settings, else (on
    /// Automatic) your machine if you've made just one, else none (it
    /// starts on the one last used).
    pub fn default_machine(&self) -> Option<&str> {
        match &self.default {
            Some(id) if self.find(id).is_some() => Some(id),
            _ => match self.yours().as_slice() {
                [only] => Some(&only.id),
                _ => None,
            },
        }
    }

    /// Your machines: ZigZag's that you have, then those you've made.
    pub fn yours(&self) -> Vec<&Profile> {
        self.added
            .iter()
            .filter_map(|id| profile::builtin().iter().find(|b| b.id == *id))
            .chain(&self.mine)
            .collect()
    }

    pub fn is_yours(&self, id: &str) -> bool {
        self.is_mine(id) || self.added.iter().any(|a| a == id)
    }

    /// Make machine `id` one of yours without saving yet.
    pub fn adopt_unsaved(&mut self, id: &str) -> bool {
        if self.is_yours(id) || self.find(id).is_none() {
            return false;
        }
        self.added.push(id.to_string());
        true
    }

    /// Make machine `id` one of yours (one of ZigZag's, chosen or added
    /// from the catalogue). True if it wasn't.
    pub fn adopt(&mut self, id: &str) -> bool {
        if !self.adopt_unsaved(id) {
            return false;
        }
        self.save();
        true
    }

    /// Take machine `id` off your machines: one of ZigZag's goes back to
    /// the catalogue, one you made is forgotten. The app's machine, if it
    /// was this one, becomes your first.
    pub fn let_go(&mut self, id: &str) {
        self.added.retain(|a| a != id);
        if self.is_mine(id) {
            self.mine.retain(|p| p.id != id);
        }
        if self.default.as_deref() == Some(id) {
            self.default = None;
        }
        if self.current.as_deref() == Some(id) {
            self.current = self.yours().first().map(|p| p.id.clone());
        }
        self.save();
    }

    /// The model of ZigZag's that machine `p` is (or was made from), if
    /// it's one.
    pub fn model_of<'a>(&'a self, p: &'a Profile) -> Option<&'a Profile> {
        let id = p.based_on.as_deref().unwrap_or(&p.id);
        profile::builtin().iter().find(|b| b.id == id)
    }

    /// Model `id` of ZigZag's added to your machines: as it comes the
    /// first time, then (another of the same machine) yours, named with a
    /// number to tell it apart. Its id.
    pub fn add_model(&mut self, id: &str) -> Option<String> {
        // (One you've changed is still that model.)
        let have = self
            .yours()
            .iter()
            .any(|p| self.model_of(p).is_some_and(|m| m.id == id));
        if !have {
            return self.adopt(id).then(|| id.to_string());
        }
        let base = self.find(id)?.name.clone();
        let mut n = 2;
        let names: Vec<String> = self.yours().iter().map(|p| p.name.clone()).collect();
        while names.contains(&format!("{base} {n}")) {
            n += 1;
        }
        let new = self.duplicate_unsaved(id)?;
        if let Some(m) = self.mine_mut(&new) {
            m.name = format!("{base} {n}");
        }
        self.save();
        Some(new)
    }

    /// One of ZigZag's machines you have, made yours to change: a copy
    /// under the same name, in its place (the app's machine and the
    /// default follow). Its id; one already yours keeps its own.
    pub fn make_own(&mut self, id: &str) -> Option<String> {
        if self.is_mine(id) {
            return Some(id.to_string());
        }
        let from = self.find(id)?.clone();
        let new = self.duplicate_unsaved(id)?;
        if let Some(m) = self.mine_mut(&new) {
            m.name = from.name.clone();
        }
        self.added.retain(|a| a != id);
        for slot in [&mut self.current, &mut self.default] {
            if slot.as_deref() == Some(id) {
                *slot = Some(new.clone());
            }
        }
        self.save();
        Some(new)
    }

    /// Your machines and their hoops, as kept (synced as they are; the
    /// machine new documents start with is synced on its own).
    pub fn mine_json(&self) -> serde_json::Value {
        serde_json::json!({
            "machines": self.mine.iter().map(Profile::to_json).collect::<Vec<_>>(),
            "added": self.added,
        })
    }

    /// Your machines, from what `mine_json` wrote (another computer's).
    pub fn set_mine_json(&mut self, v: &serde_json::Value) {
        let taken = self.load_mine(v);
        if let Some(list) = v["added"].as_array() {
            self.added = list
                .iter()
                .filter_map(|id| id.as_str())
                .filter(|id| profile::builtin().iter().any(|b| b.id == *id))
                .fold(Vec::new(), |mut v, id| {
                    if !v.iter().any(|x| x == id) {
                        v.push(id.to_string());
                    }
                    v
                });
        }
        for id in taken {
            if !self.added.contains(&id) {
                self.added.push(id);
            }
        }
        if self
            .current
            .as_deref()
            .is_some_and(|id| self.find(id).is_none())
        {
            self.current = profile::builtin().first().map(|p| p.id.clone());
        }
    }

    pub fn save(&self) {
        if let Some(f) = self.on_save {
            f();
        }
        let Some(path) = &self.path else { return };
        let v = serde_json::json!({
            "current": self.current,
            "default": self.default,
            "added": self.added,
            "machines": self.mine.iter().map(Profile::to_json).collect::<Vec<_>>(),
        });
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::safe_write::write(path, serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes());
    }

    /// Every machine: ZigZag's, then yours.
    pub fn all(&self) -> impl Iterator<Item = &Profile> {
        profile::builtin().iter().chain(&self.mine)
    }

    /// The brand a machine is listed under: yours under [`YOURS`], ZigZag's
    /// under its maker.
    pub fn brand_of(&self, p: &Profile) -> String {
        if self.is_mine(&p.id) {
            YOURS.into()
        } else if p.brand.is_empty() {
            "Other".into()
        } else {
            p.brand.clone()
        }
    }

    pub fn find(&self, id: &str) -> Option<&Profile> {
        self.all().find(|p| p.id == id)
    }

    /// The machine with this id, or (any case) this name.
    pub fn named(&self, name: &str) -> Option<&Profile> {
        let n = name.trim();
        self.find(n)
            .or_else(|| self.all().find(|p| p.name.eq_ignore_ascii_case(n)))
    }

    pub fn is_mine(&self, id: &str) -> bool {
        self.mine.iter().any(|p| p.id == id)
    }

    fn mine_mut(&mut self, id: &str) -> Option<&mut Profile> {
        self.mine.iter_mut().find(|p| p.id == id)
    }

    fn add_unsaved(&mut self, name: &str, hoop: (f64, f64)) -> String {
        let base = profile::slug(name);
        let mut id = base.clone();
        let mut n = 2;
        while self.find(&id).is_some() {
            id = format!("{base}-{n}");
            n += 1;
        }
        self.mine.push(Profile::new(id.clone(), name, hoop));
        id
    }

    /// Add a machine of your own called `name`, with one hoop. Returns its
    /// id (the name's, numbered if another machine has it).
    pub fn add(&mut self, name: &str, hoop: (f64, f64)) -> String {
        let id = self.add_unsaved(name, hoop);
        self.save();
        id
    }

    /// [`Machines::add`] from a document: its hoop, and its shortest
    /// stitch and locks where they aren't the usual.
    pub fn add_from(&mut self, name: &str, s: &Settings) -> String {
        let id = self.add_unsaved(name, s.hoop);
        if let Some(m) = self.mine_mut(&id) {
            take_stitch_rules(m, s);
        }
        self.save();
        id
    }

}

impl Machines {
    /// Put one of your machines, changed, in place of what it was (by its
    /// id). False if it isn't one of yours: ZigZag's own aren't changed.
    pub fn replace(&mut self, p: Profile) -> bool {
        match self.mine_mut(&p.id.clone()) {
            Some(m) => {
                *m = p;
                true
            }
            None => false,
        }
    }

    fn duplicate_unsaved(&mut self, id: &str) -> Option<String> {
        let from = self.find(id)?.clone();
        let name = format!("{} copy", from.name);
        let new = self.add_unsaved(&name, from.default_hoop);
        let based_on = from.based_on.clone().or_else(|| {
            profile::builtin().iter().any(|b| b.id == from.id).then(|| from.id.clone())
        });
        if let Some(m) = self.mine_mut(&new) {
            *m = Profile {
                id: new.clone(),
                name,
                // (Yours now: where its values came from, and whether
                // they've been sewn with, is no longer ZigZag's to say.)
                source: String::new(),
                tested: false,
                based_on,
                ..from
            };
        }
        Some(new)
    }

    /// A machine of your own that starts as a copy of machine `id` (one of
    /// ZigZag's or one of yours). Its id, or `None` if there's no such
    /// machine.
    pub fn duplicate(&mut self, id: &str) -> Option<String> {
        let new = self.duplicate_unsaved(id)?;
        self.save();
        Some(new)
    }
}

/// Make a document's shortest stitch and locks a machine's (none where
/// they're the usual ones).
fn take_stitch_rules(m: &mut Profile, s: &Settings) {
    m.min_stitch_mm = (s.min_stitch_mm != DEFAULT_MIN_STITCH_MM).then_some(s.min_stitch_mm);
    m.lock = (s.lock != Lock::default()).then_some(s.lock);
    m.spm = s.spm;
}

/// The standard hoops, smallest first; any other size is a custom hoop.
/// (id, label, width mm, height mm). The id is the size as files and
/// agents write it.
pub const HOOPS: [(&str, &str, f64, f64); 10] = [
    ("20x60", "1×2.5 in (20 × 60 mm)", 20.0, 60.0),
    ("70x70", "70 × 70 mm · Skitch small frame", 70.0, 70.0),
    (
        "100x100",
        "4×4 in (100 × 100 mm) · Skitch / PE",
        100.0,
        100.0,
    ),
    ("110x110", "110 × 110 mm · Janome A", 110.0, 110.0),
    ("130x180", "5×7 in (130 × 180 mm) · PE800", 130.0, 180.0),
    ("140x200", "140 × 200 mm · Janome B", 140.0, 200.0),
    ("160x260", "6×10 in (160 × 260 mm)", 160.0, 260.0),
    ("200x200", "8×8 in (200 × 200 mm)", 200.0, 200.0),
    ("200x300", "8×12 in (200 × 300 mm)", 200.0, 300.0),
    ("240x360", "9.5×14 in (240 × 360 mm)", 240.0, 360.0),
];

/// The hoop for a design `size` mm (width, height) as it sits: the
/// smallest of `hoops` it fits, else the largest. `None` if there are none.
pub fn hoop_to_fit(hoops: &[(f64, f64)], size: (f64, f64)) -> Option<(f64, f64)> {
    let area = |a: &&(f64, f64), b: &&(f64, f64)| (a.0 * a.1).total_cmp(&(b.0 * b.1));
    profile::smallest_hoop_fitting(hoops, size, false).or_else(|| hoops.iter().max_by(area).copied())
}

#[cfg(test)]
#[test]
fn a_design_gets_the_smallest_hoop_it_fits_as_it_sits() {
    let hoops = [(100.0, 100.0), (150.0, 250.0), (130.0, 200.0), (200.0, 130.0)];
    assert_eq!(hoop_to_fit(&hoops, (127.4, 183.6)), Some((130.0, 200.0)));
    assert_eq!(hoop_to_fit(&hoops, (183.6, 127.4)), Some((200.0, 130.0)));
    assert_eq!(hoop_to_fit(&hoops, (100.0, 100.0)), Some((100.0, 100.0)));
    assert_eq!(hoop_to_fit(&hoops, (300.0, 300.0)), Some((150.0, 250.0)));
    assert_eq!(hoop_to_fit(&[], (10.0, 10.0)), None);
}

/// Show the actual sewing field in the chosen unit. Keep any model name
/// after the size. The catalog's nominal sizes remain stable for file and API use.
pub fn display_hoop(label: &str, w: f64, h: f64) -> String {
    let size = super::units::fmt_size(w * 10.0, h * 10.0);
    match tr(label).split_once('·') {
        Some((_, model)) => format!("{} · {}", size, model.trim()),
        None => size,
    }
}

/// The standard hoop of this size, if it is one.
pub fn standard_hoop(
    (w, h): (f64, f64),
) -> Option<&'static (&'static str, &'static str, f64, f64)> {
    HOOPS
        .iter()
        .find(|x| (x.2 - w).abs() < 0.005 && (x.3 - h).abs() < 0.005)
}

/// Another maker's hoop the design is in ([`accessory`]), if it was chosen
/// by its id and still has the document's size.
pub fn accessory_hoop(s: &Settings) -> Option<(&'static accessory::Brand, &'static accessory::Accessory)> {
    accessory::find(s.hoop_preset.as_deref()?).filter(|(_, h)| h.of_size(s.hoop).is_some())
}

/// What a hoop that isn't a plain rectangle is called, after its size: in
/// the interface's language when it's `shown`, in English for agents.
pub fn shape_word(shape: HoopShape, shown: bool) -> Option<&'static str> {
    match (shape, shown) {
        (HoopShape::Round, true) => Some(trc("hoop", "round")),
        (HoopShape::Round, false) => Some("round"),
        (HoopShape::Oval, true) => Some(trc("hoop", "oval")),
        (HoopShape::Oval, false) => Some("oval"),
        (HoopShape::Rect | HoopShape::Rounded { .. }, _) => None,
    }
}

/// Typical single-needle home machine speed, for time estimates.
pub const SPM: f64 = 400.0;

impl Workspace {
    /// The hoop a design `size` mm opens in ([`hoop_to_fit`]): one of the
    /// app's machine's, or with none chosen, a standard one.
    pub fn hoop_for_size(&self, size: (f64, f64)) -> Option<Hoop> {
        self.hoop_for_file(size, &[])
    }

    /// A newly opened machine file has manual stitch paths even before
    /// planning. Only build their outline when a curved edge needs it.
    pub fn hoop_for_file(&self, size: (f64, f64), shapes: &[crate::svg::Shape]) -> Option<Hoop> {
        let outline = std::cell::OnceCell::new();
        match self.machines.current.as_deref().and_then(|id| self.machines.find(id)) {
            Some(p) => p.own_hoops()
                .filter(|h| {
                    if h.fits_size(size.0, size.1, false) {
                        return true;
                    }
                    if h.shape == HoopShape::Rect || size.0 > h.w || size.1 > h.h || shapes.is_empty() {
                        return false;
                    }
                    let pts = outline.get_or_init(|| {
                        let points = shapes.iter().flat_map(|s| s.geometry.points());
                        crate::hoop::hull(points.map(|p| (p.x.round() / 10.0, p.y.round() / 10.0)).collect())
                    });
                    !pts.is_empty() && h.holds(pts, 0.0, false)
                })
                .min_by(|a, b| (a.w * a.h).total_cmp(&(b.w * b.h)))
                .or_else(|| hoop_to_fit(&p.hoops, size).map(|(w, h)| Hoop::rect(w, h))),
            None => {
                let standard: Vec<(f64, f64)> = HOOPS.iter().map(|h| (h.2, h.3)).collect();
                hoop_to_fit(&standard, size).map(|(w, h)| Hoop::rect(w, h))
            }
        }
    }

    /// The document's machine, if this computer knows it.
    pub fn machine(&self, ed: &Editor) -> Option<&Profile> {
        self.machines.find(ed.doc.settings.machine.as_deref()?)
    }

    /// The document's machine by name: one this computer doesn't know is
    /// named by the id the file has.
    pub fn machine_label(&self, ed: &Editor) -> Option<String> {
        let id = ed.doc.settings.machine.as_deref()?;
        Some(
            self.machines
                .find(id)
                .map_or_else(|| id.to_string(), |p| p.name.clone()),
        )
    }

    /// The hoop's name: another maker's, a round or oval one's, a standard hoop's,
    /// one of the machine's by its size and the machine, or a custom one's
    /// size. In English (it's written into the worksheet), or `shown`: in
    /// the interface's language, for the canvas.
    pub fn hoop_label(&self, ed: &Editor, shown: bool) -> String {
        let (w, h) = ed.doc.settings.hoop;
        let size = || super::units::fmt_size(w * 10.0, h * 10.0);
        if let Some((brand, x)) = accessory_hoop(&ed.doc.settings) {
            let size = if shown { size() } else { format!("{} × {} mm", crate::params::fmt_num(w), crate::params::fmt_num(h)) };
            return format!("{size} · {} {}", brand.name, x.name);
        }
        if let Some(word) = shape_word(ed.doc.settings.hoop().shape, shown) {
            let named = format!("{} · {}", size(), word);
            return match self.machine(ed) {
                Some(p) if p.shaped_hoops.contains(&ed.doc.settings.hoop()) => format!("{named} · {}", p.name),
                _ => named,
            };
        }
        match (standard_hoop((w, h)), self.machine(ed)) {
            (Some(x), _) if shown => display_hoop(x.1, w, h),
            (Some(x), _) => x.1.to_string(),
            (None, Some(p)) if p.has_hoop((w, h)) => format!("{} · {}", size(), p.name),
            _ => format!("{} · {}", if shown { tr("Custom") } else { "Custom" }, size()),
        }
    }
}
