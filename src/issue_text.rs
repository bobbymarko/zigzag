//! What the design checks say, each once: the sentence an
//! [`Issue`](crate::checks::Issue)'s `message` is made from, and the same
//! one in the window's language.
//!
//! A message is in English, whatever language the window is in: agents
//! read it, issues are told apart by it, and it's kept with a design's
//! plan. The window shows [`shown`] instead, which finds the sentence a
//! message was made from, reads the values back out of it, and puts them
//! into that sentence's translation. Every sentence here is collected for
//! `po/` (by `studio/language.rs`).
//!
//! A value is a number, but for `{why}` (another sentence of these, shown
//! in the window's language too) and `{error}` (what a library said, shown
//! as it is): each of those two is the last value in its sentence.

use crate::i18n;
use std::borrow::Cow;
use std::fmt::Display;

/// One sentence the checks say, with `{name}`s for its values. Where it
/// counts something (`{n}`), there's one for 1 and one for the rest.
#[derive(Debug)]
pub struct Say {
    pub one: &'static str,
    pub other: Option<&'static str>,
}

impl Say {
    /// The sentence in English, with its values (see [`say!`]).
    pub fn english(&self, values: &[(&str, &dyn Display)]) -> String {
        let one = values.iter().any(|(k, v)| *k == "n" && v.to_string() == "1");
        i18n::format(self.other.filter(|_| !one).unwrap_or(self.one), values)
    }

    /// `message` in the window's language, if it was made from this.
    fn translated(&self, message: &str) -> Option<String> {
        let values = [Some(self.one), self.other]
            .into_iter()
            .flatten()
            .find_map(|template| read(template, message))?;
        let n = values.iter().find(|v| v.0 == "n").and_then(|v| v.1.parse().ok());
        let template = match (self.other, n) {
            (Some(other), Some(n)) => i18n::trn(n, self.one, other),
            _ => i18n::tr(self.one),
        };
        let values: Vec<(&str, Cow<str>)> = values
            .into_iter()
            .map(|(k, v)| (k, if k == "why" { shown(v) } else { v.into() }))
            .collect();
        let values: Vec<(&str, &dyn Display)> = values.iter().map(|(k, v)| (*k, v as &dyn Display)).collect();
        Some(i18n::format(template, &values))
    }
}

/// A [`Say`] in English with its values, by name:
/// `say!(OFF_LIMIT, n = count, limit = mm(2.0))`.
macro_rules! say {
    ($say:ident $(, $k:ident = $v:expr)* $(,)?) => {
        $crate::issue_text::$say.english(&[$((stringify!($k), &$v as &dyn ::std::fmt::Display)),*])
    };
}
pub(crate) use say;

/// A message of the checks (or a [`Place`](crate::checks::Place)'s label)
/// in the language the window's in. As it is in English, and where it's
/// nothing the checks say.
pub fn shown(message: &str) -> Cow<'_, str> {
    if i18n::language() == "en" {
        return message.into();
    }
    ALL.iter().find_map(|s| s.translated(message)).map_or(message.into(), Cow::Owned)
}

/// The values `message` has where `template` has its `{name}`s; `None` if
/// it wasn't made from it.
fn read<'m>(template: &'static str, message: &'m str) -> Option<Vec<(&'static str, &'m str)>> {
    let mut values = Vec::new();
    let (mut template, mut rest) = (template, message);
    while let Some(i) = template.find('{') {
        rest = rest.strip_prefix(&template[..i])?;
        let end = i + template[i..].find('}')?;
        let name = &template[i + 1..end];
        template = &template[end + 1..];
        let len = if matches!(name, "why" | "error") {
            // (Anything: all there is before how the sentence ends.)
            rest.strip_suffix(template)?.len()
        } else {
            rest.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-'))).unwrap_or(rest.len())
        };
        if len == 0 {
            return None;
        }
        values.push((name, &rest[..len]));
        rest = &rest[len..];
    }
    (rest == template).then_some(values)
}

/// The sentences, and `ALL` of them, in the order they're tried.
macro_rules! says {
    ($($(#[$doc:meta])* $name:ident = $one:literal $(| $other:literal)?;)*) => {
        $($(#[$doc])* pub const $name: Say = Say {
            one: $one,
            other: says!(@other $($other)?),
        };)*
        /// Every sentence the checks say.
        pub const ALL: &[&Say] = &[$(&$name),*];
    };
    (@other) => { None };
    (@other $other:literal) => { Some($other) };
}

says! {
    // What a machine does with the stitches.
    TOO_SHORT = "{n} stitch too short: under {limit} mm (shortest {worst} mm, at {x}, {y} mm). A machine may drop it."
        | "{n} stitches too short: under {limit} mm (shortest {worst} mm, at {x}, {y} mm). A machine may drop them.";
    TOO_LONG = "{n} stitch too long: over {limit} mm (longest {worst} mm, at {x}, {y} mm). Shorten them, or turn on auto split."
        | "{n} stitches too long: over {limit} mm (longest {worst} mm, at {x}, {y} mm). Shorten them, or turn on auto split.";
    HARD_TO_TRIM = "{n} piece hard to trim: under {few} stitches or {limit} mm between cuts (shortest {worst} mm, at {x}, {y} mm). Join with Connect, or make longer."
        | "{n} pieces hard to trim: under {few} stitches or {limit} mm between cuts (shortest {worst} mm, at {x}, {y} mm). Join with Connect, or make longer.";
    TINY = "Tiny stitches one after another in {n} place: {many}+ in a row under {limit} mm (down to {worst} mm, at {x}, {y} mm). The thread frays and breaks. Raise Min stitch to {limit} mm, or make this bigger."
        | "Tiny stitches one after another in {n} places: {many}+ in a row under {limit} mm (down to {worst} mm, at {x}, {y} mm). The thread frays and breaks. Raise Min stitch to {limit} mm, or make this bigger.";
    HOLES = "Needle holes bunched in {n} spot: {many}+ within {limit} mm (up to {worst}, at {x}, {y} mm). They can cut the cloth. Spread them with short stitches or a wider tip."
        | "Needle holes bunched in {n} spots: {many}+ within {limit} mm (up to {worst}, at {x}, {y} mm). They can cut the cloth. Spread them with short stitches or a wider tip.";
    THICK = "Thread piles up over {area} mm²: up to {worst} mm of thread per mm² (at {x}, {y} mm). Stiff, and hard on needles. Open the spacing or cut back overlaps (View › Density Map).";
    JUMPS = "Long jumps left uncut: {n} jump over {limit} mm (longest {worst} mm, at {x}, {y} mm). Let them be trimmed, or sew closer."
        | "Long jumps left uncut: {n} jumps over {limit} mm (longest {worst} mm, at {x}, {y} mm). Let them be trimmed, or sew closer.";

    // Thread that shows.
    SHOWS = "Thread shows on top: it crosses {n} sewn stitch between parts of this object."
        | "Thread shows on top: it crosses {n} sewn stitches between parts of this object.";
    ROUTE = "Drawn thread route shows: {seen} of its {all} mm stands out. Redraw it over a like color, or clear it to cut.";
    ROUTE_BARE = "Drawn thread route shows: {seen} of its {all} mm stands out, {bare} mm of it on bare cloth. Redraw it over a like color, or clear it to cut.";

    // In the hoop.
    TOO_BIG = "Design is {w} × {h} mm; the hoop sews {hoop_w} × {hoop_h} mm.";
    TOO_BIG_TURN = "Design is {w} × {h} mm; the hoop sews {hoop_w} × {hoop_h} mm. Turned a quarter turn, it fits.";
    OFF_CENTER = "Outside the hoop's sewing field where it sits: moved to the center, it fits.";
    EDGE = "Close to the hoop's edge: {room} mm away; leave {limit} mm for the presser foot: make it smaller, or use a bigger hoop.";
    EDGE_TURN = "Close to the hoop's edge: {room} mm away; leave {limit} mm for the presser foot: turn it a quarter turn, which leaves that.";
    CORNER_OUT = "Part of the design is outside the hoop's sewing field: a round hoop, or one with rounded corners, leaves its corners unsewn.";
    CORNER_OUT_TURN = "Part of the design is outside the hoop's sewing field: a round hoop, or one with rounded corners, leaves its corners unsewn. Turned a quarter turn, it fits.";

    // Shapes and sizes.
    COVERED = "Covered by objects on top; it won't be sewn.";
    TOO_SMALL = "Too small to fill: {size} mm across. Make it bigger, or use Run.";
    SMALL_TYPE = "Looks like small lettering (under {limit} mm tall): fill won't read. Use Satin, or make it taller.";
    NARROW_FILL = "Narrow for a fill: {size} mm wide. Satin looks cleaner.";
    GAP = "Gap under {limit} mm: thread will close it up.";

    // Satin.
    SATIN_ROWS = "Sewn in rows that turn with it: up to {max} mm wide, so rows are split into stitches under {limit} mm.";
    SATIN_SPLIT = "Long stitches split: up to {max} mm wide, split past {split} mm.";
    SATIN_LONG = "Stitches too long: this satin is up to {max} mm wide; over {limit} mm they snag. Turn on auto split, or use Fill.";
    SATIN_LONG_SPLIT = "Stitches too long: this satin is up to {max} mm wide; over {limit} mm they snag. They're split only past {split} mm: split them sooner, or use Fill.";
    SATIN_THIN = "Satin only {mean} mm wide on average: too thin to look smooth. Use Run.";
    THIN_PARTS = "{share}% of this satin is under {limit} mm (thin strokes, points): ragged there. Make it larger, or sew the thin parts as Run.";
    THIN_LETTERS = "{share}% of this satin is under {limit} mm (thin strokes, points): ragged there. Make the letters taller, or use a heavier font.";
    FILLED_HOLES = "Sewn as a fill, not satin: part of this shape has more than one hole, too many for one satin column.";
    FILLED_COMPLEX = "Sewn as a fill, not satin: part of this shape branches or bends too much for satin; split it into simple strokes, or use Fill.";
    FILLED_WIDE = "Sewn as a fill, not satin: part of this shape is {size} mm wide; satin stitches over {limit} mm snag. Narrow it, or use Fill.";
    FILLED_GAP = "Sewn as a fill, not satin: part of this shape has a gap across the automatic column.";
    FILLED = "Sewn as a fill, not satin: {why}";

    // What the planner couldn't do.
    NOT_SEWN = "Couldn't work out this object's stitches ({error}); it's left out. Try another stitch type, Object › Path › Clean Up, or Simplify.";
    NO_MOTIF = "Choose a swatch in Pattern Fill. Until then the shape uses a plain fill.";
    MOTIF_LIMIT = "Pattern skipped. Increase repeat spacing or simplify the swatch.";
    MOTIF_EMPTY = "The motif has no lines, or no size.";
    MOTIF_SMALL = "The tile is too small: at {w} × {h} mm, the motif is lost in the stitches (it needs 1.5 mm).";
    MOTIF_ALONG = "{share}% of the motif runs along the fill's rows, and won't show: turn the fill's angle, or the motif.";
    MOTIF_APART = "The motif ends {gap} mm from where the next copy starts (its start, one tile to the right): a straight stitch joins them.";
    COUCHING_SMALL = "Part of this shape is too small to fill with yarn, and isn't sewn. Choose Outline, or make it bigger.";
    NO_PICTURE = "This photo's picture isn't in the design, so it's filled instead: bring the picture back in with Trace Image.";
    PHOTO = "This photo isn't sewn: {why}.";
    PHOTO_FRAME = "it has no frame";
    PHOTO_SIZE = "a photo is sewn 5 to 1000 mm across";
    PHOTO_BACKGROUND = "with its background gone there's nothing of the photo left to sew";
    PHOTO_LITTLE = "there's too little inside its frame to sew";
    PHOTO_STITCHES = "that's {count} stitches: sew it smaller, or with its rows further apart";
    PHOTO_STITCHES_OVER = "that's over {most} stitches: sew it smaller, or with its rows further apart";
    PHOTO_KEPT = "its picture isn't one kept in the design";
    PHOTO_UNREAD = "its picture can't be read ({error})";

    // A satin's directions and divisions, drawn by hand.
    GUIDES = "Some satin guides aren't used: {why}";
    GUIDES_REGION = "Region {region}: {why}";
    GUIDES_INVALID = "Satin controls need repositioning (invalid data or changed outline topology).";
    GUIDES_OPEN = "Guided satin needs closed outlines.";
    GUIDES_CROSSED = "Guided satin needs simple outlines without crossings.";
    GUIDES_HOLE = "Add a virtual division across the hole to open it for satin.";
    GUIDES_REGIONS = "Divisions must form connected regions.";
    GUIDES_SEQUENCE = "Divisions must form a connected sequence.";
    DIVISION_BEAD = "Division {id} has an invalid bead.";
    DIVISION_TOUCHES = "Division {id} crosses or touches another division.";
    DIVISION_REGION = "Division {id} must cross exactly one region.";
    DIVISION_SLIVER = "Division {id} only cuts off a sliver. Drag one end to the other side.";
    DIRECTION_BEAD = "Direction {id} has an invalid bead.";
    DIRECTION_OUTSIDE = "Direction {id} must cross the shape.";
    DIRECTION_TOUCHES = "Direction {id} crosses or touches another direction.";
    DIRECTION_FIRST = "direction {id}: first bead must be on the same side as the other first beads.";
    DIRECTION_SECOND = "direction {id}: second bead must be on the opposite side; swap its ends if needed.";
    DIRECTION_NONE = "add a stitch direction before generating satin.";
    DIRECTION_SIDES = "direction endpoints must follow opposite sides";
    DIRECTION_ORDER = "direction lines must advance along both sides.";
    DIRECTION_CAPS = "place direction lines inside the column, away from its end caps.";
    DIRECTION_ENDS = "ambiguous end caps; divide the outline into simpler regions.";
    DIRECTION_GAP = "rows cross a gap. Add a virtual division at the base of the notch and direct each side.";
    DIRECTION_ASTRAY = "directions would sew outside this region; add a virtual division or adjust the lines.";

    // At each place on the canvas, in a few words.
    AT_GAP = "Satin rows cross this gap";
    AT_THIN = "Under {limit} mm wide here";
    AT_SHOWS = "Crosses {n} stitch on top" | "Crosses {n} stitches on top";
    AT_ROUTE = "{seen} mm of route stands out";
    AT_PIECE = "{n} stitch, {length} mm between cuts" | "{n} stitches, {length} mm between cuts";
    AT_STITCH = "{length} mm stitch";
    AT_TINY = "{n} stitch under {limit} mm" | "{n} stitches under {limit} mm";
    AT_HOLES = "{n} needle hole within {limit} mm" | "{n} needle holes within {limit} mm";
    AT_JUMP = "{length} mm jump, not cut";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{brief, guide_for};

    /// A sentence with values of the kinds its names take.
    fn sample(s: &Say, n: &str) -> String {
        let mut out = s.other.filter(|_| n != "1").unwrap_or(s.one).to_string();
        for name in crate::i18n::placeholders(&out.clone()) {
            let value = match name {
                "n" => n,
                "why" => DIRECTION_GAP.one,
                "error" => "index (3) out of range: odd",
                "x" => "-12.5",
                _ => "7.25",
            };
            out = out.replace(&format!("{{{name}}}"), value);
        }
        out
    }

    #[test]
    fn every_sentence_is_shown_in_every_language() {
        for language in crate::i18n::LANGUAGES {
            i18n::set_thread_language(Some(language.code));
            for s in ALL {
                for n in ["1", "2", "5", "22"] {
                    let english = sample(s, n);
                    let said = shown(&english);
                    let code = language.code;
                    assert_ne!(said, english, "{code}");
                    assert!(!said.contains(['{', '}']), "{code}: {said}");
                    // (From its own sentence, not one tried before it.)
                    assert_eq!(Some(said.as_ref()), s.translated(&english).as_deref(), "{code}");
                    for name in crate::i18n::placeholders(s.one) {
                        let kept = match name {
                            "why" => i18n::tr(DIRECTION_GAP.one),
                            "error" => "index (3) out of range: odd",
                            "x" => "-12.5",
                            "n" => continue,
                            _ => "7.25",
                        };
                        assert!(said.contains(kept), "{code}: {{{name}}} in {said}");
                    }
                    // What it's about comes first, as in English: that's
                    // all a narrow panel has room for.
                    if brief(&english).len() < english.trim_end_matches('.').len() {
                        let about = brief(&said).chars().count();
                        assert!(about < said.chars().count() * 3 / 4, "{code}: {said}");
                    }
                }
            }
        }
        i18n::set_thread_language(None);
    }

    #[test]
    fn a_message_stays_english_and_unknown_text_is_left_alone() {
        let m = say!(TOO_SHORT, n = 1, limit = "0.3", worst = "0.10", x = "-1.0", y = "2.0");
        assert_eq!(m, "1 stitch too short: under 0.3 mm (shortest 0.10 mm, at -1.0, 2.0 mm). A machine may drop it.");
        assert_eq!(shown(&m), m);
        i18n::set_thread_language(Some("de"));
        let again = say!(TOO_SHORT, n = 1, limit = "0.3", worst = "0.10", x = "-1.0", y = "2.0");
        assert_eq!(again, m);
        assert_ne!(shown(&m), m);
        assert_eq!(shown("Something else: 3 mm."), "Something else: 3 mm.");
        i18n::set_thread_language(None);
    }

    /// The whole of it, English included, for each issue with a page in
    /// the guide: none's left without a sentence here.
    #[test]
    fn every_section_of_the_guide_has_its_sentence() {
        for id in crate::checks::GUIDE_SECTIONS {
            let found = ALL.iter().any(|s| {
                [None, Some(0)].into_iter().any(|shape| {
                    guide_for(&crate::checks::Issue {
                        shape,
                        level: crate::checks::Level::Info,
                        message: sample(s, "5"),
                        at: None,
                    }) == Some(id)
                })
            });
            assert!(found, "{id}");
        }
    }

    /// The reasons a part isn't a satin column are put together where
    /// it's filled: each is one of these, whole.
    #[test]
    fn reasons_for_a_fill_have_their_own_sentence() {
        use crate::stitch::satin::AutoSatinError as E;
        for (why, say) in [(E::TooManyHoles, FILLED_HOLES), (E::TooComplex, FILLED_COMPLEX), (E::TooWide(104.0), FILLED_WIDE)] {
            let m = format!("{}: part of this shape {why}.", crate::checks::SAID_FILLED);
            assert!(read(say.one, &m).is_some(), "{m}");
        }
    }
}
