//! A fill sewn in sections, put together as the one shape it is.
//!
//! A machine can't always sew a fill in one go: a hole, or another shape
//! over it, cuts its rows, so it sews to there, jumps, and sews the rest.
//! Each section is a run of its own in the file.
use super::*;
use std::ops::Range;

/// Rows this far apart in angle (degrees) are one fill's: a section's are
/// measured from what may be only a few of them.
const SAME_WAY: f64 = 4.0;
/// Rows this many times as close together are another fill's.
const DENSER: f64 = 1.6;
/// Sections lie side by side for at least this much of the shorter one's
/// rows. Two shapes that only touch are two shapes.
const ALONGSIDE: f64 = 0.5;
/// A gap this wide between them on the whole, half a thread, is one left to
/// be seen: a finger beside a hand, not one shape.
const GAP: f64 = 2.0;
/// Under this much of a section on another, they're side by side; over it,
/// one is sewn on top.
const ON_TOP: f64 = 0.5;
/// The most ways of putting a row of sections together that are tried.
const MOST_TRIES: usize = 12;

/// What may be part of a fill: rows of stitches lying one way.
struct Section {
    /// The file's runs it was read from.
    runs: Range<usize>,
    /// How many objects it was read as.
    objects: usize,
    /// The way its rows lie, radians.
    angle: f64,
    /// How far apart they are, mm, where it was read as a fill.
    spacing: Option<f64>,
    /// Where they are.
    rows: HashSet<(i32, i32)>,
}

impl Section {
    fn of(file: &Document, runs: Range<usize>, objects: &[Object]) -> Option<Self> {
        // (What was read as satin or a line is that. What was kept as sewn
        // can be a section that made no sense without the rest.)
        if !objects.iter().all(|o| matches!(o.params.kind, Some(Kind::Fill | Kind::Manual))) {
            return None;
        }
        let sewn = file.sewn(runs.clone());
        let pts = sewn.concat();
        if !traceable(&sewn) || swings(&pts) {
            return None;
        }
        let (angle, _) = axis(&pts).filter(|a| a.1 >= 0.5 * polyline_length(&pts))?;
        let angle = angle.to_radians().rem_euclid(std::f64::consts::PI);
        // (Not the underlay across them.)
        let rows = cells(sewn).into_iter().filter(|&(_, a)| !turned(a, angle, TURNED)).map(|c| c.0).collect();
        let spacing = objects.iter().find_map(|o| o.params.spacing);
        Some(Self { runs, objects: objects.len(), angle, spacing, rows })
    }

    /// How far along the rows the two lie side by side.
    fn beside(&self, other: &Section) -> f64 {
        let (few, many) = if self.rows.len() < other.rows.len() { (self, other) } else { (other, self) };
        let next = few.rows.iter().filter(|&&(x, y)| {
            (-1..=1).any(|dx| (-1..=1).any(|dy| many.rows.contains(&(x + dx, y + dy))))
        });
        self.along(next)
    }

    /// How long `cells` are, the way the rows lie.
    fn along<'a>(&self, cells: impl Iterator<Item = &'a (i32, i32)>) -> f64 {
        let (sin, cos) = self.angle.sin_cos();
        let steps: HashSet<i32> = cells.map(|&(x, y)| (x as f64 * cos + y as f64 * sin).round() as i32).collect();
        steps.len() as f64 * CELL
    }

    /// Whether `other`'s rows go on from this one's: they lie the same way,
    /// as close together, with nothing between.
    fn goes_with(&self, other: &Section) -> bool {
        let as_close = match (self.spacing, other.spacing) {
            (Some(a), Some(b)) => a.max(b) <= DENSER * a.min(b),
            _ => true,
        };
        let shorter = self.along(self.rows.iter()).min(self.along(other.rows.iter()));
        as_close
            && !turned(self.angle, other.angle, SAME_WAY.to_radians())
            && self.beside(other) >= ALONGSIDE * shorter
    }
}

/// Whether each of `some` goes on from one before it.
fn together(some: &[Section]) -> bool {
    (1..some.len()).all(|k| some[..k].iter().any(|s| s.goes_with(&some[k])))
}

fn area(rings: &[Polyline]) -> f64 {
    boolean::parts(rings, EvenOdd).iter().map(|p| piece_area(p)).sum()
}

fn without(rings: &[Polyline], those: &[Polyline]) -> Vec<Polyline> {
    boolean::difference(rings, EvenOdd, those)
}

impl Document {
    /// The needle points of `runs`.
    fn sewn(&self, runs: Range<usize>) -> Vec<&[P]> {
        runs.filter_map(|i| self.run_points(i)).collect()
    }

    /// Put the sections of a fill together, where that's what runs in a row
    /// were `read` as, and it sews as they do.
    pub(super) fn join_sections(&self, read: &mut [Read]) {
        let mut parts: Vec<Option<Section>> = Vec::new();
        let mut from = 0;
        for (i, (objects, ..)) in read.iter().enumerate() {
            if !objects.is_empty() {
                parts.push(Section::of(self, from..i + 1, objects));
                from = i + 1;
            }
        }
        let mut row: Vec<Section> = Vec::new();
        // (And nothing after the last, to finish with.)
        for part in parts.into_iter().chain([None]) {
            let goes_on = |s: &Section| {
                row.last().is_some_and(|l| self.goes_on(l.runs.end - 1, s.runs.end - 1))
                    && row.iter().any(|r| r.goes_with(s))
            };
            if !part.as_ref().is_some_and(goes_on) {
                let mut tries = MOST_TRIES;
                for (runs, objects) in self.joined(&std::mem::take(&mut row), &mut tries) {
                    let last = runs.end - 1;
                    read[runs].fill_with(Default::default);
                    read[last].0 = objects;
                }
            }
            row.extend(part);
        }
    }

    /// The most of `row` that can be put together, then the most of what's
    /// left on either side.
    fn joined(&self, row: &[Section], tries: &mut usize) -> Vec<(Range<usize>, Vec<Object>)> {
        for n in (2..=row.len()).rev() {
            for (k, some) in row.windows(n).enumerate() {
                if *tries == 0 {
                    return Vec::new();
                }
                if !together(some) {
                    continue;
                }
                *tries -= 1;
                if let Some(objects) = self.as_one(some) {
                    let mut out = self.joined(&row[..k], tries);
                    out.push((some[0].runs.start..some[n - 1].runs.end, objects));
                    out.extend(self.joined(&row[k + n..], tries));
                    return out;
                }
            }
        }
        Vec::new()
    }

    /// `some` as one fill, if it's fewer objects that sew as the file does.
    fn as_one(&self, some: &[Section]) -> Option<Vec<Object>> {
        let runs = some.first()?.runs.start..some.last()?.runs.end;
        let last = runs.end - 1;
        let sewn = self.sewn(runs);
        let objects = super::read(|| read_as(&sewn, Reading::Fill))?;
        if objects.len() >= some.iter().map(|s| s.objects).sum() {
            return None;
        }
        if are_apart(some, &self.outlines_of(some), &sewn.concat()) {
            return None;
        }
        let t = self.try_over(last, objects, &sewn, &self.sewn_after(last))?;
        (t.close() && !t.apart.shows()).then_some(t.objects)
    }

    /// Where each of `some` is. (Too few rows have no outline.)
    fn outlines_of(&self, some: &[Section]) -> Vec<Vec<Polyline>> {
        some.iter().map(|s| outlines(&self.sewn(s.runs.clone()).concat())).collect()
    }

    /// Where the file goes on to sew after run `last`, in the same thread.
    pub(super) fn sewn_after(&self, last: usize) -> HashMap<(i32, i32), f64> {
        let next = (last + 1..self.shapes.len()).take_while(|&i| self.goes_on(i - 1, i));
        cells(next.filter_map(|i| self.run_points(i)))
    }
}

/// Whether `some`, with outlines `each`, are shapes of their own: one lies on
/// another, or there's a gap between them that all their stitches `pts` as
/// one shape would close.
fn are_apart(some: &[Section], each: &[Vec<Polyline>], pts: &[P]) -> bool {
    let on_top = |a: &[Polyline], b: &[Polyline]| {
        let (big, small) = if area(a) < area(b) { (b, a) } else { (a, b) };
        !small.is_empty() && area(&without(small, big)) < (1.0 - ON_TOP) * area(small)
    };
    if (1..each.len()).any(|k| each[..k].iter().any(|e| on_top(e, &each[k]))) {
        return true;
    }
    let mut gap = outlines(pts);
    // What's under a row's thread is no gap, however few rows there are.
    let row = (2.0 * area(&gap) / axis(pts).map_or(f64::INFINITY, |a| a.1)).min(9.0);
    let under = boolean::offset(&boolean::brush_area(pts, row), EvenOdd, -row / 2.0 - 0.15);
    for e in each.iter().chain([&under]) {
        gap = without(&gap, e);
    }
    // (An outline is never quite where another reading has it.)
    gap = boolean::offset(&boolean::offset(&gap, EvenOdd, -0.5), EvenOdd, 0.5);
    let beside: f64 = (1..some.len()).flat_map(|k| some[..k].iter().map(move |s| s.beside(&some[k]))).sum();
    area(&gap) > GAP * beside
}
