//! Words read from the needle points themselves ([`StitchReader`]).
use super::*;

/// A line of text read from needle points.
pub struct SewnText {
    /// What it says, the likeliest first.
    pub guesses: Vec<String>,
    /// Its baseline as it reads, in the points' units.
    pub baseline: Vec<P>,
    /// Which of the points its letters are.
    pub points: Vec<Range<usize>>,
}

/// A needle point for a [`StitchReader`]: x and y in 0.1 mm, right and
/// down, and what's before it (0: a stitch, 1: a gap).
pub type Needle = (i32, i32, u8);

/// Reads the text in needle points.
pub type StitchReader<'a> = dyn Fn(&[Needle]) -> Vec<SewnText> + Sync + 'a;

/// The lines `read` sees in `runs` as `frame` straightens them: in all of
/// them together, and in each word that stands on its own. (A reader made
/// for a line of text loses its way in a patch of several.)
pub(super) fn lines(runs: &[&[P]], frame: Frame, read: &StitchReader<'_>) -> Vec<Line> {
    let straight = |r: &[P]| -> Option<Vec<P>> {
        let seen = |q: &P| match frame {
            Frame::Line { .. } => true,
            Frame::Arc { r, .. } => q.x.abs() < ROUND * r,
        };
        let q: Vec<P> = r.iter().map(|&p| frame.to(p)).collect();
        q.iter().all(seen).then_some(q)
    };
    let runs: Vec<Vec<P>> = runs.iter().filter_map(|r| straight(r)).collect();
    let all: Vec<usize> = (0..runs.len()).collect();
    let mut pieces = words(&runs);
    pieces.retain(|w| *w != all);
    pieces.insert(0, all);
    let mut out = Vec::new();
    for piece in pieces {
        let mut needles: Vec<Needle> = Vec::new();
        let mut at: Vec<P> = Vec::new();
        for &i in &piece {
            for (k, q) in runs[i].iter().enumerate() {
                needles.push((q.x.round() as i32, -q.y.round() as i32, u8::from(k == 0 && !at.is_empty())));
                at.push(*q);
            }
        }
        for t in read(&needles) {
            let of: Vec<P> = t.points.iter().filter_map(|r| at.get(r.clone())).flatten().copied().collect();
            out.extend(as_lines(frame, &t, &of));
        }
    }
    out
}

/// A line read in what `frame` straightened, as one of its own: straight,
/// and as it bends if it does. `of` is its letters' points.
fn as_lines(frame: Frame, t: &SewnText, of: &[P]) -> Vec<Line> {
    let guesses: Vec<String> = t.guesses.iter().filter_map(|g| said(g)).collect();
    let base: Vec<P> = t.baseline.iter().map(|p| P::new(p.x, -p.y)).collect();
    let (Some(&a), Some(&z), false) = (base.first(), base.last(), guesses.is_empty()) else {
        return Vec::new();
    };
    let (along, middle) = (z - a, a.lerp(z, 0.5));
    if along.len() < 1.0 {
        return Vec::new();
    }
    let ways = match frame {
        // (Straightened already.)
        Frame::Arc { .. } if along.y.abs() > 0.15 * along.x => Vec::new(),
        Frame::Arc { .. } => vec![frame.at(middle)],
        Frame::Line { .. } => {
            let (a, z, m) = (frame.from(a), frame.from(z), frame.from(base[base.len() / 2]));
            let along = (z - a).norm();
            let up = P::new(along.y, -along.x);
            let (wide, rise) = (a.dist(z), (m - a).dot(up));
            let bent = (rise.abs() > 0.04 * wide).then(|| {
                // (The circle through its ends and its middle.)
                let r = (wide * wide / 4.0 + rise * rise) / (2.0 * rise.abs());
                let out = if rise > 0.0 { up } else { up * -1.0 };
                Frame::Arc { center: m - out * r, r, mid: out.y.atan2(out.x), over: rise > 0.0 }
            });
            std::iter::once(Frame::Line { at: a.lerp(z, 0.5), along }).chain(bent).collect()
        }
    };
    ways.into_iter()
        .filter_map(|way| {
            let mut area = Bounds::empty();
            of.iter().for_each(|&q| area.add(way.to(frame.from(q))));
            (area.height() > 10.0).then(|| Line { frame: way, area, guesses: guesses.clone() })
        })
        .collect()
}

/// The most words looked at in one piece: past that it isn't lettering.
const MOST_WORDS: usize = 60;

/// Straightened `runs` that stand together as words, in rows: each about as
/// tall as the next, and closer to it than a space is wide.
fn words(runs: &[Vec<P>]) -> Vec<Vec<usize>> {
    let boxes: Vec<(usize, Bounds)> = runs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.len() >= 6)
        .map(|(i, r)| {
            let mut b = Bounds::empty();
            r.iter().for_each(|&p| b.add(p));
            (i, b)
        })
        .collect();
    if !(2..=400).contains(&boxes.len()) {
        return Vec::new();
    }
    let mut tall: Vec<f64> = boxes.iter().map(|(_, b)| b.height()).collect();
    tall.sort_by(f64::total_cmp);
    let mut out: Vec<Vec<usize>> = Vec::new();
    // (Letters are as tall as most of it is. Or as the taller things are,
    // if there's more besides them.)
    for tall in [tall[tall.len() / 2], tall[tall.len() * 3 / 4]].into_iter().filter(|t| *t >= 25.0) {
        let mut letters: Vec<&(usize, Bounds)> = boxes
            .iter()
            .filter(|(_, b)| (0.3 * tall..=1.5 * tall).contains(&b.height()) && b.width() < 12.0 * tall)
            .collect();
        letters.sort_by(|a, b| b.1.center().y.total_cmp(&a.1.center().y));
        let mut rows: Vec<(f64, Vec<&(usize, Bounds)>)> = Vec::new();
        for l in letters {
            let y = l.1.center().y;
            match rows.last_mut() {
                Some((at, row)) if (*at - y).abs() < 0.45 * tall => {
                    row.push(l);
                    *at += (y - *at) / row.len() as f64;
                }
                _ => rows.push((y, vec![l])),
            }
        }
        for (_, mut row) in rows {
            row.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
            let mut end = f64::MIN;
            let mut word: Vec<usize> = Vec::new();
            for (i, b) in row {
                if b.min.x - end > 0.42 * tall && !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                word.push(*i);
                end = end.max(b.max.x);
            }
            out.push(word);
        }
    }
    for w in &mut out {
        // (In the order they're sewn.)
        w.sort_unstable();
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|w| w.iter().map(|&i| runs[i].len()).sum::<usize>() >= 35 && seen.insert(w.clone()));
    out.truncate(MOST_WORDS);
    out
}
