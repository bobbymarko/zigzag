//! The distance of an appliqué from the design it was put around (see
//! `Document::add_applique_around`), changed as it's dragged: the outline
//! is drawn new at each distance from the design's own, and written once
//! it's let go, as one undo step.

use crate::document::{Around, grown};
use crate::editor::Editor;
use crate::editor::workspace::Workspace;

/// How far a new piece reaches past its design, mm.
pub const USUAL_MM: f64 = 3.0;
/// The distances there are, mm.
pub const RANGE_MM: std::ops::RangeInclusive<f64> = 0.5..=30.0;

/// The pieces last asked for, read from the document once for as long as
/// it's the same: the panel asks on every frame.
#[derive(Default)]
pub struct Found {
    asked: Option<(u64, Vec<usize>)>,
    /// None: not all of them were put around a design.
    pieces: Option<Vec<Around>>,
}

/// A distance in hand.
pub struct Held {
    uids: Vec<usize>,
    /// The distance shown (design units).
    pub by: f64,
}

impl Workspace {
    /// The distances (design units) of the objects at `indices` from the
    /// designs they were put around: none unless every one of them was.
    /// While one's dragged, the distance shown.
    pub fn around_distances(&mut self, ed: &Editor, indices: &[usize]) -> Vec<f64> {
        let uids: Vec<usize> =
            indices.iter().filter_map(|&i| ed.doc.shapes.get(i)).map(|s| s.uid).collect();
        if let Some(held) = self.around.as_ref().filter(|h| h.uids == uids) {
            return vec![held.by];
        }
        let asked = Some((ed.doc.rev(), uids));
        if self.around_found.asked != asked {
            let pieces = ed.doc.arounds(indices);
            self.around_found =
                Found { asked, pieces: (pieces.len() == indices.len()).then_some(pieces) };
        }
        self.around_found.pieces.iter().flatten().map(|a| a.by).collect()
    }

    /// Show the pieces last asked for `by` units from their designs,
    /// without writing it: see [`Workspace::take_around`].
    pub fn show_around(&mut self, ed: &mut Editor, by: f64) {
        let (Some((_, uids)), Some(pieces)) = (&self.around_found.asked, &self.around_found.pieces) else {
            return;
        };
        if self.around.as_ref().is_some_and(|h| h.by == by) {
            return;
        }
        for a in pieces {
            ed.doc.preview_path(a.index, &grown(&a.outline, by));
        }
        self.around = Some(Held { uids: uids.clone(), by });
        ed.dirty = true;
    }

    /// Let go of a distance: the document is as it was before, and the
    /// distance chosen for which objects, if it's another than they had.
    pub fn take_around(&mut self, ed: &mut Editor) -> Option<(Vec<usize>, f64)> {
        let held = self.around.take()?;
        ed.doc = ed.stable.clone();
        ed.dirty = true;
        let same = self.around_found.pieces.iter().flatten().all(|a| (a.by - held.by).abs() < 1e-6);
        (!same).then_some((held.uids, held.by))
    }
}
