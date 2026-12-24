//! Words in a stitch file, read back as text to edit.
//!
//! The words themselves are read by whatever there is to read them with
//! ([`TextReaders`]): from the needle points, from a picture of the
//! stitches, or from both. The rest is worked out here: which runs the
//! letters are, the font whose letters have their outlines, and its size,
//! spacing and place. The text is then sewn, to see that it comes out as
//! the file does.
use super::*;
use crate::document::TextSpec;
use crate::formats::bx::{self, BxFont};
use crate::geom::{Affine, Bounds, FillRule, affine_apply, affine_mul, translation};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Range;
use std::sync::{Arc, Mutex};

mod sewn;
pub use sewn::{Needle, SewnText, StitchReader};

/// Stitches drawn for a [`TextReader`]: a byte a pixel, thread black on
/// white.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub gray: Vec<u8>,
}

/// A line of text seen in a [`Picture`].
pub struct SeenText {
    /// What it says, the likeliest first.
    pub guesses: Vec<String>,
    /// How sure the reader is of the first, 0 to 1.
    pub sure: f32,
    /// Its corners in pixels, as it reads: top left, top right, bottom
    /// right, bottom left.
    pub corners: [P; 4],
}

/// Reads the text in a picture.
pub type TextReader<'a> = dyn Fn(&Picture) -> Vec<SeenText> + Sync + 'a;

/// What there is to read words with. With both, what either reads is tried,
/// and what sews most like the file is what it says.
#[derive(Clone, Copy, Default)]
pub struct TextReaders<'a> {
    pub picture: Option<&'a TextReader<'a>>,
    pub stitches: Option<&'a StitchReader<'a>>,
}

/// A line of text found in a stitch file.
#[derive(Clone, Debug)]
pub struct TracedText {
    /// The trace's parts it's the letters of, in order.
    pub parts: Vec<usize>,
    pub spec: TextSpec,
    /// It as a document of its own, to put in their place.
    pub doc: Document,
    /// How much of the file's letters and the font's is the same, 0 to 1.
    pub alike: f64,
    /// How far it sews from the file's stitches.
    pub apart: Apart,
    /// It's as good as the shapes it takes the place of.
    pub sure: bool,
}

/// How a line of text runs: distances along its baseline and up from it.
#[derive(Clone, Copy, Debug)]
enum Frame {
    Line { at: P, along: P },
    /// Round `center`, its baseline at `r`: over the top of a circle, or
    /// along the bottom of one. `mid` is the angle it's measured from.
    Arc { center: P, r: f64, mid: f64, over: bool },
}

impl Frame {
    /// Over something, or along the bottom of it. None: it's straight.
    fn bent(&self) -> Option<bool> {
        match *self {
            Frame::Line { .. } => None,
            Frame::Arc { over, .. } => Some(over),
        }
    }

    fn to(&self, p: P) -> P {
        match *self {
            Frame::Line { at, along } => {
                let d = p - at;
                P::new(d.dot(along), d.dot(P::new(along.y, -along.x)))
            }
            Frame::Arc { center, r, mid, over } => {
                let d = p - center;
                let turn = (d.y.atan2(d.x) - mid + PI).rem_euclid(TAU) - PI;
                let s = if over { 1.0 } else { -1.0 };
                P::new(s * turn * r, s * (d.len() - r))
            }
        }
    }

    fn from(&self, q: P) -> P {
        match *self {
            Frame::Line { at, along } => at + along * q.x + P::new(along.y, -along.x) * q.y,
            Frame::Arc { center, r, mid, over } => {
                let s = if over { 1.0 } else { -1.0 };
                let (sin, cos) = (mid + s * q.x / r).sin_cos();
                center + P::new(cos, sin) * (r + s * q.y)
            }
        }
    }

    /// Ways like it a line `wide` long could run instead, by the middle of
    /// its baseline: level, bent a little, or round a wider or a tighter
    /// circle.
    fn others(&self, wide: f64) -> Vec<Frame> {
        let level = |d: P| {
            [P::new(1.0, 0.0), P::new(0.0, 1.0), P::new(-1.0, 0.0), P::new(0.0, -1.0)]
                .into_iter()
                .find(|l| (0.003..0.3).contains(&l.dot(d).clamp(-1.0, 1.0).acos()))
        };
        match *self {
            Frame::Line { at, along } => {
                let up = P::new(along.y, -along.x);
                let bent = [-1.8, -1.4, -1.0, -0.7, -0.45, -0.25, 0.25, 0.45, 0.7, 1.0, 1.4, 1.8].map(|by: f64| {
                    let (r, over) = (wide / by.abs(), by > 0.0);
                    let out = if over { up } else { up * -1.0 };
                    Frame::Arc { center: at - out * r, r, mid: out.y.atan2(out.x), over }
                });
                level(along).map(|along| Frame::Line { at, along }).into_iter().chain(bent).collect()
            }
            Frame::Arc { center, r, mid, over } => {
                let out = P::new(mid.cos(), mid.sin());
                let at = center + out * r;
                [Some(out), level(out)]
                    .into_iter()
                    .flatten()
                    .flat_map(|out| {
                        [0.7, 0.78, 0.86, 0.93, 1.0, 1.07, 1.15, 1.25, 1.4, 1.65, 2.0].map(|by| Frame::Arc {
                            center: at - out * (r * by),
                            r: r * by,
                            mid: out.y.atan2(out.x),
                            over,
                        })
                    })
                    .collect()
            }
        }
    }

    /// The same way of running, measured from `q` (in this one's terms).
    fn at(&self, q: P) -> Frame {
        match *self {
            Frame::Line { along, .. } => Frame::Line { at: self.from(q), along },
            Frame::Arc { center, r, mid, over } => {
                let s = if over { 1.0 } else { -1.0 };
                Frame::Arc { center, r: r + s * q.y, mid: mid + s * q.x / r, over }
            }
        }
    }
}

/// Which of a grid's squares something covers.
#[derive(Clone)]
struct Mask {
    w: usize,
    h: usize,
    on: Vec<bool>,
}

impl Mask {
    fn new(w: usize, h: usize) -> Mask {
        Mask { w, h, on: vec![false; w * h] }
    }

    /// Everything within `r` of the line from `a` to `b`.
    fn line(&mut self, a: P, b: P, r: f64) {
        let v = b - a;
        let l2 = v.dot(v).max(1e-9);
        let rows = |y: f64| (y.max(0.0) as usize).min(self.h);
        let (top, bottom) = (rows(a.y.min(b.y) - r), rows(a.y.max(b.y) + r + 1.0));
        for y in top..bottom {
            let cy = y as f64 + 0.5;
            // (Only the squares the line passes in this row, not all it
            // spans.)
            let (mut x0, mut x1) = (a.x.min(b.x), a.x.max(b.x));
            if v.y.abs() > 1e-6 {
                let at = |y: f64| a.x + v.x * ((y - a.y) / v.y).clamp(0.0, 1.0);
                let (p, q) = (at(cy - r), at(cy + r));
                (x0, x1) = (p.min(q), p.max(q));
            }
            let col = |x: f64| (x.max(0.0) as usize).min(self.w);
            for x in col(x0 - r)..col(x1 + r + 1.0) {
                let q = P::new(x as f64 + 0.5, cy) - a;
                let off = q - v * (q.dot(v) / l2).clamp(0.0, 1.0);
                if off.dot(off) <= r * r {
                    self.on[y * self.w + x] = true;
                }
            }
        }
    }

    /// The inside of closed `rings`, each mapped by `to`.
    fn fill(&mut self, rings: &[Polyline], rule: FillRule, to: impl Fn(P) -> P) {
        let mut crossed: Vec<Vec<(f64, i32)>> = vec![Vec::new(); self.h];
        for ring in rings {
            let pts: Vec<P> = ring.iter().map(|&p| to(p)).collect();
            for (i, &b) in pts.iter().enumerate() {
                let a = pts[(i + pts.len() - 1) % pts.len()];
                let (lo, hi, way) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
                let first = (lo.y - 0.5).ceil().max(0.0) as usize;
                let last = (hi.y - 0.5).ceil().clamp(0.0, self.h as f64) as usize;
                for (y, row) in crossed.iter_mut().enumerate().take(last).skip(first) {
                    let t = (y as f64 + 0.5 - lo.y) / (hi.y - lo.y);
                    row.push((lo.x + (hi.x - lo.x) * t, way));
                }
            }
        }
        for (y, mut row) in crossed.into_iter().enumerate() {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for w in row.windows(2) {
                winding += w[0].1;
                if rule.inside(winding) {
                    let col = |x: f64| ((x - 0.5).ceil().max(0.0) as usize).min(self.w);
                    let (x0, x1) = (col(w[0].0), col(w[1].0));
                    self.on[y * self.w + x0..y * self.w + x1.max(x0)].fill(true);
                }
            }
        }
    }

    /// Without what's within `r` of its edge.
    fn eroded(&self, r: f64) -> Mask {
        let mut out = self.clone();
        let on = |x: isize, y: isize| {
            x >= 0 && y >= 0 && x < self.w as isize && y < self.h as isize && self.on[y as usize * self.w + x as usize]
        };
        let n = r.ceil() as isize;
        let disc: Vec<(isize, isize)> = (-n..=n)
            .flat_map(|dy| (-n..=n).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| ((dx * dx + dy * dy) as f64) <= r * r)
            .collect();
        for y in -1..=self.h as isize {
            for x in -1..=self.w as isize {
                if on(x, y) || !(on(x - 1, y) || on(x + 1, y) || on(x, y - 1) || on(x, y + 1)) {
                    continue;
                }
                for (dx, dy) in &disc {
                    let (x, y) = (x + dx, y + dy);
                    if x >= 0 && y >= 0 && x < self.w as isize && y < self.h as isize {
                        out.on[y as usize * self.w + x as usize] = false;
                    }
                }
            }
        }
        out
    }

    fn count(&self) -> usize {
        self.on.iter().filter(|&&b| b).count()
    }

    /// How much of what either covers, both do.
    fn alike(&self, other: &Mask) -> f64 {
        let (mut both, mut either) = (0, 0);
        for (&a, &b) in self.on.iter().zip(&other.on) {
            both += (a && b) as usize;
            either += (a || b) as usize;
        }
        both as f64 / either.max(1) as f64
    }
}

/// Half as wide as thread is drawn for reading (0.1 mm).
const THREAD: f64 = 2.0;
/// How far round a circle text is looked for, each way from its top or
/// bottom (radians): most of the way.
const ROUND: f64 = 2.4;
/// The longest a stitch is: further is a move.
const LONGEST: f64 = 130.0;

fn stitches<'a>(runs: &'a [&'a [P]]) -> impl Iterator<Item = (P, P)> + 'a {
    runs.iter().flat_map(|r| r.windows(2)).map(|w| (w[0], w[1])).filter(|(a, b)| a.dist(*b) <= LONGEST)
}

/// `runs` drawn as `frame` straightens them, `k` pixels to the unit.
struct Drawn {
    picture: Picture,
    frame: Frame,
    k: f64,
    /// The top left corner, in the frame's terms.
    corner: P,
}

impl Drawn {
    fn of(runs: &[&[P]], frame: Frame, most: f64) -> Option<Drawn> {
        let mut b = Bounds::empty();
        let mut lines = Vec::new();
        for (a, z) in stitches(runs) {
            // (Straight stitches bend where a circle's straightened.)
            let n = match frame {
                Frame::Line { .. } => 1,
                Frame::Arc { .. } => (a.dist(z) / 10.0).ceil().max(1.0) as usize,
            };
            let mut from = frame.to(a);
            for i in 1..=n {
                let to = frame.to(a.lerp(z, i as f64 / n as f64));
                // (Not what's upside down across the circle, nor from one
                // end of it to the other.)
                let seen = |q: P| match frame {
                    Frame::Line { .. } => true,
                    Frame::Arc { r, .. } => q.x.abs() < ROUND * r,
                };
                if seen(from) && seen(to) {
                    b.add(from);
                    b.add(to);
                    lines.push((from, to));
                }
                from = to;
            }
        }
        if b.is_empty() {
            return None;
        }
        const ROOM: f64 = 30.0;
        // (A long strip isn't looked at closely: with room above and below,
        // it is.)
        let (wide, tall) = (b.width() + 2.0 * ROOM, b.height() + 2.0 * ROOM);
        let tall = tall.max(wide / 2.5);
        let k = (most / wide.max(tall)).min(1.2);
        let corner = P::new(b.min.x - ROOM, b.center().y + tall / 2.0);
        let size = |v: f64| (v * k).ceil() as usize;
        let mut mask = Mask::new(size(wide), size(tall));
        let px = |q: P| P::new((q.x - corner.x) * k, (corner.y - q.y) * k);
        for (a, z) in lines {
            mask.line(px(a), px(z), (THREAD * k).max(0.8));
        }
        let gray = mask.on.iter().map(|&b| if b { 0 } else { 255 }).collect();
        Some(Drawn { picture: Picture { width: mask.w, height: mask.h, gray }, frame, k, corner })
    }

    /// A line seen in it, as one of its own.
    fn line(&self, seen: SeenText) -> Option<Line> {
        let q = seen.corners.map(|c| P::new(self.corner.x + c.x / self.k, self.corner.y - c.y / self.k));
        let along = (q[1] - q[0]) + (q[2] - q[3]);
        if along.len() < 1.0 {
            return None;
        }
        let frame = match self.frame {
            Frame::Line { .. } => {
                let (a, b) = (self.frame.from(P::default()), self.frame.from(along));
                Frame::Line { at: self.frame.from(q[3].lerp(q[2], 0.5)), along: (b - a).norm() }
            }
            Frame::Arc { .. } => {
                if along.y.abs() > 0.15 * along.x {
                    return None;
                }
                self.frame.at(q[3].lerp(q[2], 0.5))
            }
        };
        let mut area = Bounds::empty();
        for q in q {
            area.add(frame.to(self.frame.from(q)));
        }
        let guesses: Vec<String> = seen.guesses.iter().filter_map(|t| said(t)).collect();
        (!guesses.is_empty() && area.height() > 10.0).then_some(Line { frame, area, guesses })
    }
}

/// A line of text and where it is.
#[derive(Debug)]
struct Line {
    frame: Frame,
    /// Its room, in the frame's terms.
    area: Bounds,
    guesses: Vec<String>,
}

/// What was read, tidied: letters of another script that look the same are
/// the ones they look like among Latin ones. None: it isn't words.
fn said(text: &str) -> Option<String> {
    const ALIKE: [(&str, &str); 2] =
        [("АВЕЅІЈКМНОРСТУХаеѕіјорсухц", "ABESIJKMHOPCTYXaesijopcyxu"), ("ΑΒΕΖΗΙΚΜΝΟΡΤΥΧο", "ABEZHIKMNOPTYXo")];
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = words
        .chars()
        .map(|c| {
            ALIKE
                .iter()
                .find_map(|(from, to)| to.chars().nth(from.chars().position(|f| f == c)?))
                .unwrap_or(match c {
                    '‘' | '’' => '\'',
                    '“' | '”' => '"',
                    '–' | '—' => '-',
                    c => c,
                })
        })
        .collect();
    let letters = text.chars().filter(|c| c.is_alphanumeric()).count();
    let latin = text.chars().all(|c| (c as u32) < 0x250);
    (letters >= 2 && letters * 3 >= text.chars().filter(|c| *c != ' ').count() * 2 && latin).then_some(text)
}

/// The middle of the circle a line that was read as straight goes round:
/// round it, its letters stand in a lower row. None: it's straight.
fn bend(runs: &[&[P]], line: &Line) -> Option<P> {
    let Frame::Line { .. } = line.frame else {
        return None;
    };
    let room = 0.3 * line.area.height();
    let a = &line.area;
    let mut pts: Vec<P> = runs
        .iter()
        .flat_map(|r| r.iter())
        .map(|&p| line.frame.to(p))
        .filter(|q| q.x > a.min.x - room && q.x < a.max.x + room && q.y > a.min.y - room && q.y < a.max.y + room)
        .collect();
    let every = pts.len().div_ceil(1500);
    pts = pts.into_iter().step_by(every.max(1)).collect();
    if pts.len() < 20 {
        return None;
    }
    // How tall it is bent `by` radians from end to end.
    let tall = |by: f64| {
        let r = a.width() / by;
        let mut v: Vec<f64> = pts
            .iter()
            .map(|q| if by == 0.0 { q.y } else { (q.x * q.x + (q.y + r) * (q.y + r)).sqrt() * r.signum() - r })
            .collect();
        v.sort_by(f64::total_cmp);
        v[v.len() * 99 / 100] - v[v.len() / 100]
    };
    let by = (-25..=25).map(|i| i as f64 / 10.0).min_by(|a, b| tall(*a).total_cmp(&tall(*b)))?;
    (by.abs() > 0.15 && tall(by) < 0.88 * tall(0.0)).then(|| line.frame.from(P::new(0.0, -a.width() / by)))
}

/// The middle of the circle most of `runs` stand round, if they do: the
/// letters of a word on an arc.
fn round_letters(runs: &[&[P]]) -> Option<P> {
    let each: Vec<Bounds> = runs
        .iter()
        .filter(|r| r.len() > 5)
        .map(|r| {
            let mut b = Bounds::empty();
            r.iter().for_each(|&p| b.add(p));
            b
        })
        .collect();
    let n = each.len();
    if !(4..=200).contains(&n) {
        return None;
    }
    let mut sizes: Vec<f64> = each.iter().map(|b| b.width().max(b.height())).collect();
    sizes.sort_by(f64::total_cmp);
    let near = 0.3 * sizes[n / 2];
    let c: Vec<P> = each.iter().map(Bounds::center).collect();
    let step = n.div_ceil(12);
    let some: Vec<usize> = (0..n).step_by(step).collect();
    let mut best: Option<(usize, P)> = None;
    for (x, &i) in some.iter().enumerate() {
        for (y, &j) in some.iter().enumerate().skip(x + 1) {
            for &k in &some[y + 1..] {
                let (a, b, d) = (c[i], c[j] - c[i], c[k] - c[i]);
                let det = 2.0 * (b.x * d.y - b.y * d.x);
                if det.abs() < 1.0 {
                    continue;
                }
                let (bb, dd) = (b.dot(b), d.dot(d));
                let to = P::new((d.y * bb - b.y * dd) / det, (b.x * dd - d.x * bb) / det);
                let r = to.len();
                // (An arc, not nearly a line.)
                if r < sizes[n / 2] || bb.max(dd) < 0.12 * r * r {
                    continue;
                }
                let on = c.iter().filter(|p| (p.dist(a + to) - r).abs() < near).count();
                if best.is_none_or(|b| on > b.0) {
                    best = Some((on, a + to));
                }
            }
        }
    }
    best.filter(|b| b.0 >= 4 && b.0 * 10 >= n * 6).map(|b| b.1)
}

/// A font as text is set in it.
#[derive(Clone)]
struct Face {
    id: usvg::fontdb::ID,
    /// A BX font: its letters are stitches already, sewn as they are.
    bx: Option<Arc<BxFont>>,
    family: String,
    bold: bool,
    italic: bool,
}

/// Every face lettering can be set in, each once.
fn faces() -> Arc<Vec<Face>> {
    use usvg::fontdb::{Family, Query, Style, Weight};
    static KNOWN: Mutex<Option<(usize, Arc<Vec<Face>>)>> = Mutex::new(None);
    let n = svg::font_faces();
    if let Some((of, faces)) = &*KNOWN.lock().unwrap_or_else(|e| e.into_inner())
        && *of == n
    {
        return faces.clone();
    }
    let db = svg::fontdb();
    // (A variable font is bold by its weight, in the same file.)
    let varies = |id| {
        db.with_face_data(id, |data, i| {
            ttf_parser::Face::parse(data, i).is_ok_and(|f| f.variation_axes().into_iter().any(|a| a.tag == WEIGHT))
        })
        .unwrap_or(false)
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for family in super::super::font_families() {
        if let Some(bx) = bx::font(&family) {
            out.push(Face { id: usvg::fontdb::ID::dummy(), bx: Some(bx), family, bold: false, italic: false });
            continue;
        }
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let query = Query {
                families: &[Family::Name(&family)],
                weight: if bold { Weight::BOLD } else { Weight::NORMAL },
                style: if italic { Style::Italic } else { Style::Normal },
                ..Default::default()
            };
            if let Some(id) = db.query(&query)
                && (seen.insert((id, false)) || (bold && !seen.contains(&(id, true)) && varies(id) && seen.insert((id, true))))
            {
                out.push(Face { id, bx: None, family: family.clone(), bold, italic });
            }
        }
    }
    let faces = Arc::new(out);
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((n, faces.clone()));
    faces
}

const WEIGHT: ttf_parser::Tag = ttf_parser::Tag::from_bytes(b"wght");

/// A face's outlines for some letters, in its own units, up being up.
struct Glyphs(HashMap<char, (Vec<Polyline>, f64)>);

#[derive(Default)]
struct Rings(Vec<Polyline>);

impl ttf_parser::OutlineBuilder for Rings {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(vec![P::new(x as f64, y as f64)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        if let Some(r) = self.0.last_mut() {
            r.push(P::new(x as f64, y as f64));
        }
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let Some(r) = self.0.last_mut() else { return };
        let (a, b, c) = (r[r.len() - 1], P::new(x1 as f64, y1 as f64), P::new(x as f64, y as f64));
        r.extend((1..=4).map(|i| i as f64 / 4.0).map(|t| a.lerp(b, t).lerp(b.lerp(c, t), t)));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let Some(r) = self.0.last_mut() else { return };
        let p = |x: f32, y: f32| P::new(x as f64, y as f64);
        let (a, b, c, d) = (r[r.len() - 1], p(x1, y1), p(x2, y2), p(x, y));
        r.extend((1..=6).map(|i| i as f64 / 6.0).map(|t| {
            let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
        }));
    }
    fn close(&mut self) {}
}

impl Glyphs {
    /// None: it hasn't got them all.
    fn of(face: &ttf_parser::Face, letters: &[char]) -> Option<Glyphs> {
        letters
            .iter()
            .map(|&c| {
                let g = face.glyph_index(c).filter(|g| g.0 != 0)?;
                let mut rings = Rings::default();
                if face.outline_glyph(g, &mut rings).is_none() && !c.is_whitespace() {
                    return None;
                }
                Some((c, (rings.0, face.glyph_hor_advance(g)? as f64)))
            })
            .collect::<Option<_>>()
            .map(Glyphs)
    }

    /// The same of a BX font's: round their stitches.
    fn of_bx(font: &BxFont, letters: &[char]) -> Option<Glyphs> {
        letters
            .iter()
            .map(|&c| {
                if c.is_whitespace() {
                    return Some((c, (Vec::new(), bx::SPACE * font.cap)));
                }
                let g = font.glyph(c)?;
                let rings = g.outline().iter();
                let rings = rings.map(|r| r.iter().map(|&(x, y)| P::new(x - g.left, y - g.baseline)).collect());
                Some((c, (rings.collect(), g.width())))
            })
            .collect::<Option<_>>()
            .map(Glyphs)
    }

    /// `text` as wide for its height as `aspect` says, by the space between
    /// its letters if that will do it, over a grid: how it compares with
    /// the same of the file's. `round`: how far the baseline is from the
    /// middle it goes round, in heights (under 0: along the bottom).
    fn score(&self, text: &str, target: &Mask, aspect: f64, round: Option<f64>) -> Option<f64> {
        let bounds = |set: &[(Vec<Polyline>, f64)]| {
            let mut b = Bounds::empty();
            for (rings, x) in set {
                rings.iter().flatten().for_each(|p| b.add(P::new(p.x + x, p.y)));
            }
            b
        };
        let mut x = 0.0;
        let mut set = Vec::new();
        for c in text.chars() {
            let (rings, wide) = self.0.get(&c)?;
            set.push((rings.clone(), x));
            x += wide;
        }
        let mut b = bounds(&set);
        if let Some(round) = round {
            // (Each letter stands straight where it is, so with the circle
            // straightened they spread at the top, or at the foot.)
            let (r, s) = (round.abs() * b.height(), round.signum());
            for ((rings, _), c) in set.iter_mut().zip(text.chars()) {
                let mid = self.0.get(&c)?.1 / 2.0;
                for p in rings.iter_mut().flatten() {
                    let (dx, up) = (p.x - mid, r + s * p.y);
                    *p = P::new(mid + r * dx.atan2(up), s * (dx.hypot(up) - r));
                }
            }
            b = bounds(&set);
        }
        if b.is_empty() || b.height() < 1.0 {
            return None;
        }
        let gaps = (set.len() - 1).max(1) as f64;
        let space = (aspect * b.height() - b.width()) / gaps;
        let fits = (-0.15..=0.8).contains(&(space / b.height()));
        let space = if fits { space } else { 0.0 };
        let wide = b.width() + space * gaps;
        let mut mask = Mask::new(target.w, target.h);
        let (kx, ky) = (target.w as f64 / wide, target.h as f64 / b.height());
        let rings: Vec<Polyline> = set
            .iter()
            .enumerate()
            .flat_map(|(i, (rings, x))| {
                let x = x + space * i as f64;
                rings.iter().map(move |r: &Polyline| r.iter().map(|p| P::new(p.x + x, p.y)).collect())
            })
            .collect();
        mask.fill(&rings, FillRule::NonZero, |p| P::new((p.x - b.min.x) * kx, (b.max.y - p.y) * ky));
        let squeezed = (wide / b.height() / aspect).ln().abs();
        Some(mask.alike(target) - 0.5 * squeezed - 0.05 * (space / b.height()).abs())
    }
}

/// How much wider on each side letters are usually sewn than drawn.
const PULL: f64 = 2.0;
/// Letters this much like the file's are in much the same font.
const KNOWN: f64 = 0.6;
/// Letters less like them aren't worth offering.
const LIKE: f64 = 0.6;
/// And this much, they are the file's.
const SURE: f64 = 0.8;
/// How sure of a line the reader has to be.
const SEEN: f32 = 0.5;
/// How many fonts are set in full, of those whose letters come closest.
const FINALISTS: usize = 16;

/// The letters of the file a line is, to compare a font's with.
struct Letters<'a> {
    runs: Vec<&'a [P]>,
    frame: Frame,
    area: Bounds,
    /// Pixels to the unit.
    k: f64,
    mask: Mask,
}

impl<'a> Letters<'a> {
    fn of(runs: Vec<&'a [P]>, frame: Frame) -> Option<Letters<'a>> {
        let mut area = Bounds::empty();
        runs.iter().flat_map(|r| r.iter()).for_each(|&p| area.add(frame.to(p)));
        if area.is_empty() || area.height() < 10.0 {
            return None;
        }
        // (Measured from the middle of its baseline.)
        let mid = P::new(area.center().x, area.min.y);
        let frame = frame.at(mid);
        let mut area = Bounds::empty();
        runs.iter().flat_map(|r| r.iter()).for_each(|&p| area.add(frame.to(p)));
        let k = (140.0 / area.height()).min(1800.0 / area.width());
        let mut mask = Mask::new((area.width() * k).ceil() as usize + 1, (area.height() * k).ceil() as usize + 1);
        // Thread wide enough to close the gaps between rows, less what that
        // adds round the edge.
        let wide = 3.0;
        for (a, b) in stitches(&runs) {
            let px = |p: P| {
                let q = frame.to(p);
                P::new((q.x - area.min.x) * k, (area.max.y - q.y) * k)
            };
            mask.line(px(a), px(b), wide * k);
        }
        let mask = mask.eroded(wide * k * 0.85);
        // (Next to nothing left: a line or two of running stitches. Or next
        // to nothing bare: a patch, whatever it was taken for.)
        let covered = mask.count() as f64 / mask.on.len() as f64;
        if !(0.08..0.75).contains(&covered) {
            return None;
        }
        Some(Letters { runs, frame, area, k, mask })
    }

    /// The letters as they're sewn, or as they were `drawn`, as near as can
    /// be told: on a small grid as tall as `h`, and how wide they are for
    /// their height.
    fn small(&self, h: usize, drawn: bool) -> (Mask, f64) {
        let thin = drawn.then(|| self.mask.eroded(PULL * self.k));
        let all = self.mask.count();
        // (Unless there's little left of them: they're thin.)
        let (mask, edge) = match &thin {
            Some(thin) if thin.count() * 5 > all * 2 => (thin, PULL * self.k),
            _ => (&self.mask, 0.0),
        };
        let (wide, tall) = (mask.w as f64 - 2.0 * edge, mask.h as f64 - 2.0 * edge);
        let w = ((wide / tall * h as f64).round() as usize).clamp(8, 900);
        let mut out = Mask::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let at = |i: usize, n: usize, of: f64| (edge + (i as f64 + 0.5) / n as f64 * of) as usize;
                out.on[y * w + x] = mask.on[at(y, h, tall) * mask.w + at(x, w, wide)];
            }
        }
        (out, wide / tall)
    }

    /// How alike `rings`, put there by `place` and sewn `pull` wider, are.
    fn alike(&self, rings: &[Polyline], rule: FillRule, place: Affine, pull: f64) -> f64 {
        let mut mask = Mask::new(self.mask.w, self.mask.h);
        let px = |p: P| {
            let q = self.frame.to(affine_apply(place, p));
            P::new((q.x - self.area.min.x) * self.k, (self.area.max.y - q.y) * self.k)
        };
        mask.fill(rings, rule, px);
        if pull > 0.0 {
            for r in rings {
                for (i, &b) in r.iter().enumerate() {
                    mask.line(px(r[(i + r.len() - 1) % r.len()]), px(b), pull * self.k);
                }
            }
        }
        mask.alike(&self.mask)
    }
}

/// Text set in a font to fit the file's letters.
#[derive(Clone)]
struct Fit {
    spec: TextSpec,
    /// Where it goes: design units from the text's own.
    place: Affine,
    way: Way,
    alike: f64,
}

/// How text is made to fit.
#[derive(Clone, Copy, Default)]
struct Way {
    /// By the width of its letters, not the space between them.
    squeeze: bool,
    /// How much wider its strokes are sewn, on each side.
    pull: f64,
    /// At this size (mm), whatever the letters' is.
    size: Option<f64>,
}

fn outline_of(doc: &Document, i: usize) -> Option<(&[Polyline], FillRule)> {
    match &doc.shapes.get(i)?.geometry {
        Geometry::Fill { rings, rule } if !rings.is_empty() => Some((rings, *rule)),
        _ => None,
    }
}

fn bounds_of(rings: &[Polyline], to: impl Fn(P) -> P) -> Bounds {
    let mut b = Bounds::empty();
    rings.iter().flatten().for_each(|&p| b.add(to(p)));
    b
}

fn turn(by: f64) -> Affine {
    let (sin, cos) = by.sin_cos();
    [cos, sin, -sin, cos, 0.0, 0.0]
}

/// `spec`'s size, spacing and place, changed to fit `to` when its strokes
/// are sewn `pull` wider on each side; `blank` is a document to set it in.
fn fit(blank: &Document, mut spec: TextSpec, to: &Letters, way: Way) -> Option<Fit> {
    let Way { squeeze, pull, size } = way;
    let gaps = (spec.text.chars().count() - 1).max(1) as f64;
    let (tall, wide) = (to.area.height() - 2.0 * pull, to.area.width() - 2.0 * pull);
    if tall < 10.0 || wide < 3.0 {
        return None;
    }
    spec.size_mm = size.unwrap_or(tall / 10.0);
    spec.spacing_mm = 0.0;
    let mut frame = to.frame;
    let mut best: Option<Fit> = None;
    // (Straight text grows evenly: measured once, it's right the next time.
    // Round an arc it takes another go or two.)
    let steps = if matches!(frame, Frame::Line { .. }) { 2 } else { 4 };
    for step in 0..steps {
        // (It's kept to a tenth of a point or so, as it's written.)
        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        (spec.size_mm, spec.spacing_mm) = (r2(spec.size_mm), r2(spec.spacing_mm));
        // Where the text's own frame is: straight, or round the arc it's
        // set on.
        let own = match frame {
            Frame::Line { .. } => {
                spec.arc_mm = 0.0;
                Frame::Line { at: P::default(), along: P::new(1.0, 0.0) }
            }
            Frame::Arc { r, over, .. } => {
                let s = if over { 1.0 } else { -1.0 };
                spec.arc_mm = r2(s * r / 10.0);
                Frame::Arc { center: P::new(0.0, spec.arc_mm * 10.0), r: spec.arc_mm.abs() * 10.0, mid: -s * FRAC_PI_2, over }
            }
        };
        let mut doc = blank.clone();
        let i = doc.add_lettering_as_set(&spec, crate::geom::IDENTITY).ok()?;
        let (rings, rule) = outline_of(&doc, i)?;
        let b = bounds_of(rings, |p| own.to(p));
        if b.is_empty() || b.height() < 1.0 {
            return None;
        }
        let there = {
            let mut t = Bounds::empty();
            to.runs.iter().flat_map(|r| r.iter()).for_each(|&p| t.add(frame.to(p)));
            t
        };
        let off = there.center() - b.center();
        let place = match (frame, own) {
            (Frame::Arc { center, mid, r, over }, Frame::Arc { center: from, mid: was, .. }) => {
                let s = if over { 1.0 } else { -1.0 };
                let by = mid + s * off.x / r - was;
                affine_mul(translation(center), affine_mul(turn(by), translation(-from)))
            }
            (Frame::Line { along, .. }, _) => {
                affine_mul(translation(frame.from(off)), turn(along.y.atan2(along.x)))
            }
            _ => return None,
        };
        let alike = to.alike(rings, rule, place, pull);
        if best.as_ref().is_none_or(|b| alike > b.alike) {
            best = Some(Fit { spec: spec.clone(), place, way, alike });
        }
        if step + 1 == steps {
            break;
        }
        if let Frame::Arc { center, mid, r, over } = frame {
            let s = if over { 1.0 } else { -1.0 };
            frame = Frame::Arc { center, mid, r: (r + s * (there.min.y + pull - b.min.y)).max(10.0), over };
        }
        let grown = if size.is_some() { 1.0 } else { tall / b.height() };
        spec.size_mm = (spec.size_mm * grown).clamp(1.0, 300.0);
        if squeeze {
            spec.h_scale = (spec.h_scale * wide / (b.width() * grown)).clamp(50.0, 200.0).round();
        } else {
            spec.spacing_mm = spec.spacing_mm * grown + (wide - b.width() * grown) / gaps / 10.0;
            if !(-0.2..=1.2).contains(&(spec.spacing_mm / spec.size_mm)) {
                break;
            }
        }
    }
    best
}

/// What a line's letters are sewn as: runs of the file, and the parts
/// those were read as.
struct Lettered {
    runs: Vec<usize>,
    parts: Vec<usize>,
    /// What's sewn among them that isn't theirs, for each unit that is.
    others: f64,
}

impl Lettered {
    fn shares(&self, other: &Lettered) -> bool {
        self.parts.iter().any(|p| other.parts.contains(p))
    }
}

/// Letters taken for each other.
const TAKEN_FOR: [&str; 14] =
    ["OQDC0", "I1lTJ7", "S58", "B8RDP", "Z2", "GC6", "UVW", "PRF", "EFL", "MNH", "uvn", "aeocq", "il1jtf", "rnt"];
/// And one taken for two.
const TWO: [(&str, &str); 7] =
    [("N", "IV"), ("U", "LI"), ("m", "rn"), ("d", "cl"), ("O", "Cl"), ("M", "IVI"), ("w", "vv")];

/// What `text` can also say, if one letter of it was read wrong, a space
/// or a point was missed, or a swash was taken for a letter.
fn misread(text: &str, points: bool) -> Vec<String> {
    let all: Vec<char> = text.chars().collect();
    let with = |at: usize, len: usize, put: &str| -> String {
        all[..at].iter().copied().chain(put.chars()).chain(all[at + len..].iter().copied()).collect()
    };
    let mut out = Vec::new();
    for (i, &c) in all.iter().enumerate() {
        for other in TAKEN_FOR.iter().filter(|s| s.contains(c)).flat_map(|s| s.chars()).filter(|&o| o != c) {
            out.push(with(i, 1, other.encode_utf8(&mut [0; 4])));
        }
        out.extend(TWO.iter().filter(|(one, _)| one.contains(c)).map(|(_, two)| with(i, 1, two)));
        if i > 0 && c != ' ' && all[i - 1] != ' ' {
            out.push(with(i, 0, " "));
        }
        if c.is_ascii_punctuation() || (all.len() > 3 && (i == 0 || i + 1 == all.len())) {
            out.push(with(i, 1, ""));
        }
        if points && c.is_alphabetic() && all.get(i + 1).is_none_or(|n| *n == ' ') {
            out.push(with(i + 1, 0, "."));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

impl Document {
    /// The lines of text among this stitch file's runs, which `trace` read
    /// as shapes: what `readers` read among them, in the font here that's
    /// most like it. Slow the first time, when the fonts are read.
    pub fn trace_text(&self, trace: &StitchTrace, readers: TextReaders<'_>) -> Vec<TracedText> {
        self.trace_text_in(trace, readers, |_| true)
    }

    /// The same, in the fonts of the families `among`.
    pub(super) fn trace_text_in(
        &self,
        trace: &StitchTrace,
        readers: TextReaders<'_>,
        among: impl Fn(&str) -> bool,
    ) -> Vec<TracedText> {
        let lines = self.read_lines(trace, readers);
        if lines.is_empty() {
            return Vec::new();
        }
        let Ok(blank) = self.drawn(Vec::new()) else {
            return Vec::new();
        };
        let faces: Vec<Face> = faces().iter().filter(|f| among(&f.family)).cloned().collect();
        let mut lines: Vec<(Lettered, Line)> = lines
            .into_iter()
            .filter_map(|(block, line)| Some((self.letters_of(trace, block, &line)?, line)))
            .collect();
        // The same letters can be read as more than one line: the longest
        // of them, and of those the one they stand straightest along.
        lines.sort_by(|(a, l), (b, m)| {
            b.parts.len().cmp(&a.parts.len()).then(l.area.height().total_cmp(&m.area.height()))
        });
        let mut found: Vec<TracedText> = Vec::new();
        let mut tried: Vec<(&Lettered, (Option<bool>, &str))> = Vec::new();
        for (letters, line) in &lines {
            // (Read as straight, and as over and along the bottom of
            // something: whichever its letters fit better. The first of
            // each, for each thing it's read as.)
            let way = (line.frame.bent(), line.guesses[0].as_str());
            let before = tried.iter().any(|(t, w)| if t.parts == letters.parts { *w == way } else { t.shares(letters) });
            if before {
                continue;
            }
            tried.push((letters, way));
            let set = crate::design::caught(|| self.set_line(letters, line, &blank, &faces)).ok().flatten();
            // (A picture can look like a word or two of a few letters.)
            let Some(t) = set.filter(|t| t.alike > if count(&t.spec.text) < 4 { 1.2 * LIKE } else { 0.7 * LIKE }) else {
                continue;
            };
            match found.iter_mut().find(|f| f.parts == t.parts) {
                Some(f) if t.alike > f.alike => *f = t,
                Some(_) => {}
                None => found.push(t),
            }
        }
        found.sort_by_key(|t| t.parts[0]);
        found
    }

    /// Runs one after another in the same thread.
    fn blocks(&self) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = Vec::new();
        for i in 0..self.shapes.len() {
            match out.last_mut() {
                Some(b) if self.goes_on(i - 1, i) => b.end = i + 1,
                _ => out.push(i..i + 1),
            }
        }
        out
    }

    /// Every line `readers` read, and the runs it's among.
    fn read_lines(&self, trace: &StitchTrace, readers: TextReaders<'_>) -> Vec<(Range<usize>, Line)> {
        // Text goes round the middle of a badge: of a circle in it, or
        // of all of it.
        let all = svg::shapes_bounds(&self.shapes);
        let mut middles = vec![all.center()];
        for s in &trace.doc.shapes {
            let b = svg::shapes_bounds(std::slice::from_ref(s));
            if s.id.contains("Circle") && b.width() > 150.0 {
                middles.push(b.center());
            }
        }
        let mut out = Vec::new();
        for block in self.blocks() {
            let runs: Vec<&[P]> = block.clone().filter_map(|i| self.run_points(i)).collect();
            if runs.iter().map(|r| r.len()).sum::<usize>() < 30 {
                continue;
            }
            let look = |frame: Frame, runs: &[&[P]]| -> Vec<Line> {
                let mut out = Vec::new();
                if let Some(read) = readers.picture
                    && let Some(drawn) = Drawn::of(runs, frame, 2400.0)
                {
                    let seen = read(&drawn.picture).into_iter().filter(|s| s.sure >= SEEN);
                    out.extend(seen.filter_map(|s| drawn.line(s)));
                }
                if let Some(read) = readers.stitches {
                    out.extend(sewn::lines(runs, frame, read));
                }
                out
            };
            let straight = look(Frame::Line { at: P::default(), along: P::new(1.0, 0.0) }, &runs);
            // And round what it bends round itself, on its own.
            let own = straight.iter().filter_map(|l| bend(&runs, l)).chain(round_letters(&runs));
            let mut round: Vec<P> = Vec::new();
            for m in own.chain(middles.iter().copied()) {
                if round.len() < 4 && round.iter().all(|r| r.dist(m) > 10.0) {
                    round.push(m);
                }
            }
            out.extend(straight.into_iter().map(|l| (block.clone(), l)));
            for center in round {
                // (What goes round it, not what's in it.)
                let far = runs.iter().flat_map(|r| r.iter()).map(|p| p.dist(center)).fold(0.0, f64::max);
                let round: Vec<&[P]> = runs
                    .iter()
                    .copied()
                    .filter(|r| {
                        let (near, reach) = r
                            .iter()
                            .map(|p| p.dist(center))
                            .fold((f64::MAX, 0.0f64), |(a, b), d| (a.min(d), b.max(d)));
                        near > 0.3 * far && reach - near < 0.5 * far
                    })
                    .collect();
                if far < 50.0 || round.is_empty() {
                    continue;
                }
                for over in [true, false] {
                    let mid = if over { -FRAC_PI_2 } else { FRAC_PI_2 };
                    let seen = look(Frame::Arc { center, r: far * 0.85, mid, over }, &round);
                    out.extend(seen.into_iter().map(|l| (block.clone(), l)));
                }
            }
        }
        out
    }

    /// The runs of `block` that are `line`'s letters, if they're nothing
    /// else's.
    fn letters_of(&self, trace: &StitchTrace, block: Range<usize>, line: &Line) -> Option<Lettered> {
        let room = 0.25 * line.area.height();
        let within = |p: P, by: f64| {
            let (q, a) = (line.frame.to(p), &line.area);
            q.x > a.min.x - by && q.x < a.max.x + by && q.y > a.min.y - by && q.y < a.max.y + by
        };
        let (mut runs, mut parts) = (Vec::new(), Vec::new());
        let (mut theirs, mut others) = (0.0, 0.0);
        for k in 0..trace.runs.len() {
            if trace.runs[k].objects.is_empty() || !block.contains(&trace.runs[k].run) {
                continue;
            }
            let of: Vec<usize> = trace.runs_in(k).collect();
            let pts: Vec<&[P]> = of.iter().filter_map(|&i| self.run_points(i)).collect();
            let n = pts.iter().map(|r| r.len()).sum::<usize>();
            let inside = pts.iter().flat_map(|r| r.iter()).filter(|&&p| within(p, room)).count();
            let sewn: f64 = stitches(&pts)
                .filter(|(a, b)| within(a.lerp(*b, 0.5), -0.1 * line.area.height()))
                .map(|(a, b)| a.dist(b))
                .sum();
            if inside * 100 >= n * 96 {
                theirs += sewn;
                runs.extend(of);
                parts.push(k);
            } else {
                others += sewn;
            }
        }
        (others < 0.1 * theirs).then(|| Lettered { runs, parts, others: others / theirs })
    }

    /// `line` set as text in the font most like it.
    fn set_line(
        &self,
        Lettered { runs, parts, others }: &Lettered,
        line: &Line,
        blank: &Document,
        faces: &[Face],
    ) -> Option<TracedText> {
        let last = *runs.last()?;
        let sewn: Vec<&[P]> = runs.iter().filter_map(|&i| self.run_points(i)).collect();
        let best_of = |f: &[(Face, String, f64)]| f.first().map_or(0.0, |f| f.2);
        let mut letters = Letters::of(sewn.clone(), line.frame)?;
        // (Letters missing at either end: they're part of something else.)
        if letters.area.width() < 0.8 * line.area.width() {
            return None;
        }
        let mut fonts = finalists(&letters, &line.guesses, faces, 40);
        // Seen to climb or bend a little more or less than it does, no
        // font's letters fit it well: the way that these fit best.
        let some: Vec<Face> = fonts.iter().map(|f| f.0.clone()).collect();
        // (Again if it's bent: then how much.)
        for _ in 0..3 {
            let best = letters
                .frame
                .others(letters.area.width())
                .into_iter()
                .filter_map(|f| {
                    let l = Letters::of(sewn.clone(), f)?;
                    let score = best_of(&finalists(&l, &line.guesses, &some, 1));
                    Some((l, score))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let now = best_of(&fonts);
            let Some((l, _)) = best.filter(|(l, score)| {
                // (Anything fits a little better bent, the right way or not.)
                let bent = matches!((l.frame, letters.frame), (Frame::Arc { .. }, Frame::Line { .. }));
                *score > now + if bent { 0.04 } else { 0.0 }
            }) else {
                break;
            };
            fonts = finalists(&l, &line.guesses, faces, 40);
            letters = l;
        }
        fonts.truncate(FINALISTS);
        let spec = TextSpec { color: self.shapes[last].color, kind: Kind::Satin, ..Default::default() };
        let mut tried: Vec<Fit> = Vec::new();
        for (face, text, _) in fonts {
            let spec = TextSpec { text, font: face.family, bold: face.bold, italic: face.italic, ..spec.clone() };
            if let Some(font) = &face.bx {
                // (The size it was digitized at is the likeliest.)
                let own = Way { size: Some(font.cap * bx::UNIT_MM), ..Way::default() };
                let set = [own, Way::default()].map(|way| fit(blank, spec.clone(), &letters, way));
                tried.extend(match set {
                    [Some(a), Some(b)] if b.alike > a.alike + 0.02 => Some(b),
                    [a, b] => a.or(b),
                });
                continue;
            }
            let as_is = Way { pull: PULL, ..Way::default() };
            let set = fit(blank, spec.clone(), &letters, as_is);
            let squeezed = matches!(letters.frame, Frame::Line { .. })
                .then(|| fit(blank, spec, &letters, Way { squeeze: true, ..as_is }))
                .flatten()
                .filter(|f| (f.spec.h_scale - 100.0).abs() >= 4.0);
            tried.extend(match (set, squeezed) {
                (Some(a), Some(b)) if b.alike > a.alike + 0.02 => Some(b),
                (a, b) => a.or(b),
            });
        }
        // (In a font of capitals alone they're the same whatever they're
        // written as: as they were read. And a font is often here under
        // more names than one: the plainest.)
        let rank = |f: &Fit| {
            f.alike - if f.spec.text == line.guesses[0] { 0.0 } else { 0.01 } - 0.001 * f.spec.font.len().min(20) as f64
        };
        let mut best = tried.into_iter().max_by(|a, b| rank(a).total_cmp(&rank(b)))?;
        let stitched = bx::is_stitch_font(&best.spec.font);
        for pull in [0.0, 1.0, 3.0, 4.0].into_iter().filter(|_| !stitched) {
            let other = fit(blank, best.spec.clone(), &letters, Way { pull, ..best.way });
            if let Some(f) = other.filter(|f| f.alike > best.alike) {
                best = f;
            }
        }
        // A letter taken for another: the font's own says which it is.
        // (One is so much of the word.)
        let letter = 0.15 / count(&best.spec.text).max(1) as f64;
        // (A BX font's own stitches are hardly like another's at all.)
        let known = if stitched { 0.7 * KNOWN } else { KNOWN };
        for _ in 0..if best.alike > known { 3 } else { 0 } {
            let better = misread(&best.spec.text, stitched || best.alike > 0.75)
                .into_iter()
                .filter_map(|text| {
                    fit(blank, TextSpec { text, ..best.spec.clone() }, &letters, best.way)
                })
                .fold(None::<Fit>, |b, f| if b.as_ref().is_none_or(|b| f.alike > b.alike) { Some(f) } else { b });
            match better {
                Some(f) if f.alike > best.alike + letter => best = f,
                _ => break,
            }
        }
        let mut t = self.sew_line(best, runs, parts.clone(), blank)?;
        // (Half a letter's worth of something else among them: a letter that
        // was missed.)
        t.sure &= others * (count(&t.spec.text) as f64) < 0.4;
        Some(t)
    }

    /// The text that fits, stitched as the file's letters are.
    fn sew_line(&self, fit: Fit, runs: &[usize], parts: Vec<usize>, blank: &Document) -> Option<TracedText> {
        let last = *runs.last()?;
        let sewn: Vec<&[P]> = runs.iter().filter_map(|&i| self.run_points(i)).collect();
        let columns = satin_columns(&sewn);
        let pts = sewn.concat();
        let mut spec = fit.spec;
        // (A BX font's letters are sewn as they are.)
        let stitched = bx::is_stitch_font(&spec.font);
        let given = if stitched {
            Params::default()
        } else if swings(&pts) {
            Params { spacing: spacing(&columns, Column::spacing), ..Default::default() }
        } else {
            let area = fit.alike.max(0.1) * bounds_area(&sewn);
            fill_settings(&pts, polyline_length(&pts), area)?
        };
        spec.kind = given.kind.unwrap_or(Kind::Satin);
        let mut doc = blank.clone();
        let place = affine_mul(affine_mul([0.1, 0.0, 0.0, 0.1, 0.0, 0.0], fit.place), [10.0, 0.0, 0.0, 10.0, 0.0, 0.0]);
        let i = doc.add_lettering_as_set(&spec, place).ok()?;
        let own = &self.shapes[last].params;
        let p = &mut doc.shapes[i].params;
        *p = Params {
            kind: Some(spec.kind),
            pull: (!stitched).then_some(fit.way.pull / 10.0),
            keep: Some(true),
            trim: own.trim,
            stop: own.stop,
            hide: own.hide,
            lock: own.lock,
            ..given
        };
        doc.sync().ok()?;
        let apart = |d: &Document| {
            let plan = crate::design::caught(|| d.plan()).ok()?;
            Some(Apart::of(&sewn, &runs_of(&plan)))
        };
        let apart = apart(&doc)?;
        // (Its thread, for when it's copied into the design.)
        doc.xml = doc.xml.replacen("<text ", &format!("<text{} ", self.thread_attrs(last)), 1);
        let letters = count(&spec.text);
        // (Sewn as it was, stitch for stitch, or as a BX font sews it. Else
        // as near as another program's satins come.)
        let same = apart.difference <= 0.03 && apart.bare <= 0.02;
        let near = apart.difference <= 0.2 && apart.bare <= 0.1 && apart.turned <= 0.15 && apart.breaks <= 3 * letters;
        // (Two or three letters can look like something that isn't any.)
        let alike = fit.alike >= SURE + 0.3 / (letters * letters).max(1) as f64;
        let sure = letters > 1 && !only_bars(&spec.text) && ((same && fit.alike >= 0.9 * SURE) || (alike && near && !stitched));
        Some(TracedText { parts, spec, doc, alike: fit.alike, apart, sure })
    }
}

/// Every letter of `text` is one bar, so any few lines side by side in a
/// drawing look like it, and sew like it too.
fn only_bars(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || "Il1iıíìîïÍÌÎÏİ!.:;'’-".contains(c))
}

/// How many letters `text` has.
fn count(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

fn bounds_area(runs: &[&[P]]) -> f64 {
    cells(runs.iter().copied()).len() as f64 * CELL * CELL
}

/// The fonts whose letters are most like `letters`, each with what it says.
fn finalists(letters: &Letters, guesses: &[String], faces: &[Face], most: usize) -> Vec<(Face, String, f64)> {
    let mut texts: Vec<String> = guesses.iter().take(3).cloned().collect();
    let first = &guesses[0];
    let title = first
        .split(' ')
        .map(|w| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1).flat_map(char::to_lowercase)).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ");
    for t in [first.to_uppercase(), title, first.to_lowercase()] {
        if !texts.contains(&t) {
            texts.push(t);
        }
    }
    let (target, aspect) = letters.small(40, true);
    let sewn = letters.small(40, false);
    let round = match letters.frame {
        Frame::Line { .. } => None,
        Frame::Arc { r, over, .. } => Some(r / letters.area.height() * if over { 1.0 } else { -1.0 }),
    };
    let db = svg::fontdb();
    let each = |glyphs: &dyn Fn(&[char]) -> Option<Glyphs>, target: &Mask, aspect: f64| -> Vec<(f64, usize)> {
        texts
            .iter()
            .enumerate()
            .filter_map(|(t, text)| {
                let mut all: Vec<char> = text.chars().collect();
                all.sort_unstable();
                all.dedup();
                glyphs(&all)?.score(text, target, aspect, round).map(|s| (s, t))
            })
            .collect()
    };
    let one = |face: &Face| -> Vec<(f64, usize)> {
        if let Some(font) = &face.bx {
            return each(&|all| Glyphs::of_bx(font, all), &sewn.0, sewn.1);
        }
        db.with_face_data(face.id, |data, index| {
            let mut parsed = ttf_parser::Face::parse(data, index).ok()?;
            // (As it's set: see `cap_ratio`'s probe and what usvg does.)
            parsed.set_variation(WEIGHT, if face.bold { 700.0 } else { 400.0 });
            Some(each(&|all| Glyphs::of(&parsed, all), &target, aspect))
        })
        .flatten()
        .unwrap_or_default()
    };
    // (Half the cores: the window is drawing on another.)
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 8);
    let mut scores: Vec<(f64, usize, usize)> = std::thread::scope(|s| {
        let each: Vec<_> = faces
            .chunks(faces.len().div_ceil(threads).max(1))
            .enumerate()
            .map(|(c, some)| {
                let one = &one;
                let from = c * faces.len().div_ceil(threads).max(1);
                s.spawn(move || {
                    some.iter()
                        .enumerate()
                        .flat_map(|(i, f)| one(f).into_iter().map(move |(s, t)| (s, from + i, t)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        each.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    scores.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    // (Each font as the two ways of writing it that come closest.)
    let mut times: HashMap<usize, usize> = HashMap::new();
    scores.retain(|s| {
        let n = times.entry(s.1).or_default();
        *n += 1;
        *n <= 2
    });
    scores.truncate(most);
    scores.into_iter().map(|(s, f, t)| (faces[f].clone(), texts[t].clone(), s)).collect()
}
