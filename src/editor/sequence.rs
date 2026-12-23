//! The order the Sequence lists objects in (the plan's, or as last
//! listed while it's behind), their color blocks, and keeping a block in
//! the order listed when a cut, a stop or a join is set on one of its
//! objects (by hand, or by an agent's batch).

use super::Editor;
use super::workspace::Workspace;
use crate::params::Kind;
use crate::{tr, trn};

/// A color block kept in the order it's listed, for when a cut, a stop or
/// a join is set on one of its objects: see `Editor::block_pin`.
pub struct BlockPin {
    /// The document's objects in the order they're to be in.
    order: Vec<usize>,
    /// The ones kept where they're listed (`keep=1`).
    keep: Vec<usize>,
    /// The objects as listed (uids), until the plan of it is here.
    pub uids: Vec<usize>,
}

fn is_permutation(order: &[usize], n: usize) -> bool {
    if order.len() != n {
        return false;
    }
    let mut seen = vec![false; n];
    order
        .iter()
        .all(|&i| i < n && !std::mem::replace(&mut seen[i], true))
}

impl BlockPin {
    /// Done to the document (in the edit's own undo step).
    pub fn apply(&self, d: &mut crate::document::Document) {
        if !is_permutation(&self.order, d.shapes.len()) {
            return;
        }
        for &j in &self.keep {
            if let Some(s) = d.shapes.get_mut(j) {
                s.params.keep = Some(true);
            }
        }
        if !self.order.iter().copied().eq(0..self.order.len()) {
            let mut old: Vec<Option<crate::svg::Shape>> =
                std::mem::take(&mut d.shapes).into_iter().map(Some).collect();
            d.shapes = self.order.iter().filter_map(|&j| old[j].take()).collect();
        }
    }

    /// Where the object that was at `i` is afterwards.
    pub fn index_of(&self, i: usize) -> usize {
        self.order.iter().position(|&j| j == i).unwrap_or(i)
    }
}

impl Editor {
    /// The plan shown is of the document as it is, and says where every
    /// object is sewn. (A big design is planned off this thread: an edit
    /// shows before its plan does, and until then the plan's places are of
    /// the document as it was.)
    pub fn sequence_planned(&self) -> bool {
        let n = self.doc.shapes.len();
        let d = &self.design;
        if !self.plan_is_current()
            || d.block_shapes.len() != d.blocks.len()
            || d.sew_order.len() != n
        {
            return false;
        }
        is_permutation(&d.sew_order, n)
    }

    /// Objects in an order they'd be sewn in, cut where their thread
    /// changes and where the machine stops (after an object that says so:
    /// the same thread again is a block of its own, as it is at the
    /// machine). By the objects' own threads, not a plan: for an order
    /// that isn't planned yet.
    pub fn color_runs(&self, order: &[usize]) -> Vec<(Option<[u8; 3]>, Vec<usize>)> {
        self.color_runs_hid(order).into_iter().map(|(c, v, _)| (c, v)).collect()
    }

    /// [`Self::color_runs`], and for a block that's hidden whole the
    /// thread it's in (see the Sequence panel's `SeqRun::hid`): it's a block of its own, as
    /// it is in the plan's list, so hiding one doesn't shuffle the list
    /// while the plan catches up.
    #[allow(clippy::type_complexity)]
    pub fn color_runs_hid(
        &self,
        order: &[usize],
    ) -> Vec<(Option<[u8; 3]>, Vec<usize>, Option<[u8; 3]>)> {
        let mut blocks: Vec<(Option<[u8; 3]>, Vec<usize>, Option<[u8; 3]>)> = Vec::new();
        // The object before stops the machine.
        let mut stopped = false;
        for &i in order {
            let s = &self.doc.shapes[i];
            let hidden = s.params.hidden();
            let sews = !hidden && s.params.kind != Some(Kind::Skip);
            let after_stop = (stopped || s.params.stops_before()) && sews;
            if sews {
                stopped = s.params.stop == Some(true);
            }
            let joins = |c: &Option<[u8; 3]>, hid: &Option<[u8; 3]>| {
                if sews {
                    !after_stop && hid.is_none() && (c.is_none() || *c == Some(s.color))
                } else if hidden {
                    *hid == Some(s.color) || (hid.is_none() && *c == Some(s.color))
                } else {
                    true
                }
            };
            match blocks.last_mut() {
                Some((c, v, hid)) if joins(c, hid) => {
                    if sews {
                        *c = Some(s.color);
                    }
                    v.push(i);
                }
                _ => blocks.push((sews.then_some(s.color), vec![i], hidden.then_some(s.color))),
            }
        }
        blocks
    }

    /// The color blocks of the objects `of` kept in the order `listed`
    /// (every object, as the Sequence lists them). An object with a cut,
    /// a stop or a join said of it is no longer moved to shorten the
    /// thread's way (see `design::shorten_travel`), which would sew its
    /// block in another order, and put another object after it than the
    /// one the command was meant for. So its block is kept in the order
    /// listed (`keep=1`), as when it's put in order by hand; the other
    /// blocks stay in the document's order.
    pub fn block_pin(&self, listed: &[usize], of: &[usize]) -> BlockPin {
        let uids = listed.iter().map(|&j| self.doc.shapes[j].uid).collect();
        // (Cap order sews by where things are on the cap, not by the
        // order they're in: there's no order of the document's to keep,
        // and putting it in the order sewn would restack its layers.)
        if self.doc.settings.hat_order {
            return BlockPin { order: Vec::new(), keep: Vec::new(), uids };
        }
        let mut order: Vec<usize> = Vec::with_capacity(listed.len());
        let mut keep: Vec<usize> = Vec::new();
        for (_, mut run) in self.color_runs(listed) {
            if run.len() > 1 && run.iter().any(|j| of.contains(j)) {
                keep.extend(&run);
            } else {
                // (Alone in its block, it's kept where it is too: the plan
                // groups threads and would move it from where it was seen.)
                keep.extend(run.iter().filter(|j| of.contains(j)));
                run.sort_unstable();
            }
            order.extend(run);
        }
        BlockPin { order, keep, uids }
    }
}

impl Workspace {
    /// The objects in the order the Sequence view lists them: the order
    /// they're sewn, which is the plan's (among objects of one thread
    /// that don't overlap, the shortest way round them, not the
    /// document's). While the plan is behind the document: as they were
    /// last listed (or put, by a move here), by the objects themselves,
    /// with any added since after them.
    pub fn sequence_order(&self, ed: &Editor) -> Vec<usize> {
        if ed.sequence_planned() {
            return ed.design.sew_order.clone();
        }
        let n = ed.doc.shapes.len();
        let at: std::collections::HashMap<usize, usize> = ed.doc
            .shapes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.uid, i))
            .collect();
        let mut seen = vec![false; n];
        let mut order: Vec<usize> = Vec::with_capacity(n);
        for uid in &self.sequence_listed {
            if let Some(&i) = at.get(uid)
                && !std::mem::replace(&mut seen[i], true)
            {
                order.push(i);
            }
        }
        order.extend((0..n).filter(|&i| !seen[i]));
        order
    }

    /// The pins asked for by an agent's steps (`set_object` with a cut,
    /// a stop or a join), made at the end of its batch: the order as it
    /// was listed when the first was set, so a step's objects stay where
    /// the agent saw them. In the batch's undo step.
    pub fn apply_agent_pins(&mut self, ed: &mut Editor) {
        let pins = std::mem::take(&mut self.agent_pins);
        let Some((was, doc_was)) = self.agent_pin_listed.take() else {
            return;
        };
        let at: std::collections::HashMap<usize, usize> =
            ed.doc.shapes.iter().enumerate().map(|(i, s)| (s.uid, i)).collect();
        // Moved about by the batch itself (the objects that were there,
        // no longer in the order they were in): the order it left them
        // in is the one it means, and that's what's kept. Else the order
        // listed when the first was set.
        let now: Vec<usize> = doc_was.iter().filter_map(|u| at.get(u).copied()).collect();
        let moved = now.windows(2).any(|w| w[0] > w[1]);
        let mut listed: Vec<usize> = if moved {
            (0..ed.doc.shapes.len()).collect()
        } else {
            was.iter().filter_map(|u| at.get(u).copied()).collect()
        };
        let mut seen = vec![false; ed.doc.shapes.len()];
        for &i in &listed {
            seen[i] = true;
        }
        listed.extend((0..seen.len()).filter(|&i| !seen[i]));
        let of: Vec<usize> = pins.iter().filter_map(|u| at.get(u).copied()).collect();
        if of.is_empty() {
            return;
        }
        let pin = ed.block_pin(&listed, &of);
        if self.structural(ed, |d| { pin.apply(d); Ok(()) }).is_ok() {
            self.sequence_listed = pin.uids;
        }
    }
}

/// A bar of the Sequence: a color block and the objects it sews.
/// A color block of the Sequence view and the objects listed under it.
#[derive(Clone)]
pub struct SeqRun {
    pub color: Option<[u8; 3]>,
    pub members: Vec<usize>,
    /// The machine's color blocks it sews: see [`Bar::at`].
    pub at: Option<(usize, usize)>,
    pub stop: bool,
    /// A block that's hidden (nothing of it sews): the thread its objects
    /// are in, shown on its bar. It keeps its place in the list, and its
    /// eye to show it again.
    pub hid: Option<[u8; 3]>,
}



impl Workspace {
    /// The Sequence view's color blocks, in the order sewn: the machine's
    /// own (the plan's), so a bar's number is the one the machine shows.
    /// Objects sewn in one of its blocks are under one bar; an object
    /// that sews several threads (a multicolor satin, a tartan, an
    /// appliqué's steps) has a bar to itself, numbered for all of them;
    /// one that sews nothing (hidden, off, or wholly under what's sewn on
    /// top) is listed in the block it falls in. While the plan is behind
    /// the document: cut where the objects' own threads change, and
    /// numbered as listed.
    pub fn sequence_runs(&self, ed: &Editor) -> Vec<SeqRun> {
        let order = self.sequence_order(ed);
        if !ed.sequence_planned() {
            let mut k = 0;
            let mut last: Option<[u8; 3]> = None;
            return ed
                .color_runs_hid(&order)
                .into_iter()
                .map(|(color, members, hid)| {
                    let stop = color.is_some() && color == last;
                    last = color.or(last);
                    let at = color.map(|_| {
                        k += 1;
                        (k, k)
                    });
                    SeqRun { color, members, at, stop, hid }
                })
                .collect();
        }
        let d = &ed.design;
        // Each object's machine blocks: the first and the last (from 0).
        let mut span: Vec<Option<(usize, usize)>> = vec![None; ed.doc.shapes.len()];
        for (k, shapes) in d.block_shapes.iter().enumerate() {
            for &i in shapes {
                if let Some(s) = span.get_mut(i) {
                    *s = Some(s.map_or((k, k), |(a, _)| (a, k)));
                }
            }
        }
        // The block the object before ended in.
        let mut last: Option<usize> = None;
        let mut runs: Vec<SeqRun> = Vec::new();
        for &i in &order {
            let s = span[i];
            let before = if let Some((_, b)) = s { last.replace(b) } else { last };
            let run = |i: usize, s: Option<(usize, usize)>| SeqRun {
                color: s.map(|(a, _)| d.blocks[a].color),
                members: vec![i],
                at: s.map(|(a, b)| (a + 1, b + 1)),
                // (The same thread as the block before: the machine stops.
                // Not in the block an appliqué's cover began, say.)
                stop: s.is_some_and(|(a, _)| {
                    a > 0 && before != Some(a) && d.blocks[a - 1].color == d.blocks[a].color
                }),
                hid: None,
            };
            // Hidden: with its thread's block while that's listed just
            // before it; else under a bar of its own (not one of another
            // thread's, where a block hidden whole would be lost).
            let own = ed.doc.shapes[i].color;
            let hidden = s.is_none() && ed.doc.shapes[i].params.hidden();
            match (runs.last_mut(), s) {
                (Some(r), None) if hidden && r.color != Some(own) && r.hid != Some(own) => {
                    runs.push(SeqRun { hid: Some(own), ..run(i, None) })
                }
                (None, None) if hidden => runs.push(SeqRun { hid: Some(own), ..run(i, None) }),
                (Some(r), None) => r.members.push(i),
                // (The first to sew of a block begun by ones that don't;
                // not of a hidden block, which is another's.)
                (Some(r), Some(_)) if r.at.is_none() && r.hid.is_none() => {
                    let first = run(i, s);
                    r.members.push(i);
                    (r.color, r.at, r.stop) = (first.color, first.at, first.stop);
                }
                (Some(r), Some((a, b))) if a == b && r.at == Some((a + 1, a + 1)) => {
                    r.members.push(i)
                }
                _ => runs.push(run(i, s)),
            }
        }
        runs
    }

    /// The Sequence view's color blocks: each one's thread (none while
    /// nothing in it sews) and its objects. See [`Self::sequence_runs`].
    pub fn sequence_blocks(&self, ed: &Editor) -> Vec<(Option<[u8; 3]>, Vec<usize>)> {
        self.sequence_runs(ed)
            .into_iter()
            .map(|r| (r.color, r.members))
            .collect()
    }

    /// Move the objects at `moving` to just before the one at `before` in
    /// the Sequence view (as many as there are objects: last of all), in
    /// the order they're listed. The list is the order sewn, so the
    /// document follows it where they land: the objects of their thread
    /// there are put in the order listed and kept so (`keep=1`), where
    /// the plan would otherwise sew them the shortest way round. A whole
    /// block moved keeps the order it had. One undo step; whether
    /// anything moved.
    pub fn sequence_move(&mut self, ed: &mut Editor, moving: &[usize], before: usize) -> bool {
        if ed.doc.settings.hat_order {
            return false;
        }
        let n = ed.doc.shapes.len();
        let blocks = self.sequence_blocks(ed);
        let listed: Vec<usize> = blocks.iter().flat_map(|(_, v)| v.iter().copied()).collect();
        let mut is_moving = vec![false; n];
        for &i in moving {
            if i < n {
                is_moving[i] = true;
            }
        }
        let moved: Vec<usize> = listed
            .iter()
            .copied()
            .filter(|&i| is_moving[i])
            .collect();
        if moved.is_empty() {
            return false;
        }
        // (Before one of those moving: before what's listed after them.)
        let before = match listed.iter().position(|&i| i == before) {
            Some(at) => listed[at..]
                .iter()
                .copied()
                .find(|&i| !is_moving[i])
                .unwrap_or(n),
            None => n,
        };
        let mut now: Vec<usize> = Vec::with_capacity(n);
        for &i in &listed {
            if i == before {
                now.extend(&moved);
            }
            if !is_moving[i] {
                now.push(i);
            }
        }
        if before >= n {
            now.extend(&moved);
        }
        self.sequence_apply(ed, &blocks, now, &moved)
    }

    /// Sew the objects in the order `now` (the Sequence view's blocks
    /// being `blocks`), `moved` being the ones put somewhere else: see
    /// [`Self::sequence_move`]. One undo step; whether anything moved.
    pub fn sequence_apply(
        &mut self,
        ed: &mut Editor,
        blocks: &[(Option<[u8; 3]>, Vec<usize>)],
        now: Vec<usize>,
        moved: &[usize],
    ) -> bool {
        if ed.doc.settings.hat_order {
            return false;
        }
        let n = ed.doc.shapes.len();
        if !is_permutation(&now, n) || blocks.iter().flat_map(|(_, v)| v).eq(now.iter()) {
            return false;
        }
        // (What the move changes is told by the objects' own threads, as
        // the blocks there'll be are: the order isn't planned yet.)
        let listed: Vec<usize> = blocks.iter().flat_map(|(_, v)| v.iter().copied()).collect();
        let was = ed.color_runs(&listed);
        // As listed from now, until the plan of it is here.
        let listed: Vec<usize> = now.iter().map(|&i| ed.doc.shapes[i].uid).collect();
        let mut is_moved = vec![false; n];
        for &i in moved {
            if i < n {
                is_moved[i] = true;
            }
        }
        // The blocks there'll be. One the move reordered or added to is
        // kept as listed; the others stay in the document's order (and
        // the plan's, among themselves).
        let mut order: Vec<usize> = Vec::with_capacity(n);
        let mut is_keep = vec![false; n];
        for (_, mut run) in ed.color_runs(&now) {
            let changed = run.len() > 1
                && run.iter().any(|&i| is_moved[i])
                && !was.iter().any(|(_, v)| *v == run);
            if changed {
                for &i in &run {
                    is_keep[i] = true;
                }
            } else {
                run.sort_unstable();
            }
            order.extend(run);
        }
        // What was moved stays where it was put: the plan groups threads
        // (see `crate::design::PlanOptions::group_colors`), and would
        // otherwise sew an object moved alone back with its thread.
        for &i in moved {
            if i < n {
                is_keep[i] = true;
            }
        }
        let keep: Vec<usize> = (0..n).filter(|&i| is_keep[i]).collect();
        let label = match moved {
            [i] => ed.names.get(*i).cloned().unwrap_or_default(),
            many => trn!("{n} layer", "{n} layers", n = many.len()),
        };
        let done = self.edit(ed, |d| {
            for &i in &keep {
                d.shapes[i].params.keep = Some(true);
            }
            let mut old: Vec<Option<crate::svg::Shape>> = std::mem::take(&mut d.shapes)
                .into_iter()
                .map(Some)
                .collect();
            d.shapes = order.iter().filter_map(|&i| old[i].take()).collect();
            Ok(())
        });
        if done.is_ok() {
            self.sequence_listed = listed;
            self.status = tr!("Moved {what} in the sewing order.", what = label);
        }
        done.is_ok()
    }

    /// The selection one color block earlier or later in the Sequence
    /// view (Wilcom's Back and Forward 1 Color): before the block before
    /// the first of it, or after the block after the last of it.
    pub fn sequence_step_color(&mut self, ed: &mut Editor, delta: isize) {
        if delta == 0 || ed.doc.settings.hat_order {
            return;
        }
        let sel = ed.sel_indices();
        let blocks = self.sequence_blocks(ed);
        let mut block_of = vec![usize::MAX; ed.doc.shapes.len()];
        for (bi, (_, v)) in blocks.iter().enumerate() {
            for &i in v {
                if i < block_of.len() {
                    block_of[i] = bi;
                }
            }
        }
        let mut at: Vec<usize> = sel
            .iter()
            .filter_map(|&i| block_of.get(i).copied().filter(|&b| b != usize::MAX))
            .collect();
        at.sort_unstable();
        let (Some(&first), Some(&last)) = (at.first(), at.last()) else {
            return;
        };
        let before = if delta < 0 {
            match first.checked_sub(1) {
                Some(k) => blocks[k].1[0],
                None => return,
            }
        } else {
            if last + 1 >= blocks.len() {
                return;
            }
            blocks
                .get(last + 2)
                .map_or(ed.doc.shapes.len(), |(_, v)| v[0])
        };
        self.sequence_move(ed, &sel, before);
    }
}

/// What the plan does after each object (by uid), so every row that sews
/// has something to say for its end: the thread cut, sewn on to the next
/// object, changed for another, or the design finished.
#[derive(Default)]
pub struct PlannedAfter {
    pub cut: std::collections::HashSet<usize>,
    pub sewn: std::collections::HashSet<usize>,
    /// The last of a color block: the thread it changes to.
    pub change: std::collections::HashMap<usize, [u8; 3]>,
    /// The last object sewn.
    pub end: Option<usize>,
    /// The object sewn next, where the thread's cut between the two
    /// (uid to uid): its Trim Before is the same cut, shown on this row.
    pub cut_by: std::collections::HashMap<usize, usize>,
    /// The object sewn next in its block (uid to uid), cut or not.
    pub next: std::collections::HashMap<usize, usize>,
}

impl PlannedAfter {
    /// Worked out from the plan (nothing while the plan's behind the
    /// document).
    pub fn of(ed: &Editor) -> PlannedAfter {
        let mut made = PlannedAfter::default();
        if ed.sequence_planned() {
            // Where each object's stitches end: the block, the run
            // and its place among the run's spans. What comes next
            // there says what the thread does after it.
            let d = &ed.design;
            let mut last: std::collections::HashMap<usize, (usize, usize, usize)> =
                std::collections::HashMap::new();
            for (b, runs) in d.stitch_shapes.iter().enumerate() {
                for (r, spans) in runs.iter().enumerate() {
                    for (k, s) in spans.iter().enumerate() {
                        last.insert(s.1, (b, r, k));
                    }
                }
            }
            for (i, (b, r, k)) in last {
                let (Some(s), Some(block)) = (ed.doc.shapes.get(i), d.blocks.get(b)) else {
                    continue;
                };
                let then = d.stitch_shapes[b][r].get(k + 1).or_else(|| {
                    d.stitch_shapes[b].get(r + 1).and_then(|spans| spans.first())
                });
                if let Some(to) = then.and_then(|span| ed.doc.shapes.get(span.1)) {
                    made.next.insert(s.uid, to.uid);
                }
                if d.stitch_shapes[b][r].get(k + 1).is_some() {
                    made.sewn.insert(s.uid);
                } else if let Some(next) = block.runs.get(r + 1) {
                    // (Uncut: a jump, which only a join asks for, and
                    // that shows as the object's own.)
                    if next.trim_before {
                        made.cut.insert(s.uid);
                        let to = d.stitch_shapes[b]
                            .get(r + 1)
                            .and_then(|spans| spans.first())
                            .and_then(|span| ed.doc.shapes.get(span.1));
                        if let Some(to) = to {
                            made.cut_by.insert(s.uid, to.uid);
                        }
                    }
                } else if let Some(next) = d.blocks.get(b + 1) {
                    made.change.insert(s.uid, next.color);
                } else {
                    made.end = Some(s.uid);
                }
            }
        }
        made
    }
}
