//! A fill sewn in sections, put together as the one shape it is.
//!
//! A machine can't always sew a fill in one go: a hole, or another shape
//! over it, cuts its rows, so it sews to there, jumps, and sews the rest.
//! Each section is a run of its own in the file, or a shape in a run that
//! goes on to sew another: the last of a head, then the body. An underlay
//! sewn as a run of its own goes with the shape over it. And a shape can be
//! sewn in strips, each turned a little from the one before to catch the
//! light: foil, say.
use super::*;
use std::f64::consts::{FRAC_PI_2, PI};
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
/// A line of another thread along this much of where they meet is drawn
/// between two shapes.
const DRAWN: f64 = 0.75;
/// Rows that turn this far (degrees) in the middle of a run are another
/// fill's from there on.
const TURNS: f64 = 8.0;
/// Rows of one fill lie this close (degrees) to the way they lie on the whole.
const STRAIGHT: f64 = 3.0;
/// And this much more of the run has to lie straight, taken as two.
const STRAIGHTER: f64 = 0.1;
/// Less than this much of a run is a step in it, not a fill of its own.
const LEAST: f64 = 0.1;
/// An underlay can stick out from under its shape by this much of itself.
const PEEPS_OUT: f64 = 0.2;
/// Strips of one shape turn no more than this (degrees) from one to the
/// next. Two shapes in one thread, sewn to be told apart, turn further:
/// foil's 15, and 33 or more where a person would say there are two.
const FANS: f64 = 20.0;
/// And there are at least this many. Two could be two shapes.
const STRIPS: usize = 3;
/// The most ways of putting a row of sections together that are tried.
const MOST_TRIES: usize = 12;

/// What may be part of a fill: rows of stitches lying one way.
struct Section {
    /// The file's runs it was read from.
    runs: Range<usize>,
    /// It's only one of the shapes in them.
    piece: bool,
    /// Its needle points.
    sewn: Vec<Vec<P>>,
    /// What it was read as.
    objects: Vec<Object>,
    /// The way its rows lie, radians.
    angle: f64,
    /// How far apart they are, mm, where it was read as a fill.
    spacing: Option<f64>,
    /// Where they are. (Nowhere: this is something else.)
    rows: HashSet<(i32, i32)>,
}

/// The shapes in runs of the file (from, to), where they sew more than one:
/// the stitches of each, in the order they're sewn.
type Shapes = HashMap<(usize, usize), Vec<Vec<Vec<P>>>>;

impl Section {
    /// One of the shapes in `runs`, before it's read.
    fn unread(runs: Range<usize>, sewn: Vec<Vec<P>>) -> Self {
        let (angle, rows) = rows(&sewn).unwrap_or_default();
        Self { runs, piece: true, sewn, objects: Vec::new(), angle, spacing: None, rows }
    }

    fn of(runs: Range<usize>, sewn: Vec<Vec<P>>, objects: &[Object]) -> Option<Self> {
        // (What was read as satin or a line is that. What was kept as sewn
        // can be a section that made no sense without the rest.)
        if !objects.iter().all(|o| matches!(o.params.kind, Some(Kind::Fill | Kind::Manual))) {
            return None;
        }
        let (angle, rows) = rows(&sewn)?;
        let spacing = objects.iter().find_map(|o| o.params.spacing);
        Some(Self { runs, piece: false, sewn, objects: objects.to_vec(), angle, spacing, rows })
    }

    /// How far along the rows the two lie side by side.
    fn beside(&self, other: &Section) -> f64 {
        self.along(self.meets(other))
    }

    /// Where the smaller of the two is next to the other.
    fn meets<'a>(&'a self, other: &'a Section) -> impl Iterator<Item = &'a (i32, i32)> {
        let (few, many) = if self.rows.len() < other.rows.len() { (self, other) } else { (other, self) };
        few.rows.iter().filter(|&&(x, y)| {
            (-1..=1).any(|dx| (-1..=1).any(|dy| many.rows.contains(&(x + dx, y + dy))))
        })
    }

    /// How long `cells` are, the way the rows lie.
    fn along<'a>(&self, cells: impl Iterator<Item = &'a (i32, i32)>) -> f64 {
        let (sin, cos) = self.angle.sin_cos();
        let steps: HashSet<i32> = cells.map(|&(x, y)| (x as f64 * cos + y as f64 * sin).round() as i32).collect();
        steps.len() as f64 * CELL
    }

    /// Whether `other`'s rows go on from this one's: they lie the same way,
    /// or `fanned` a little from it, as close together, with nothing between.
    fn goes_with(&self, other: &Section, fanned: bool) -> bool {
        let turn = if fanned { FANS } else { SAME_WAY };
        if self.rows.is_empty() || other.rows.is_empty() || turned(self.angle, other.angle, turn.to_radians()) {
            return false;
        }
        let as_close = match (self.spacing, other.spacing) {
            (Some(a), Some(b)) => a.max(b) <= DENSER * a.min(b),
            _ => true,
        };
        let shorter = self.along(self.rows.iter()).min(self.along(other.rows.iter()));
        as_close && self.beside(other) >= ALONGSIDE * shorter
    }
}

/// The way most of `sewn` lies, if it's rows (radians), and where they are.
fn rows(sewn: &[Vec<P>]) -> Option<(f64, HashSet<(i32, i32)>)> {
    let pts = sewn.concat();
    if !traceable(&slices(sewn)) || swings(&pts) {
        return None;
    }
    let (angle, _) = axis(&pts).filter(|a| a.1 >= 0.5 * polyline_length(&pts))?;
    let angle = angle.to_radians().rem_euclid(PI);
    // (Not the underlay across them.)
    let on = cells(slices(sewn)).into_iter().filter(|&(_, a)| !turned(a, angle, TURNED)).map(|c| c.0);
    Some((angle, on.collect()))
}

fn slices(sewn: &[Vec<P>]) -> Vec<&[P]> {
    sewn.iter().map(Vec::as_slice).collect()
}

/// The stitches of `sewn` that are in `part`. (By their middles: their ends
/// are on its edge.)
fn sewn_in(part: &[Polyline], sewn: &[Vec<P>]) -> Vec<Vec<P>> {
    let mut out = Vec::<Vec<P>>::new();
    for run in sewn {
        let mut on = false;
        for w in run.windows(2) {
            let is = crate::geom::point_inside(part, EvenOdd, w[0].lerp(w[1], 0.5));
            match out.last_mut().filter(|_| on) {
                Some(o) if is => o.push(w[1]),
                _ if is => out.push(w.to_vec()),
                _ => {}
            }
            on = is;
        }
    }
    out
}

/// `sewn`, taken apart by which of `parts` it's in, in the order they're
/// sewn. (The way from one to the next is with the one it leaves.)
fn shared_out(parts: &[Vec<Polyline>], sewn: Vec<Vec<P>>) -> Vec<Vec<Vec<P>>> {
    if parts.len() < 2 {
        return vec![sewn];
    }
    let mut out: Vec<(usize, Vec<Vec<P>>)> = Vec::new();
    let (mut now, mut way) = (None, Vec::<Vec<P>>::new());
    for run in &sewn {
        let mut on = None;
        for w in run.windows(2) {
            let middle = w[0].lerp(w[1], 0.5);
            let is = |k: &usize| crate::geom::point_inside(&parts[*k], EvenOdd, middle);
            now = now.filter(is).or_else(|| (0..parts.len()).find(is)).or(now);
            let own = match now {
                Some(k) => {
                    let at = out.iter().position(|o| o.0 == k).unwrap_or_else(|| {
                        out.push((k, std::mem::take(&mut way)));
                        out.len() - 1
                    });
                    &mut out[at].1
                }
                None => &mut way,
            };
            match own.last_mut().filter(|_| on == Some(now)) {
                Some(o) => o.push(w[1]),
                None => own.push(w.to_vec()),
            }
            on = Some(now);
        }
    }
    out.into_iter().map(|o| o.1).collect()
}

/// Where in a run its rows turn another way for good, if they do, with at
/// least this much sewn both before and after.
fn turns(pts: &[P], least: f64) -> Option<usize> {
    let straight = |way: f64| {
        let mut sum = 0.0;
        let along = pts.windows(2).map(move |w| {
            let v = w[1] - w[0];
            if !turned(v.y.atan2(v.x), way.to_radians(), STRAIGHT.to_radians()) {
                sum += v.len();
            }
            sum
        });
        [0.0].into_iter().chain(along).collect::<Vec<f64>>()
    };
    let length = polyline_length(pts);
    if length < 2.0 * least {
        return None;
    }
    let one = *straight(axis(pts)?.0).last()?;
    let mut best = (one + STRAIGHTER * length, None);
    let (mut sewn, mut next) = (0.0, 0.1);
    for k in 1..pts.len() - 1 {
        sewn += pts[k - 1].dist(pts[k]);
        if sewn < next * length || next > 0.9 {
            continue;
        }
        next += 0.05;
        let (Some((a, _)), Some((b, _))) = (axis(&pts[..=k]), axis(&pts[k..])) else { continue };
        if !turned(a.to_radians(), b.to_radians(), TURNS.to_radians()) {
            continue;
        }
        // (With the two ways known, exactly where.)
        let (before, after) = (straight(a), straight(b));
        let mut upto = 0.0;
        for at in 1..pts.len() - 1 {
            upto += pts[at - 1].dist(pts[at]);
            if upto < least || length - upto < least {
                continue;
            }
            let both = before[at] + after[pts.len() - 1] - after[at];
            if both > best.0 {
                best = (both, Some(at));
            }
        }
    }
    best.1
}

/// `sewn`, cut wherever its rows turn another way.
fn stretches(sewn: Vec<Vec<P>>, least: f64, out: &mut Vec<Vec<Vec<P>>>) {
    let pts = sewn.concat();
    let Some(mut at) = turns(&pts, least) else {
        out.push(sewn);
        return;
    };
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for run in sewn {
        if at == 0 {
            after.push(run);
        } else if at >= run.len() {
            at -= run.len();
            before.push(run);
        } else {
            after.push(run[at..].to_vec());
            before.push(run[..=at].to_vec());
            at = 0;
        }
    }
    stretches(before, least, out);
    stretches(after, least, out);
}

/// The fills `sewn` holds, one after another, each with the underlay that's
/// under it.
fn fills(sewn: &[Vec<P>]) -> Vec<Vec<Vec<P>>> {
    let mut all = Vec::new();
    stretches(sewn.to_vec(), LEAST * polyline_length(&sewn.concat()), &mut all);
    if all.len() < 2 {
        return all;
    }
    let each: Vec<Vec<Polyline>> = all.iter().map(|s| outlines(&s.concat())).collect();
    let length = |sewn: &[Vec<P>]| sewn.iter().map(|r| polyline_length(r)).sum::<f64>();
    // (By its stitches: its rows can be too far apart to have an outline.)
    let under = |k: usize, s: &[Vec<P>]| {
        let over: f64 = each[k + 1..].iter().map(|over| length(&sewn_in(over, s))).sum();
        over > ON_TOP * length(s)
    };
    let (mut out, mut hidden): (Vec<(usize, Vec<Vec<P>>)>, Vec<_>) = (Vec::new(), Vec::new());
    for (k, s) in all.into_iter().enumerate() {
        if under(k, &s) { hidden.push(s) } else { out.push((k, s)) }
    }
    for s in hidden {
        for (k, own) in &mut out {
            own.splice(0..0, sewn_in(&each[*k], &s));
        }
    }
    out.into_iter().map(|o| o.1).collect()
}

/// Each of the shapes `sewn` holds, in the order they're sewn, if there's
/// more than one. (Read together, their rows are measured as if they all lay
/// one way.)
fn shapes_in(sewn: &[Vec<P>]) -> Vec<Vec<Vec<P>>> {
    let mut out = Vec::new();
    if !traceable(&slices(sewn)) || swings(&sewn.concat()) {
        return out;
    }
    for fill in fills(sewn) {
        let pts = fill.concat();
        out.extend(shared_out(&pieces(&outlines(&pts), &pts), fill));
    }
    if !(2..=64).contains(&out.len()) {
        out.clear();
    }
    out
}

/// Whether each of `some` goes on from one before it.
fn together(some: &[Section], fanned: bool) -> bool {
    (1..some.len()).all(|k| some[..k].iter().any(|s| s.goes_with(&some[k], fanned)))
}

/// How many ways `some` lie.
fn ways(some: &[Section]) -> usize {
    let another = |k: &usize| some[..*k].iter().all(|s| turned(s.angle, some[*k].angle, SAME_WAY.to_radians()));
    (0..some.len()).filter(another).count()
}

/// The way that's nearest to all of the ways `some` lie (radians), if none
/// lies so far from it that anyone would see.
fn middle_way(some: &[Section]) -> Option<f64> {
    let first = some.first()?.angle;
    let from = |s: &Section| (s.angle - first + FRAC_PI_2).rem_euclid(PI) - FRAC_PI_2;
    let (lo, hi) = some.iter().map(from).fold((0.0_f64, 0.0_f64), |(lo, hi), a| (lo.min(a), hi.max(a)));
    (hi - lo <= 2.0 * SEEN_TURNED).then_some(first + (lo + hi) / 2.0)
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
        self.join_underlays(read);
        // (Whole runs first: one can be both sides of what another is the
        // middle of. Strips last: they're a guess at what looks like one.)
        let mut shapes = HashMap::new();
        for (by_piece, fanned) in [(false, false), (true, false), (true, true)] {
            let sections = self.sections(read, by_piece.then_some(&mut shapes), fanned);
            if by_piece && !fanned && !sections.iter().any(|s| s.piece) {
                continue;
            }
            let mut found = Vec::new();
            let mut row = 0..0;
            for (k, s) in sections.iter().enumerate() {
                let goes_on = sections[row.clone()].last().is_some_and(|l| {
                    l.runs == s.runs
                        || l.runs.end == s.runs.start && self.goes_on(l.runs.end - 1, s.runs.end - 1)
                });
                if !goes_on || !sections[row.clone()].iter().any(|r| r.goes_with(s, fanned)) {
                    let row = std::mem::replace(&mut row, k..k);
                    self.joined(&sections, row, fanned, &mut MOST_TRIES.clone(), &mut found);
                }
                row.end = k + 1;
            }
            self.joined(&sections, row, fanned, &mut MOST_TRIES.clone(), &mut found);
            self.put(read, &sections, fanned, found);
        }
    }

    /// What may be sections in what the runs were `read` as, in the order
    /// they're sewn. With `shapes`, the ones found so far in each, runs that
    /// sew more than one are taken in pieces where one of those may go with
    /// what's sewn before or after.
    fn sections(&self, read: &[Read], mut shapes: Option<&mut Shapes>, fanned: bool) -> Vec<Section> {
        struct Own<'a> {
            runs: Range<usize>,
            sewn: Vec<Vec<P>>,
            objects: &'a [Object],
            /// What's sewn in one go with it has the same.
            row: usize,
            each: Vec<Section>,
        }
        let mut all: Vec<Own> = Vec::new();
        let (mut from, mut row) = (0, 0);
        for (i, (objects, ..)) in read.iter().enumerate() {
            if objects.is_empty() {
                continue;
            }
            let runs = std::mem::replace(&mut from, i + 1)..i + 1;
            let before = runs.start > 0 && self.goes_on(runs.start - 1, runs.start);
            let after = i + 1 < read.len() && self.goes_on(i, i + 1);
            row += usize::from(!before);
            if !before && !after {
                continue;
            }
            let sewn: Vec<Vec<P>> = self.sewn(runs.clone()).into_iter().map(<[P]>::to_vec).collect();
            let area = objects.iter().all(|o| matches!(o.params.kind, Some(Kind::Fill | Kind::Manual)));
            let mut each = Vec::new();
            if let Some(shapes) = shapes.as_deref_mut().filter(|_| area) {
                let found = shapes
                    .entry((runs.start, runs.end))
                    .or_insert_with(|| crate::design::caught(|| shapes_in(&sewn)).unwrap_or_default());
                each.extend(found.iter().map(|s| Section::unread(runs.clone(), s.clone())));
            }
            all.push(Own { runs, sewn, objects, row, each });
        }
        let whole = |own: &Own| Section::of(own.runs.clone(), own.sewn.clone(), own.objects);
        let mut out = Vec::new();
        // (Reading them takes the longest, and most go with nothing.)
        let near: Vec<Vec<Section>> = match shapes {
            Some(_) => all
                .iter_mut()
                .map(|own| if own.each.is_empty() { whole(own).into_iter().collect() } else { std::mem::take(&mut own.each) })
                .collect(),
            None => all.iter().map(|_| Vec::new()).collect(),
        };
        for (k, own) in all.iter().enumerate() {
            let goes = |s: &Section| {
                let others = near.iter().zip(&all).enumerate().filter(|(j, (_, o))| *j != k && o.row == own.row);
                others.flat_map(|(_, (some, _))| some).any(|o| s.goes_with(o, fanned))
            };
            let pieces = (near[k].iter().any(|s| s.piece) && near[k].iter().any(goes))
                .then(|| near[k].iter().map(|s| self.read_piece(s)).collect::<Option<Vec<_>>>())
                .flatten();
            match pieces {
                Some(each) => out.extend(each),
                None => out.extend(whole(own)),
            }
        }
        out
    }

    /// One of the shapes runs sew, read on its own.
    fn read_piece(&self, piece: &Section) -> Option<Section> {
        let Section { runs, sewn, .. } = piece;
        let (objects, ..) = crate::design::caught(|| self.read_sewn(runs.end - 1, &slices(sewn))).ok()?;
        // (Kept as sewn, it would be all of the run.)
        if objects.iter().any(|o| o.params.kind == Some(Kind::Manual)) {
            return None;
        }
        Some(match Section::of(runs.clone(), sewn.clone(), &objects) {
            Some(s) => Section { piece: true, ..s },
            None => Section { objects, rows: HashSet::new(), ..Section::unread(runs.clone(), sewn.clone()) },
        })
    }

    /// An underlay can be a run of its own: rows further apart, across those
    /// of the shape sewn over it. The shape has one anyway.
    fn join_underlays(&self, read: &mut [Read]) {
        let sections = self.sections(read, None, false);
        for two in sections.windows(2) {
            let [under, over] = two else { continue };
            let further = under.spacing.zip(over.spacing).is_some_and(|(a, b)| a >= DENSER * b);
            if !further
                || under.runs.end != over.runs.start
                || !self.goes_on(under.runs.end - 1, over.runs.end - 1)
                || !turned(under.angle, over.angle, TURNED)
            {
                continue;
            }
            let (a, b) = (outlines(&under.sewn.concat()), outlines(&over.sewn.concat()));
            let hidden = area(&without(&a, &b)) <= PEEPS_OUT * area(&a) && area(&a) >= ON_TOP * area(&b);
            let last = over.runs.end - 1;
            let sewn = self.sewn(under.runs.start..over.runs.end);
            if hidden && let Some(objects) = self.sews_as(last, over.objects.clone(), &sewn, false) {
                read[under.runs.clone()].fill_with(Default::default);
                read[last].0 = objects;
            }
        }
    }

    /// The most of `row` that can be put together, then the most of what's
    /// left on either side.
    fn joined(
        &self,
        sections: &[Section],
        row: Range<usize>,
        fanned: bool,
        tries: &mut usize,
        found: &mut Vec<(Range<usize>, Vec<Object>)>,
    ) {
        for n in (2..=row.len()).rev() {
            for from in row.start..=row.end - n {
                if *tries == 0 {
                    return;
                }
                let some = &sections[from..from + n];
                // (Whole runs were tried before any was taken in pieces.)
                let tried = !fanned && !some.iter().any(|s| s.piece) && sections.iter().any(|s| s.piece);
                if tried || !together(some, fanned) || fanned && ways(some) < STRIPS {
                    continue;
                }
                *tries -= 1;
                if let Some(objects) = self.as_one(some, fanned) {
                    self.joined(sections, row.start..from, fanned, tries, found);
                    found.push((from..from + n, objects));
                    self.joined(sections, from + n..row.end, fanned, tries, found);
                    return;
                }
            }
        }
    }

    /// `some` as one fill, if it's fewer objects that sew as the file does.
    /// (Strips `fanned` a little are one shape or none, and it's sewn the way
    /// that's nearest to all of theirs.)
    fn as_one(&self, some: &[Section], fanned: bool) -> Option<Vec<Object>> {
        let last = some.last()?.runs.end - 1;
        let sewn: Vec<&[P]> = some.iter().flat_map(|s| slices(&s.sewn)).collect();
        let mut objects = super::read(|| read_as(&sewn, Reading::Fill))?;
        if fanned {
            let [one] = &mut objects[..] else { return None };
            let biggest = some.iter().filter(|s| s.spacing.is_some()).max_by_key(|s| s.rows.len())?;
            let angle = (middle_way(some)?.to_degrees() + 90.0).rem_euclid(180.0) - 90.0;
            one.params = Params { angle: Some((angle * 10.0).round() / 10.0), ..biggest.objects.first()?.params.clone() };
        }
        if objects.len() >= some.iter().map(|s| s.objects.len()).sum() {
            return None;
        }
        if are_apart(some, &outlines_of(some), &sewn.concat()) || self.drawn_between(last, some) {
            return None;
        }
        self.sews_as(last, objects, &sewn, fanned)
    }

    /// `objects`, if they sew as the file does up to run `last` (where it
    /// does, the way its strips are `fanned` aside).
    fn sews_as(&self, last: usize, objects: Vec<Object>, sewn: &[&[P]], fanned: bool) -> Option<Vec<Object>> {
        let mut t = self.try_over(last, objects, sewn, &self.sewn_after(last))?;
        if fanned {
            let now = crate::design::caught(|| t.doc.plan()).ok()?;
            t.apart.difference = difference(&cells(sewn.iter().copied()), &cells(runs_of(&now)), SEEN_TURNED);
            t.apart.turned = 0.0;
        }
        (t.close() && !t.apart.shows()).then_some(t.objects)
    }

    /// Whether another thread sews a line, after run `last`, where `some` meet.
    fn drawn_between(&self, last: usize, some: &[Section]) -> bool {
        let others = (last + 1..self.shapes.len()).filter(|&i| self.shapes[i].color != self.shapes[last].color);
        let later = cells(others.filter_map(|i| self.run_points(i)));
        // (A line, not a shape that covers where they meet: 1.5 mm to at
        // least two sides, there's none of it.)
        let line = |&(x, y): &(i32, i32)| {
            let around = [(3, 0), (-3, 0), (0, 3), (0, -3)];
            near(&later, (x, y)) && around.iter().filter(|(dx, dy)| later.contains_key(&(x + dx, y + dy))).count() <= 2
        };
        let (mut meet, mut under) = (0, 0);
        for (k, s) in some.iter().enumerate() {
            for cell in some[..k].iter().flat_map(|other| s.meets(other)) {
                meet += 1;
                under += usize::from(line(cell));
            }
        }
        under as f64 > DRAWN * meet as f64
    }

    /// Have the sections `found` to be one stand for the runs they're in,
    /// with whatever else those sew.
    fn put(&self, read: &mut [Read], sections: &[Section], fanned: bool, found: Vec<(Range<usize>, Vec<Object>)>) {
        let mut found = found.into_iter().peekable();
        while let Some((of, objects)) = found.next() {
            // All the sections in the same runs, and theirs.
            let mut start = of.start;
            while start > 0 && sections[start - 1].runs == sections[start].runs {
                start -= 1;
            }
            let mut now: Vec<Object> = sections[start..of.start].iter().flat_map(|s| s.objects.clone()).collect();
            now.extend(objects);
            let mut end = of.end;
            while end < sections.len() && sections[end].runs == sections[end - 1].runs {
                match found.next_if(|f| f.0.start == end) {
                    Some((of, objects)) => {
                        now.extend(objects);
                        end = of.end;
                    }
                    None => {
                        now.extend(sections[end].objects.clone());
                        end += 1;
                    }
                }
            }
            let runs = sections[start].runs.start..sections[end - 1].runs.end;
            let last = runs.end - 1;
            if (start..end) != of {
                match self.sews_as(last, now, &self.sewn(runs.clone()), fanned) {
                    Some(o) => now = o,
                    None => continue,
                }
            }
            read[runs].fill_with(Default::default);
            read[last].0 = now;
        }
    }

    /// Where the file goes on to sew after run `last`, in the same thread.
    pub(super) fn sewn_after(&self, last: usize) -> HashMap<(i32, i32), f64> {
        let next = (last + 1..self.shapes.len()).take_while(|&i| self.goes_on(i - 1, i));
        cells(next.filter_map(|i| self.run_points(i)))
    }
}

/// Where each of `some` is. (Too few rows have no outline.)
fn outlines_of(some: &[Section]) -> Vec<Vec<Polyline>> {
    some.iter().map(|s| outlines(&s.sewn.concat())).collect()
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
