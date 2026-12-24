//! Per-shape stitch parameters, read from SVG element and group ids, and the
//! fabric presets that supply their defaults.
//!
//! Illustrator turns layer and object names into `id`s, so naming a layer
//! `satin w=3` or `fill a=45 s=0.3` is how parameters are attached. Illustrator
//! escapes characters in ids (`satin_w_x3D_3`), which is decoded here.
//! Parameters on a group apply to everything inside it; children override.
//!
//! Tokens (separated by spaces, underscores, commas or semicolons):
//!   fill | satin | run | contour | blanket | couching | applique | meander | ripple | cross | tartan | manual | photo | skip   stitch type
//!   a=DEG      fill angle
//!   s=MM       row / zigzag spacing
//!   l=MM       max stitch length
//!   u=0|1      underlay on/off
//!   ul=LIST    satin underlay: center+contour+zigzag, or none
//!   fu=LIST    fill underlay: walk+rows, or none (the fabric's unless it's said)
//!   pc=MM      pull compensation per side
//!   us=MM      spacing of fill underlay rows or satin zigzag peaks (0.5 to 5)
//!   ui=MM      how far inside the edge the underlay runs (0 to 3; the stock 0.4 if not said)
//!   ulen=MM    stitch length of underlay passes (1 to 7; default 3 fill rows, 2 edge walk, 2.5 satin)
//!   ua=DEG     fill underlay row angle relative to the top fill (-90 to 90; default 90)
//!   r=N        running-stitch passes (3 = bean)
//!   w=MM       satin width (overrides stroke width)
//!   nib=NAME   satin brush profile (round, flat, oval or tapered)
//!   nibturn=A  how far a flat or an oval brush is turned from the way it's held
//!              (flat: its edge at 45 degrees, oval: lying flat), degrees: with its
//!              line as that's turned, or by the Angle it's given
//!   corner=C   how a satin line turns sharp corners: auto, hand, mitre or cap
//!   tack=T     appliqué tack-down: off, zigzag (the default), e, v or run
//!   cover=C    appliqué cover: satin (the default), e or v (these hold the
//!              piece down themselves: no tack-down is sewn with them)
//!   material=1 appliqué: sew the outline on the appliqué fabric first, then
//!              stop, to cut the piece out on
//!   place2=1   appliqué: sew the placement line twice
//!   border     satin on a filled shape follows its outline instead of filling it
//!              (couching: border=0 fills the shape with rows of yarn)
//!   follow=F   contour fill's rows go round the outline (shape) or in circles (circle).
//!              Unset: circles for a spiral, the outline for rings
//!   spiral     contour fill wound as a spiral rather than rings
//!   rows=R     contour rows that follow the shape: even, or flexible (each a
//!              smaller copy of the outline)
//!   rings=J    contour fill's rings: joined by a stitch (sewn) or each tied off
//!              (cut). Unset: whichever the way between them allows
//!   from=F     contour spiral: starts at the edge or the center
//!   open=1     contour fill whose rows leave what's beneath them whole, near as
//!              they are (an older design's open rows; past 1.5 mm they always do)
//!   bends=B    how a contour's even rows go past a corner into the shape: round or
//!              sharp. Unset: round one sharper than square (for rings, only if
//!              `rings` is set)
//!   middle=X:Y what a contour's circles go round, mm from the element's own origin
//!              (as `guide`). Unset: the middle of the shape
//!   joinat=T   the point of the outline (0-1 along it) a contour's rings are
//!              joined nearest
//!   seq=S      couching fill: spiral (round and round) or zigzag (back and forth rows)
//!   from=F     couching fill starts: edge or center (spiral), auto, tl, tr, bl or br (zigzag)
//!   ends=E     couching fill ends at the start or opposite it (start, opposite)
//!   style=S    satin top stitches: satin, s (S-stitch) or zigzag
//!   colors=LIST  multicolor satin: thread colors across the column (RRGGBB+RRGGBB…)
//!   sett=LIST  tartan stripes: COLOR:MM+COLOR:MM… (mirrored to a symmetric sett)
//!   cell=MM    cross-stitch cell size
//!   contrast=N photo: flatter (to −100) or starker (to 100) than the picture
//!   sews=light photo: the thread is the picture's light, for dark cloth
//!              (sews=dark: its dark, for light cloth)
//!   nobg       photo: the picture's background is left bare (nobg=0: sewn)
//!   tol=N      photo: how unlike its edges the picture can be and still be
//!              background, 0 to 1
//!   stagger=N random=PCT feather=MM featherside=start|end|both   fill texture
//!   featherposition=inside|outside   shorten or extend the selected row ends
//!   stops=own:0+RRGGBB:60  fill: the threads it blends through and where each
//!              is across the shape, percent (`own`: the object's own color).
//!              own:100:40 opens the rows up to 40% there, :0 to bare cloth
//!   fade=PCT   fill: the rows open up across the shape, to bare cloth at 100
//!              (negative: from the other side)
//!   ss=0|1     short stitches on tight satin curves
//!   split=MM splitrandom=PCT   satin: split stitches longer than this (0: off),
//!              and how much where they're split varies
//!   lean=DEG   satin stitches lean this far from square across (−60 to 60)
//!   even=0|1   satin zigzag: 1 shares each step between the stitch over and the
//!              stitch back (the default); 0 sews one straight across and the
//!              other the whole step
//!   cut        satin on a filled shape: cut into columns where its strokes part,
//!              corners squared (the default; cut=0: read as strokes by their
//!              chordal axis, corners mitred, unless a corner is too sharp or a
//!              join unclear, when it's cut)
//!   mitred     satin on a filled shape, with cut=0: every corner mitred however
//!              sharp (mitred=0: not)
//!   overlap    satin on a filled shape: its letters' strokes as whole columns
//!              laid over each other where they meet, as a hand digitiser sews
//!              them (overlap=0: not)
//!   rails=A+B  two-rail satin: which subpaths are the rails (1 = the path's first)
//!              first (a piece of a route, which the next piece goes on from)
//!   t=RRGGBB   thread color (overrides the SVG paint)
//!   o=N        sewing order
//!   st=T       start sewing at this point of the outline (0–1 along it)
//!   en=T       end sewing at this point of the outline
//!   trimbefore cut before this object (if a thread is running); trimbefore=0
//!              overrides an inherited request and leaves automatic planning
//!   trim       cut the thread after this object
//!   stop       pause the machine after this object (add foam, trim appliqué)
//!   keep=1     sewn where it's listed (objects of one thread that don't overlap
//!              are otherwise sewn the shortest way round)
//! A `stroke.` prefix (e.g. `stroke.run`) applies a token only to the stroke of
//! an element that has both a fill and a stroke; that element's unprefixed
//! tokens are its fill's alone.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Fill,
    Satin,
    Run,
    Skip,
    /// Concentric rows that follow the outline (Hatch "contour fill").
    Contour,
    /// Blanket / E-stitch edge: a run with prongs into the shape.
    Blanket,
    /// Yarn couched down with Brother's couching foot "Y": a line of small
    /// triangles, each pointing the way it's sewn (see
    /// [`crate::stitch::couching`]). Each line starts after a machine stop.
    Couching,
    /// Fabric appliqué: placement line, stop, tack-down, stop, satin cover.
    Applique,
    /// Every path vertex is a needle point (imported machine files, hand digitizing).
    Manual,
    /// One wandering line through the shape (quilting-style meander).
    Meander,
    /// Running-stitch rows between two open lines. (On a filled shape, in
    /// files made before Contour had them: see [`Params::ripple_as_contour`].)
    Ripple,
    /// A grid of X's.
    Cross,
    /// Woven stripes in several threads.
    Tartan,
    /// A motif repeated over the shape in rows of running stitch (see
    /// [`crate::stitch::motif`]).
    Motif,
    /// A picture sewn by its light and dark, in one thread (see
    /// [`crate::photo`]): the shape is the picture's frame, and `angle`
    /// and `spacing` are its rows' (the angle from the frame's top edge:
    /// a photo that's turned turns its rows with it).
    Photo,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Fill => "fill",
            Kind::Satin => "satin",
            Kind::Run => "run",
            Kind::Skip => "skip",
            Kind::Contour => "contour",
            Kind::Blanket => "blanket",
            Kind::Couching => "couching",
            Kind::Applique => "applique",
            Kind::Manual => "manual",
            Kind::Meander => "meander",
            Kind::Ripple => "ripple",
            Kind::Cross => "cross",
            Kind::Tartan => "tartan",
            Kind::Motif => "motif",
            Kind::Photo => "photo",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        match s.to_ascii_lowercase().as_str() {
            "fill" | "tatami" => Some(Kind::Fill),
            "satin" => Some(Kind::Satin),
            "run" | "running" => Some(Kind::Run),
            "skip" | "off" | "nostitch" => Some(Kind::Skip),
            "contour" => Some(Kind::Contour),
            "blanket" | "estitch" => Some(Kind::Blanket),
            "couching" => Some(Kind::Couching),
            "applique" | "appliqué" => Some(Kind::Applique),
            "manual" => Some(Kind::Manual),
            "meander" => Some(Kind::Meander),
            "ripple" => Some(Kind::Ripple),
            "cross" | "crossstitch" | "cross-stitch" => Some(Kind::Cross),
            "tartan" | "plaid" => Some(Kind::Tartan),
            "motif" => Some(Kind::Motif),
            "photo" => Some(Kind::Photo),
            _ => None,
        }
    }
}

/// Satin underlay passes (bit flags).
pub mod underlay {
    pub const CENTER: u8 = 1;
    pub const CONTOUR: u8 = 2;
    pub const ZIGZAG: u8 = 4;

    pub fn parse(v: &str) -> Option<u8> {
        if v == "none" || v == "0" {
            return Some(0);
        }
        let mut m = 0;
        for part in v.split(['+', '|', '/']) {
            m |= match part {
                "center" | "c" => CENTER,
                "contour" | "edge" | "e" => CONTOUR,
                "zigzag" | "z" => ZIGZAG,
                _ => return None,
            };
        }
        Some(m)
    }

    pub fn format(m: u8) -> String {
        if m == 0 {
            return "none".into();
        }
        let mut v = Vec::new();
        for (bit, name) in [(CENTER, "center"), (CONTOUR, "contour"), (ZIGZAG, "zigzag")] {
            if m & bit != 0 {
                v.push(name);
            }
        }
        v.join("+")
    }
}

/// Fill underlay passes (bit flags). (Their own, not a satin's: an object
/// keeps both as its stitch type changes.)
pub mod fill_underlay {
    /// A run just inside the edge.
    pub const WALK: u8 = 1;
    /// Rows across the fill's.
    pub const ROWS: u8 = 2;

    pub fn parse(v: &str) -> Option<u8> {
        if v == "none" || v == "0" {
            return Some(0);
        }
        v.split(['+', '|', '/']).try_fold(0, |m, part| match part {
            "walk" | "w" => Some(m | WALK),
            "rows" | "r" => Some(m | ROWS),
            _ => None,
        })
    }

    /// The names of the passes `m` has.
    pub fn names(m: u8) -> Vec<&'static str> {
        [(WALK, "walk"), (ROWS, "rows")]
            .into_iter()
            .filter(|(bit, _)| m & bit != 0)
            .map(|(_, name)| name)
            .collect()
    }

    pub fn format(m: u8) -> String {
        let names = names(m);
        if names.is_empty() { "none".into() } else { names.join("+") }
    }
}

/// The most a satin's stitches can lean from square across, degrees.
pub const MAX_LEAN: f64 = 60.0;

/// How the thread gets from an object to the next one in its color
/// block when it's told not to be cut there (as the connectors of
/// Wilcom's EmbroideryStudio and Hatch: a jump, or a travel run).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Join {
    /// The needle is carried there without sewing: a loose thread across
    /// the cloth, tied at both ends, to be snipped by hand.
    Jump,
    /// Sewn straight there with running stitches: it shows, unless what's
    /// sewn later covers it.
    Run,
}

/// What the thread does on leaving one letter of a text for another,
/// said of that letter (a text's `letters` setting): cut, or not cut and
/// on to the next by a jump or a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    Trim,
    Jump,
    Run,
}

impl Link {
    /// The longest Link Letters may be set to, mm.
    pub const LINK_MAX: f64 = 20.0;

    /// A text's Link Letters as written in its settings: the link's code
    /// and how far, `j3` (a jump of up to 3 mm). Only Jump and Run link.
    pub fn link_code((how, mm): (Link, f64)) -> String {
        debug_assert_ne!(how, Link::Trim);
        format!("{}{}", how.code(), fmt_num(mm.clamp(0.5, Self::LINK_MAX)))
    }

    /// The reverse of [`Self::link_code`]: `None` for anything else.
    pub fn parse_link(v: &str) -> Option<(Link, f64)> {
        let how = Link::of(v.chars().next()?).filter(|l| *l != Link::Trim)?;
        let mm = v[1..].parse::<f64>().ok().filter(|m| m.is_finite() && *m > 0.0)?;
        Some((how, mm.clamp(0.5, Self::LINK_MAX)))
    }

    fn code(self) -> char {
        match self {
            Link::Trim => 't',
            Link::Jump => 'j',
            Link::Run => 'r',
        }
    }

    fn of(c: char) -> Option<Link> {
        match c {
            't' => Some(Link::Trim),
            'j' => Some(Link::Jump),
            'r' => Some(Link::Run),
            _ => None,
        }
    }
}

impl Join {
    pub fn parse(s: &str) -> Option<Join> {
        match s {
            "jump" => Some(Join::Jump),
            "run" => Some(Join::Run),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Join::Jump => "jump",
            Join::Run => "run",
        }
    }
}

/// One of an appliqué's steps, sewn by an object of its own once
/// the appliqué is broken apart (Stitch › Appliqué › Break Apart Appliqué): its
/// appliqué material outline, placement line, tack-down or cover.
/// `step=material`, `step=placement`, `step=tackdown`, `step=cover` in an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppliqueStep {
    /// The outline sewn on the appliqué fabric, to cut the piece out on
    /// (PE-Design's Appliqué material): sewn only when asked for. A PES can
    /// have it too (see [`crate::formats::pes`]), and keeps it.
    Material,
    Placement,
    TackDown,
    Cover,
}

impl AppliqueStep {
    /// Those an appliqué can sew, in order.
    pub const ALL: [AppliqueStep; 4] = [
        AppliqueStep::Material,
        AppliqueStep::Placement,
        AppliqueStep::TackDown,
        AppliqueStep::Cover,
    ];

    pub fn parse(s: &str) -> Option<AppliqueStep> {
        match s {
            "material" => Some(AppliqueStep::Material),
            "placement" => Some(AppliqueStep::Placement),
            "tackdown" => Some(AppliqueStep::TackDown),
            "cover" => Some(AppliqueStep::Cover),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AppliqueStep::Material => "material",
            AppliqueStep::Placement => "placement",
            AppliqueStep::TackDown => "tackdown",
            AppliqueStep::Cover => "cover",
        }
    }

    /// The word its object's name ends with once the appliqué is broken
    /// apart (`heart placement`).
    pub fn word(self) -> &'static str {
        match self {
            AppliqueStep::Material => "material",
            AppliqueStep::Placement => "placement",
            AppliqueStep::TackDown => "tack-down",
            AppliqueStep::Cover => "cover",
        }
    }

    /// Which of the appliqué's sewing steps it is (0, 1, 2), or 3 for the
    /// outline sewn before them. (Plan files have these numbers.)
    pub fn index(self) -> usize {
        match self {
            AppliqueStep::Placement => 0,
            AppliqueStep::TackDown => 1,
            AppliqueStep::Cover => 2,
            AppliqueStep::Material => 3,
        }
    }
}

/// How an appliqué's piece is held down before it's trimmed and covered
/// (PE-Design's tack-down stitches, plus a running line). `tack=v` in an
/// id; unset, a narrow zigzag. Not sewn with an E or V stitch cover,
/// which holds the piece down itself (see [`AppliqueCover::tacks`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppliqueTack {
    /// No tack-down: the piece is cut to shape before it's laid down.
    Off,
    /// A narrow zigzag across the cut edge (ZigZag's tack-down before
    /// there was a choice).
    #[default]
    Zigzag,
    /// E stitch: a running line on the edge with prongs into the piece.
    E,
    /// V stitch: a running line on the edge with a V into the piece now
    /// and then.
    V,
    /// A running line a little inside the edge, so it always catches the
    /// piece.
    Run,
}

impl AppliqueTack {
    pub const ALL: [AppliqueTack; 5] = [
        AppliqueTack::Off,
        AppliqueTack::Zigzag,
        AppliqueTack::E,
        AppliqueTack::V,
        AppliqueTack::Run,
    ];

    pub fn parse(s: &str) -> Option<AppliqueTack> {
        match s {
            "off" | "none" | "0" => Some(AppliqueTack::Off),
            "zigzag" | "z" => Some(AppliqueTack::Zigzag),
            "e" | "estitch" => Some(AppliqueTack::E),
            "v" | "vstitch" => Some(AppliqueTack::V),
            "run" | "running" => Some(AppliqueTack::Run),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AppliqueTack::Off => "off",
            AppliqueTack::Zigzag => "zigzag",
            AppliqueTack::E => "e",
            AppliqueTack::V => "v",
            AppliqueTack::Run => "run",
        }
    }
}

/// The stitch that covers an appliqué's raw edge (PE-Design's covering
/// stitches). `cover=e` in an id; unset, satin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppliqueCover {
    /// A satin column over the edge.
    #[default]
    Satin,
    /// E stitch (blanket stitch): a running line along the edge with
    /// straight prongs into the piece.
    E,
    /// V stitch: a running line along the edge with a V into the piece
    /// every so often.
    V,
}

impl AppliqueCover {
    pub const ALL: [AppliqueCover; 3] = [AppliqueCover::Satin, AppliqueCover::E, AppliqueCover::V];

    pub fn parse(s: &str) -> Option<AppliqueCover> {
        match s {
            "satin" => Some(AppliqueCover::Satin),
            "e" | "estitch" | "blanket" => Some(AppliqueCover::E),
            "v" | "vstitch" => Some(AppliqueCover::V),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AppliqueCover::Satin => "satin",
            AppliqueCover::E => "e",
            AppliqueCover::V => "v",
        }
    }

    /// Whether a tack-down is sewn before this cover: an E or a V stitch
    /// holds the piece down itself, as in PE-Design.
    pub fn tacks(self) -> bool {
        self == AppliqueCover::Satin
    }
}

/// The most an underlay may be set back from the edge, mm.
pub const MAX_UNDERLAY_INSET_MM: f64 = 3.0;
pub const MIN_UNDERLAY_SPACING_MM: f64 = 0.5;
pub const MAX_UNDERLAY_SPACING_MM: f64 = 5.0;
pub const MIN_UNDERLAY_LEN_MM: f64 = 1.0;
pub const MAX_UNDERLAY_LEN_MM: f64 = 7.0;
pub const MIN_UNDERLAY_ANGLE_DEG: f64 = -90.0;
pub const MAX_UNDERLAY_ANGLE_DEG: f64 = 90.0;

use crate::stitch::contour::{Bends, Follow, RingJoin, Rows};
use crate::stitch::fill::{FeatherPosition, FeatherSide, Texture};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    pub kind: Option<Kind>,
    /// Stitch type restored when an outlined shape's fill is switched back on.
    pub resume_fill: Option<Kind>,
    pub angle: Option<f64>,
    pub spacing: Option<f64>,
    pub len: Option<f64>,
    pub underlay: Option<bool>,
    pub satin_underlay: Option<u8>,
    /// A fill's passes (see [`fill_underlay`]); None: the fabric's.
    pub fill_underlay: Option<u8>,
    pub pull: Option<f64>,
    /// How far inside the shape's edge the underlay runs, mm (satin contour
    /// and zigzag, fill rows and edge walk); None: [`defaults::UNDERLAY_INSET_MM`].
    /// `ui=0.8` in an id.
    pub underlay_inset: Option<f64>,
    /// Distance between fill underlay rows or satin zigzag peaks, in mm.
    /// Unset follows the fabric for fills and the stock zigzag for satin.
    pub underlay_spacing: Option<f64>,
    /// Stitch length of underlay passes in mm (fill rows/edge walk, satin
    /// center/contour). Unset keeps the stock lengths. `ulen=3.5` in an id.
    pub underlay_len: Option<f64>,
    /// Fill underlay row angle relative to the top fill direction, degrees
    /// (-90 to 90); None: 90 (perpendicular). `ua=45` in an id.
    pub underlay_angle: Option<f64>,
    /// Where a satin stroke or border sits on its line, percent: 0 all
    /// outside (right of the way an open line runs), 50 centered, 100 all
    /// inside (left); None: 50. `pos=80` in an id.
    pub satin_position: Option<f64>,
    /// Width along a satin line or border. Unset keeps a constant width.
    pub satin_brush: Option<crate::stitch::satin::SatinBrush>,
    /// How far a flat or an oval brush is turned from the way it's held,
    /// degrees: with its line, so turning a stroke doesn't change its widths,
    /// and by the angle it's given (see [`Params::satin_brush_angle`]).
    pub satin_brush_turn: Option<f64>,
    /// How a satin line or border turns its line's sharp corners (see
    /// [`crate::stitch::satin::SatinCorner`]). Unset: Auto, fanned round.
    /// `corner=mitre` in an id.
    pub satin_corner: Option<crate::stitch::satin::SatinCorner>,
    pub repeats: Option<u32>,
    pub width: Option<f64>,
    pub border: Option<bool>,
    pub short_stitches: Option<bool>,
    pub thread: Option<[u8; 3]>,
    pub order: Option<u32>,
    /// Satin auto-split: stitches longer than this (mm) are split; 0 = off.
    pub split: Option<f64>,
    /// How much where they're split varies from stitch to stitch, percent.
    pub split_random: Option<f64>,
    /// Random satin edge variation as a percent of the stitch width.
    pub edge_a: Option<f64>,
    pub edge_b: Option<f64>,
    /// Running stitch rows interpolated between two open rails.
    pub ripple_lines: Option<f64>,
    pub ripple_reverse: Option<bool>,
    /// How far a satin's stitches lean from square across the column,
    /// degrees (−60 to 60).
    pub lean: Option<f64>,
    /// Satin zigzag: each step along the column shared evenly between the
    /// stitch over and the stitch back (see [`defaults::SATIN_EVEN`]).
    pub even: Option<bool>,
    /// Satin on a filled shape: cut into columns where its strokes part,
    /// their corners squared (see [`crate::stitch::columns::split`]),
    /// instead of read as strokes by its chordal axis, corners mitred (see
    /// [`crate::stitch::cat`]). Unset: cut. `false`: by the chordal axis,
    /// unless its corners are too sharp or its joins unclear for that.
    pub cut: Option<bool>,
    /// Satin on a filled shape not cut: read as strokes by its chordal
    /// axis, every corner mitred, however sharp. Unset: as `cut` says.
    pub mitred: Option<bool>,
    /// Satin on a filled shape: its strokes as whole columns that overlap
    /// where they meet, instead of the pieces it's cut into there (see
    /// [`crate::stitch::columns::overlapping`]). Unset: not.
    pub overlap: Option<bool>,
    /// A two-rail satin's rails: which of the path's subpaths they are,
    /// counted from 1 (the rest are rungs). Unset: worked out from what
    /// crosses what.
    pub rails: Option<(u32, u32)>,
    /// Subpaths of a detached outline are independent lines, even around a hole.
    pub centerlines: Option<bool>,
    /// Where on the outline sewing starts and ends (0–1 along it; see
    /// [`crate::design::outline_at`]), like Ink/Stitch's start and end
    /// commands.
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// Contour fill as a spiral, not rings.
    pub spiral: Option<bool>,
    /// Contour fill: what its rows go round (see [`Params::contour_follow`]).
    pub follow: Option<Follow>,
    /// Contour fill that follows the shape: how its rows are spaced.
    pub rows: Option<Rows>,
    /// Contour fill: what the thread does between its rings.
    pub rings: Option<RingJoin>,
    /// Contour fill: its rows let what's beneath them show, near as they are
    /// (see [`Params::contour_opens`]).
    pub open: Option<bool>,
    /// How a contour's even rows go past a corner into the shape (see
    /// [`crate::design::contour_bends`]).
    pub bends: Option<Bends>,
    /// What a contour's circles go round, where that isn't the middle of the
    /// shape: mm from the element's own origin, as [`Params::guide`].
    pub middle: Option<(f64, f64)>,
    /// The point of the outline (0-1 along it) a contour's rings are joined
    /// nearest.
    pub join_at: Option<f64>,
    /// Couching fill: the way the yarn goes (see
    /// [`crate::stitch::couching::Sequence`]).
    pub sequence: Option<crate::stitch::couching::Sequence>,
    /// Couching fill, or a contour's spiral: where it starts.
    pub from: Option<crate::stitch::couching::Start>,
    /// Couching fill: it ends where it started.
    pub back: Option<bool>,
    /// Satin top-stitch pattern.
    pub style: Option<crate::stitch::satin::SatinStyle>,
    /// Multicolor satin: the threads across the column, first at rail a.
    pub colors: Option<Vec<[u8; 3]>>,
    /// Tartan stripes (color, width mm), mirrored into a symmetric sett.
    pub sett: Option<Vec<([u8; 3], f64)>>,
    /// Cross-stitch cell size, mm.
    pub cell: Option<f64>,
    /// A fill that fades: its rows open up across the shape, from its
    /// spacing on one side to bare cloth on the other at 100 (percent;
    /// negative: from the other side; 0: not at all, said outright, as an
    /// object in a group that fades does). See [`crate::stitch::fill::FillParams::fade`].
    pub fade: Option<f64>,
    /// A fill that blends from thread to thread across the shape (the way
    /// `fade` goes, which it takes the place of): in order of place, two at
    /// least. See [`Params::fill_stops`].
    pub stops: Option<Vec<FadeStop>>,
    /// Optional overrides inherit independently from the group.
    pub stagger: Option<u32>,
    pub randomness: Option<f64>,
    pub feather: Option<f64>,
    pub feather_side: Option<FeatherSide>,
    pub feather_position: Option<FeatherPosition>,
    /// A motif (see [`crate::stitch::motif`]): its lines, mm, each a list
    /// of points; laid out from their top-left corner. On a fill, a
    /// patterned fill; on a motif fill, what's repeated. `motif=X:Y+X:Y`,
    /// lines separated by `/`.
    pub motif: Option<Vec<Vec<(f64, f64)>>>,
    /// Shared drawing. The lines above remain self-contained on export.
    pub pattern_id: Option<u64>,
    /// A fill's direction line: its rows follow this line, laid across
    /// it, instead of running straight at `angle` (see
    /// [`crate::stitch::fill::guided`]). A path of its own, edited with
    /// the path tools: its points, mm, from the element's own origin (see
    /// [`crate::svg::Shape::origin`]), so it moves with the object.
    /// `guide=X:Y+X:Y`, a point that curves as `X:Y:IX:IY:OX:OY` (see
    /// [`parse_line`]).
    pub guide: Option<Vec<LinePoint>>,
    /// The motif's tile, mm (width, height): how far apart its copies are.
    /// Unset: the motif's own size. `tile=W:H`.
    pub tile: Option<(f64, f64)>,
    /// How the motif's tiles are laid out. Unset: brick. `layout=grid`.
    pub layout: Option<crate::stitch::motif::Layout>,
    /// On a patterned fill: needle points only where the motif is, and
    /// where a stitch would be longer than `len` without one (see
    /// [`Params::pattern_only`]). `needles=pattern`; `needles=all` says
    /// it isn't, in a group that is.
    pub only_pattern: Option<bool>,
    /// A photo's contrast, −100 (flatter) to 100 (starker): 0, the
    /// picture's own. `contrast=20`.
    pub contrast: Option<f64>,
    /// A photo sewn on dark cloth: the thread is the picture's light,
    /// where on light cloth it's its dark. `sews=light` (`sews=dark`:
    /// not).
    pub dark: Option<bool>,
    /// A photo's background left bare, its subject alone sewn. `nobg`
    /// (`nobg=0`: not).
    pub no_background: Option<bool>,
    /// How unlike its edges a photo can be and still be background, 0 to
    /// 1 (see [`crate::photo::FlashOptions::background_tolerance`]).
    /// `tol=0.3`.
    pub tolerance: Option<f64>,
    /// The way the thread comes to this object from the one sewn before
    /// it in the same thread, drawn by hand: points (mm, the design's
    /// coordinates) it's sewn through with running stitches, in place of
    /// a cut or the planner's own way. None of them: straight there.
    /// `via=X:Y+X:Y` in an id (`via=direct` for none); a point the way
    /// curves through has its two handles after it, as a direction line's
    /// has (see [`parse_line`]).
    pub via: Option<Vec<LinePoint>>,
    /// Cut the thread after this object, whatever comes next.
    pub trim: Option<bool>,
    /// Don't cut after this object: the thread goes on to the next one in
    /// its color block, however far, by a jump or a run (see [`Join`]).
    /// A cut asked for (here, or before the next object) or a stop wins.
    /// `join=jump`, `join=run` in an id.
    pub join: Option<Join>,
    /// An appliqué sewing one of its steps alone (see [`AppliqueStep`]):
    /// `None`, all three, with a stop after the first two.
    pub step: Option<AppliqueStep>,
    /// An appliqué's tack-down stitch (see [`AppliqueTack`]). `tack=run`.
    pub applique_tack: Option<AppliqueTack>,
    /// An appliqué's cover stitch (see [`AppliqueCover`]). `cover=e`.
    pub applique_cover: Option<AppliqueCover>,
    /// An appliqué sews its outline on the appliqué fabric first, with a
    /// stop after it, to cut the piece out on (see
    /// [`AppliqueStep::Material`]). `material=1` in an id.
    pub applique_material: Option<bool>,
    /// An appliqué's placement line is sewn twice, there and back, to
    /// show up better. `place2=1` in an id.
    pub applique_place_twice: Option<bool>,
    /// The cut, stop or join said of this object was set by an agent,
    /// not by hand: the lists show it as they show what ZigZag decides
    /// (an agent's choices are automatic ones, made for the person).
    /// Cleared when any of them is set by hand. `set=agent` in an id.
    pub agent_set: Option<bool>,
    /// A text's letters that say what the thread does after them (see
    /// [`Link`]): each by its place among the text's glyphs, from 0.
    /// The rest are left to the planner. `letters=0t+2j` in an id.
    pub letters: Option<Vec<(usize, Link)>>,
    /// Force a cut before this object; false/None lets the planner decide.
    pub trim_before: Option<bool>,
    /// Hidden: not shown and not sewn (its stitch settings are kept for
    /// when it's shown again). `hide=1` in an id.
    pub hide: Option<bool>,
    /// Locked: it can't be selected or moved on the canvas (a background,
    /// so dragging over it selects what's on it). It sews as usual.
    /// `lock=1` in an id.
    pub lock: Option<bool>,
    /// Pause the machine after this object (same thread, new color block).
    pub stop: Option<bool>,
    /// This stop was added for One Piece at a Time. Only that command's
    /// own stops may be taken away by All Fabric at Once.
    pub piece_stop: bool,
    /// Sewn where it's listed: put there by hand (in the Sequence panel),
    /// so the shortest way round the objects of its thread leaves it be.
    /// `keep=1` in an id.
    pub keep: Option<bool>,
}

/// Fabric presets: the defaults every stitch setting falls back to. Picking the
/// right one matters more than any single slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fabric {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub fill_spacing: f64,
    pub fill_len: f64,
    pub fill_pull: f64,
    /// Run an inset outline before the fill (stops edges from curling).
    pub fill_edge_walk: bool,
    /// Spacing of the perpendicular fill underlay rows, mm.
    pub fill_underlay_spacing: f64,
    pub satin_spacing: f64,
    pub satin_pull: f64,
    /// The narrowest satin (mm) that gets a center walk under it when its
    /// underlay is automatic: narrower ones have none. Lower on cloth that
    /// stitches sink into.
    pub satin_underlay_from: f64,
    pub run_len: f64,
}

pub const FABRICS: [Fabric; 8] = [
    Fabric {
        id: "standard",
        name: "Standard (twill, denim, patches)",
        about: "Stable woven fabric. Classic densities.",
        fill_spacing: 0.25,
        fill_len: 3.0,
        fill_pull: 0.2,
        fill_edge_walk: false,
        fill_underlay_spacing: 1.5,
        satin_spacing: 0.4,
        satin_pull: 0.15,
        satin_underlay_from: 1.5,
        run_len: 2.5,
    },
    Fabric {
        id: "light-woven",
        name: "Light woven (shirts, quilting cotton)",
        about: "Thin, stable cloth that puckers under dense stitching. Lighter fill and satin, a little more pull compensation, and an edge walk to hold shapes flat.",
        fill_spacing: 0.32,
        fill_len: 3.0,
        fill_pull: 0.25,
        fill_edge_walk: true,
        fill_underlay_spacing: 2.0,
        satin_spacing: 0.42,
        satin_pull: 0.2,
        satin_underlay_from: 1.5,
        run_len: 2.3,
    },
    Fabric {
        id: "thin-cap",
        name: "Thin cotton cap (unstructured)",
        about: "Light, flexible crown. Lighter fill, more pull compensation, edge walk to keep shapes flat.",
        fill_spacing: 0.35,
        fill_len: 3.0,
        fill_pull: 0.2,
        fill_edge_walk: true,
        fill_underlay_spacing: 2.0,
        satin_spacing: 0.42,
        satin_pull: 0.2,
        satin_underlay_from: 1.5,
        run_len: 2.2,
    },
    Fabric {
        id: "structured-cap",
        name: "Structured cap (buckram front)",
        about: "Stiff front panel. Medium density.",
        fill_spacing: 0.3,
        fill_len: 3.5,
        fill_pull: 0.15,
        fill_edge_walk: true,
        fill_underlay_spacing: 1.8,
        satin_spacing: 0.4,
        satin_pull: 0.2,
        satin_underlay_from: 1.5,
        run_len: 2.5,
    },
    Fabric {
        id: "knit",
        name: "Knit (beanie, jersey, fleece)",
        about: "Stretchy or lofty. Strong underlay (a center walk under satins from 1 mm) and pull compensation so stitches don't sink.",
        fill_spacing: 0.3,
        fill_len: 2.8,
        fill_pull: 0.3,
        fill_edge_walk: true,
        fill_underlay_spacing: 1.2,
        satin_spacing: 0.38,
        satin_pull: 0.3,
        satin_underlay_from: 1.0,
        run_len: 2.0,
    },
    Fabric {
        id: "performance-knit",
        name: "Performance knit (polo, athletic)",
        about: "Thin and very stretchy. Light fill so it doesn't pucker, the most pull compensation, and underlay under satins from 1 mm.",
        fill_spacing: 0.38,
        fill_len: 3.0,
        fill_pull: 0.35,
        fill_edge_walk: true,
        fill_underlay_spacing: 1.5,
        satin_spacing: 0.42,
        satin_pull: 0.35,
        satin_underlay_from: 1.0,
        run_len: 2.2,
    },
    Fabric {
        id: "pile",
        name: "Towel and high pile (terry, sherpa)",
        about: "Loops or nap that stitches sink into. The closest underlay to hold the pile down, longer stitches that lie on top of it, and generous pull compensation. Sew it with a topping.",
        fill_spacing: 0.3,
        fill_len: 3.5,
        fill_pull: 0.35,
        fill_edge_walk: true,
        fill_underlay_spacing: 1.0,
        satin_spacing: 0.36,
        satin_pull: 0.35,
        satin_underlay_from: 1.0,
        run_len: 2.5,
    },
    Fabric {
        id: "leather",
        name: "Leather and vinyl",
        about: "Every needle hole stays, and too many in a line cut it. Open fill and satin, long stitches, light underlay, little pull compensation.",
        fill_spacing: 0.45,
        fill_len: 4.0,
        fill_pull: 0.1,
        fill_edge_walk: false,
        fill_underlay_spacing: 2.5,
        satin_spacing: 0.5,
        satin_pull: 0.1,
        satin_underlay_from: 2.0,
        run_len: 3.0,
    },
];

impl Fabric {
    pub fn by_id(id: &str) -> Option<&'static Fabric> {
        FABRICS.iter().find(|f| f.id == id)
    }
    pub fn standard() -> &'static Fabric {
        &FABRICS[0]
    }
}

/// The smallest spacing and stitch length (mm) an object can ask for.
pub const MIN_SPACING: f64 = 0.05;
pub const MIN_LEN: f64 = 0.3;

/// Fixed defaults that don't depend on fabric (mm / degrees).
pub mod defaults {
    /// How far inside the edge an underlay runs, mm (the satin's; a fill's
    /// rows too, its edge walk 0.5).
    pub const UNDERLAY_INSET_MM: f64 = 0.4;
    pub const ZIGZAG_SPACING_MM: f64 = 3.0;
    pub const FILL_UNDERLAY_LEN_MM: f64 = 3.0;
    pub const FILL_WALK_LEN_MM: f64 = 2.0;
    pub const SATIN_UNDERLAY_LEN_MM: f64 = 2.5;
    /// Fill underlay rows run across (perpendicular to) the top fill by default.
    pub const UNDERLAY_ANGLE_DEG: f64 = 90.0;
    /// A satin stroke or border centered on its line, percent.
    pub const SATIN_POSITION_PCT: f64 = 50.0;
    pub const FILL_ANGLE: f64 = 0.0;
    /// The longest stitch of a fill that's only its pattern, mm: what PES
    /// holds, the least of the formats (DST 12.1). Longer ones would be
    /// split as they're written, with needle points off the pattern.
    pub const PATTERN_LEN: f64 = 12.0;
    /// Width of a satin border that follows a filled shape's outline.
    pub const OUTLINE_SATIN_WIDTH: f64 = 2.0;
    pub const RUN_REPEATS: u32 = 1;
    pub const UNDERLAY: bool = true;
    pub const SHORT_STITCHES: bool = true;
    /// A satin's zigzag shares each step between its two stitches.
    pub const SATIN_EVEN: bool = true;
    /// Satin stitches longer than this are split (mm).
    pub const SATIN_SPLIT: f64 = 7.0;
    pub const CONTOUR_SPACING: f64 = 0.45;
    /// How far apart a contour's rows can be set.
    pub const CONTOUR_SPACING_MM: std::ops::RangeInclusive<f64> = 0.25..=20.0;
    /// The furthest apart they are and still cover the cloth.
    pub const CONTOUR_COVERS: f64 = 1.5;
    /// The nearest rows an older design's open contour could have were
    /// 0.5 mm apart.
    pub const CONTOUR_OPEN_LEAST: f64 = 0.499;
    /// About the furthest apart rings are that the planner joins unasked.
    pub const CONTOUR_JOINED: f64 = 4.0;
    pub const BLANKET_SPACING: f64 = 2.5;
    pub const BLANKET_WIDTH: f64 = 2.5;
    /// Couching: a triangle every 3 mm, 1.8 mm across, as Brother's
    /// built-in couching designs are sewn.
    pub const COUCHING_SPACING: f64 = 3.0;
    pub const COUCHING_WIDTH: f64 = 1.8;
    /// The spacing and width couching is sewn at, mm. A spacing or width
    /// kept from another stitch type (a fill's 0.4 mm rows, a satin's
    /// 5 mm column), or given by a group, is brought inside them: closer
    /// triangles stitch back over the yarn too often for the foot.
    pub const COUCHING_SPACING_MM: std::ops::RangeInclusive<f64> = 1.5..=6.0;
    pub const COUCHING_WIDTH_MM: std::ops::RangeInclusive<f64> = 0.8..=4.0;
    pub const APPLIQUE_WIDTH: f64 = 3.0;
    /// An appliqué's tack-down zigzag, sewn centered on the cut edge, mm.
    pub const APPLIQUE_TACK_WIDTH: f64 = 1.2;
    /// An E or V stitch appliqué cover: how far its prongs reach into the
    /// piece, and how far apart they are, mm. A width or spacing kept from
    /// a satin cover (its 0.4 mm density) is brought inside the ranges.
    pub const APPLIQUE_E_WIDTH: f64 = 2.5;
    pub const APPLIQUE_E_SPACING: f64 = 2.5;
    pub const APPLIQUE_V_WIDTH: f64 = 3.0;
    pub const APPLIQUE_V_SPACING: f64 = 4.0;
    pub const APPLIQUE_PRONG_WIDTH_MM: std::ops::RangeInclusive<f64> = 1.0..=6.0;
    pub const APPLIQUE_PRONG_SPACING_MM: std::ops::RangeInclusive<f64> = 1.5..=10.0;
    /// An E or V stitch tack-down's prongs: reach and spacing, mm.
    pub const APPLIQUE_TACK_PRONG: f64 = 1.5;
    pub const APPLIQUE_TACK_E_SPACING: f64 = 2.5;
    pub const APPLIQUE_TACK_V_SPACING: f64 = 4.0;
    /// How far inside the cut edge a running tack-down is sewn, mm: far
    /// enough that it catches the piece if it has shifted a little.
    pub const APPLIQUE_TACK_RUN_INSET: f64 = 1.0;
    pub const CROSS_CELL: f64 = 2.5;
    pub const MEANDER_SPACING: f64 = 3.0;
    pub const RIPPLE_SPACING: f64 = 2.5;
}

/// The most points a thread's way (`via=`) is read with.
pub const MAX_VIA: usize = 2_000;

impl Params {
    /// The settings of one object made from several: a custom setting any of
    /// them has is kept, and where numbers disagree the smaller wins (shorter
    /// stitches, tighter spacing). Other disagreements keep the first's.
    pub fn merged_smallest(many: &[&Params]) -> Params {
        let Some(first) = many.first() else {
            return Params::default();
        };
        let mut out = (*first).clone();
        macro_rules! keep {
            ($($field:ident),* $(,)?) => {
                $(if out.$field.is_none() {
                    out.$field = many[1..].iter().find_map(|p| p.$field.clone());
                })*
            };
        }
        macro_rules! min {
            ($($field:ident),* $(,)?) => {
                $(out.$field = many
                    .iter()
                    .filter_map(|p| p.$field)
                    .reduce(|a, b| if a <= b { a } else { b });)*
            };
        }
        min!(angle, spacing, len, pull, underlay_inset, underlay_spacing);
        min!(underlay_len, underlay_angle, satin_position, satin_brush_turn);
        min!(repeats, width, split, split_random, edge_a, edge_b, ripple_lines);
        min!(lean, cell, fade, stagger, randomness, feather, contrast);
        min!(tolerance, join_at, satin_underlay, fill_underlay);
        keep!(kind, resume_fill, underlay, satin_brush, satin_corner, border);
        keep!(short_stitches, thread, order, ripple_reverse, even, cut, mitred);
        keep!(overlap, rails, centerlines, start, end, spiral, follow, rows);
        keep!(open, rings, bends, middle, sequence, from, back, style, colors, sett);
        keep!(stops, feather_side, feather_position, motif, pattern_id, guide);
        keep!(tile, layout, only_pattern, dark, no_background, via, trim, join);
        keep!(step, applique_tack, applique_cover, applique_material);
        keep!(applique_place_twice, agent_set, letters, trim_before, hide);
        keep!(lock, stop, keep);
        out
    }

    /// Hidden: not shown, not sewn.
    pub fn hidden(&self) -> bool {
        self.hide == Some(true)
    }

    /// Deterministic hash of all fields without heap allocation (replacing
    /// `format!("{:?}", params)` in cache and fingerprint keys).
    pub fn hash_canonical(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        #[inline]
        fn fbits(v: f64) -> u64 {
            if v == 0.0 {
                0.0f64.to_bits()
            } else if v.is_nan() {
                f64::NAN.to_bits()
            } else {
                v.to_bits()
            }
        }
        #[inline]
        fn hopt_f64(v: Option<f64>, h: &mut impl std::hash::Hasher) {
            v.map(fbits).hash(h);
        }
        #[inline]
        fn hline(pts: Option<&[LinePoint]>, h: &mut impl std::hash::Hasher) {
            pts.is_some().hash(h);
            if let Some(pts) = pts {
                pts.len().hash(h);
                for p in pts {
                    // (Every field named: a new one fails to build here.)
                    let LinePoint { x, y, h_in, h_out } = p;
                    for v in [*x, *y, h_in.0, h_in.1, h_out.0, h_out.1] {
                        fbits(v).hash(h);
                    }
                }
            }
        }
        let Params {
            kind, resume_fill,
            angle,
            spacing,
            len,
            underlay,
            satin_underlay,
            fill_underlay,
            pull,
            underlay_inset,
            underlay_spacing,
            underlay_len,
            underlay_angle,
            satin_position,
            satin_brush,
            satin_brush_turn,
            satin_corner,
            repeats,
            width,
            border,
            short_stitches,
            thread,
            order,
            split,
            split_random,
            edge_a, edge_b, ripple_lines, ripple_reverse,
            lean,
            even,
            cut,
            mitred,
            overlap,
            rails, centerlines,
            start,
            end,
            spiral,
            follow,
            rows,
            rings,
            open,
            bends,
            middle,
            join_at,
            sequence,
            from,
            back,
            style,
            colors,
            sett,
            cell,
            fade,
            stops,
            stagger,
            randomness,
            feather,
            feather_side,
            feather_position,
            motif,
            pattern_id: _, // The lines, not the swatch identity, determine the stitches.
            guide,
            tile,
            layout,
            only_pattern,
            contrast,
            dark,
            no_background,
            tolerance,
            via,
            trim,
            join,
            step,
            applique_tack,
            applique_cover,
            applique_material,
            applique_place_twice,
            agent_set,
            letters,
            trim_before,
            hide,
            lock,
            stop,
            piece_stop,
            keep,
        } = self;
        kind.hash(h);
        resume_fill.hash(h);
        hopt_f64(*angle, h);
        hopt_f64(*spacing, h);
        hopt_f64(*len, h);
        underlay.hash(h);
        satin_underlay.hash(h);
        fill_underlay.hash(h);
        hopt_f64(*pull, h);
        hopt_f64(*underlay_inset, h);
        hopt_f64(*underlay_spacing, h);
        hopt_f64(*underlay_len, h);
        hopt_f64(*underlay_angle, h);
        hopt_f64(*satin_position, h);
        satin_brush.hash(h);
        hopt_f64(*satin_brush_turn, h);
        satin_corner.hash(h);
        repeats.hash(h);
        hopt_f64(*width, h);
        border.hash(h);
        short_stitches.hash(h);
        thread.hash(h);
        order.hash(h);
        hopt_f64(*split, h);
        hopt_f64(*split_random, h);
        hopt_f64(*edge_a, h);
        hopt_f64(*edge_b, h);
        hopt_f64(*ripple_lines, h);
        ripple_reverse.hash(h);
        hopt_f64(*lean, h);
        even.hash(h);
        cut.hash(h);
        mitred.hash(h);
        overlap.hash(h);
        rails.hash(h);
        centerlines.hash(h);
        hopt_f64(*start, h);
        hopt_f64(*end, h);
        spiral.hash(h);
        follow.hash(h);
        rows.hash(h);
        rings.hash(h);
        open.hash(h);
        bends.hash(h);
        middle.map(|(x, y)| (fbits(x), fbits(y))).hash(h);
        hopt_f64(*join_at, h);
        sequence.hash(h);
        from.hash(h);
        back.hash(h);
        style.hash(h);
        colors.hash(h);
        sett.is_some().hash(h);
        if let Some(sett) = sett {
            sett.len().hash(h);
            for &(c, w) in sett {
                c.hash(h);
                fbits(w).hash(h);
            }
        }
        hopt_f64(*cell, h);
        hopt_f64(*fade, h);
        stops.as_ref().map(Vec::len).hash(h);
        for FadeStop { color, at, opacity } in stops.iter().flatten() {
            color.hash(h);
            fbits(*at).hash(h);
            fbits(*opacity).hash(h);
        }
        stagger.hash(h);
        hopt_f64(*randomness, h);
        hopt_f64(*feather, h);
        feather_side.hash(h);
        feather_position.hash(h);
        motif.is_some().hash(h);
        if let Some(motif) = motif {
            motif.len().hash(h);
            for line in motif {
                line.len().hash(h);
                for &(x, y) in line {
                    fbits(x).hash(h);
                    fbits(y).hash(h);
                }
            }
        }
        hline(guide.as_deref(), h);
        tile.map(|(w, ht)| (fbits(w), fbits(ht))).hash(h);
        layout.hash(h);
        only_pattern.hash(h);
        hopt_f64(*contrast, h);
        dark.hash(h);
        no_background.hash(h);
        hopt_f64(*tolerance, h);
        hline(via.as_deref(), h);
        trim.hash(h);
        join.hash(h);
        step.hash(h);
        applique_tack.hash(h);
        applique_cover.hash(h);
        applique_material.hash(h);
        applique_place_twice.hash(h);
        agent_set.hash(h);
        letters.hash(h);
        trim_before.hash(h);
        hide.hash(h);
        lock.hash(h);
        stop.hash(h);
        piece_stop.hash(h);
        keep.hash(h);
    }

    /// Locked: not to be selected or moved on the canvas.
    pub fn locked(&self) -> bool {
        self.lock == Some(true)
    }

    pub fn fill_angle(&self) -> f64 {
        self.angle.unwrap_or(defaults::FILL_ANGLE)
    }
    /// The spacing set on this object, never below what can be sewn. (The
    /// panel, the tools and ids all keep it above this; a zero from
    /// anywhere else would have the stitch generators loop forever.)
    pub fn spacing_set(&self) -> Option<f64> {
        self.spacing.map(|s| s.max(MIN_SPACING))
    }
    /// The stitch length set on this object, likewise.
    pub fn len_set(&self) -> Option<f64> {
        self.len.map(|l| l.max(MIN_LEN))
    }
    pub fn fill_spacing(&self, f: &Fabric) -> f64 {
        self.spacing_set().unwrap_or(f.fill_spacing)
    }
    pub fn fill_len(&self, f: &Fabric) -> f64 {
        self.len_set().unwrap_or(self.usual_fill_len(f))
    }
    /// A fill's longest stitch unless it's set: the fabric's, or as long as
    /// machines take where only the pattern is to show.
    pub fn usual_fill_len(&self, f: &Fabric) -> f64 {
        if self.pattern_only() { defaults::PATTERN_LEN } else { f.fill_len }
    }
    /// A patterned fill with no needle points but its pattern's. (One that
    /// fades has no pattern to keep to: it's an ordinary fill.)
    pub fn pattern_only(&self) -> bool {
        self.only_pattern == Some(true)
            && self.kind.unwrap_or(Kind::Fill) == Kind::Fill
            && self.motif.is_some()
            && self.fill_fade() == 0.0
    }
    pub fn fill_pull(&self, f: &Fabric) -> f64 {
        self.pull.unwrap_or(f.fill_pull)
    }
    pub fn satin_spacing(&self, f: &Fabric) -> f64 {
        self.spacing_set().unwrap_or(f.satin_spacing)
    }
    /// Auto spacing: unless set explicitly, narrow columns are sewn more
    /// openly (they'd pile up) and wide ones a little denser.
    pub fn satin_spacing_for(&self, f: &Fabric, width_mm: f64) -> f64 {
        if let Some(s) = self.spacing_set() {
            return s;
        }
        let k = if width_mm < 1.5 {
            1.25
        } else if width_mm < 2.5 {
            1.1
        } else if width_mm > 5.0 {
            0.92
        } else {
            1.0
        };
        f.satin_spacing * k
    }
    /// How far a satin's stitches lean from square across, degrees.
    pub fn satin_lean(&self) -> f64 {
        self.lean.unwrap_or(0.0).clamp(-MAX_LEAN, MAX_LEAN)
    }
    /// Whether a satin's zigzag shares each step evenly between the stitch
    /// over and the stitch back.
    pub fn satin_even(&self) -> bool {
        self.even.unwrap_or(defaults::SATIN_EVEN)
    }
    /// A two-rail satin's marked rails, as indices into its subpaths.
    pub fn satin_rails(&self) -> Option<(usize, usize)> {
        self.rails
            .filter(|&(a, b)| a >= 1 && b >= 1 && a != b)
            .map(|(a, b)| (a as usize - 1, b as usize - 1))
    }
    /// Longest satin stitch before it's split, mm (`None` = never split).
    pub fn satin_split(&self) -> Option<f64> {
        let v = self.split.unwrap_or(defaults::SATIN_SPLIT);
        (v > 0.0).then_some(v.max(3.0))
    }
    /// How much where a satin's long stitches are split varies, percent.
    pub fn satin_split_random_pct(&self) -> f64 {
        self.split_random.unwrap_or(0.0).clamp(0.0, 100.0)
    }
    /// Top stitch variation per edge, as fractions of satin width.
    pub fn satin_edges(&self) -> [f64; 2] {
        [self.edge_a, self.edge_b].map(|v| v.unwrap_or(0.0).clamp(0., 40.) / 100.)
    }

    pub fn ripple_count(&self) -> usize {
        self.ripple_lines.unwrap_or(8.).round().clamp(2., 100.) as usize
    }

    pub fn satin_split_random(&self) -> f64 {
        self.satin_split().map_or(0.0, |_| self.satin_split_random_pct() / 100.0)
    }
    pub fn contour_spacing(&self) -> f64 {
        self.spacing_set().unwrap_or(defaults::CONTOUR_SPACING)
    }
    /// What a contour's rows go round. (Unsaid, a spiral is a round one:
    /// it was the only kind there was.)
    pub fn contour_follow(&self) -> Follow {
        self.follow.unwrap_or(if self.spiral == Some(true) { Follow::Circle } else { Follow::Shape })
    }
    pub fn contour_flexible(&self) -> bool {
        self.contour_follow() == Follow::Shape && self.rows == Some(Rows::Flexible)
    }
    /// Contour as a spiral or as rings. What its rows go round stays as it
    /// is, unsaid or not, and a new spiral winds outward.
    pub fn set_spiral(&mut self, on: bool) {
        self.follow = Some(self.contour_follow());
        if on && self.spiral != Some(true) {
            self.from.get_or_insert(crate::stitch::couching::Start::Center);
        }
        self.spiral = on.then_some(true);
    }
    /// Whether a contour's spiral begins in the middle and winds outward.
    pub fn contour_from_center(&self) -> bool {
        self.from.is_none_or(|f| f.spiral_from_center())
    }
    /// How a contour's rings are joined: as it's set, or as the planner
    /// comes to on its own, which sews a stitch between two that are near
    /// enough and cuts the thread for two that aren't. (Told where to join
    /// them, it joins them.)
    pub fn contour_rings(&self) -> RingJoin {
        self.rings.unwrap_or(if self.contour_spacing() <= defaults::CONTOUR_JOINED || self.join_at.is_some() {
            RingJoin::Sewn
        } else {
            RingJoin::Cut
        })
    }
    /// A contour whose rows are too far apart to cover the cloth: what's
    /// beneath it shows, and is left whole. (Open rows in older designs could
    /// be nearer than that: they stay open, unless they're brought nearer
    /// than those ever were.)
    pub fn contour_opens(&self) -> bool {
        let least = if self.open == Some(true) { defaults::CONTOUR_OPEN_LEAST } else { defaults::CONTOUR_COVERS };
        self.contour_spacing() > least
    }
    /// A filled shape's ripple as the contour it is: rows round the outline
    /// or a spiral of them from the edge, at a ripple's own spacing. (Only
    /// lines are rippled now: see [`Kind::Ripple`].)
    pub fn ripple_as_contour(mut self) -> Params {
        // (Or was one, before its stitching was turned off.)
        let was = self.resume_fill == Some(Kind::Ripple);
        if was {
            self.resume_fill = Some(Kind::Contour);
        }
        if was || self.kind == Some(Kind::Ripple) {
            if !was {
                self.kind = Some(Kind::Contour);
            }
            self.spacing = Some(self.ripple_spacing());
            if !self.contour_opens() {
                self.open = Some(true);
            }
            if self.spiral == Some(true) {
                self.follow = self.follow.or(Some(Follow::Shape));
                self.from = self.from.or(Some(crate::stitch::couching::Start::Edge));
            } else if self.rings.is_none() && self.contour_rings() == RingJoin::Sewn {
                // (Its rings were joined wherever they were near enough.)
                self.rings = Some(RingJoin::Sewn);
                self.bends = self.bends.or(Some(Bends::Sharp));
            }
        }
        self
    }
    pub fn satin_pull(&self, f: &Fabric) -> f64 {
        self.pull.unwrap_or(f.satin_pull)
    }
    pub fn run_len(&self, f: &Fabric) -> f64 {
        self.len_set().unwrap_or(f.run_len)
    }
    pub fn run_repeats(&self) -> u32 {
        self.repeats.unwrap_or(defaults::RUN_REPEATS)
    }
    /// The underlay's inset in mm: what's said, or the stock 0.4.
    pub fn underlay_inset_mm(&self) -> f64 {
        self.underlay_inset.unwrap_or(defaults::UNDERLAY_INSET_MM)
    }

    pub fn underlay_spacing_mm(&self, default: f64) -> f64 {
        self.underlay_spacing.filter(|v| v.is_finite())
            .map_or(default, |v| v.clamp(MIN_UNDERLAY_SPACING_MM, MAX_UNDERLAY_SPACING_MM))
    }

    fn underlay_len_override(&self) -> Option<f64> {
        self.underlay_len.filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_UNDERLAY_LEN_MM, MAX_UNDERLAY_LEN_MM))
    }

    pub fn underlay_len_mm(&self, default: f64) -> f64 {
        self.underlay_len_override().unwrap_or(default)
    }

    /// The length shared by the active fill passes. With both passes
    /// automatic there is no single length: the walk is 2 mm, rows 3 mm.
    pub fn fill_underlay_len_mm(&self, passes: u8) -> Option<f64> {
        use fill_underlay::{ROWS, WALK};
        match passes {
            WALK => Some(self.underlay_len_mm(defaults::FILL_WALK_LEN_MM)),
            ROWS => Some(self.underlay_len_mm(defaults::FILL_UNDERLAY_LEN_MM)),
            0 => None,
            _ => self.underlay_len_override(),
        }
    }

    /// Fill underlay row angle relative to the top fill direction, degrees.
    pub fn underlay_angle_deg(&self) -> f64 {
        self.underlay_angle.filter(|v| v.is_finite())
            .map_or(defaults::UNDERLAY_ANGLE_DEG, |v| v.clamp(MIN_UNDERLAY_ANGLE_DEG, MAX_UNDERLAY_ANGLE_DEG))
    }
    /// The angle a satin's flat or oval brush is held at, degrees: 0 lying
    /// flat, 90 upright (see `SatinBrush::angle`). None for a brush that
    /// has no edge to hold.
    pub fn satin_brush_angle(&self) -> Option<f64> {
        self.satin_brush?.angle(self.satin_brush_turn.unwrap_or(0.0))
    }
    /// Hold the brush at `angle` (see [`Params::satin_brush_angle`]); None:
    /// as the brush is held to begin with.
    pub fn set_satin_brush_angle(&mut self, angle: Option<f64>) {
        let brush = self.satin_brush;
        self.satin_brush_turn = angle.and_then(|a| brush?.turn_for(a));
    }
    /// Sew with `brush` (None: the round one). Another brush is held its
    /// own way to begin with, not as the one before it was turned.
    pub fn set_satin_brush(&mut self, brush: Option<crate::stitch::satin::SatinBrush>) {
        if brush.unwrap_or_default() != self.satin_brush.unwrap_or_default() {
            self.satin_brush_turn = None;
        }
        self.satin_brush = brush;
    }
    /// A satin stroke or border's position on its line, percent: what's
    /// said, or 50 (centered).
    pub fn satin_position_pct(&self) -> f64 {
        self.satin_position.unwrap_or(defaults::SATIN_POSITION_PCT)
    }
    /// An appliqué cover's position on the cut edge, percent: the satin
    /// position, held to [`Params::applique_position_range`].
    pub fn applique_position_pct(&self) -> f64 {
        let r = self.applique_position_range();
        self.satin_position_pct().clamp(*r.start(), *r.end())
    }
    /// How far an appliqué's cover may be moved off the cut edge, percent:
    /// as far as keeps the fabric's raw edge a quarter of the cover's width
    /// inside it, and the tack-down wholly under it. 25 to 75 at the stock
    /// 3 mm; less on a narrower cover, 40 to 60 at 1.5 mm.
    pub fn applique_position_range(&self) -> std::ops::RangeInclusive<f64> {
        let w = self.width.unwrap_or(defaults::APPLIQUE_WIDTH).max(1e-3);
        let off = (w / 2.0 - defaults::APPLIQUE_TACK_WIDTH / 2.0).max(0.0) / w;
        let off = off.min(0.25) * 100.0;
        (50.0 - off)..=(50.0 + off)
    }
    /// The steps a whole appliqué is sewn in, in order: a stop after each
    /// but the last. No tack-down where none is sewn (see
    /// [`Params::applique_tack`]).
    pub fn applique_steps(&self) -> Vec<AppliqueStep> {
        let mut steps = Vec::with_capacity(4);
        if self.applique_material == Some(true) {
            steps.push(AppliqueStep::Material);
        }
        steps.push(AppliqueStep::Placement);
        if self.applique_tack().is_some() {
            steps.push(AppliqueStep::TackDown);
        }
        steps.push(AppliqueStep::Cover);
        steps
    }
    /// Whether what it sews first is an appliqué's outline on the appliqué
    /// fabric: that goes in the hoop by itself, so the machine stops before
    /// it as well as after it.
    pub fn stops_before(&self) -> bool {
        self.kind == Some(Kind::Applique)
            && match self.step {
                Some(step) => step == AppliqueStep::Material,
                None => self.applique_material == Some(true),
            }
    }
    /// The stitch an appliqué's raw edge is covered with.
    pub fn applique_cover(&self) -> AppliqueCover {
        self.applique_cover.unwrap_or_default()
    }
    /// The tack-down an appliqué is sewn with: `None` when there's none,
    /// switched off or not sewn under an E or V stitch cover.
    pub fn applique_tack(&self) -> Option<AppliqueTack> {
        let tack = self.applique_tack.unwrap_or_default();
        (self.applique_cover().tacks() && tack != AppliqueTack::Off).then_some(tack)
    }
    /// An E or V stitch cover's prong reach and spacing, mm (see
    /// [`defaults::APPLIQUE_E_WIDTH`]).
    pub fn applique_prongs(&self) -> (f64, f64) {
        let (w, sp) = match self.applique_cover() {
            AppliqueCover::V => (defaults::APPLIQUE_V_WIDTH, defaults::APPLIQUE_V_SPACING),
            _ => (defaults::APPLIQUE_E_WIDTH, defaults::APPLIQUE_E_SPACING),
        };
        let clamp = |v: f64, r: std::ops::RangeInclusive<f64>| v.clamp(*r.start(), *r.end());
        (
            clamp(self.width.unwrap_or(w), defaults::APPLIQUE_PRONG_WIDTH_MM),
            clamp(
                self.spacing_set().unwrap_or(sp),
                defaults::APPLIQUE_PRONG_SPACING_MM,
            ),
        )
    }
    pub fn underlay_on(&self) -> bool {
        self.underlay.unwrap_or(defaults::UNDERLAY)
    }
    /// A fill is sewn over underlay: asked for, and it doesn't fade (an
    /// edge walk or rows under one that does would show through where it
    /// opens up, as an outline round bare cloth).
    pub fn fill_underlay_on(&self) -> bool {
        self.underlay_on() && !self.fill_opens()
    }
    /// The underlay passes sewn under a fill (see [`fill_underlay`]): those
    /// it asks for, and none under one that fades.
    pub fn fill_underlay_for(&self, f: &Fabric) -> u8 {
        if self.fill_underlay_on() { self.fill_underlay_asked(f) } else { 0 }
    }
    /// Those a fill asks for: the ones it's given, or rows, and an edge
    /// walk too where the fabric needs it.
    pub fn fill_underlay_asked(&self, f: &Fabric) -> u8 {
        if !self.underlay_on() {
            return 0;
        }
        self.fill_underlay.unwrap_or(if f.fill_edge_walk {
            fill_underlay::WALK | fill_underlay::ROWS
        } else {
            fill_underlay::ROWS
        })
    }
    pub fn short_stitches_on(&self) -> bool {
        self.short_stitches.unwrap_or(defaults::SHORT_STITCHES)
    }
    /// Whether a satin's strokes are columns laid over each other.
    pub fn satin_overlap(&self) -> bool {
        self.overlap.unwrap_or(false)
    }
    /// Whether a filled satin is cut into columns, corners squared, not
    /// read as strokes by its chordal axis.
    pub fn satin_cut(&self) -> bool {
        // (Asked to be mitred, it isn't cut unless that's asked too.)
        self.cut.unwrap_or(!self.mitred.unwrap_or(false))
    }
    /// Whether a filled satin is read as strokes by its chordal axis with
    /// every corner mitred, however sharp (and not cut).
    pub fn satin_mitred(&self) -> bool {
        !self.satin_cut() && self.mitred.unwrap_or(false)
    }
    pub fn is_border(&self) -> bool {
        self.border.unwrap_or(false)
    }
    /// Couching on a filled shape: whether the yarn fills it (`border=0`)
    /// instead of following its outline (the default).
    pub fn couching_fills(&self) -> bool {
        self.border == Some(false)
    }
    /// Couching's spacing and width, mm, inside what it's sewn at
    /// ([`defaults::COUCHING_SPACING_MM`]).
    pub fn couching_spacing(&self) -> f64 {
        let r = defaults::COUCHING_SPACING_MM;
        self.spacing.unwrap_or(defaults::COUCHING_SPACING).clamp(*r.start(), *r.end())
    }
    pub fn couching_width(&self) -> f64 {
        let r = defaults::COUCHING_WIDTH_MM;
        self.width.unwrap_or(defaults::COUCHING_WIDTH).clamp(*r.start(), *r.end())
    }
    /// How couching fills a shape: its sequence, where it starts, whether
    /// it ends there, and zigzag rows' angle.
    pub fn couching_order(&self) -> crate::stitch::couching::FillOrder {
        crate::stitch::couching::FillOrder {
            sequence: self.sequence.unwrap_or_default(),
            start: self.from.unwrap_or_default(),
            back: self.back.unwrap_or(false),
            // (A line laid across it, as a fill's is, turns its rows: from
            // its first point to its last.)
            angle: match self.guide.as_ref().filter(|g| g.len() >= 2) {
                Some(g) => {
                    let (a, b) = (&g[0], &g[g.len() - 1]);
                    (b.y - a.y).atan2(b.x - a.x)
                }
                None => self.fill_angle().to_radians(),
            },
        }
    }
    pub fn satin_style(&self) -> crate::stitch::satin::SatinStyle {
        self.style.unwrap_or_default()
    }
    /// Settings kept on a shape switched to another kind must not
    /// affect the plain fill used as a fallback by that kind.
    pub fn fill_texture(&self) -> Texture {
        if !matches!(self.kind, None | Some(Kind::Fill)) {
            return Texture::STANDARD;
        }
        Texture {
            stagger: self.stagger.unwrap_or(4).clamp(1, Texture::MAX_STAGGER),
            randomness: self.randomness.unwrap_or(0.0).clamp(0.0, 100.0),
            feather_mm: self.feather.unwrap_or(0.0).clamp(0.0, Texture::MAX_DEPTH),
            side: self.feather_side.unwrap_or_default(),
            position: self.feather_position.unwrap_or_default(),
        }
    }

    /// A preset sets every override, even on a group with its own texture.
    pub fn set_fill_texture(&mut self, t: Texture) {
        self.stagger = Some(t.stagger);
        self.randomness = Some(t.randomness);
        self.feather = Some(t.feather_mm);
        self.feather_side = Some(t.side);
        self.feather_position = Some(t.position);
    }

    /// How far a fill fades, −1 to 1 (0: not at all; see [`Params::fade`]).
    /// A fill's alone: a satin or a motif fill that kept the setting from
    /// when it was one sews solid, also where part of it is filled instead
    /// (what's under it is cut away as under any of its kind).
    pub fn fill_fade(&self) -> f64 {
        if !matches!(self.kind, None | Some(Kind::Fill)) || self.fill_stops().is_some() {
            return 0.0;
        }
        self.fade.unwrap_or(0.0).clamp(-100.0, 100.0) / 100.0
    }
    /// Whether what's under a fill shows where its rows open up: it fades,
    /// or a color stop isn't opaque. (Then it has no underlay and hides
    /// nothing under it. One that only goes from thread to thread covers
    /// as any fill does.)
    pub fn fill_opens(&self) -> bool {
        self.fill_fade() != 0.0 || self.fill_stops().is_some_and(|s| s.iter().any(|s| s.opacity < 100.0))
    }
    /// The color stops a fill goes through, which [`Params::fill_fade`]
    /// gives way to.
    pub fn fill_stops(&self) -> Option<&[FadeStop]> {
        if !matches!(self.kind, None | Some(Kind::Fill)) {
            return None;
        }
        self.stops.as_deref().filter(|s| s.len() >= 2)
    }
    /// Its gradient the other way round.
    pub fn reverse_gradient(&mut self) {
        self.fade = self.fade.map(|v| -v);
        if let Some(stops) = &mut self.stops {
            stops.reverse();
            stops.iter_mut().for_each(|s| s.at = 100.0 - s.at);
        }
    }
    /// Which way a fill's rows run, as its gradient goes by: along its
    /// direction line from end to end, or its angle. (The gradient goes from
    /// this way's left to its right, y being down.)
    pub fn rows_way(&self) -> crate::geom::P {
        use crate::geom::P;
        match self.guide.as_deref() {
            Some([from, .., to]) if (to.x - from.x).hypot(to.y - from.y) > 1e-6 => {
                P::new(to.x - from.x, to.y - from.y).norm()
            }
            _ => {
                let (sin, cos) = self.fill_angle().to_radians().sin_cos();
                P::new(cos, sin)
            }
        }
    }
    /// Its direction line taken away: straight rows at its angle, with its
    /// gradient on the side it was.
    pub fn straighten_rows(&mut self) {
        let was = self.rows_way();
        self.guide = None;
        if was.dot(self.rows_way()) < 0.0 {
            self.reverse_gradient();
        }
    }
    /// Sewn solid, with no gradient. `grouped`: in a group, which may have
    /// one, so it's said outright (`fade=0`) that this hasn't.
    pub fn clear_gradient(&mut self, grouped: bool) {
        let had = self.fade.is_some() || (grouped && self.stops.is_some());
        self.fade = had.then_some(0.0);
        self.stops = None;
    }
    /// A fill's gradient as stops, to show and edit: the ones it has, or
    /// what its `fade` comes to.
    pub fn gradient(&self) -> Option<Vec<FadeStop>> {
        if let Some(stops) = self.fill_stops() {
            return Some(stops.to_vec());
        }
        let fade = self.fill_fade() * 100.0;
        let ends = if fade < 0.0 { (100.0 + fade, 100.0) } else { (100.0, 100.0 - fade) };
        (fade != 0.0).then(|| {
            [(0.0, ends.0), (100.0, ends.1)]
                .map(|(at, opacity)| FadeStop { color: None, at, opacity })
                .to_vec()
        })
    }
    /// [`Params::fill_stops`] for an object whose thread is `own`: each
    /// thread once, in the order they're sewn (its own, then the others
    /// from the start), and the stops, for [`crate::stitch::fill::Blend`].
    pub fn blend_threads(&self, own: [u8; 3]) -> Option<(Vec<[u8; 3]>, Vec<crate::stitch::fill::Stop>)> {
        let mut threads = vec![own];
        let stops = self
            .fill_stops()?
            .iter()
            .map(|s| {
                // (Bare, it has no thread there to change: see `Blend`.)
                if s.opacity <= 0.0 {
                    return crate::stitch::fill::Stop { at: s.at / 100.0, thread: 0, opacity: 0.0 };
                }
                let c = s.color.unwrap_or(own);
                let thread = threads.iter().position(|t| *t == c).unwrap_or_else(|| {
                    threads.push(c);
                    threads.len() - 1
                });
                crate::stitch::fill::Stop { at: s.at / 100.0, thread, opacity: s.opacity / 100.0 }
            })
            .collect();
        Some((threads, stops))
    }
    /// Every thread an object is sewn in, once each, when its own is
    /// `own`: a gradient's, a multicolor satin's and a tartan's too.
    pub fn threads(&self, own: [u8; 3]) -> Vec<[u8; 3]> {
        let several: Vec<[u8; 3]> = match self.kind {
            Some(Kind::Satin) => self.colors.clone().filter(|c| c.len() >= 2).unwrap_or_default(),
            // (With no sett of its own, its stripes are made from `own`.)
            Some(Kind::Tartan) => self.tartan_sett(own).into_iter().map(|s| s.0).collect(),
            _ => self.blend_threads(own).map(|b| b.0).unwrap_or_default(),
        };
        let mut out: Vec<[u8; 3]> = Vec::new();
        for c in several {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        if out.is_empty() { vec![own] } else { out }
    }
    /// Change the threads it's sewn in besides its own, each to what `to`
    /// gives for it. (Those kept for another stitch type go with them.)
    pub fn map_threads(&mut self, mut to: impl FnMut([u8; 3]) -> [u8; 3]) {
        self.stops.iter_mut().flatten().filter_map(|s| s.color.as_mut()).for_each(|c| *c = to(*c));
        self.colors.iter_mut().flatten().for_each(|c| *c = to(*c));
        self.sett.iter_mut().flatten().for_each(|s| s.0 = to(s.0));
    }
    /// The thread it leaves in the needle, where it's sewn in several: a
    /// multicolor satin's last, or a blended fill's.
    pub fn last_thread(&self, own: [u8; 3]) -> Option<[u8; 3]> {
        match self.kind {
            Some(Kind::Satin) => self.colors.as_ref().filter(|c| c.len() >= 2)?.last().copied(),
            _ => self.blend_threads(own)?.0.last().copied(),
        }
    }
    /// A fill's stitches hide what's sewn beneath them: no further apart
    /// than `within` (mm), with no faded or feathered areas.
    pub fn fill_hides(&self, f: &Fabric, within: f64) -> bool {
        self.fill_spacing(f) <= within && !self.fill_opens() && self.fill_texture().feather_mm == 0.0
    }
    /// Cross-stitch cell, mm.
    pub fn cross_cell(&self) -> f64 {
        self.cell.unwrap_or(defaults::CROSS_CELL)
    }
    /// Meander line spacing, mm.
    pub fn meander_spacing(&self) -> f64 {
        self.spacing_set().unwrap_or(defaults::MEANDER_SPACING)
    }
    /// Ripple row spacing, mm.
    pub fn ripple_spacing(&self) -> f64 {
        self.spacing_set().unwrap_or(defaults::RIPPLE_SPACING)
    }
    /// The tartan's stripes, or a default two-colour sett in the object's
    /// thread and a darker one.
    pub fn tartan_sett(&self, base: [u8; 3]) -> Vec<([u8; 3], f64)> {
        self.sett.clone().unwrap_or_else(|| {
            // A lighter stripe of the same hue (towards white).
            let light = [base[0] / 2 + 128, base[1] / 2 + 128, base[2] / 2 + 128];
            vec![(base, 4.0), (light, 2.0)]
        })
    }
    /// Satin underlay passes for a column of `width_mm`: explicit setting, or
    /// none under the fabric's narrowest (1.5 mm; 1 mm on knit), center
    /// walk up to 4 mm, contour + zigzag above.
    pub fn satin_underlay_for(&self, f: &Fabric, width_mm: f64) -> u8 {
        if !self.underlay_on() {
            return 0;
        }
        self.satin_underlay
            .unwrap_or(if width_mm < f.satin_underlay_from {
                0
            } else if width_mm <= 4.0 {
                underlay::CENTER
            } else {
                underlay::CONTOUR | underlay::ZIGZAG
            })
    }

    /// `self` is the parent; values set on `child` win.
    pub fn merged(&self, child: &Params) -> Params {
        Params {
            kind: child.kind.or(self.kind),
            resume_fill: child.resume_fill,
            angle: child.angle.or(self.angle),
            spacing: child.spacing.or(self.spacing),
            len: child.len.or(self.len),
            underlay: child.underlay.or(self.underlay),
            satin_underlay: child.satin_underlay.or(self.satin_underlay),
            fill_underlay: child.fill_underlay.or(self.fill_underlay),
            pull: child.pull.or(self.pull),
            underlay_spacing: child.underlay_spacing.or(self.underlay_spacing),
            underlay_inset: child.underlay_inset.or(self.underlay_inset),
            underlay_len: child.underlay_len.or(self.underlay_len),
            underlay_angle: child.underlay_angle.or(self.underlay_angle),
            satin_position: child.satin_position.or(self.satin_position),
            satin_brush: child.satin_brush.or(self.satin_brush),
            satin_brush_turn: child.satin_brush_turn.or(self.satin_brush_turn),
            satin_corner: child.satin_corner.or(self.satin_corner),
            repeats: child.repeats.or(self.repeats),
            width: child.width.or(self.width),
            border: child.border.or(self.border),
            short_stitches: child.short_stitches.or(self.short_stitches),
            thread: child.thread.or(self.thread),
            order: child.order.or(self.order),
            split: child.split.or(self.split),
            split_random: child.split_random.or(self.split_random),
            edge_a: child.edge_a.or(self.edge_a),
            edge_b: child.edge_b.or(self.edge_b),
            ripple_lines: child.ripple_lines.or(self.ripple_lines),
            ripple_reverse: child.ripple_reverse.or(self.ripple_reverse),
            lean: child.lean.or(self.lean),
            even: child.even.or(self.even),
            cut: child.cut.or(self.cut),
            mitred: child.mitred.or(self.mitred),
            overlap: child.overlap.or(self.overlap),
            rails: child.rails.or(self.rails),
            centerlines: child.centerlines.or(self.centerlines),
            start: child.start.or(self.start),
            end: child.end.or(self.end),
            spiral: child.spiral.or(self.spiral),
            follow: child.follow.or(self.follow),
            rows: child.rows.or(self.rows),
            rings: child.rings.or(self.rings),
            open: child.open.or(self.open),
            bends: child.bends.or(self.bends),
            // (An object's own: places on it, not on its group.)
            middle: child.middle,
            join_at: child.join_at,
            sequence: child.sequence.or(self.sequence),
            from: child.from.or(self.from),
            back: child.back.or(self.back),
            style: child.style.or(self.style),
            colors: child.colors.clone().or_else(|| self.colors.clone()),
            sett: child.sett.clone().or_else(|| self.sett.clone()),
            cell: child.cell.or(self.cell),
            fade: child.fade.or(self.fade),
            // (A fade of its own, or none, is instead of the group's stops.)
            stops: child.stops.clone().or_else(|| self.stops.clone().filter(|_| child.fade.is_none())),
            stagger: child.stagger.or(self.stagger),
            randomness: child.randomness.or(self.randomness),
            feather: child.feather.or(self.feather),
            feather_side: child.feather_side.or(self.feather_side),
            feather_position: child.feather_position.or(self.feather_position),
            pattern_id: if child.motif.is_some() { child.pattern_id } else { self.pattern_id },
            motif: child.motif.clone().or_else(|| self.motif.clone()),
            // (An object's own: drawn across it, not across its group.)
            guide: child.guide.clone(),
            tile: child.tile.or(self.tile),
            layout: child.layout.or(self.layout),
            only_pattern: child.only_pattern.or(self.only_pattern),
            contrast: child.contrast.or(self.contrast),
            dark: child.dark.or(self.dark),
            no_background: child.no_background.or(self.no_background),
            tolerance: child.tolerance.or(self.tolerance),
            // (An object's own: not every object of a group it's set on.)
            via: child.via.clone(),
            agent_set: child.agent_set,
            letters: child.letters.clone(),
            trim: child.trim.or(self.trim),
            join: child.join.or(self.join),
            // (An object's own: which step of its appliqué it is.)
            step: child.step,
            applique_tack: child.applique_tack.or(self.applique_tack),
            applique_cover: child.applique_cover.or(self.applique_cover),
            applique_material: child.applique_material.or(self.applique_material),
            applique_place_twice: child.applique_place_twice.or(self.applique_place_twice),
            trim_before: child.trim_before.or(self.trim_before),
            hide: child.hide.or(self.hide),
            lock: child.lock.or(self.lock),
            stop: child.stop.or(self.stop),
            piece_stop: if child.stop.is_some() { child.piece_stop } else { self.piece_stop },
            // (An object's own, as its place in the order is.)
            keep: child.keep,
        }
    }

    /// Parameters for one part of an element: tokens prefixed `stroke.` apply
    /// only when `stroke_part` is true, and override unprefixed ones.
    pub fn parse_part(id: &str, stroke_part: bool) -> Params {
        let decoded = decode_illustrator_id(id);
        let mut base = Params::default();
        let mut stroke = Params::default();
        for tok in decoded
            .split([' ', '_', ',', ';'])
            .filter(|t| !t.is_empty())
        {
            let lower = tok.to_ascii_lowercase();
            match lower.strip_prefix("stroke.") {
                Some(rest) => stroke.apply_token(rest),
                None => base.apply_token(&lower),
            }
        }
        if stroke_part {
            base.merged(&stroke)
        } else {
            base
        }
    }

    pub fn parse(id: &str) -> Params {
        Params::parse_part(id, false)
    }

    fn apply_token(&mut self, tok: &str) {
        if let Some(k) = Kind::parse(tok) {
            self.kind = Some(k);
            return;
        }
        match tok {
            "border" => {
                self.border = Some(true);
                return;
            }
            "trimbefore" => {
                self.trim_before = Some(true);
                return;
            }
            "trim" => {
                self.trim = Some(true);
                return;
            }
            "spiral" => {
                self.spiral = Some(true);
                return;
            }
            "stop" => {
                self.stop = Some(true);
                return;
            }
            "even" => {
                self.even = Some(true);
                return;
            }
            "overlap" => {
                self.overlap = Some(true);
                return;
            }
            "cut" => {
                self.cut = Some(true);
                return;
            }
            "mitred" => {
                self.mitred = Some(true);
                return;
            }
            "nobg" => {
                self.no_background = Some(true);
                return;
            }
            _ => {}
        }
        let Some((k, v)) = tok.split_once('=') else {
            return;
        };
        let num = v.parse::<f64>().ok().filter(|n| n.is_finite());
        let flag = match v {
            "1" | "on" | "yes" | "true" => Some(true),
            "0" | "off" | "no" | "false" => Some(false),
            _ => None,
        };
        match k {
            "a" | "angle" => self.angle = num,
            "s" | "spacing" | "d" | "density" => self.spacing = num.filter(|v| *v >= MIN_SPACING),
            "l" | "len" | "length" => self.len = num.filter(|v| *v >= MIN_LEN),
            "u" | "underlay" => self.underlay = flag,
            "ul" => self.satin_underlay = underlay::parse(v),
            "fu" => self.fill_underlay = fill_underlay::parse(v),
            "pc" | "pull" => self.pull = num.filter(|v| *v >= 0.0),
            "us" => self.underlay_spacing = num.filter(|v| v.is_finite())
                .map(|v| v.clamp(MIN_UNDERLAY_SPACING_MM, MAX_UNDERLAY_SPACING_MM)),
            "ui" => self.underlay_inset = num.map(|v| v.clamp(0.0, MAX_UNDERLAY_INSET_MM)),
            "ulen" => self.underlay_len = num
                .map(|v| v.clamp(MIN_UNDERLAY_LEN_MM, MAX_UNDERLAY_LEN_MM)),
            "ua" => self.underlay_angle = num
                .map(|v| v.clamp(MIN_UNDERLAY_ANGLE_DEG, MAX_UNDERLAY_ANGLE_DEG)),
            "pos" => self.satin_position = num.map(|v| v.clamp(0.0, 100.0)),
            "r" | "repeats" => self.repeats = num.map(|v| v.clamp(1.0, 9.0) as u32),
            "w" | "width" => self.width = num.filter(|v| *v > 0.0),
            "border" => self.border = flag,
            "ss" => self.short_stitches = flag,
            "t" | "thread" => self.thread = parse_hex(v),
            "o" | "order" => self.order = num.filter(|v| *v >= 0.0).map(|v| v as u32),
            "split" => self.split = num.filter(|v| *v >= 0.0),
            "resumefill" => self.resume_fill = Kind::parse(v).filter(|k| !matches!(k, Kind::Skip | Kind::Photo)),
            "edgea" => self.edge_a = num.map(|v| v.clamp(0., 40.)),
            "edgeb" => self.edge_b = num.map(|v| v.clamp(0., 40.)),
            "ripplerows" => self.ripple_lines = num.map(|v| v.round().clamp(2., 100.)),
            "ripplereverse" => self.ripple_reverse = num.map(|v| v != 0.),
            "splitrandom" => self.split_random = num.map(|v| v.clamp(0.0, 100.0)),
            "lean" => self.lean = num.map(|v| v.clamp(-MAX_LEAN, MAX_LEAN)),
            "even" => self.even = flag,
            "overlap" => self.overlap = flag,
            "cut" => self.cut = flag,
            "mitred" => self.mitred = flag,
            "centerlines" => self.centerlines = flag.filter(|&v| v),
            "rails" => {
                self.rails = v.split_once('+').and_then(|(a, b)| {
                    let (a, b) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
                    (a >= 1 && b >= 1 && a != b).then_some((a, b))
                })
            }
            "st" | "start" => self.start = num.map(along_outline),
            "en" | "end" => self.end = num.map(along_outline),
            "trim" => self.trim = flag,
            "trimbefore" => self.trim_before = flag,
            "hide" => self.hide = flag.filter(|&on| on),
            "lock" => self.lock = flag.filter(|&on| on),
            "keep" => self.keep = flag.filter(|&on| on),
            "spiral" => self.spiral = flag,
            "follow" => self.follow = Follow::parse(v),
            "rows" => self.rows = Rows::parse(v),
            "rings" => self.rings = RingJoin::parse(v),
            "open" => self.open = flag,
            "bends" => self.bends = Bends::parse(v),
            "middle" => {
                self.middle = v.split_once(':').and_then(|(x, y)| {
                    let n = |v: &str| v.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= 10_000.0);
                    Some((n(x)?, n(y)?))
                });
            }
            "joinat" => self.join_at = num.map(along_outline),
            "nib" => self.satin_brush = crate::stitch::satin::SatinBrush::parse(v),
            "corner" => self.satin_corner = crate::stitch::satin::SatinCorner::parse(v),
            "nibturn" => self.satin_brush_turn = num.filter(|v| v.is_finite()).map(|v| v % 180.0),
            "seq" => self.sequence = crate::stitch::couching::Sequence::parse(v),
            "from" => self.from = crate::stitch::couching::Start::parse(v),
            // (Not a word of its own: "back" is a name's word as often.)
            "ends" => {
                self.back = match v {
                    "start" => Some(true),
                    "opposite" => Some(false),
                    _ => None,
                }
            }
            "style" => self.style = crate::stitch::satin::SatinStyle::parse(v),
            "colors" => {
                let cs: Option<Vec<[u8; 3]>> = v.split('+').map(parse_hex).collect();
                self.colors = cs.filter(|c| !c.is_empty());
            }
            "sett" => {
                const MAX_SETT: usize = 256;
                let st: Option<Vec<([u8; 3], f64)>> = v
                    .split('+')
                    .take(MAX_SETT + 1)
                    .map(|part| {
                        let (c, w) = part.split_once(':')?;
                        let w = w.parse::<f64>().ok().filter(|w| w.is_finite() && *w > 0.0)?;
                        Some((parse_hex(c)?, w))
                    })
                    .collect();
                self.sett = st.filter(|s| !s.is_empty() && s.len() <= MAX_SETT);
            }
            "cell" => self.cell = num.filter(|v| *v >= 1.0),
            // (`fade=0` is kept: it's how an object in a group that fades
            // says it doesn't.)
            "stops" => self.stops = parse_stops(v),
            "fade" => self.fade = num.map(|v| v.clamp(-100.0, 100.0)),
            "stagger" => self.stagger = num.map(|x| (x.round() as u32).clamp(1, Texture::MAX_STAGGER)),
            "random" => self.randomness = num.map(|x| x.clamp(0.0, 100.0)),
            "feather" => self.feather = num.map(|x| x.clamp(0.0, Texture::MAX_DEPTH)),
            "featherside" => self.feather_side = FeatherSide::parse(v),
            "featherposition" => self.feather_position = FeatherPosition::parse(v),
            "swatch" => self.pattern_id = v.parse().ok(),
            "motif" => self.motif = parse_motif(v),
            "guide" => self.guide = parse_line(v),
            "tile" => {
                self.tile = v.split_once(':').and_then(|(w, h)| {
                    let n = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0);
                    Some((n(w)?, n(h)?))
                })
            }
            "layout" => self.layout = crate::stitch::motif::Layout::parse(v),
            "needles" => {
                self.only_pattern = match v {
                    "pattern" => Some(true),
                    "all" => Some(false),
                    _ => None,
                }
            }
            "contrast" => self.contrast = num.map(|v| v.clamp(-100.0, 100.0)),
            "sews" => {
                self.dark = match v {
                    "light" => Some(true),
                    "dark" => Some(false),
                    _ => None,
                }
            }
            "nobg" => self.no_background = flag,
            "tol" => self.tolerance = num.map(|v| v.clamp(0.0, 1.0)),
            "join" => self.join = Join::parse(v),
            "step" => self.step = AppliqueStep::parse(v),
            "tack" => self.applique_tack = AppliqueTack::parse(v),
            "cover" => self.applique_cover = AppliqueCover::parse(v),
            "material" => self.applique_material = flag.filter(|&on| on),
            "place2" => self.applique_place_twice = flag.filter(|&on| on),
            "set" => self.agent_set = (v == "agent").then_some(true),
            "letters" => {
                let said: Vec<(usize, Link)> = v
                    .split('+')
                    .filter_map(|w| {
                        let how = Link::of(w.chars().last()?)?;
                        Some((w[..w.len() - 1].parse().ok()?, how))
                    })
                    .collect();
                self.letters = (!said.is_empty()).then_some(said);
            }
            "via" => {
                self.via = if v == "direct" {
                    Some(Vec::new())
                } else {
                    // (More points than any hand-drawn way has: a file
                    // can say anything, and each is planned around.)
                    parse_points(v, MAX_VIA).filter(|pts| !pts.is_empty())
                };
            }
            "stop" => self.stop = flag,
            "piecestop" => self.piece_stop = flag == Some(true),
            _ => {}
        }
    }

    /// Canonical tokens for this parameter set (the inverse of `parse`).
    pub fn tokens(&self) -> Vec<String> {
        let mut t = Vec::new();
        if let Some(k) = self.kind {
            t.push(k.name().to_string());
        }
        if let Some(k) = self.resume_fill {
            t.push(format!("resumefill={}", k.name()));
        }
        if self.border == Some(true) {
            t.push("border".into());
        } else if self.border == Some(false) {
            t.push("border=0".into());
        }
        if self.spiral == Some(true) {
            t.push("spiral".into());
        }
        if let Some(f) = self.follow {
            t.push(format!("follow={}", f.name()));
        }
        if let Some(r) = self.rows {
            t.push(format!("rows={}", r.name()));
        }
        if let Some(r) = self.rings {
            t.push(format!("rings={}", r.name()));
        }
        if let Some(open) = self.open {
            t.push(format!("open={}", u8::from(open)));
        }
        if let Some(b) = self.bends {
            t.push(format!("bends={}", b.name()));
        }
        if let Some((x, y)) = self.middle {
            t.push(format!("middle={x}:{y}"));
        }
        if let Some(q) = self.sequence {
            t.push(format!("seq={}", q.name()));
        }
        if let Some(f) = self.from {
            t.push(format!("from={}", f.name()));
        }
        match self.back {
            Some(true) => t.push("ends=start".into()),
            Some(false) => t.push("ends=opposite".into()),
            None => {}
        }
        if let Some(on) = self.trim_before {
            t.push(format!("trimbefore={}", u8::from(on)));
        }
        if self.trim == Some(true) {
            t.push("trim".into());
        }
        if let Some(j) = self.join {
            t.push(format!("join={}", j.name()));
        }
        if let Some(st) = self.step {
            t.push(format!("step={}", st.name()));
        }
        if let Some(tack) = self.applique_tack {
            t.push(format!("tack={}", tack.name()));
        }
        if let Some(cover) = self.applique_cover {
            t.push(format!("cover={}", cover.name()));
        }
        if self.applique_material == Some(true) {
            t.push("material=1".into());
        }
        if self.applique_place_twice == Some(true) {
            t.push("place2=1".into());
        }
        if self.agent_set == Some(true) {
            t.push("set=agent".into());
        }
        if let Some(said) = self.letters.as_ref().filter(|s| !s.is_empty()) {
            let words: Vec<String> =
                said.iter().map(|(k, how)| format!("{k}{}", how.code())).collect();
            t.push(format!("letters={}", words.join("+")));
        }
        if self.stop == Some(true) {
            t.push("stop".into());
            if self.piece_stop {
                t.push("piecestop=1".into());
            }
        }
        if self.hide == Some(true) {
            t.push("hide=1".into());
        }
        if self.keep == Some(true) {
            t.push("keep=1".into());
        }
        if self.lock == Some(true) {
            t.push("lock=1".into());
        }
        let mut num = |k: &str, v: Option<f64>| {
            if let Some(v) = v {
                t.push(format!("{k}={}", fmt_num(v)));
            }
        };
        num("a", self.angle);
        num("s", self.spacing);
        num("l", self.len);
        num("pc", self.pull);
        num("ui", self.underlay_inset);
        num("us", self.underlay_spacing);
        num("ulen", self.underlay_len);
        num("ua", self.underlay_angle);
        num("pos", self.satin_position);
        num("w", self.width);
        num("r", self.repeats.map(|r| r as f64));
        num("split", self.split);
        num("splitrandom", self.split_random);
        num("edgea", self.edge_a);
        num("edgeb", self.edge_b);
        num("ripplerows", self.ripple_lines);
        num("ripplereverse", self.ripple_reverse.map(|b| u8::from(b) as f64));
        num("lean", self.lean.filter(|l| *l != 0.0));
        num("st", self.start);
        num("joinat", self.join_at);
        num("en", self.end);
        num("cell", self.cell);
        num("fade", self.fade);
        num("stagger", self.stagger.map(f64::from));
        num("random", self.randomness);
        num("feather", self.feather);
        if let Some(side) = self.feather_side {
            t.push(format!("featherside={}", side.name()));
        }
        if let Some(position) = self.feather_position {
            t.push(format!("featherposition={}", position.name()));
        }
        if let Some(e) = self.even {
            t.push(format!("even={}", e as u8));
        }
        match self.overlap {
            Some(true) => t.push("overlap".into()),
            Some(false) => t.push("overlap=0".into()),
            None => {}
        }
        match self.cut {
            Some(true) => t.push("cut".into()),
            Some(false) => t.push("cut=0".into()),
            None => {}
        }
        match self.mitred {
            Some(true) => t.push("mitred".into()),
            Some(false) => t.push("mitred=0".into()),
            None => {}
        }
        if self.centerlines == Some(true) {
            t.push("centerlines=1".into());
        }
        if let Some((a, b)) = self.rails {
            t.push(format!("rails={a}+{b}"));
        }
        if let Some(brush) = self.satin_brush {
            t.push(format!("nib={}", brush.name()));
        }
        if let Some(turn) = self.satin_brush_turn {
            t.push(format!("nibturn={}", fmt_num(turn)));
        }
        if let Some(corner) = self.satin_corner {
            t.push(format!("corner={}", corner.name()));
        }
        if let Some(st) = self.style {
            t.push(format!("style={}", st.name()));
        }
        if let Some(stops) = &self.stops {
            let each = stops.iter().map(|s| {
                let c = s.color.map_or("own".into(), |c| format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
                if s.opacity < 100.0 { format!("{c}:{}:{}", s.at, s.opacity) } else { format!("{c}:{}", s.at) }
            });
            t.push(format!("stops={}", each.collect::<Vec<_>>().join("+")));
        }
        if let Some(cs) = &self.colors {
            t.push(format!(
                "colors={}",
                cs.iter()
                    .map(|c| format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
                    .collect::<Vec<_>>()
                    .join("+")
            ));
        }
        if let Some(sett) = &self.sett {
            t.push(format!(
                "sett={}",
                sett.iter()
                    .map(|(c, w)| format!("{:02x}{:02x}{:02x}:{}", c[0], c[1], c[2], fmt_num(*w)))
                    .collect::<Vec<_>>()
                    .join("+")
            ));
        }
        if let Some(m) = &self.motif {
            t.push(format!("motif={}", format_motif(m)));
            if let Some(id) = self.pattern_id {
                t.push(format!("swatch={id}"));
            }
        }
        if let Some(g) = &self.guide {
            t.push(format!("guide={}", format_line(g)));
        }
        if let Some((w, h)) = self.tile {
            t.push(format!("tile={}:{}", fmt_num(w), fmt_num(h)));
        }
        if let Some(l) = self.layout {
            t.push(format!("layout={}", l.name()));
        }
        if let Some(only) = self.only_pattern {
            t.push(format!("needles={}", if only { "pattern" } else { "all" }));
        }
        if let Some(c) = self.contrast {
            t.push(format!("contrast={}", fmt_num(c)));
        }
        if let Some(dark) = self.dark {
            t.push(format!("sews={}", if dark { "light" } else { "dark" }));
        }
        match self.no_background {
            Some(true) => t.push("nobg".into()),
            Some(false) => t.push("nobg=0".into()),
            None => {}
        }
        if let Some(tol) = self.tolerance {
            t.push(format!("tol={}", fmt_num(tol)));
        }
        if let Some(via) = &self.via {
            t.push(if via.is_empty() {
                "via=direct".to_string()
            } else {
                format!("via={}", format_line(via))
            });
        }
        if let Some(u) = self.underlay {
            t.push(format!("u={}", u as u8));
        }
        if let Some(m) = self.satin_underlay {
            t.push(format!("ul={}", underlay::format(m)));
        }
        if let Some(m) = self.fill_underlay {
            t.push(format!("fu={}", fill_underlay::format(m)));
        }
        if let Some(s) = self.short_stitches {
            t.push(format!("ss={}", s as u8));
        }
        if let Some(c) = self.thread {
            t.push(format!("t={:02x}{:02x}{:02x}", c[0], c[1], c[2]));
        }
        if let Some(o) = self.order {
            t.push(format!("o={o}"));
        }
        t
    }
}

/// A motif's lines from `X:Y+X:Y/X:Y+…` (mm): lines of two points or more.
pub fn parse_motif(v: &str) -> Option<Vec<Vec<(f64, f64)>>> {
    let lines: Option<Vec<Vec<(f64, f64)>>> = v
        .split('/')
        .map(|line| {
            line.split('+')
                .map(|pt| {
                    let (x, y) = pt.split_once(':')?;
                    let n = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite());
                    Some((n(x)?, n(y)?))
                })
                .collect::<Option<Vec<_>>>()
        })
        .collect();
    lines
        .map(|ls| ls.into_iter().filter(|l| l.len() >= 2).collect::<Vec<_>>())
        .filter(|ls| !ls.is_empty())
}

/// The most color stops a fill has.
pub const MAX_FADE_STOPS: usize = 8;

/// One of a fill's color stops: a thread, and where across the shape it's
/// at its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeStop {
    /// None: the object's own thread, whatever that is.
    pub color: Option<[u8; 3]>,
    /// Percent of the way across, from the side its rows start.
    pub at: f64,
    /// How many of the rows are sewn there, percent: 0 is bare cloth.
    pub opacity: f64,
}

/// `own:0+e05020:60+own:100:0…`, put in order of place.
fn parse_stops(v: &str) -> Option<Vec<FadeStop>> {
    let mut stops: Vec<FadeStop> = v
        .split('+')
        .take(MAX_FADE_STOPS + 1)
        .map(|s| {
            let mut of = s.split(':');
            let color = match of.next()? {
                "own" => None,
                c => Some(parse_hex(c)?),
            };
            let percent = |v: &str| v.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));
            let at = percent(of.next()?)?;
            let opacity = of.next().map_or(Some(100.0), percent)?;
            if of.next().is_some() {
                return None;
            }
            Some(FadeStop { color, at, opacity })
        })
        .collect::<Option<_>>()?;
    stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    ((2..=MAX_FADE_STOPS).contains(&stops.len()) && stops.iter().any(|s| s.color.is_none())).then_some(stops)
}

/// A point of a line kept with an object (a fill's direction line): where
/// it is, mm, and the handles of the curve through it, each as how far it
/// reaches from the point (nowhere: the line turns a corner there, or
/// leaves it straight).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LinePoint {
    pub x: f64,
    pub y: f64,
    pub h_in: (f64, f64),
    pub h_out: (f64, f64),
}

impl LinePoint {
    pub fn corner(x: f64, y: f64) -> LinePoint {
        LinePoint { x, y, ..LinePoint::default() }
    }
}

/// The most points a line kept with an object has (it's saved in the
/// object's name).
pub const MAX_LINE: usize = 64;

/// A line from `X:Y+X:Y+…` (mm), a point with handles as
/// `X:Y:IX:IY:OX:OY` (the handle coming in, then the one going out, each
/// from the point). Two points or more.
pub fn parse_line(v: &str) -> Option<Vec<LinePoint>> {
    parse_points(v, MAX_LINE).filter(|line| line.len() >= 2)
}

/// Points as a direction line or a thread's way is written: `+` between
/// them, each `X:Y` or `X:Y:IX:IY:OX:OY`, no more than `most` of them.
pub fn parse_points(v: &str, most: usize) -> Option<Vec<LinePoint>> {
    const FAR_MM: f64 = 10_000.0;
    let line = v
        .split('+')
        .take(most + 1)
        .map(|pt| {
            let mut n = [0.0; 6];
            let mut len = 0;
            for t in pt.split(':') {
                if len == 6 {
                    return None;
                }
                n[len] = t.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= FAR_MM)?;
                len += 1;
            }
            match len {
                2 => Some(LinePoint::corner(n[0], n[1])),
                6 => Some(LinePoint { x: n[0], y: n[1], h_in: (n[2], n[3]), h_out: (n[4], n[5]) }),
                _ => None,
            }
        })
        .collect::<Option<Vec<_>>>()?;
    (line.len() <= most).then_some(line)
}

/// A line as `parse_line` reads it.
pub fn format_line(line: &[LinePoint]) -> String {
    line.iter()
        .map(|p| {
            let mut s = format!("{}:{}", fmt_num(p.x), fmt_num(p.y));
            if p.h_in != (0.0, 0.0) || p.h_out != (0.0, 0.0) {
                for v in [p.h_in.0, p.h_in.1, p.h_out.0, p.h_out.1] {
                    s.push(':');
                    s.push_str(&fmt_num(v));
                }
            }
            s
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// A motif's lines as `parse_motif` reads them.
pub fn format_motif(lines: &[Vec<(f64, f64)>]) -> String {
    lines
        .iter()
        .map(|l| {
            l.iter()
                .map(|(x, y)| format!("{}:{}", fmt_num(*x), fmt_num(*y)))
                .collect::<Vec<_>>()
                .join("+")
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Where along an outline a saved start or end point is. 1 is the far end
/// (what [`fmt_num`] makes of the 0.9999 a point there is kept as), not
/// round to where the line begins.
fn along_outline(v: f64) -> f64 {
    if v == 1.0 { 0.9999 } else { v.rem_euclid(1.0) }
}

pub fn fmt_num(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

pub fn parse_hex(v: &str) -> Option<[u8; 3]> {
    let h = v.trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

/// True for tokens that carry settings (as opposed to plain name words).
pub fn is_param_token(tok: &str) -> bool {
    let lower = tok.to_ascii_lowercase();
    let lower = lower.strip_prefix("stroke.").unwrap_or(&lower);
    // (Every word `apply_token` reads as a setting: one left out here is
    // kept as part of the name, written again beside it at each save, and
    // read back as on however it's been set since.)
    Kind::parse(lower).is_some()
        || matches!(
            lower,
            "border"
                | "trim"
                | "trimbefore"
                | "spiral"
                | "stop"
                | "even"
                | "overlap"
                | "cut"
                | "mitred"
                | "nobg"
        )
        || lower.contains('=')
}

/// Decode Illustrator's `_xHH_` escapes (e.g. `_x3D_` → `=`, `_x2E_` → `.`).
pub fn decode_illustrator_id(id: &str) -> String {
    let b = id.as_bytes();
    let mut out = String::with_capacity(id.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'_'
            && b.get(i + 1) == Some(&b'x')
            && b.get(i + 4) == Some(&b'_')
            && let Some(v) = id
                .get(i + 2..i + 4)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v as char);
            i += 5;
            continue;
        }
        let c = id[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_photos_settings_are_kept_in_the_name() {
        let p = Params::parse("photo_a=45_s=1.2_contrast=-20_sews=light_nobg_tol=0.45");
        assert_eq!(p.kind, Some(Kind::Photo));
        assert_eq!((p.angle, p.spacing), (Some(45.0), Some(1.2)));
        assert_eq!((p.contrast, p.dark), (Some(-20.0), Some(true)));
        assert_eq!((p.no_background, p.tolerance), (Some(true), Some(0.45)));
        // Written back, they read the same.
        let back = p.tokens().join("_");
        assert_eq!(Params::parse(&back), p, "{back}");
        for t in p.tokens() {
            assert!(is_param_token(&t), "{t}");
        }
        // Said outright where a group says otherwise.
        let q = Params::parse("photo_sews=dark_nobg=0");
        assert_eq!((q.dark, q.no_background), (Some(false), Some(false)));
        assert_eq!(Params::parse(&q.tokens().join("_")), q);
        let group = Params::parse("sews=light_nobg_contrast=30");
        let both = group.merged(&q);
        assert_eq!((both.dark, both.no_background, both.contrast), (Some(false), Some(false), Some(30.0)));
        // Out of range, or not a number: within it, or not set.
        let r = Params::parse("contrast=250_tol=7_sews=sideways");
        assert_eq!((r.contrast, r.tolerance, r.dark), (Some(100.0), Some(1.0), None));
    }

    #[test]
    fn trim_before_is_a_distinct_id_token() {
        assert_eq!(Params::parse("trim_before_photo").trim_before, None);
        let p = Params::parse("name_trimbefore_trim");
        assert_eq!((p.trim_before, p.trim), (Some(true), Some(true)));
        assert_eq!(
            Params::parse_part("stroke.trimbefore=1", true).trim_before,
            Some(true)
        );
        assert_eq!(crate::svg::name_words("name_trimbefore=0"), ["name"]);
    }

    #[test]
    fn a_thread_route_is_kept_in_the_name() {
        let mut p = Params::default();
        for t in ["via=12.5:-3+20:0"] {
            p.apply_token(t);
        }
        assert_eq!(p.via, Some(vec![LinePoint::corner(12.5, -3.0), LinePoint::corner(20.0, 0.0)]));
        let back = p.tokens().join("_");
        assert!(back.contains("via=12.5:-3+20:0"), "{back}");
        let mut q = Params::default();
        q.apply_token("via=direct");
        assert_eq!(q.via, Some(Vec::new()));
        assert!(q.tokens().iter().any(|t| t == "via=direct"));
        assert!(is_param_token("via=1:2"));
        // A point the way curves through keeps its handles.
        let mut c = Params::default();
        c.apply_token("via=10:20:-3:0:3:0+30:5");
        let curved = LinePoint { x: 10.0, y: 20.0, h_in: (-3.0, 0.0), h_out: (3.0, 0.0) };
        assert_eq!(c.via, Some(vec![curved, LinePoint::corner(30.0, 5.0)]));
        assert!(c.tokens().iter().any(|t| t == "via=10:20:-3:0:3:0+30:5"));
        assert_eq!(Params::parse("b via=10:20:1").via, None);
    }

    use super::*;

    #[test]
    fn parses_plain_and_illustrator_ids() {
        let p = Params::parse("satin w=3 pc=0.2");
        assert_eq!(p.kind, Some(Kind::Satin));
        assert_eq!(p.width, Some(3.0));
        assert_eq!(p.pull, Some(0.2));

        let p = Params::parse("fill_a_x3D_45_s_x3D_0_x2E_3");
        assert_eq!(p.kind, Some(Kind::Fill));
        assert_eq!(p.angle, Some(45.0));
        assert_eq!(p.spacing, Some(0.3));

        let p = Params::parse("Layer_1");
        assert_eq!(p, Params::default());
    }

    #[test]
    fn child_overrides_parent() {
        let parent = Params::parse("fill a=30 u=0");
        let child = Params::parse("a=60");
        let m = parent.merged(&child);
        assert_eq!(m.angle, Some(60.0));
        assert_eq!(m.underlay, Some(false));
        assert_eq!(m.kind, Some(Kind::Fill));
    }

    #[test]
    fn a_direction_line_keeps_its_points_and_their_handles() {
        let p = Params::parse("leaf guide=0:0+5:2.5:-2:0:2:0.25+10:0");
        let g = p.guide.clone().expect("a line");
        assert_eq!(g.len(), 3);
        assert_eq!(g[0], LinePoint::corner(0.0, 0.0));
        assert_eq!(g[1], LinePoint { x: 5.0, y: 2.5, h_in: (-2.0, 0.0), h_out: (2.0, 0.25) });
        assert!(p.tokens().contains(&"guide=0:0+5:2.5:-2:0:2:0.25+10:0".to_string()), "{:?}", p.tokens());
        // One point, or a point said in some other way, is no line.
        for bad in ["guide=1:2", "guide=0:0+1:2:3", "guide=0:0+x:1", "guide="] {
            assert_eq!(Params::parse(&format!("leaf {bad}")).guide, None, "{bad}");
        }
    }

    #[test]
    fn tokens_round_trip() {
        let p = Params {
            kind: Some(Kind::Satin),
            angle: Some(-30.0),
            spacing: Some(0.35),
            width: Some(2.5),
            satin_underlay: Some(underlay::CENTER | underlay::ZIGZAG),
            fill_underlay: Some(fill_underlay::WALK),
            short_stitches: Some(false),
            border: Some(true),
            thread: Some([0xe8, 0xa3, 0x3c]),
            order: Some(4),
            repeats: Some(3),
            split: Some(0.0),
            split_random: Some(25.0),
            edge_a: Some(16.), edge_b: Some(28.),
            ripple_lines: Some(12.), ripple_reverse: Some(true),
            lean: Some(-8.0),
            even: Some(false),
            overlap: Some(true),
            cut: Some(true),
            mitred: Some(true),
            rails: Some((2, 3)),
            start: Some(0.25),
            end: Some(0.875),
            trim: Some(true),
            trim_before: Some(true),
            stop: Some(true),
            spiral: Some(true),
            follow: Some(Follow::Circle),
            rows: Some(Rows::Flexible),
            rings: Some(RingJoin::Cut),
            open: Some(true),
            bends: Some(Bends::Round),
            middle: Some((12.5, -3.25)),
            join_at: Some(0.75),
            from: Some(crate::stitch::couching::Start::Center),
            style: Some(crate::stitch::satin::SatinStyle::SStitch),
            colors: Some(vec![[255, 0, 0], [0, 0, 255]]),
            sett: Some(vec![([10, 20, 30], 4.0), ([200, 200, 0], 1.5)]),
            cell: Some(3.0),
            fade: Some(-60.0),
            stops: Some(vec![
                FadeStop { color: None, at: 10.0, opacity: 100.0 },
                FadeStop { color: Some([224, 80, 32]), at: 62.0, opacity: 35.0 },
            ]),
            stagger: Some(5),
            randomness: Some(65.0),
            feather: Some(1.75),
            feather_side: Some(FeatherSide::Start),
            feather_position: Some(FeatherPosition::Outside),
            motif: Some(vec![
                vec![(0.0, 0.0), (1.25, -2.5), (2.5, 0.0)],
                vec![(0.5, 0.5), (2.0, 0.5)],
            ]),
            tile: Some((3.0, 2.75)),
            layout: Some(crate::stitch::motif::Layout::HexColumn),
            only_pattern: Some(true),
            ..Params::default()
        };
        assert_eq!(Params::parse(&p.tokens().join(" ")), p);
        assert_eq!(Params::parse(&p.tokens().join("_")), p);
    }

    #[test]
    fn a_filled_ripple_is_read_as_the_contour_it_was() {
        let read = |id: &str| Params::parse(id).ripple_as_contour();
        let p = read("ripple");
        assert_eq!((p.kind, p.spacing, p.rings), (Some(Kind::Contour), Some(2.5), Some(RingJoin::Sewn)));
        assert_eq!(p.contour_follow(), Follow::Shape);
        assert_eq!(p.open, None, "it's open by its spacing");
        // Near enough to pass for a solid one, it stays open.
        let near = read("ripple s=1");
        assert!(near.contour_opens() && !read("contour s=1").contour_opens());
        assert_eq!(Params::parse(&near.tokens().join("_")), near);
        assert!(!Params { spacing: None, ..near }.contour_opens(), "put back to a solid one's");
        // Too far apart to have been joined: as the planner finds.
        assert_eq!(read("ripple s=6").rings, None);
        // Its spiral followed the outline, inward.
        let p = read("ripple spiral s=3");
        assert_eq!((p.contour_follow(), p.contour_from_center()), (Follow::Shape, false));
        // Written and read again, it's the same.
        assert_eq!(Params::parse(&p.tokens().join("_")), p);
        // A contour's own spiral goes round in circles, from the center.
        let p = read("contour spiral");
        assert_eq!((p.contour_follow(), p.contour_from_center()), (Follow::Circle, true));
        // Turned off, it's still what it was to be turned on again.
        assert_eq!(read("skip resumefill=ripple s=3").resume_fill, Some(Kind::Contour));
    }

    #[test]
    fn a_motif_survives_illustrator_escapes_and_bad_points() {
        // Illustrator writes `=` and `:` as `_x3D_` and `_x3A_`.
        let p = Params::parse("leaf_fill_motif_x3D_0_x3A_0+1_x3A_1");
        assert_eq!(p.kind, Some(Kind::Fill));
        assert_eq!(p.motif, Some(vec![vec![(0.0, 0.0), (1.0, 1.0)]]));
        // A line of one point is no line; none left is no motif.
        assert_eq!(Params::parse("motif=1:1").motif, None);
        assert_eq!(Params::parse("motif=1:x+2:2").motif, None);
        // (The bare word is the stitch type, not a motif.)
        assert_eq!(Params::parse("motif").kind, Some(Kind::Motif));
    }

    #[test]
    fn stroke_prefixed_tokens_only_apply_to_stroke_part() {
        let id = "badge fill a=45 stroke.run stroke.l=2";
        assert_eq!(Params::parse_part(id, false).kind, Some(Kind::Fill));
        let s = Params::parse_part(id, true);
        assert_eq!(s.kind, Some(Kind::Run));
        assert_eq!(s.len, Some(2.0));
        assert_eq!(s.angle, Some(45.0));
        let illustrator = "badge_fill_stroke_x2E_run";
        assert_eq!(Params::parse_part(illustrator, true).kind, Some(Kind::Run));
    }

    #[test]
    fn a_fills_underlay_is_the_fabrics_until_its_said() {
        use fill_underlay::{ROWS, WALK};
        let auto = Params::default();
        for f in &FABRICS {
            let want = if f.fill_edge_walk { WALK | ROWS } else { ROWS };
            assert_eq!(auto.fill_underlay_for(f), want, "{}", f.id);
            for m in 0..4 {
                let set = Params { fill_underlay: Some(m), ..Params::default() };
                assert_eq!(set.fill_underlay_for(f), m, "{}", f.id);
                let off = Params { underlay: Some(false), ..set.clone() };
                let faded = Params { fade: Some(40.0), ..set.clone() };
                assert_eq!((off.fill_underlay_for(f), faded.fill_underlay_for(f)), (0, 0));
                // As it's written, and read again.
                let name = format!("leaf_{}", set.tokens().join("_"));
                assert_eq!(Params::parse_part(&name, false).fill_underlay, Some(m), "{name}");
            }
        }
        assert!(auto.tokens().is_empty(), "nothing's written for the fabric's");
        assert_eq!(Params::parse_part("leaf fu=walk+nonsense", false).fill_underlay, None);
        // A satin's is its own, and a group's is its objects'.
        let both = Params::parse_part("leaf ul=center fu=rows", false);
        assert_eq!((both.satin_underlay, both.fill_underlay), (Some(underlay::CENTER), Some(ROWS)));
        assert_eq!(both.merged(&Params::default()).fill_underlay, Some(ROWS));
        assert_eq!(both.merged(&Params::parse_part("x fu=none", false)).fill_underlay, Some(0));
    }

    #[test]
    fn satin_underlay_defaults_by_width() {
        let p = Params::default();
        let f = Fabric::standard();
        assert_eq!(p.satin_underlay_for(f, 1.0), 0);
        assert_eq!(p.satin_underlay_for(f, 1.3), 0);
        assert_eq!(p.satin_underlay_for(f, 3.0), underlay::CENTER);
        assert_eq!(
            p.satin_underlay_for(f, 6.0),
            underlay::CONTOUR | underlay::ZIGZAG
        );
        let off = Params {
            underlay: Some(false),
            ..Params::default()
        };
        assert_eq!(off.satin_underlay_for(f, 6.0), 0);
        // Stitches sink into a knit or a fleece: a narrow column that
        // would have nothing under it elsewhere gets a center walk there.
        let knit = Fabric::by_id("knit").unwrap();
        assert_eq!(p.satin_underlay_for(knit, 1.3), underlay::CENTER);
        assert_eq!(p.satin_underlay_for(knit, 1.0), underlay::CENTER);
        assert_eq!(p.satin_underlay_for(knit, 0.9), 0);
        assert_eq!(off.satin_underlay_for(knit, 1.3), 0);
    }

    #[test]
    fn an_object_in_a_group_that_fades_can_say_it_doesnt() {
        let group = Params::parse_part("shade fade=60", false);
        assert_eq!(group.merged(&Params::parse_part("leaf", false)).fill_fade(), 0.6);
        // `fade=0` is its own word on it, kept when it's written again.
        let solid = Params::parse_part("stem fade=0", false);
        assert_eq!(solid.fade, Some(0.0));
        assert_eq!(group.merged(&solid).fill_fade(), 0.0);
        assert!(solid.tokens().contains(&"fade=0".to_string()), "{:?}", solid.tokens());
        // A fill that fades sews no underlay, whatever it asks for.
        let faded = Params {
            underlay: Some(true),
            fade: Some(40.0),
            ..Params::default()
        };
        assert!(faded.underlay_on() && !faded.fill_underlay_on());
        assert!(group.merged(&solid).fill_underlay_on());
    }

    #[test]
    fn texture_values_inherit_independently_and_only_apply_to_fills() {
        assert_eq!(Params::parse("fill feather=2").fill_texture().position, FeatherPosition::Inside);
        let parent = Params::parse("stagger=12 random=160 feather=8 featherside=end featherposition=outside");
        let mut p = parent.merged(&Params::parse("fill feather=0"));
        assert_eq!(p.fill_texture(), Texture {
            stagger: 8, randomness: 100.0, feather_mm: 0.0, side: FeatherSide::End,
            position: FeatherPosition::Outside,
        });
        p.kind = Some(Kind::Satin);
        assert_eq!(p.fill_texture(), Texture::STANDARD);
        p.kind = Some(Kind::Fill);
        p.set_fill_texture(Texture::STANDARD);
        let child = Params::parse(&p.tokens().join("_"));
        assert_eq!(parent.merged(&child).fill_texture(), Texture::STANDARD);
    }

    #[test]
    fn a_fade_or_none_of_its_own_is_instead_of_the_groups_gradient() {
        let group = Params::parse_part("g stops=own:0+ff0000:100", false);
        let child = |set: &str| group.merged(&Params::parse_part(&format!("leaf {set}"), false));
        assert_eq!(child("a=20").fill_stops().map(|s| s.len()), Some(2));
        assert!(child("fade=0").gradient().is_none());
        assert_eq!(child("fade=40").fill_fade(), 0.4);
        // Made solid, one in a group says so, and is when it's opened again.
        let mut solid = child("");
        solid.clear_gradient(true);
        let back = Params::parse_part(&format!("leaf {}", solid.tokens().join(" ")), false);
        assert!(group.merged(&back).gradient().is_none(), "{:?}", solid.tokens());
        let mut alone = Params::parse_part("x stops=own:0+ff0000:100", false);
        alone.clear_gradient(false);
        assert!(alone.fade.is_none() && alone.stops.is_none());
    }

    #[test]
    fn a_gradient_stays_on_its_side_when_its_line_is_taken_away() {
        let mut p = Params::parse_part("x stops=own:0+ff0000:100", false);
        for (points, turned) in [([(0.0, 0.0), (9.0, 1.0)], false), ([(9.0, 1.0), (0.0, 0.0)], true)] {
            let mut p = Params { guide: Some(points.map(|(x, y)| LinePoint::corner(x, y)).to_vec()), ..p.clone() };
            p.straighten_rows();
            assert!(p.guide.is_none());
            assert_eq!(p.stops.unwrap()[0].color.is_some(), turned);
        }
        p.straighten_rows();
        assert!(p.stops.unwrap()[0].color.is_none());
    }

    #[test]
    fn an_objects_threads_are_all_of_those_its_sewn_in() {
        let (own, red, blue) = ([1, 2, 3], [255, 0, 0], [0, 0, 255]);
        let of = |set: &str| Params::parse_part(&format!("x {set}"), false);
        assert_eq!(of("fill").threads(own), [own]);
        // A gradient's, once each; a bare stop's thread isn't sewn.
        assert_eq!(of("fill stops=own:0+ff0000:40+ff0000:60+0000ff:100:0").threads(own), [own, red]);
        // (Kept from when it was a fill, they aren't a satin's.)
        assert_eq!(of("satin stops=own:0+ff0000:100").threads(own), [own]);
        assert_eq!(of("satin colors=ff0000+0000ff").threads(own), [red, blue]);
        assert_eq!(of("tartan sett=ff0000:4+0000ff:2+ff0000:1").threads(own), [red, blue]);
        // (With no sett of its own, its thread and the lighter one made from it.)
        assert_eq!(of("tartan").threads(own), [own, [128, 129, 129]]);
        // Changed all at once, so two can change places.
        let mut p = of("fill stops=own:0+ff0000:40+0000ff:100");
        p.map_threads(|c| if c == red { blue } else { red });
        assert_eq!(p.threads(own), [own, blue, red]);
    }

    #[test]
    fn only_a_fill_fades() {
        let f = Fabric::standard();
        let mut p = Params {
            fade: Some(60.0),
            ..Params::default()
        };
        assert_eq!(p.fill_fade(), 0.6);
        assert!(!p.fill_hides(f, 10.0));
        p.kind = Some(Kind::Fill);
        assert_eq!(p.fill_fade(), 0.6);
        // A satin or a motif fill that kept the setting (it was a fill
        // once) sews solid, where it's filled instead too.
        for kind in [Kind::Satin, Kind::Motif, Kind::Contour] {
            p.kind = Some(kind);
            assert_eq!(p.fill_fade(), 0.0, "{kind:?}");
            assert!(p.fill_hides(f, 10.0));
        }
    }

    #[test]
    fn underlay_spacing_round_trips_and_inherits() {
        let p = Params::parse("fill_us=1.8");
        assert_eq!(p.underlay_spacing, Some(1.8));
        assert!(p.tokens().contains(&"us=1.8".to_string()));
        assert_eq!(p.merged(&Params::default()).underlay_spacing, Some(1.8));
        assert_eq!(p.merged(&Params::parse("us=0")).underlay_spacing, Some(0.5));
        assert_eq!(Params::parse("us=9").underlay_spacing, Some(5.0));
        assert_eq!(Params::parse("us=NaN").underlay_spacing, None);
        assert_eq!(Params::default().underlay_spacing_mm(1.2), 1.2);
    }

    #[test]
    fn underlay_len_and_angle_round_trip_clamp_and_inherit() {
        let p = Params::parse("fill_ulen=4.2_ua=45");
        assert_eq!(p.underlay_len, Some(4.2));
        assert_eq!(p.underlay_angle, Some(45.0));
        assert!(p.tokens().contains(&"ulen=4.2".to_string()));
        assert!(p.tokens().contains(&"ua=45".to_string()));
        assert_eq!(p.merged(&Params::default()).underlay_len, Some(4.2));
        assert_eq!(p.merged(&Params::default()).underlay_angle, Some(45.0));
        assert_eq!(Params::parse("ulen=0").underlay_len, Some(MIN_UNDERLAY_LEN_MM));
        assert_eq!(Params::parse("ulen=99").underlay_len, Some(MAX_UNDERLAY_LEN_MM));
        assert_eq!(Params::parse("ua=-180").underlay_angle, Some(MIN_UNDERLAY_ANGLE_DEG));
        assert_eq!(Params::parse("ua=180").underlay_angle, Some(MAX_UNDERLAY_ANGLE_DEG));
        assert_eq!(Params::parse("ulen=NaN_ua=NaN").underlay_len, None);
        assert_eq!(Params::parse("ulen=NaN_ua=NaN").underlay_angle, None);
        assert_eq!(Params::default().underlay_len_mm(3.0), 3.0);
        assert_eq!(Params::default().underlay_angle_deg(), 90.0);
    }

    #[test]
    fn underlay_inset_round_trips_defaults_to_none_and_merges() {
        assert_eq!(Params::parse("satin").underlay_inset, None);
        assert!(!Params::parse("satin").tokens().iter().any(|t| t.starts_with("ui=")));
        let p = Params::parse("satin_ui=0.8");
        assert_eq!(p.underlay_inset, Some(0.8));
        assert!(p.tokens().contains(&"ui=0.8".to_string()), "{:?}", p.tokens());
        assert_eq!(Params::parse("ui=0").underlay_inset, Some(0.0));
        assert_eq!(Params::parse("ui=9").underlay_inset, Some(MAX_UNDERLAY_INSET_MM));
        assert_eq!(Params::parse("ui=x").underlay_inset, None);
        let parent = Params { underlay_inset: Some(1.0), ..Params::default() };
        assert_eq!(parent.merged(&Params::default()).underlay_inset, Some(1.0));
        let own = Params { underlay_inset: Some(0.2), ..Params::default() };
        assert_eq!(parent.merged(&own).underlay_inset, Some(0.2));
        assert_eq!(Params::default().underlay_inset_mm(), 0.4);
    }

    #[test]
    fn satin_brush_tokens_survive_editing_and_unknown_styles_are_ignored() {
        use crate::stitch::satin::SatinBrush;
        let flat = Params::parse("satin_nib=flat");
        assert_eq!(
            flat.merged(&Params::default()).satin_brush,
            Some(SatinBrush::Flat)
        );
        for brush in SatinBrush::ALL {
            let own = Params::parse(&format!("satin_nib={}", brush.name()));
            assert_eq!(flat.merged(&own).satin_brush, Some(brush));
            assert_eq!(Params::parse(&own.tokens().join("_")), own);
        }
        assert_eq!(Params::parse("satin_nib=unknown"), Params::parse("satin"));
    }

    #[test]
    fn satin_position_round_trips_defaults_to_none_clamps_and_merges() {
        assert_eq!(Params::parse("satin").satin_position, None);
        assert!(!Params::parse("satin").tokens().iter().any(|t| t.starts_with("pos=")));
        assert_eq!(Params::default().satin_position_pct(), 50.0);
        let p = Params::parse("satin_pos=80");
        assert_eq!(p.satin_position, Some(80.0));
        assert!(p.tokens().contains(&"pos=80".to_string()), "{:?}", p.tokens());
        assert_eq!(Params::parse("pos=0").satin_position, Some(0.0));
        assert_eq!(Params::parse("pos=150").satin_position, Some(100.0));
        assert_eq!(Params::parse("pos=-20").satin_position, Some(0.0));
        assert_eq!(Params::parse("pos=x").satin_position, None);
        let parent = Params { satin_position: Some(20.0), ..Params::default() };
        assert_eq!(parent.merged(&Params::default()).satin_position, Some(20.0));
        let own = Params { satin_position: Some(70.0), ..Params::default() };
        assert_eq!(parent.merged(&own).satin_position, Some(70.0));
    }

    #[test]
    fn parse_hex_rejects_non_ascii_six_byte_strings_without_panicking() {
        for bad in ["aébcd", "ééé", "中文", "#aébcd", "#ééé", "#中文"] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
        assert_eq!(parse_hex("#12abEF"), Some([0x12, 0xab, 0xef]));
    }

    #[test]
    fn via_and_sett_reject_unbounded_values() {
        assert_eq!(Params::parse("b via=1e12:0").via, None);
        assert_eq!(Params::parse("b via=1e308:0").via, None);
        assert_eq!(Params::parse("b via=10:20").via, Some(vec![LinePoint::corner(10.0, 20.0)]));
        assert_eq!(Params::parse("b sett=ff0000:inf").sett, None);
        assert_eq!(Params::parse("b sett=ff0000:NaN").sett, None);
    }

    #[test]
    fn link_parse_and_encode_clamp_sub_minimum_distances() {
        let parsed = Link::parse_link("j0.0001").expect("clamped link");
        assert_eq!(parsed, (Link::Jump, 0.5));
        let encoded = Link::link_code((Link::Jump, 0.0001));
        assert_eq!(encoded, "j0.5");
        assert_eq!(Link::parse_link(&encoded), Some((Link::Jump, 0.5)));
        assert_eq!(Link::parse_link("r999"), Some((Link::Run, Link::LINK_MAX)));
    }

    #[test]
    fn apply_token_accepts_exact_minimum_spacing_and_length() {
        let p = Params::parse(&format!("s={MIN_SPACING} l={MIN_LEN}"));
        assert_eq!(p.spacing, Some(MIN_SPACING));
        assert_eq!(p.len, Some(MIN_LEN));
        let below = Params::parse("s=0.01 l=0.1");
        assert_eq!(below.spacing, None);
        assert_eq!(below.len, None);
    }
}
