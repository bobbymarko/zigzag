//! Machine profiles: what stays the same from design to design because the
//! machine does. A profile is a name for a bundle of ordinary settings (the
//! hoops the machine has, the file it reads, the shortest stitch it sews
//! and how it wants the thread locked), nothing a machine gets code
//! of its own for: the ones built in ([`builtin`]) are a data file in the
//! same form as the ones people make themselves.
//!
//! Choosing a machine copies its settings into the document
//! ([`Profile::apply`]), which keeps the machine's id only as a label. So a
//! design opens the same on a computer that has never heard of the machine.

use crate::document::{DEFAULT_MIN_STITCH_MM, MIN_STITCH_MM, SPM, Settings, format_hoop, parse_hoop};
use crate::formats::{Lock, LockStyle, MACHINE_FORMATS};
use serde_json::{Value, json};
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// The name files and agents write: lowercase letters, digits and
    /// dashes (see [`slug`]).
    pub id: String,
    pub name: String,
    /// Who makes it ("Brother", "BERNINA"), for choosing a brand first:
    /// empty for one of your own that doesn't say.
    pub brand: String,
    /// The sewing fields of the machine's hoops, mm (never empty).
    pub hoops: Vec<(f64, f64)>,
    /// The hoops that are round: a circle across the shorter side, mm.
    /// Anything not listed is taken as a rectangular sewing field.
    pub round_hoops: Vec<(f64, f64)>,
    /// The hoop a new design starts in: one of `hoops`.
    pub default_hoop: (f64, f64),
    /// The machine format it reads (one of [`MACHINE_FORMATS`]), if known.
    pub format: Option<&'static str>,
    /// The shortest stitch it sews, mm, if it drops shorter ones.
    pub min_stitch_mm: Option<f64>,
    /// How fast it sews, stitches a minute, if known: what
    /// the stitch-out plays at, at 1×.
    pub spm: Option<f64>,
    /// The lock stitches it wants, if not the usual ones.
    pub lock: Option<Lock>,
    /// How ZigZag sends a design straight to it (one of [`LINKS`]), if it
    /// does: the rest take a file.
    pub link: Option<&'static str>,
    /// Where the values come from.
    pub source: String,
    /// Someone has sewn on this machine from ZigZag with these values.
    pub tested: bool,
    /// One of your own made from one of ZigZag's: that one's id (its
    /// model), so two of the same machine, named apart, still say what
    /// they are.
    pub based_on: Option<String>,
}

/// Whether two hoop sizes are the same hoop.
pub fn same_hoop(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.005 && (a.1 - b.1).abs() < 0.005
}

/// The ways ZigZag sends a design straight to a machine instead of by a
/// file: what files and agents call each, and what people do. (A machine
/// with one is offered Send; one without isn't.)
pub const LINKS: [(&str, &str); 4] = [
    ("skitch", "Bluetooth (Brother Skitch)"),
    ("brother-wlan", "Wi-Fi and USB cable (Brother, Baby Lock Wireless LAN)"),
    ("brother-wifi", "Wi-Fi (Brother Wireless LAN)"),
    ("brother-usb", "USB cable (Brother, Baby Lock)"),
];

/// The link named `name` (any case), as [`LINKS`] has it.
pub fn machine_link(name: &str) -> Option<&'static str> {
    LINKS
        .iter()
        .map(|l| l.0)
        .find(|l| l.eq_ignore_ascii_case(name))
}

/// The machine format named `ext` (any case), as [`MACHINE_FORMATS`] has it.
pub fn machine_format(ext: &str) -> Option<&'static str> {
    MACHINE_FORMATS
        .iter()
        .map(|f| f.0)
        .find(|f| f.eq_ignore_ascii_case(ext))
}

/// Whether `id` can name a machine in a file: what [`slug`] makes.
pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
}

/// An id for a machine called `name`: its letters and digits in lowercase,
/// everything else a dash.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-');
    if s.is_empty() {
        "machine".into()
    } else {
        s.into()
    }
}

impl Profile {
    /// A machine of your own with one hoop.
    pub fn new(id: String, name: &str, hoop: (f64, f64)) -> Profile {
        Profile {
            id,
            name: name.trim().to_string(),
            brand: String::new(),
            hoops: vec![hoop],
            round_hoops: Vec::new(),
            default_hoop: hoop,
            format: None,
            min_stitch_mm: None,
            spm: None,
            lock: None,
            link: None,
            source: String::new(),
            tested: false,
            based_on: None,
        }
    }

    /// Read one machine. `None` without an id, a name or a hoop; a format
    /// ZigZag doesn't write is left out, and a default hoop the machine
    /// doesn't have is its first.
    pub fn from_json(v: &Value) -> Option<Profile> {
        let id = v["id"].as_str().filter(|s| is_id(s))?.to_string();
        let name = v["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let mut hoops: Vec<(f64, f64)> = Vec::new();
        for h in v["hoops"].as_array()?.iter().filter_map(Value::as_str) {
            if let Some(h) = parse_hoop(h)
                && !hoops.iter().any(|&k| same_hoop(k, h))
            {
                hoops.push(h);
            }
        }
        let round_hoops: Vec<(f64, f64)> = v["round_hoops"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(parse_hoop)
            .filter(|h| hoops.iter().any(|&k| same_hoop(k, *h)))
            .collect();
        let first = *hoops.first()?;
        let default_hoop = v["default_hoop"]
            .as_str()
            .and_then(parse_hoop)
            .filter(|&d| hoops.iter().any(|&h| same_hoop(h, d)))
            .unwrap_or(first);
        Some(Profile {
            id,
            name: name.to_string(),
            brand: v["brand"].as_str().unwrap_or("").trim().to_string(),
            hoops,
            round_hoops,
            default_hoop,
            format: v["format"].as_str().and_then(machine_format),
            min_stitch_mm: v["min_stitch_mm"]
                .as_f64()
                .filter(|m| MIN_STITCH_MM.contains(m)),
            spm: v["spm"].as_f64().filter(|m| SPM.contains(m)),
            lock: lock_from_json(&v["lock"]),
            link: v["link"].as_str().and_then(machine_link),
            source: v["source"].as_str().unwrap_or("").to_string(),
            tested: v["tested"].as_bool().unwrap_or(false),
            based_on: v["based_on"].as_str().filter(|s| is_id(s)).map(str::to_string),
        })
    }

    /// [`Profile::from_json`]'s inverse.
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "id": self.id,
            "name": self.name,
            "hoops": self.hoops.iter().map(|&h| format_hoop(h)).collect::<Vec<_>>(),
            "default_hoop": format_hoop(self.default_hoop),
        });
        if !self.round_hoops.is_empty() {
            v["round_hoops"] = json!(
                self.round_hoops
                    .iter()
                    .map(|&h| format_hoop(h))
                    .collect::<Vec<_>>()
            );
        }
        if !self.brand.is_empty() {
            v["brand"] = json!(self.brand);
        }
        if let Some(f) = self.format {
            v["format"] = json!(f);
        }
        if let Some(m) = self.min_stitch_mm {
            v["min_stitch_mm"] = json!(m);
        }
        if let Some(m) = self.spm {
            v["spm"] = json!(m);
        }
        if let Some(l) = self.lock {
            v["lock"] = lock_json(l);
        }
        if let Some(l) = self.link {
            v["link"] = json!(l);
        }
        if !self.source.is_empty() {
            v["source"] = json!(self.source);
        }
        if self.tested {
            v["tested"] = json!(true);
        }
        if let Some(b) = &self.based_on {
            v["based_on"] = json!(b);
        }
        v
    }

    /// Its name without its brand in front ("Memory Craft 550E"), for a
    /// list of one brand's machines.
    pub fn model(&self) -> &str {
        let b = self.brand.trim();
        if b.is_empty() {
            return &self.name;
        }
        match self.name.get(..b.len()) {
            Some(head) if head.eq_ignore_ascii_case(b) => {
                let rest = self.name[b.len()..].trim_start();
                if rest.is_empty() { &self.name } else { rest }
            }
            _ => &self.name,
        }
    }

    /// Whether the machine has a hoop of this size.
    pub fn has_hoop(&self, hoop: (f64, f64)) -> bool {
        self.hoops.iter().any(|&h| same_hoop(h, hoop))
    }

    /// The shape of the machine's hoop of this size: a circle if the
    /// profile says it's round, else a rectangle.
    pub fn hoop_shape(&self, hoop: (f64, f64)) -> crate::hoop::HoopShape {
        if self.round_hoops.iter().any(|&h| same_hoop(h, hoop)) {
            crate::hoop::HoopShape::Round
        } else {
            crate::hoop::HoopShape::Rect
        }
    }

    /// Make this the document's machine. With `keep_hoop` a hoop the
    /// machine has stays (a design already laid out in it); otherwise, and
    /// for a hoop it hasn't, the document moves to the machine's default.
    /// The shortest stitch and the locks become the machine's (the usual
    /// ones for a machine that doesn't say). A shortest stitch under the
    /// usual is the document's own, a machine file's sewn as it came, say:
    /// a machine that doesn't say leaves it.
    pub fn apply(&self, s: &mut Settings, keep_hoop: bool) {
        s.machine = Some(self.id.clone());
        if !(keep_hoop && self.has_hoop(s.hoop)) {
            s.hoop = self.default_hoop;
            s.hoop_preset = None;
        }
        s.min_stitch_mm = match self.min_stitch_mm {
            Some(mm) => mm,
            None => s.min_stitch_mm.min(DEFAULT_MIN_STITCH_MM),
        };
        s.lock = self.lock.unwrap_or_default();
        s.spm = self.spm;
    }
}

/// A lock as agents and machine files write it: its style, and (unless
/// there's none) each stitch's length and how many.
pub fn lock_json(l: Lock) -> Value {
    match l.style {
        LockStyle::None => json!({ "style": "none" }),
        s => json!({ "style": s.name(), "length_mm": l.len_mm, "count": l.count }),
    }
}

/// [`lock_json`]'s inverse; a style's name alone will do. What's left out
/// is as in `base` (the usual lock, if none is given).
pub fn lock_from(v: &Value, base: Lock) -> Option<Lock> {
    if let Some(s) = v.as_str() {
        return Lock::parse(s);
    }
    let style = match v.get("style") {
        Some(s) => LockStyle::parse(s.as_str()?)?,
        None if v.is_object() => base.style,
        None => return None,
    };
    let len = match v.get("length_mm") {
        Some(l) => l.as_f64()?,
        None => base.len_mm,
    };
    let count = match v.get("count") {
        Some(c) => u32::try_from(c.as_u64()?).ok()?,
        None => base.count,
    };
    Some(Lock::new(style, len, count))
}

fn lock_from_json(v: &Value) -> Option<Lock> {
    lock_from(v, Lock::default())
}

/// The machines in a `{"machines": [...]}` file, leaving out any that
/// can't be read and any whose id an earlier one has.
pub fn parse_list(v: &Value) -> Vec<Profile> {
    let mut out: Vec<Profile> = Vec::new();
    for p in v["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Profile::from_json)
    {
        if !out.iter().any(|o| o.id == p.id) {
            out.push(p);
        }
    }
    out
}

/// The smallest of `hoops` (mm, width × height) a design `size` mm fits:
/// as it sits, or with `turn`, either way round (a file can be turned on
/// the machine). `None` if it fits none. The rule both the app's hoop for
/// a file opened and the file checker's suggestion go by.
pub fn smallest_hoop_fitting(hoops: &[(f64, f64)], (w, h): (f64, f64), turn: bool) -> Option<(f64, f64)> {
    // Allow for floating-point conversion to mm, even for fractional hoops.
    let sits = |(hw, hh): (f64, f64), (w, h): (f64, f64)| w <= hw + 1e-6 && h <= hh + 1e-6;
    hoops
        .iter()
        .copied()
        .filter(|&hoop| sits(hoop, (w, h)) || (turn && sits(hoop, (h, w))))
        .min_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)))
}

/// The built-in machines' names and hoops (mm): a table `build.rs` makes
/// of `profiles.json`, for what only asks which hoop a design fits (the
/// file checker, which in the WebAssembly engine then carries neither
/// the file nor a JSON reader).
pub fn builtin_hoops() -> &'static [(&'static str, &'static [(f64, f64)])] {
    mod generated {
        include!(concat!(env!("OUT_DIR"), "/builtin_hoops.rs"));
    }
    generated::BUILTIN_HOOPS
}

/// The machines ZigZag comes with.
pub fn builtin() -> &'static [Profile] {
    static BUILTIN: OnceLock<Vec<Profile>> = OnceLock::new();
    BUILTIN.get_or_init(|| {
        serde_json::from_str::<Value>(include_str!("profiles.json"))
            .map(|v| parse_list(&v))
            .unwrap_or_default()
    })
}

/// The built-in machine with this id, or (any case) this name.
pub fn builtin_named(name: &str) -> Option<&'static Profile> {
    let n = name.trim();
    builtin()
        .iter()
        .find(|p| p.id == n)
        .or_else(|| builtin().iter().find(|p| p.name.eq_ignore_ascii_case(n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_machine_reads_whole() {
        let raw: Value = serde_json::from_str(include_str!("profiles.json")).unwrap();
        let listed = raw["machines"].as_array().unwrap();
        // None dropped for a bad id, name or hoop, or for a repeated id.
        assert_eq!(builtin().len(), listed.len());
        assert_eq!(builtin_hoops().len(), builtin().len());
        for (p, &(name, hoops)) in builtin().iter().zip(builtin_hoops()) {
            assert_eq!(p.name, name);
            assert_eq!(p.hoops.as_slice(), hoops);
        }
        assert!(builtin().len() >= 5);
        for (p, v) in builtin().iter().zip(listed) {
            assert_eq!(p.id, slug(&p.id), "{}", p.id);
            assert!(p.has_hoop(p.default_hoop), "{}", p.id);
            // Every hoop written was a size that reads, and none repeats.
            assert_eq!(
                p.hoops.len(),
                v["hoops"].as_array().unwrap().len(),
                "{}",
                p.id
            );
            assert_eq!(
                v["default_hoop"].as_str().and_then(parse_hoop),
                Some(p.default_hoop),
                "{}",
                p.id
            );
            // A format that's named is one ZigZag writes.
            assert_eq!(v["format"].as_str(), p.format, "{}", p.id);
            assert!(
                !p.source.is_empty(),
                "{} says where its values come from",
                p.id
            );
        }
        // Only what has been sewn from ZigZag says so.
        let tested: Vec<&str> = builtin()
            .iter()
            .filter(|p| p.tested)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(
            tested,
            [
                "brother-skitch",
                "brother-innov-is-f580",
                "brother-bp1530l",
                "brother-bp2100",
            ]
        );
    }

    #[test]
    fn the_750e_needs_repositioning_beyond_its_sewing_field() {
        let p = builtin_named("brother-innov-is-750e").unwrap();
        assert_eq!(p.default_hoop, (130.0, 180.0));
        assert!(smallest_hoop_fitting(&p.hoops, (120.0, 240.0), true).is_none());
        assert_eq!(p.link, None);
    }

    #[test]
    fn bai_profiles_match_their_specs() {
        for (id, name, hoops) in [
            (
                "bai-the-vision",
                "BAi The Vision (15-needle)",
                &[(500.0, 400.0), (390.0, 390.0), (290.0, 290.0)][..],
            ),
            (
                "bai-the-vision-2-head",
                "BAi The Vision 2-Head (15-needle)",
                &[(500.0, 400.0), (390.0, 390.0), (290.0, 290.0)][..],
            ),
            (
                "bai-the-mirror",
                "BAi The Mirror (15-needle)",
                &[(500.0, 350.0), (290.0, 290.0)][..],
            ),
        ] {
            let p = builtin_named(id).unwrap();
            assert_eq!(p.brand, "BAi", "{id}");
            assert_eq!(p.name, name, "{id}");
            assert_eq!(p.hoops.as_slice(), hoops, "{id}");
            assert_eq!(p.default_hoop, hoops[0], "{id}");
            assert_eq!(p.format, Some("dst"), "{id}");
            assert_eq!(p.spm, Some(1200.0), "{id}");
            assert_eq!(p.link, None, "{id}");
            assert!(!p.tested, "{id}");
            // The profiles use the longer side as the width. A tall design
            // needs a quarter turn to fit the same field.
            let fits = |size, turn| smallest_hoop_fitting(&p.hoops, size, turn);
            assert_eq!(fits((450.0, 320.0), false), Some(p.default_hoop), "{id}");
            assert_eq!(fits((320.0, 450.0), false), None, "{id}");
            assert_eq!(fits((320.0, 450.0), true), Some(p.default_hoop), "{id}");
            // Round tubular hoops are omitted until circular fields are checked.
            assert_eq!(
                smallest_hoop_fitting(&p.hoops, (80.0, 80.0), true),
                Some((290.0, 290.0)),
                "{id}"
            );
        }
    }

    #[test]
    fn a_hoop_allows_only_floating_point_roundoff() {
        let hoops = [(100.0, 100.0)];
        assert_eq!(
            smallest_hoop_fitting(&hoops, (100.0 + 1e-12, 80.0), false),
            Some(hoops[0])
        );
        assert_eq!(smallest_hoop_fitting(&hoops, (100.04, 80.0), true), None);
    }

    #[test]
    fn a_machine_round_trips_and_bad_ones_are_left_out() {
        let mut p = Profile::new(slug("Shop's Melco #2"), " Shop's Melco #2 ", (300.0, 210.5));
        assert_eq!(p.id, "shop-s-melco-2");
        assert_eq!(p.name, "Shop's Melco #2");
        p.hoops.push((150.0, 150.0));
        p.format = machine_format("EXP");
        assert_eq!(p.format, Some("exp"));
        assert_eq!(Profile::from_json(&p.to_json()), Some(p.clone()));
        p.min_stitch_mm = Some(0.4);
        p.lock = Some(Lock::new(LockStyle::Triangle, 0.5, 3));
        assert_eq!(Profile::from_json(&p.to_json()), Some(p.clone()));
        p.lock = Some(Lock::new(LockStyle::None, 0.4, 4));
        assert_eq!(Profile::from_json(&p.to_json()), Some(p.clone()));
        // A shortest stitch out of range is none.
        let mut v = p.to_json();
        v["min_stitch_mm"] = json!(7.0);
        assert_eq!(Profile::from_json(&v).unwrap().min_stitch_mm, None);
        // A default hoop the machine hasn't is its first; a format ZigZag
        // doesn't write is none.
        let mut v = p.to_json();
        v["default_hoop"] = json!("90x90");
        v["format"] = json!("xxx");
        let q = Profile::from_json(&v).unwrap();
        assert_eq!(q.default_hoop, (300.0, 210.5));
        assert_eq!(q.format, None);
        // No hoop that reads, no machine; nor with an id a file can't hold.
        v["hoops"] = json!(["5x5", "big"]);
        assert_eq!(Profile::from_json(&v), None);
        let mut v = p.to_json();
        v["id"] = json!("two words");
        assert_eq!(Profile::from_json(&v), None);
        // The first of two with one id is the one kept.
        let two = json!({ "machines": [p.to_json(), p.to_json()] });
        assert_eq!(parse_list(&two).len(), 1);
        assert_eq!(slug("  ¡!  "), "machine");
    }

    #[test]
    fn a_machine_that_names_no_shortest_stitch_leaves_a_shorter_one() {
        let p = builtin().iter().find(|p| p.min_stitch_mm.is_none()).unwrap();
        // A machine file's, sewn as it came.
        let mut s = Settings { min_stitch_mm: 0.1, ..Default::default() };
        p.apply(&mut s, true);
        assert_eq!(s.min_stitch_mm, 0.1);
        // Another machine's longer one goes back to the usual.
        s.min_stitch_mm = 0.6;
        p.apply(&mut s, true);
        assert_eq!(s.min_stitch_mm, DEFAULT_MIN_STITCH_MM);
        // A machine with its own sets it.
        let mut own = p.clone();
        own.min_stitch_mm = Some(0.5);
        s.min_stitch_mm = 0.1;
        own.apply(&mut s, true);
        assert_eq!(s.min_stitch_mm, 0.5);
    }

    #[test]
    fn a_machines_speed_is_kept_and_applied() {
        let skitch = builtin().iter().find(|p| p.id == "brother-skitch").unwrap();
        assert_eq!(skitch.spm, Some(400.0), "ZigZag's machines say how fast they sew");
        let mut p = Profile::new("mine".into(), "Mine", (100.0, 100.0));
        let mut s = Settings { spm: Some(400.0), ..Default::default() };
        p.apply(&mut s, false);
        assert_eq!(s.spm, None, "a machine that doesn't say");
        p.spm = Some(650.0);
        p.apply(&mut s, false);
        assert_eq!(s.spm, Some(650.0));
        assert_eq!(Profile::from_json(&p.to_json()).unwrap().spm, Some(650.0));
        let mut v = p.to_json();
        v["spm"] = json!(1.0);
        assert_eq!(Profile::from_json(&v).unwrap().spm, None, "not a speed a machine has");
    }

    #[test]
    fn applying_a_machine_sets_the_label_and_the_hoop() {
        let p = builtin_named("brother-5x7").unwrap();
        assert_eq!(builtin_named("BROTHER 5×7 (se2000, pe900)"), Some(p));
        // A new design starts in the machine's default hoop.
        let mut s = Settings::default();
        p.apply(&mut s, false);
        assert_eq!(
            (s.machine.as_deref(), s.hoop),
            (Some("brother-5x7"), (130.0, 180.0))
        );
        // A design in a hoop the machine has stays in it.
        let mut s = Settings::default();
        p.apply(&mut s, true);
        assert_eq!(s.hoop, (100.0, 100.0));
        // One in a hoop it hasn't moves to the default.
        s.hoop = (200.0, 300.0);
        p.apply(&mut s, true);
        assert_eq!(s.hoop, (130.0, 180.0));
        // A machine that drops short stitches says how short; the next
        // machine, which doesn't, puts the usual back.
        let melco = builtin_named("melco-summit").unwrap();
        melco.apply(&mut s, false);
        assert_eq!(s.min_stitch_mm, 0.4);
        s.lock = Lock::new(LockStyle::Triangle, 0.6, 3);
        p.apply(&mut s, false);
        assert_eq!(
            (s.min_stitch_mm, s.lock),
            (DEFAULT_MIN_STITCH_MM, Lock::default())
        );
    }
}
