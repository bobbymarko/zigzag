//! The stitch-out bar in the status bar: the sewing order as one stretch
//! per stop (a thread change, or a stop in the same thread such as an
//! appliqué's), each in its thread, sewn so far bright and the rest faded;
//! scrubbed by pressing or dragging along it, and stepped from stop to stop
//! At rest it's a thin line; pointed at, or while it plays, it opens up to show its stops.
//! (The buttons beside it, View › Previous Stop and Next Stop, or , and .)
//! Inside those, a stitch back and a stitch on, held to keep stepping; the
//! Left and Right arrows do the same on the canvas when nothing's selected.

use crate::app::Studio;
use crate::theme::pal_ui;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use zigzag::i18n::tr;

/// How near (in points) a press must be to where one stop ends for the
/// needle to land there exactly.
const SNAP: f32 = 4.0;

/// How long a held step waits before it steps again, and then how often
/// it steps (seconds): slow enough to follow each stitch by eye.
const HOLD_DELAY: f64 = 0.4;
const HOLD_EVERY: f64 = 1.0 / 12.0;

/// Needle point `i` (from 0) of `d`, in the order it's sewn: where it is
/// (design units, 0.1 mm), and the point the thread comes from, the one
/// before it in its run (none at a run's start, where the thread jumps or
/// is cut and comes there).
pub(crate) fn needle_point(
    d: &zigzag::design::Design,
    i: usize,
) -> Option<(zigzag::geom::P, Option<zigzag::geom::P>)> {
    let mut left = i;
    for run in d.blocks.iter().flat_map(|b| &b.runs) {
        if left < run.pts.len() {
            return Some((run.pts[left], left.checked_sub(1).map(|j| run.pts[j])));
        }
        left -= run.pts.len();
    }
    None
}

/// Find works in the whole design's sewing order, including underlay and
/// travel. Once found, the stitch-out bar owns the arrows, even with an
/// object or a point selected.
#[derive(Default)]
pub(crate) enum FindStitch {
    #[default]
    Closed,
    Input { text: String, fresh: bool },
    Found(zigzag::geom::P),
}

/// Accept the numbers shown by the stitch-out bar as well as plain digits.
/// A misplaced separator mustn't silently take us to a different needle.
fn stitch_number(text: &str, total: usize) -> Option<usize> {
    let text = text.trim();
    let digits = text.replace(',', "");
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse().ok()?;
    ((1..=total).contains(&n) && (digits == text || crate::widgets::fmt_int(n) == text)).then_some(n)
}

/// How far the crosshair's arms reach.
pub(crate) const CROSSHAIR: f32 = 14.0;

pub(crate) fn crosshair(painter: &egui::Painter, at: Pos2) {
    // A white edge against dark or red thread, a gap over the needle hole.
    for stroke in [Stroke::new(4.0, Color32::WHITE), Stroke::new(2.0, Color32::from_rgb(224, 30, 44))] {
        painter.circle_stroke(at, 6.0, stroke);
        for dir in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
            painter.line_segment([at + dir * 4.0, at + dir * CROSSHAIR], stroke);
        }
    }
}

impl Studio {
    pub(crate) fn can_find_stitch(&self) -> bool {
        self.plan_is_current() && self.stops().last().is_some_and(|&n| n > 0) && self.sewing_view().is_none()
    }

    pub(crate) fn open_find_stitch(&mut self) {
        self.playing = false;
        let n = self.ws.picked_stitch(&self.ed).or(self.player).filter(|&n| n > 0);
        let text = n.map(|n| n.to_string()).unwrap_or_default();
        self.find_stitch = FindStitch::Input { text, fresh: true };
    }

    fn locate_stitch(&mut self, n: usize, total: usize) {
        let Some((at, _)) = needle_point(&self.ed.design, n - 1) else { return };
        if self.ws.view_tools.stitch_view == crate::canvas::StitchView::Shapes {
            self.set_stitch_view(crate::canvas::StitchView::Lines);
        }
        self.fit_pending = false;
        self.ws.view.center = at;
        // The player uses None for a complete design. Keep the marker
        // even there, so the very last needle can be found too.
        self.player = (n < total).then_some(n);
        self.find_stitch = FindStitch::Found(at);
    }

    pub(crate) fn dismiss_find_stitch(&mut self, ctx: &egui::Context) -> bool {
        if matches!(self.find_stitch, FindStitch::Closed)
            || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return false;
        }
        // Cancel leaves a paused stitch-out alone. After a successful
        // search, Escape shows the whole design again.
        if matches!(self.find_stitch, FindStitch::Found(_)) {
            self.stop_play();
        }
        self.find_stitch = FindStitch::Closed;
        ctx.memory_mut(|m| m.surrender_focus(bar_id()));
        true
    }

    pub(crate) fn find_stitch_popup(&mut self, count: &egui::Response, total: usize) {
        let ctx = &count.ctx;
        if matches!(self.find_stitch, FindStitch::Closed) {
            return;
        }
        if self.playing || !count.enabled() {
            self.find_stitch = FindStitch::Closed;
            return;
        }
        let FindStitch::Input { text, fresh } = &mut self.find_stitch else {
            if !has_keys(ctx) {
                self.find_stitch = FindStitch::Closed;
            }
            return;
        };
        let mut open = true;
        let mut target = None;
        egui::Popup::from_response(count)
            .open_bool(&mut open)
            .align(egui::RectAlign::TOP)
            .gap(8.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(crate::theme::pad()))
            .show(|ui| {
                let label = ui.horizontal(|ui| {
                    let label = ui.label(egui::RichText::new(tr("Stitch number")).strong());
                    let p = pal_ui(ui);
                    let invalid = !text.is_empty() && stitch_number(text, total).is_none();
                    ui.colored_label(
                        if invalid { p.error } else { p.secondary },
                        format!("1–{}", crate::widgets::fmt_int(total)),
                    );
                    label
                }).inner;
                ui.horizontal(|ui| {
                    let out = egui::TextEdit::singleline(text)
                        .desired_width(114.0)
                        .margin(egui::Margin::symmetric(6, 4))
                        .show(ui);
                    let r = out.response.response.labelled_by(label.id);
                    let n = stitch_number(text, total);
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if crate::dialog::primary(ui, tr("Find"), n.is_some()).clicked() || enter {
                        target = n;
                    }
                    // Typing replaces the current stitch, or an invalid entry.
                    if std::mem::take(fresh) || (enter && n.is_none()) {
                        use egui::text::{CCursor, CCursorRange};
                        r.request_focus();
                        let mut state = out.state;
                        let end = CCursor::new(text.chars().count());
                        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
                        state.store(ctx, r.id);
                    }
                });
            });
        if let Some(n) = target {
            self.locate_stitch(n, total);
            ctx.memory_mut(|m| m.request_focus(bar_id()));
            ctx.request_repaint();
        } else if !open {
            self.find_stitch = FindStitch::Closed;
        }
    }
}

/// Room at either end of the bar for the needle's knob (its radius and
/// outline, with a point to spare) so it isn't cut off at the ends.
const INSET: f32 = 6.0;

/// How long the bar takes to open up as the stitch-out starts playing, and
/// to close when it stops (seconds).
const PLAY_EASE_S: f32 = 0.35;

/// How near (in points) the pointer must be to a break between stops for
/// its hover text to be the break's (what's done at the machine there).
const BREAK_HOVER: f32 = 3.0;

/// The gap (in points) between stops, with the bar opened up.
const STOP_GAP: f32 = 3.0;

/// The least of the bar a stop has (in points), half a gap either side of
/// it included: however few its stitches, it shows, the gaps all alike.
const STOP_LEAST: f32 = STOP_GAP + 3.0;

/// Where along `bar` each of `stops` (stitch numbers, from 0 to all of
/// them) is: as far as its stitches take it, but none less than `least`
/// from the next, the longer ones giving up the room. On whole pixels, so
/// that gaps of one width are drawn so.
fn stop_edges(stops: &[usize], bar: Rect, least: f32, ppp: f32) -> Vec<f32> {
    let counts: Vec<f32> = stops.windows(2).map(|w| (w[1] - w[0]) as f32).collect();
    // Those too short for their share have the least instead, which leaves
    // less to share out, and can make more of them too short.
    let mut short = vec![false; counts.len()];
    let per_stitch = loop {
        let given = short.iter().filter(|s| **s).count() as f32 * least;
        let rest: f32 = counts.iter().zip(&short).filter(|c| !c.1).map(|c| c.0).sum();
        let per = if rest > 0.0 { (bar.width() - given).max(0.0) / rest } else { 0.0 };
        let mut more = false;
        for (c, s) in counts.iter().zip(&mut short) {
            if !*s && c * per < least {
                *s = true;
                more = true;
            }
        }
        if !more {
            break per;
        }
    };
    let pixel = |x: f32| (x * ppp).round() / ppp;
    let mut x = bar.left();
    let mut edges = vec![x];
    for (c, s) in counts.iter().zip(&short) {
        x += if *s { least } else { c * per_stitch };
        // (Rounded, it can be a little past either end of the bar.)
        edges.push(pixel(x).max(bar.left()).min(bar.right()));
    }
    if let Some(last) = edges.last_mut().filter(|_| !counts.is_empty()) {
        *last = bar.right();
    }
    edges
}

/// Where stitch `i` is, between the `edges` of its stop.
fn x_at(stops: &[usize], edges: &[f32], i: usize) -> f32 {
    let k = stops.partition_point(|&s| s <= i).clamp(1, stops.len().max(2) - 1);
    let (Some((&a, &z)), Some((&l, &r))) =
        (stops.get(k - 1).zip(stops.get(k)), edges.get(k - 1).zip(edges.get(k)))
    else {
        return edges.first().copied().unwrap_or(0.0);
    };
    l + (r - l) * (i.min(z) - a) as f32 / (z - a).max(1) as f32
}

/// The stitch at `x`: [`x_at`] the other way.
fn stitch_at(stops: &[usize], edges: &[f32], x: f32) -> usize {
    let k = edges.partition_point(|&e| e <= x).clamp(1, edges.len().max(2) - 1);
    let (Some((&a, &z)), Some((&l, &r))) =
        (stops.get(k - 1).zip(stops.get(k)), edges.get(k - 1).zip(edges.get(k)))
    else {
        return 0;
    };
    let t = if r > l { ((x - l) / (r - l)).clamp(0.0, 1.0) } else { 0.0 };
    a + (t * (z - a) as f32).round() as usize
}

fn bar_id() -> egui::Id {
    egui::Id::unique("stitch-out bar")
}

/// Whether the bar has the keyboard's focus: the arrow keys are its own
/// then (a stitch back or on), not the selection's to be moved by.
pub(crate) fn has_keys(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused() == Some(bar_id()))
}

/// Whether a widget that's typed in has the keyboard. The bar, clicked,
/// has it for its arrows alone: Space, the tools' keys, Undo and the rest
/// stay what they are on the canvas.
pub(crate) fn typing(ctx: &egui::Context) -> bool {
    ctx.egui_wants_keyboard_input() && !has_keys(ctx)
}

/// Whether the pointer is on a window or a bar floating over the canvas:
/// the arrows, with nothing focused, aren't the stitch-out's there.
fn over_a_window(ctx: &egui::Context) -> bool {
    ctx.pointer_latest_pos()
        .and_then(|p| ctx.layer_id_at(p))
        .is_some_and(|l| l.order != egui::Order::Background)
}

impl Studio {
    /// Cached `(stops, stop_blocks)` computed once per plan (the core's).
    fn stops_and_blocks(&self) -> (std::sync::Arc<[usize]>, std::sync::Arc<[usize]>) {
        self.ed.stops_and_blocks()
    }

    /// Where each stop begins in the sewing order, and the end: `[0, the
    /// first block's stitches, …, all of them]`. (Blocks with no stitches
    /// add nothing.)
    pub(crate) fn stops(&self) -> std::sync::Arc<[usize]> {
        self.stops_and_blocks().0
    }

    /// How fast the design's machine sews, stitches a minute: the
    /// document's, or where it doesn't say, its machine's (one of yours or
    /// ZigZag's), or [`DEFAULT_SPM`]. What 1× plays at.
    pub(crate) fn spm(&self) -> f64 {
        self.ed
            .doc
            .settings
            .spm
            .or_else(|| self.machine().and_then(|p| p.spm))
            .unwrap_or(zigzag::document::DEFAULT_SPM)
    }

    /// Step the needle `by` stitches on (back, if less than 0) and stop
    /// playing. From the whole design (nothing being stepped), on starts
    /// from the first stitch and back from the last.
    pub(crate) fn step_stitch(&mut self, by: isize) {
        let total = self.ed.design.stitch_count();
        self.playing = false;
        if total == 0 || by == 0 {
            return;
        }
        if matches!(self.find_stitch, FindStitch::Found(_)) {
            let n = self.player.unwrap_or(total).saturating_add_signed(by).clamp(1, total);
            self.locate_stitch(n, total);
            return;
        }
        let at = match self.player.filter(|&p| p < total) {
            Some(p) => p as isize,
            None if by > 0 => 0,
            None => total as isize,
        };
        let to = (at + by).clamp(0, total as isize) as usize;
        self.player = (to < total).then_some(to);
    }

    /// Step while a step button or arrow is held (`held`: by how many
    /// stitches, none when let go): once at once, then again after
    /// [`HOLD_DELAY`], every [`HOLD_EVERY`].
    pub(crate) fn hold_step(&mut self, ctx: &egui::Context, held: Option<isize>) {
        let now = ctx.input(|i| i.time);
        match (held, self.step_hold) {
            (None, _) => self.step_hold = None,
            (Some(by), Some((was, next))) if was == by => {
                // (Held on past the last stitch, it stays there: only a
                // new press starts again from the first.)
                let done = by > 0 && self.player.is_none();
                if now >= next && !done {
                    self.step_stitch(by);
                    // (Not more than one step a frame, after a slow one.)
                    self.step_hold = Some((by, next.max(now - HOLD_EVERY) + HOLD_EVERY));
                }
            }
            (Some(by), _) => {
                self.step_stitch(by);
                self.step_hold = Some((by, now + HOLD_DELAY));
            }
        }
        if self.step_hold.is_some() {
            ctx.request_repaint();
        }
    }

    /// The arrows held to step the stitch-out, if they're its now: with
    /// the bar's focus, or on the canvas with nothing selected (with
    /// something, an object or a picture, they move it). A stitch each,
    /// ten with Shift. Asked by the canvas's keys (`layout_shortcuts`),
    /// so never while a window that takes the keys is up.
    pub(crate) fn step_keys(&self, ctx: &egui::Context) -> Option<isize> {
        // A modal can own the keyboard even when none of its fields has focus.
        if ctx.memory(|m| m.top_modal_layer().is_some()) || self.ed.design.stitch_count() == 0 {
            return None;
        }
        let theirs = has_keys(ctx)
            || (!ctx.egui_wants_keyboard_input()
                && !over_a_window(ctx)
                && self.sel_indices().is_empty()
                && self.ed.selected_images().is_empty()
                && self.ws.path_edit.selected.is_empty());
        if !theirs {
            return None;
        }
        ctx.input(|i| {
            let m = i.modifiers;
            if m.command || m.alt {
                return None;
            }
            let n = if m.shift { 10 } else { 1 };
            let held = |k| i.key_down(k) || i.key_pressed(k);
            match (held(egui::Key::ArrowLeft), held(egui::Key::ArrowRight)) {
                (true, false) => Some(-n),
                (false, true) => Some(n),
                _ => None,
            }
        })
    }

    /// Move the needle to where the next stop begins (where the machine
    /// stops for it), or back to where this one or the last one began. Past
    /// the last stop it's the whole design.
    pub(crate) fn jump_stop(&mut self, forward: bool) {
        self.find_stitch = FindStitch::Closed;
        let stops = self.stops();
        let total = *stops.last().unwrap_or(&0);
        let pos = self.player.unwrap_or(total).min(total);
        let to = if forward {
            stops.iter().copied().find(|&s| s > pos).unwrap_or(total)
        } else {
            stops.iter().rev().copied().find(|&s| s < pos).unwrap_or(0)
        };
        self.playing = false;
        self.player = (to < total).then_some(to);
    }

    /// The bar, `width` wide.
    pub(crate) fn stitch_bar(&mut self, ui: &mut egui::Ui, width: f32) {
        let p = pal_ui(ui);
        let (stops, blocks) = self.stops_and_blocks();
        let total = *stops.last().unwrap_or(&0);
        let enabled = total > 0;
        // (Under a name of its own: what else the arrow keys do, moving
        // the selection, asks whether the bar has them: `has_keys`.)
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
        let resp = ui.interact(
            rect,
            bar_id(),
            if enabled {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        let pos = self.player.unwrap_or(total).min(total);
        resp.widget_info(|| {
            let mut info =
                egui::WidgetInfo::labeled(egui::Role::Slider, enabled, tr("Stitch position"));
            info.value = Some(pos as f64);
            info
        });
        // At rest a thin line; pointed at or dragged, or while the
        // stitch-out plays, it opens up to show its stops and the needle's
        // knob.
        // (Quick under the pointer, so it's there to be pressed; a slower
        // ease as playing starts and stops, which is seen and not waited
        // for. Whichever has it further open.)
        let in_hand = ui.ctx().animate_bool_with_time(
            resp.id.with("open"),
            enabled && (resp.hovered() || resp.dragged() || resp.is_pointer_button_down_on()),
            0.12,
        );
        let playing = ui.ctx().animate_bool_with_time_and_easing(
            resp.id.with("playing"),
            enabled && self.playing,
            PLAY_EASE_S,
            egui::emath::easing::cubic_in_out,
        );
        let open = in_hand.max(playing);
        let lerp = |a: f32, b: f32| a + (b - a) * open;
        // The bar itself, inset so the needle's knob fits at either end.
        let bar = Rect::from_center_size(rect.center(), Vec2::new(width - 2.0 * INSET, lerp(3.0, 8.0)));
        // (Room for a gap between stops, opened up, when they're not too
        // many for one. Each has its place whether or not it's open: they
        // don't move as it opens.)
        let gaps = bar.width() / (stops.len() as f32) > STOP_LEAST + 1.0;
        let edges = stop_edges(&stops, bar, if gaps { STOP_LEAST } else { 0.0 }, ui.pixels_per_point());
        let x_of = |i: usize| x_at(&stops, &edges, i);

        // Pressed or dragged: the needle goes there, onto a stop's end when
        // that's within a few points.
        if enabled
            && (resp.is_pointer_button_down_on() || resp.dragged())
            && let Some(at) = resp.interact_pointer_pos()
        {
            self.find_stitch = FindStitch::Closed;
            let snapped = stops
                .iter()
                .copied()
                .filter(|&s| (x_of(s) - at.x).abs() <= SNAP)
                .min_by(|&a, &b| (x_of(a) - at.x).abs().total_cmp(&(x_of(b) - at.x).abs()));
            let to = snapped.unwrap_or_else(|| {
                stitch_at(&stops, &edges, at.x)
            });
            self.playing = false;
            self.player = (to < total).then_some(to);
        }
        // (A press gives it the keyboard, as a slider's does.)
        if enabled && resp.is_pointer_button_down_on() && !resp.has_focus() {
            resp.request_focus();
        }
        // With the keyboard's focus, the arrows step it a stitch (ten with
        // Shift: see `step_keys`), Home and End go to either end.
        if enabled && resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let to = ui.input(|i| {
                if i.key_pressed(egui::Key::Home) {
                    Some(0)
                } else if i.key_pressed(egui::Key::End) {
                    Some(total)
                } else {
                    None
                }
            });
            if let Some(to) = to {
                self.find_stitch = FindStitch::Closed;
                self.playing = false;
                self.player = (to < total).then_some(to);
            }
        }
        let pos = self.player.unwrap_or(total).min(total);

        let painter = ui.painter_at(rect);
        if !enabled {
            painter.rect_filled(bar, 2.0, p.hover);
            return;
        }
        let gap = if gaps { STOP_GAP * open } else { 0.0 };
        let round = lerp(1.5, 2.0);
        // Where the pointer is along the bar: over it, or dragging the
        // needle (even off it, then at the nearer end).
        let hover_x = if resp.dragged() || resp.is_pointer_button_down_on() {
            resp.interact_pointer_pos()
                .map(|h| h.x.clamp(bar.left(), bar.right()))
        } else {
            resp.hover_pos().map(|h| h.x)
        };
        // Over a break between two stops (where the machine stops), or
        // else over a stop.
        // (A break's reach is no more than half the shorter stop beside
        // it: a short stop is still pointed at across most of itself, and
        // the bar's end, past a short last stop, isn't taken for the
        // break before it.)
        let reach = |j: usize| {
            let side = |a: usize, b: usize| (x_of(stops[b]) - x_of(stops[a])) / 2.0;
            BREAK_HOVER.min(side(j - 1, j)).min(side(j, j + 1))
        };
        let near_break = hover_x.and_then(|hx| {
            (1..stops.len() - 1)
                .filter(|&j| (x_of(stops[j]) - hx).abs() <= reach(j))
                // (At the end of the bar it's the last stop, all sewn.)
                .filter(|_| hx < bar.right())
                .min_by(|&a, &b| {
                    (x_of(stops[a]) - hx).abs().total_cmp(&(x_of(stops[b]) - hx).abs())
                })
        });
        let mut hovered = None;
        for (k, (&bi, w)) in blocks.iter().zip(stops.windows(2)).enumerate() {
            let b = &self.ed.design.blocks[bi];
            let (a, z) = (w[0], w[1]);
            // (The same between any two: the shortest has room for it.)
            let trim = gap / 2.0;
            let seg = Rect::from_x_y_ranges(
                x_of(a) + if k == 0 { 0.0 } else { trim }
                    ..=x_of(z) - if z == total { 0.0 } else { trim },
                bar.y_range(),
            );
            let c = Color32::from_rgb(b.color[0], b.color[1], b.color[2]);
            // Faded where it's still to sew, bright where it's sewn (and
            // quieter at rest).
            painter.rect_filled(seg, round, c.gamma_multiply(lerp(0.22, 0.3)));
            // (Not while the needle is still in the gap before it.)
            if x_of(pos) > seg.min.x {
                let mut sewn = seg;
                sewn.max.x = sewn.max.x.min(x_of(pos));
                painter.rect_filled(sewn, round, c.gamma_multiply(lerp(0.75, 1.0)));
            }
            // (An edge, for a thread near the bar's own color.)
            painter.rect_stroke(
                seg,
                round,
                Stroke::new(1.0, Color32::from_black_alpha((30.0 * open) as u8)),
                egui::StrokeKind::Inside,
            );
            if hover_x.is_some_and(|x| {
                x >= x_of(a) && if z == total { x <= bar.right() } else { x < x_of(z) + gap }
            }) {
                hovered = Some(k);
            }
        }
        // The break pointed at: a mark across it.
        if let Some(j) = near_break.filter(|_| open > 0.5) {
            let bx = x_of(stops[j]);
            painter.line_segment(
                [Pos2::new(bx, bar.top() - 3.0), Pos2::new(bx, bar.bottom() + 3.0)],
                Stroke::new(2.0, p.secondary),
            );
        }
        // The needle: a short mark at rest (none at the end, the whole
        // design), the line and knob when open.
        let x = x_of(pos);
        let reach = lerp(if pos < total { 5.0 } else { 0.0 }, 8.0);
        if reach > 0.0 {
            painter.line_segment(
                [Pos2::new(x, rect.center().y - reach), Pos2::new(x, rect.center().y + reach)],
                Stroke::new(lerp(1.5, 2.0), p.text.gamma_multiply(lerp(0.7, 1.0))),
            );
        }
        if open > 0.0 {
            painter.circle(
                Pos2::new(x, rect.center().y),
                4.0 * open,
                // Solid at the end: the whole design sewn.
                if pos >= total { p.text } else { p.toolbar },
                Stroke::new(1.5, p.text.gamma_multiply(open)),
            );
        }

        let tip = match (near_break, hovered) {
            (Some(j), _) => Some(self.break_tip(&blocks, j)),
            (None, Some(k)) => Some(self.stop_tip(&blocks, k)),
            _ => None,
        };
        // At once, by the pointer (a tooltip that waits for the pointer to
        // rest would hardly ever show on something moved along), and while
        // the needle is dragged.
        if let (Some(tip), Some(x)) = (tip, hover_x) {
            self.tip_area(ui, resp.id.with("tip"), &tip, x, rect.top() - 4.0);
        }
    }

    /// The design's blocks that have stitches, one per stop on the bar.
    #[cfg(test)]
    fn stop_blocks(&self) -> std::sync::Arc<[usize]> {
        self.stops_and_blocks().1
    }

    /// A thread's name, as the Threads panel gives it.
    fn thread_name(&self, c: [u8; 3]) -> String {
        let (_, name, number) = crate::threads::named(self.brand, c);
        crate::threads::label(name, number)
    }

    /// A stop's hover text: just its thread.
    fn stop_tip(&self, blocks: &[usize], k: usize) -> Tip {
        Tip::Thread(self.ed.design.blocks[blocks[k]].color)
    }

    /// A break's hover text: the thread before and after it (the stretch
    /// either side can be too short to make out), or what's done at the
    /// machine there in the same thread.
    fn break_tip(&self, blocks: &[usize], j: usize) -> Tip {
        let (before, after) = (blocks[j - 1], blocks[j]);
        let (from, to) = (self.ed.design.blocks[before].color, self.ed.design.blocks[after].color);
        if from != to {
            Tip::Change(from, to)
        } else {
            use zigzag::params::AppliqueStep;
            let said = match self.applique_step(before) {
                Some(AppliqueStep::Material) => tr("Cut the piece out"),
                Some(AppliqueStep::Placement) => tr("Place the fabric"),
                Some(AppliqueStep::TackDown) => tr("Trim the fabric"),
                _ if self.ed.design.sewn_apart(after) => tr("Put the appliqué fabric in"),
                _ => tr("Pause"),
            };
            Tip::Do(said.to_string())
        }
    }

    /// The tooltip, centred on `x` with its bottom at `bottom`. Laid out
    /// here first, so it's placed by its size this frame: an area placed by
    /// its bottom would use last frame's size, and for a frame a tooltip
    /// that just grew a line would hang over the bar.
    fn tip_area(&self, ui: &egui::Ui, id: egui::Id, tip: &Tip, x: f32, bottom: f32) {
        const SWATCH: f32 = 10.0;
        const GAP: f32 = 6.0;
        const DIVIDER: f32 = 16.0;
        let galley = |text: String| {
            egui::WidgetText::from(text).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
        };
        // Each line: (swatch, text).
        let lines: Vec<(Option<[u8; 3]>, std::sync::Arc<egui::Galley>)> = match tip {
            Tip::Thread(c) => vec![(Some(*c), galley(self.thread_name(*c)))],
            Tip::Change(a, b) => vec![
                (Some(*a), galley(self.thread_name(*a))),
                (Some(*b), galley(self.thread_name(*b))),
            ],
            Tip::Do(what) => vec![(None, galley(what.clone()))],
        };
        let line_w = |l: &(Option<[u8; 3]>, std::sync::Arc<egui::Galley>)| {
            l.1.size().x + if l.0.is_some() { SWATCH + GAP } else { 0.0 }
        };
        let line_h = |l: &(Option<[u8; 3]>, std::sync::Arc<egui::Galley>)| l.1.size().y.max(SWATCH);
        let inner = Vec2::new(
            lines.iter().map(line_w).fold(0.0, f32::max),
            lines.iter().map(line_h).sum::<f32>() + DIVIDER * (lines.len() - 1) as f32,
        );
        let style = ui.style();
        let margin = style.spacing.menu_margin;
        let stroke = style.visuals.window_stroke.width;
        let outer = inner + margin.sum() + Vec2::splat(2.0 * stroke);
        let screen = ui.ctx().content_rect();
        let left = (x - outer.x / 2.0).clamp(screen.left(), (screen.right() - outer.x).max(screen.left()));
        egui::Area::new(id)
            .order(egui::Order::Tooltip)
            .fixed_pos(Pos2::new(left, bottom - outer.y))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let (r, _) = ui.allocate_exact_size(inner, Sense::hover());
                    let mut y = r.top();
                    for (k, l) in lines.iter().enumerate() {
                        if k > 0 {
                            // The divider, a down arrow on it.
                            let mid = y + DIVIDER / 2.0;
                            let line = ui.visuals().widgets.noninteractive.bg_stroke;
                            let fill = ui.visuals().window_fill;
                            let arrow = Rect::from_center_size(Pos2::new(r.center().x, mid), Vec2::splat(12.0));
                            ui.painter().hline(r.x_range(), mid, line);
                            ui.painter().rect_filled(arrow.expand(3.0), 0.0, fill);
                            crate::icons::paint(
                                ui.painter(),
                                arrow,
                                crate::icons::Icon::ArrowDown,
                                ui.visuals().weak_text_color(),
                            );
                            y += DIVIDER;
                        }
                        let h = line_h(l);
                        let mut tx = r.left();
                        if let Some(c) = l.0 {
                            let sw = Rect::from_min_size(Pos2::new(tx, y + (h - SWATCH) / 2.0), Vec2::splat(SWATCH));
                            ui.painter().rect_filled(sw, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                            ui.painter().rect_stroke(
                                sw,
                                2.0,
                                Stroke::new(1.0, Color32::from_black_alpha(40)),
                                egui::StrokeKind::Inside,
                            );
                            tx += SWATCH + GAP;
                        }
                        let text = Rect::from_min_size(Pos2::new(tx, y + (h - l.1.size().y) / 2.0), l.1.size());
                        ui.put(text, egui::Label::new(egui::WidgetText::Galley(l.1.clone())));
                        y += h;
                    }
                });
            });
    }

    /// The step of an appliqué block `k` ends with, the appliqué whole or
    /// broken apart. (Not the plan's `applique_steps`, which leaves out a
    /// placement line sewn on from an object before it.)
    fn applique_step(&self, k: usize) -> Option<zigzag::params::AppliqueStep> {
        use zigzag::params::Kind;
        let shapes = &self.ed.design.block_shapes;
        let i = *shapes.get(k)?.last()?;
        let p = &self.ed.doc.shapes.get(i)?.params;
        if p.kind != Some(Kind::Applique) {
            return None;
        }
        p.step.or_else(|| {
            let nth = shapes[..=k].iter().filter(|v| v.contains(&i)).count();
            p.applique_steps().get(nth - 1).copied()
        })
    }
}

/// What the bar's tooltip shows.
#[derive(Clone, Debug, PartialEq)]
enum Tip {
    /// A stop's thread.
    Thread([u8; 3]),
    /// A break where the thread changes: from, to.
    Change([u8; 3], [u8; 3]),
    /// A break in the same thread: what's done at the machine.
    Do(String),
}

#[cfg(test)]
mod tests {
    use crate::app::Studio;
    use eframe::egui::Vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;

    fn studio() -> Harness<'static, Studio> {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        for _ in 0..400 {
            h.run_steps(1);
            if !h.state().ed.planner.pending && h.state().ed.design.stitch_count() > 0 {
                break;
            }
        }
        h
    }

    #[test]
    fn a_path_being_drawn_keeps_its_keys_with_the_bar_clicked() {
        use crate::app::Tool;
        use eframe::egui::Key;
        use zigzag::geom::P;
        for tool in [Tool::Pen, Tool::Column, Tool::Curvature] {
            for focus in [false, true] {
                let mut h = studio();
                h.state_mut().set_tool(tool);
                h.run_steps(3);
                h.state_mut().set_selection(&[0]);
                let at = [P::new(0.0, 0.0), P::new(50.0, 0.0), P::new(50.0, 50.0)];
                let tools = &mut h.state_mut().ws;
                match tool {
                    Tool::Pen => tools.view_tools.pen.extend(at.map(zigzag::bezier::Anchor::corner)),
                    Tool::Column => tools.column.pts.extend(at.map(|p| (p, true))),
                    _ => tools.view_tools.curve.pts.extend(at.map(|p| (p, true))),
                }
                if focus {
                    h.ctx.memory_mut(|m| m.request_focus(super::bar_id()));
                }
                h.run_steps(2);
                let objects = h.state().ed.doc.shapes.len();
                h.key_press(Key::Backspace);
                h.run_steps(3);
                let ws = &h.state().ws;
                let left = match tool {
                    Tool::Pen => ws.view_tools.pen.len(),
                    Tool::Column => ws.column.pts.len(),
                    _ => ws.view_tools.curve.pts.len(),
                };
                assert_eq!((left, h.state().ed.doc.shapes.len()), (2, objects), "{tool:?}, bar clicked: {focus}");
            }
        }
    }

    #[test]
    fn a_plan_that_gets_shorter_than_where_its_playing_ends_there() {
        let mut h = studio();
        let total = h.state().ed.design.stitch_count();
        let s = h.state_mut();
        (s.player, s.playing) = (Some(total - 5), true);
        s.ed.design.blocks.truncate(1);
        assert!(s.ed.design.stitch_count() < total - 5);
        s.follow_plan(total);
        assert_eq!((s.player, s.playing), (None, false));
        // One it's still inside of goes on.
        (s.player, s.playing) = (Some(3), true);
        s.follow_plan(total);
        assert_eq!((s.player, s.playing), (Some(3), true));
    }

    #[test]
    fn find_stitch_accepts_displayed_numbers_and_rejects_invalid_input() {
        use super::stitch_number;
        assert_eq!(stitch_number(" 1,234 ", 1234), Some(1234));
        assert_eq!(stitch_number("001", 1), Some(1));
        for bad in ["", "0", "-1", "+1", "1235", "1,23", "1.2", "ab", "1000000000000000000000"] {
            assert_eq!(stitch_number(bad, 1234), None, "{bad}");
        }
        let s = Studio::with_file(None, None);
        let find = crate::commands::Action::FindStitch;
        assert!(!s.action_enabled(find));
        assert!(!s.action_enabled_with(find, &s.menu_state()));
    }

    #[test]
    fn find_stitch_tracks_the_needle_across_colors_without_moving_the_selection() {
        use eframe::egui::{Event, Key, Modifiers};
        let mut h = studio();
        h.state_mut().set_selection(&[0]);
        h.run_steps(3);
        let stop = h.state().stops()[1];
        let scale = h.state().ws.view.scale;
        let before = h.state().ed.doc.rev();
        let at = |s: &Studio, n: usize| {
            let p = s.ed.design.blocks.iter().flat_map(|b| &b.runs)
                .flat_map(|r| &r.pts).nth(n - 1).unwrap();
            assert_eq!(s.player, Some(n));
            assert!(matches!(s.find_stitch, super::FindStitch::Found(q) if q == *p));
            assert_eq!(s.ws.view.center, *p);
            assert_eq!(s.ws.view.scale, scale);
        };
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
        h.run_steps(3);
        h.event(Event::Text(crate::widgets::fmt_int(stop)));
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(3);
        at(h.state(), stop);
        assert!(super::has_keys(&h.ctx));
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        at(h.state(), stop + 1);
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        h.run_steps(2);
        at(h.state(), stop - 9);
        h.key_press(Key::Escape);
        h.run_steps(2);
        let s = h.state();
        assert!(matches!(s.find_stitch, super::FindStitch::Closed));
        assert_eq!(s.player, None);
        assert_eq!(s.sel_indices(), vec![0]);
        assert_eq!(s.ed.doc.rev(), before);
    }

    /// The number's beside the crosshair, as it is on a point the pointer
    /// rests on: clear of the needle, on the canvas, and gone with it.
    #[test]
    fn a_found_stitch_has_its_number_beside_it() {
        use eframe::egui::{Color32, Key, Rect, Shape};
        let tab = |h: &Harness<'_, Studio>| -> Option<Rect> {
            h.output().shapes.iter().find_map(|c| match &c.shape {
                Shape::Rect(r) if r.fill == Color32::from_rgb(0, 101, 216) => Some(r.rect),
                _ => None,
            })
        };
        let says = |h: &Harness<'_, Studio>, n: usize| {
            let r = tab(h).expect("its tab");
            let number = crate::widgets::fmt_int(n);
            h.output().shapes.iter().any(|c| {
                matches!(&c.shape, Shape::Text(t) if t.galley.text() == number && r.contains(t.visual_bounding_rect().center()))
            })
        };
        let needle = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let super::FindStitch::Found(p) = s.find_stitch else { panic!("not found") };
            s.ws.view.to_screen(s.ws.canvas_rect, p)
        };
        let mut h = studio();
        assert!(tab(&h).is_none());
        let total = h.state().ed.design.stitch_count();
        assert!(total > 1000);
        h.state_mut().locate_stitch(total - 1, total);
        h.ctx.memory_mut(|m| m.request_focus(super::bar_id()));
        h.run_steps(3);
        assert!(says(&h, total - 1));
        assert!(tab(&h).unwrap().left() > needle(&h).x + super::CROSSHAIR);
        // The next one, which is the last: the whole design is showing.
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        assert!(h.state().player.is_none() && says(&h, total));
        // At the canvas's right edge it's on the left.
        let (rect, at) = (h.state().ws.canvas_rect, needle(&h));
        let view = &mut h.state_mut().ws.view;
        let edge = eframe::egui::pos2(rect.right() - 20.0, at.y);
        let across = view.to_design(rect, edge) - view.to_design(rect, at);
        view.center = view.center - across;
        h.run_steps(3);
        assert!(says(&h, total));
        assert!(tab(&h).unwrap().right() < needle(&h).x - super::CROSSHAIR);
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert!(tab(&h).is_none());
    }

    #[test]
    fn find_stitch_from_the_count_includes_both_ends_and_cancels_invalid_input() {
        use crate::canvas::StitchView;
        use crate::commands::Action;
        use eframe::egui::{Event, Key};
        let mut h = studio();
        h.state_mut().set_stitch_view(StitchView::Shapes);
        h.run_steps(3);
        let total = h.state().ed.design.stitch_count();
        let count = crate::widgets::fmt_int(total);
        h.get_by_label(&format!("{count} / {count}")).click();
        h.run_steps(3);
        let center = h.state().ws.view.center;
        h.event(Event::Text("0".into()));
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(h.state().ws.view.center, center);
        assert_eq!(h.state().view_shown(), StitchView::Shapes);
        assert!(h.query_by_label("Find").is_some());
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.query_by_label("Find").is_none());
        for (n, key) in [(1, Key::ArrowLeft), (total, Key::ArrowRight)] {
            // Playback temporarily shows Thread even if Shapes is selected.
            if n == total {
                let s = h.state_mut();
                s.set_stitch_view(StitchView::Shapes);
                s.player = Some(3);
                s.playing = true;
            }
            h.state_mut().run_action(Action::FindStitch);
            h.run_steps(3);
            assert!(!h.state().playing);
            h.event(Event::Text(n.to_string()));
            h.run_steps(2);
            h.get_by_label("Find").click();
            h.run_steps(3);
            h.key_press(key);
            h.run_steps(2);
            let s = h.state();
            let (p, _) = super::needle_point(&s.ed.design, n - 1).unwrap();
            assert_eq!(s.view_shown(), StitchView::Lines);
            assert_eq!(s.player.unwrap_or(total), n);
            assert!(matches!(s.find_stitch, super::FindStitch::Found(q) if q == p));
            assert_eq!(s.ws.view.center, p);
        }
        h.state_mut().run_action(Action::PlayPause);
        h.run_steps(2);
        assert!(matches!(h.state().find_stitch, super::FindStitch::Closed));
    }

    /// However few a stop's stitches, it shows, with the same gap beside
    /// it as any other; and a press finds the stitch that's drawn there.
    #[test]
    fn the_gaps_are_alike_however_short_the_stops() {
        use super::{STOP_GAP, STOP_LEAST, stitch_at, stop_edges, x_at};
        use eframe::egui::{Rect, pos2};
        let stops = [0, 9000, 9700, 9710, 9711, 9760, 9765, 20000];
        for (left, ppp) in [(0.0, 1.0), (103.4, 1.0), (103.4, 2.0), (17.3, 1.5)] {
            let bar = Rect::from_min_size(pos2(left, 0.0), eframe::egui::vec2(142.0, 8.0));
            let edges = stop_edges(&stops, bar, STOP_LEAST, ppp);
            assert_eq!((edges[0], edges[stops.len() - 1]), (bar.left(), bar.right()));
            for (k, w) in edges.windows(2).enumerate() {
                // (To within a pixel: they're on whole ones.)
                assert!(w[1] - w[0] >= STOP_LEAST - 1.01 / ppp, "stop {k}: {edges:?}");
                assert!(w[1] - w[0] - STOP_GAP > 1.0, "stop {k} shows: {edges:?}");
            }
            for e in &edges[1..stops.len() - 1] {
                assert!((e * ppp - (e * ppp).round()).abs() < 0.01, "{e} at {ppp}");
            }
            let mut before = f32::MIN;
            for i in 0..=20000 {
                let x = x_at(&stops, &edges, i);
                assert!(x >= before && x <= bar.right() + 0.01, "{i} at {x}, after {before}");
                before = x;
            }
            for (k, &s) in stops.iter().enumerate() {
                assert!((x_at(&stops, &edges, s) - edges[k]).abs() < 0.01);
            }
            for i in [0, 5, 4500, 9704, 9710, 9740, 15000, 20000] {
                let back = stitch_at(&stops, &edges, x_at(&stops, &edges, i));
                assert!(back.abs_diff(i) <= 1, "{i} came back {back}");
            }
            assert_eq!(stitch_at(&stops, &edges, bar.left() - 50.0), 0);
            assert_eq!(stitch_at(&stops, &edges, bar.right() + 50.0), 20000);
        }
        // No room for gaps, and nothing to sew: as far as the stitches go.
        let bar = Rect::from_min_size(pos2(0.0, 0.0), eframe::egui::vec2(100.0, 8.0));
        assert_eq!(stop_edges(&[0, 25, 100], bar, 0.0, 1.0), [0.0, 25.0, 100.0]);
        assert_eq!(x_at(&[0], &stop_edges(&[0], bar, STOP_LEAST, 1.0), 0), 0.0);
        assert_eq!(stitch_at(&[0], &[0.0], 40.0), 0);
    }

    #[test]
    fn with_the_keyboard_the_arrows_move_the_needle_a_stitch() {
        use eframe::egui::{Key, Modifiers};
        let mut h = studio();
        let total = h.state().ed.design.stitch_count();
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let at = format!("{:?}", h.state().ed.doc.shapes[0].geometry);
        h.get_by_label("Stitch position").focus();
        h.run_steps(2);
        assert!(super::has_keys(&h.ctx));
        h.key_press(Key::ArrowLeft);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(total - 1));
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(total - 11));
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(total - 10));
        h.key_press(Key::Home);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(0));
        h.key_press(Key::End);
        h.run_steps(2);
        assert_eq!(h.state().player, None);
        // (The bar's keys, not the selection's: nothing was moved.)
        assert_eq!(format!("{:?}", h.state().ed.doc.shapes[0].geometry), at);
    }

    mod playback_regressions {
        use super::studio;
        use eframe::egui::{Event, Key, PointerButton};
        use egui_kittest::kittest::Queryable;

        #[test]
        fn settings_keeps_the_arrow_keys() {
            let mut h = studio();
            h.state_mut().set_selection(&[]);
            h.state_mut().open_settings(crate::settings::Section::Machines);
            h.run_steps(4);
            assert!(h.ctx.memory(|m| m.top_modal_layer().is_some()));
            h.key_press(Key::ArrowRight);
            h.run_steps(2);
            assert_eq!(h.state().player, None);
        }

        #[test]
        fn a_click_between_frames_steps_once() {
            let mut h = studio();
            h.run_steps(3);
            let pos = h.get_by_label("Next Stitch").rect().center();
            h.hover_at(pos);
            h.run_steps(2);
            // Both events arrive in one frame when the UI is busy.
            for pressed in [true, false] {
                h.input_mut().events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            h.run_steps(3);
            assert_eq!(h.state().player, Some(1));
            h.get_by_label("Next Stitch").click_modifiers(eframe::egui::Modifiers::SHIFT);
            h.run_steps(3);
            assert_eq!(h.state().player, Some(11));
            h.get_by_label("Previous Stitch").click();
            h.run_steps(3);
            assert_eq!(h.state().player, Some(10));
        }

        #[test]
        fn accesskit_activates_next_stitch() {
            let mut h = studio();
            h.run_steps(3);
            h.get_by_label("Next Stitch").click_accesskit();
            h.run_steps(3);
            assert_eq!(h.state().player, Some(1));
        }

        #[test]
        fn enter_activates_the_focused_step_button() {
            let mut h = studio();
            h.run_steps(3);
            h.get_by_label("Next Stitch").focus();
            h.run_steps(2);
            assert!(h.ctx.egui_wants_keyboard_input());
            h.key_press(Key::Enter);
            h.run_steps(3);
            assert_eq!(h.state().player, Some(1));
        }

        #[test]
        fn clicking_the_bar_gives_it_the_arrows_even_with_a_selection() {
            let mut h = studio();
            h.state_mut().set_selection(&[0]);
            h.run_steps(3);
            h.get_by_label("Stitch position").click();
            h.run_steps(3);
            assert!(crate::stitch_bar::has_keys(&h.ctx));
            let at = h.state().player.unwrap();
            h.key_press(Key::ArrowRight);
            h.run_steps(3);
            assert_eq!(h.state().player, Some(at + 1));
        }

        #[test]
        fn the_clicked_bar_leaves_the_other_keys_what_they_were() {
            let mut h = studio();
            h.state_mut().set_selection(&[]);
            h.run_steps(3);
            h.get_by_label("Stitch position").click();
            h.run_steps(3);
            assert!(crate::stitch_bar::has_keys(&h.ctx));
            assert!(!crate::stitch_bar::typing(&h.ctx));
            // A tool's key, as on the canvas.
            let pen = crate::shortcuts::bindings()
                .into_iter()
                .find(|b| b.target.action() == Some(crate::commands::Action::Tool(crate::app::Tool::Pen)))
                .and_then(|b| b.default)
                .unwrap();
            h.key_press(pen.key);
            h.run_steps(3);
            assert_eq!(h.state().ws.tool, crate::app::Tool::Pen);
            // And Space plays from where the bar was clicked.
            h.state_mut().set_tool(crate::app::Tool::Select);
            h.get_by_label("Stitch position").click();
            h.run_steps(3);
            assert!(!h.state().playing);
            h.key_press(Key::Space);
            h.run_steps(2);
            assert!(h.state().playing, "Space plays");
        }

        #[test]
        fn held_past_the_last_stitch_it_stays_there() {
            let mut h = studio();
            let ctx = h.ctx.clone();
            let total = h.state().ed.design.stitch_count();
            let s = h.state_mut();
            s.player = Some(total - 2);
            s.hold_step(&ctx, Some(1));
            assert_eq!(s.player, Some(total - 1));
            for _ in 0..4 {
                s.step_hold = s.step_hold.map(|(by, _)| (by, f64::MIN));
                s.hold_step(&ctx, Some(1));
                assert_eq!(s.player, None, "the whole design, and no further");
            }
            // Let go and pressed again: from the first stitch.
            s.hold_step(&ctx, None);
            s.hold_step(&ctx, Some(1));
            assert_eq!(s.player, Some(1));
        }

        #[test]
        fn the_arrows_over_an_open_window_dont_step() {
            let mut h = studio();
            h.state_mut().set_selection(&[]);
            h.state_mut().run_action(crate::commands::Action::PrintTemplate);
            h.run_steps(4);
            assert!(h.state().template.is_some());
            let on = h.get_by_label("Cancel").rect().center();
            h.hover_at(on);
            h.run_steps(2);
            h.key_press(Key::ArrowRight);
            h.run_steps(2);
            assert_eq!(h.state().player, None);
        }

        #[test]
        fn an_older_machine_restored_by_sync_uses_its_models_speed() {
            let mut h = studio();
            let v = serde_json::json!({ "machines": [
                { "id": "my-xj1", "name": "My XJ1", "hoops": ["100x100"],
                  "based_on": "brother-stellaire-xj1" },
                { "id": "custom-xj1", "name": "Custom XJ1", "hoops": ["100x100"],
                  "based_on": "brother-stellaire-xj1", "spm": 650 }
            ] });
            h.state_mut().ws.machines.set_mine_json(&v);
            h.state_mut().choose_machine(Some("my-xj1"));
            assert_eq!(h.state().spm(), 1050.0);
            h.state_mut().choose_machine(Some("custom-xj1"));
            assert_eq!(h.state().spm(), 650.0);
        }

        #[test]
        fn ns1850d_uses_the_embroidery_speed() {
            let mut h = studio();
            h.state_mut().choose_machine(Some("brother-ns1850d"));
            assert_eq!(h.state().spm(), 400.0);
        }

        #[test]
        fn dream_machine_2_uses_the_embroidery_speed() {
            let mut h = studio();
            h.state_mut().choose_machine(Some("brother-dream-machine-2"));
            assert_eq!(h.state().spm(), 1050.0);
        }
    }

    #[test]
    fn the_needle_steps_a_stitch_at_a_time() {
        let mut h = studio();
        let total = h.state().ed.design.stitch_count();
        // From the whole design, on is from the first stitch…
        h.state_mut().step_stitch(1);
        assert_eq!(h.state().player, Some(1));
        h.state_mut().step_stitch(-5);
        assert_eq!(h.state().player, Some(0));
        // …and back from the last.
        h.state_mut().player = None;
        h.state_mut().step_stitch(-1);
        assert_eq!(h.state().player, Some(total - 1));
        // Past the last, it's the whole design again.
        h.state_mut().step_stitch(10);
        assert_eq!(h.state().player, None);
        // Playing, a step pauses it.
        h.state_mut().toggle_play();
        h.state_mut().step_stitch(1);
        assert!(!h.state().playing);
    }

    #[test]
    fn the_arrows_step_on_the_canvas_with_nothing_selected() {
        use eframe::egui::{Key, Modifiers};
        let mut h = studio();
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(1));
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(11));
        h.key_press(Key::ArrowLeft);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(10));
        // With something selected, they're its: it's moved, not stepped.
        h.state_mut().set_selection(&[0]);
        h.run_steps(2);
        let at = format!("{:?}", h.state().ed.doc.shapes[0].geometry);
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().player, Some(10));
        assert_ne!(format!("{:?}", h.state().ed.doc.shapes[0].geometry), at);
    }

    #[test]
    fn the_arrows_move_a_selected_picture_and_leave_a_window_alone() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use eframe::egui::Key;
        let mut h = studio();
        h.state_mut().set_selection(&[]);
        let png = vectorcraft_trace::Raster::from_fn(4, 2, |_, _| [200, 100, 50, 255]).encode_png();
        let src: std::sync::Arc<str> =
            format!("data:image/png;base64,{}", STANDARD.encode(png)).into();
        let mut id = String::new();
        h.state_mut()
            .structural(|d| {
                id = d.add_reference(src.clone(), 200., 100.)?;
                Ok(())
            })
            .unwrap();
        h.state_mut().set_selection_ids(&[crate::layout::SelectionId::Image(id)]);
        h.run_steps(2);
        let at = h.state().ed.doc.images().unwrap()[0].bounds();
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().player, None, "the picture's, not the stitch-out's");
        assert_ne!(h.state().ed.doc.images().unwrap()[0].bounds().min, at.min, "moved");
        // A window that takes the keys (Designs) has them.
        h.state_mut().set_selection(&[]);
        h.state_mut().library.open = true;
        h.run_steps(2);
        h.key_press(Key::ArrowRight);
        h.run_steps(2);
        assert_eq!(h.state().player, None, "the window's");
    }

    #[test]
    fn only_the_main_button_steps() {
        let mut h = studio();
        h.run_steps(2);
        let at = h.get_by_label("Next Stitch").rect().center();
        h.event(eframe::egui::Event::PointerButton {
            pos: at,
            button: eframe::egui::PointerButton::Secondary,
            pressed: true,
            modifiers: Default::default(),
        });
        h.run_steps(2);
        h.event(eframe::egui::Event::PointerButton {
            pos: at,
            button: eframe::egui::PointerButton::Secondary,
            pressed: false,
            modifiers: Default::default(),
        });
        h.run_steps(2);
        assert_eq!(h.state().player, None, "a right click isn't a step");
        h.get_by_label("Next Stitch").click();
        h.run_steps(3);
        assert_eq!(h.state().player, Some(1));
    }

    #[test]
    fn a_held_step_waits_then_keeps_stepping() {
        let mut h = studio();
        let ctx = h.ctx.clone();
        let s = h.state_mut();
        s.hold_step(&ctx, Some(1));
        assert_eq!(s.player, Some(1), "a step at once");
        s.hold_step(&ctx, Some(1));
        assert_eq!(s.player, Some(1), "then a wait");
        // (As if the wait were over.)
        s.step_hold = s.step_hold.map(|(by, _)| (by, f64::MIN));
        s.hold_step(&ctx, Some(1));
        assert_eq!(s.player, Some(2));
        s.hold_step(&ctx, None);
        assert_eq!(s.step_hold, None, "let go");
    }

    #[test]
    fn a_design_that_doesnt_say_plays_at_its_machines_speed() {
        let mut h = studio();
        let s = h.state_mut();
        s.ed.doc.settings.spm = None;
        s.ed.doc.settings.machine = Some("brother-stellaire-xj1".into());
        assert_eq!(s.spm(), 1050.0);
        s.ed.doc.settings.machine = None;
        assert_eq!(s.spm(), zigzag::document::DEFAULT_SPM);
        s.ed.doc.settings.spm = Some(500.0);
        assert_eq!(s.spm(), 500.0);
    }

    #[test]
    fn playback_at_1x_is_the_machines_speed() {
        let mut h = studio();
        h.state_mut().ed.doc.settings.spm = Some(600.0);
        h.state_mut().speed = 1.0;
        h.state_mut().toggle_play();
        h.state_mut().player = Some(0);
        // Ten stitches a second: a tenth of a second sews one.
        for _ in 0..10 {
            h.step();
        }
        let p = h.state().player.unwrap();
        assert!((1..=10).contains(&p), "{p} stitches in ten frames");
    }

    #[test]
    fn the_needle_steps_from_stop_to_stop() {
        let mut h = studio();
        let stops = h.state().stops();
        let total = h.state().ed.design.stitch_count();
        assert!(stops.len() > 2, "the badge has several threads: {stops:?}");
        assert_eq!(*stops.last().unwrap(), total);
        // From the whole design, back to where the last stop began…
        h.state_mut().jump_stop(false);
        assert_eq!(h.state().player, Some(stops[stops.len() - 2]));
        // …and back again to the start.
        for _ in 0..stops.len() {
            h.state_mut().jump_stop(false);
        }
        assert_eq!(h.state().player, Some(0));
        // Forward: each stop's end in turn, then the whole design.
        for &s in &stops[1..stops.len() - 1] {
            h.state_mut().jump_stop(true);
            assert_eq!(h.state().player, Some(s));
        }
        h.state_mut().jump_stop(true);
        assert_eq!(h.state().player, None);
        // Part way through a stop, back goes to where it began.
        h.state_mut().player = Some(stops[1] + 1);
        h.state_mut().jump_stop(false);
        assert_eq!(h.state().player, Some(stops[1]));
        // Playing, a step pauses it.
        h.state_mut().toggle_play();
        h.state_mut().jump_stop(true);
        assert!(!h.state().playing);
    }

    #[test]
    fn cancelling_find_stitch_keeps_the_paused_preview() {
        use eframe::egui::Key;
        let mut h = studio();
        h.state_mut().step_stitch(10);
        h.state_mut().open_find_stitch();
        h.run_steps(3);
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(matches!(h.state().find_stitch, super::FindStitch::Closed));
        assert_eq!(h.state().player, Some(10));
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().player, None);
    }

    #[test]
    fn the_preview_hint_clears_the_brush_bar_and_leaves_with_the_preview() {
        use crate::app::Tool;
        use eframe::egui::{Key, Shape};
        let mut h = studio();
        h.state_mut().set_tool(Tool::Brush);
        h.run_steps(3);
        h.get_by_label("Stitch position").click();
        h.run_steps(4);
        let hint = |h: &Harness<'_, Studio>| {
            h.output().shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Esc" => Some(t.pos),
                _ => None,
            })
        };
        let key = hint(&h).expect("the preview's Esc key");
        assert!(key.y > h.get_by_label("Brush style").rect().bottom());
        assert!(h.state().ws.canvas_rect.contains(key));
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, Tool::Brush);
        assert!(hint(&h).is_none());
    }

    #[test]
    fn stitches_still_to_sew_fade_and_nothing_under_them_does() {
        use eframe::egui::{Color32, Shape};
        let mut h = studio();
        let s = h.state_mut();
        s.set_stitch_view(crate::canvas::StitchView::Thread);
        s.ed.doc.settings.cloth_look = Some(zigzag::cloth::Cloth::Denim);
        s.ws.view_tools.grid = true;
        h.run_steps(2);
        // What's drawn before the first stitches (the fabric, the grid) and
        // over them that's as big as the design, and the stitches' colors.
        let drawn = |h: &Harness<'_, Studio>| {
            let (s, shapes) = (h.state(), &h.output().shapes);
            let screen = |p| s.ws.view.to_screen(s.ws.canvas_rect, p);
            let middle = screen(s.design_bounds().center());
            let covers = shapes
                .iter()
                .filter(|c| matches!(&c.shape, Shape::Rect(r)
                    if r.rect.contains(middle) && r.fill.a() > 0 && r.rect.width() > 60.0))
                .count();
            let meshes: Vec<_> = shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    Shape::Mesh(m) if c.clip_rect.contains(middle) && m.vertices.len() > 500 => Some(m.clone()),
                    _ => None,
                })
                .collect();
            (covers, meshes)
        };
        let (covers, whole) = drawn(&h);
        h.state_mut().player = Some(1);
        h.run_steps(2);
        let (covers_part, faded) = drawn(&h);
        assert_eq!(covers_part, covers, "nothing is laid over the fabric");
        // The same stitches in the same places, each color most of the way
        // to the fabric's.
        assert!(!whole.is_empty());
        let [r, g, b] = h.state().ed.doc.settings.cloth;
        for (w, f) in whole.iter().zip(&faded) {
            assert_eq!(w.vertices.len(), f.vertices.len());
            for (w, f) in w.vertices.iter().zip(&f.vertices).filter(|(w, _)| w.color.a() == 255) {
                assert_eq!(w.pos, f.pos);
                let to = |c: u8, on: u8| (c as f32 + (on as f32 - c as f32) * 190.0 / 255.0).round() as u8;
                assert_eq!(f.color, Color32::from_rgb(to(w.color.r(), r), to(w.color.g(), g), to(w.color.b(), b)));
            }
        }
        // Stopped: as they were.
        h.state_mut().stop_play();
        h.run_steps(2);
        let (_, again) = drawn(&h);
        assert_eq!(again.len(), whole.len());
        assert!(again.iter().zip(&whole).all(|(a, w)| a.vertices == w.vertices));
    }

    #[test]
    fn stop_shows_the_whole_design_again() {
        use eframe::egui::Key;
        let mut h = studio();
        // Nothing to stop with the whole design showing.
        assert!(!h.state_mut().stop_play());
        // Playing: Escape stops it, and the whole design is back.
        h.state_mut().toggle_play();
        h.state_mut().player = Some(10);
        h.run_steps(1);
        h.key_press(Key::Escape);
        h.run_steps(1);
        assert!(!h.state().playing);
        assert_eq!(h.state().player, None);
        // Paused part way, with something selected: Escape stops it and
        // leaves the selection for the next.
        h.state_mut().set_selection(&[0]);
        h.state_mut().player = Some(10);
        h.run_steps(1);
        h.key_press(Key::Escape);
        h.run_steps(1);
        assert_eq!(h.state().player, None);
        assert_eq!(h.state().sel_indices(), vec![0]);
        // The next Play starts from the first stitch.
        h.state_mut().toggle_play();
        assert_eq!(h.state().player, Some(0));
        h.state_mut().player = Some(10);
        assert!(h.state_mut().stop_play());
        assert!(!h.state().playing);
        assert_eq!(h.state().player, None);
    }

    #[test]
    fn the_buttons_and_keys_step_too() {
        let mut h = studio();
        let stops = h.state().stops();
        h.state_mut().player = Some(0);
        h.run_steps(1);
        h.get_by_label("Next Stop").click();
        h.run_steps(1);
        assert_eq!(h.state().player, Some(stops[1]));
        h.get_by_label("Previous Stop").click();
        h.run_steps(1);
        assert_eq!(h.state().player, Some(0));
        h.key_press(eframe::egui::Key::Period);
        h.run_steps(1);
        assert_eq!(h.state().player, Some(stops[1]));
        h.key_press(eframe::egui::Key::Comma);
        h.run_steps(1);
        assert_eq!(h.state().player, Some(0));
    }

    #[test]
    fn pressing_the_bar_moves_the_needle_there() {
        let mut h = studio();
        let stops = h.state().stops();
        let total = *stops.last().unwrap();
        let bar = h.get_by_label("Stitch position").rect();
        // Halfway along: about half the stitches.
        let mid = bar.center();
        h.drag_at(mid);
        h.run_steps(1);
        h.drop_at(mid);
        h.run_steps(1);
        let at = h.state().player.expect("part way");
        assert!(at.abs_diff(total / 2) < total / 20, "{at} of {total}");
        // Near where the first stop ends: exactly there.
        let inner = bar.width() - 2.0 * super::INSET;
        let x = bar.left() + super::INSET + inner * stops[1] as f32 / total as f32 + 2.0;
        let p = eframe::egui::pos2(x, bar.center().y);
        h.drag_at(p);
        h.run_steps(1);
        h.drop_at(p);
        h.run_steps(1);
        assert_eq!(h.state().player, Some(stops[1]));
    }

    #[test]
    fn the_breaks_say_what_is_done_at_the_machine() {
        let dir = std::env::temp_dir().join(format!("zigzag-stops-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("patch.svg");
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
  <rect id="patch applique" x="2" y="2" width="30" height="30" fill="#cc2222"/>
  <circle id="dot" cx="48" cy="20" r="8" fill="#2244cc"/>
</svg>"##,
        )
        .unwrap();
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        for _ in 0..400 {
            h.run_steps(1);
            if !h.state().ed.planner.pending && h.state().ed.design.stitch_count() > 0 {
                break;
            }
        }
        let s = h.state();
        let blocks = s.stop_blocks();
        assert_eq!(blocks.len(), 4, "placement | tack-down | cover | dot");
        use super::Tip;
        let tips: Vec<Tip> = (1..4).map(|j| s.break_tip(&blocks, j)).collect();
        assert_eq!(tips[0], Tip::Do("Place the fabric".into()));
        assert_eq!(tips[1], Tip::Do("Trim the fabric".into()));
        assert_eq!(tips[2], Tip::Change([0xcc, 0x22, 0x22], [0x22, 0x44, 0xcc]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_breaks_of_an_applique_with_an_outline_say_its_steps() {
        use super::Tip;
        let tips = |inner: &str, apart: bool| -> Vec<Tip> {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">{inner}</svg>"##
            );
            let mut s = Studio::with_file(None, None);
            s.set_document(zigzag::document::Document::from_svg(&svg, "t", None).unwrap());
            if apart {
                let i = s.ed.names.iter().position(|n| n == "patch").unwrap();
                s.set_selection(&[i]);
                s.break_apart_applique_selected(zigzag::document::Sewn::Apart);
            }
            s.replan();
            let blocks = s.stop_blocks();
            (1..blocks.len()).map(|j| s.break_tip(&blocks, j)).collect()
        };
        let says = |of: &[&str]| -> Vec<Tip> { of.iter().map(|t| Tip::Do(t.to_string())).collect() };
        let patch = |said: &str| {
            format!(r##"<rect id="patch_applique{said}" x="5" y="5" width="20" height="20" fill="#cc2222"/>"##)
        };
        let dot = r##"<rect id="dot_fill" x="50" y="5" width="15" height="15" fill="#cc2222"/>"##;
        for apart in [false, true] {
            let (cut, place, trim) = ("Cut the piece out", "Place the fabric", "Trim the fabric");
            assert_eq!(tips(&patch("_material=1"), apart), says(&[cut, place, trim]), "{apart}");
            assert_eq!(tips(&patch("_material=1_cover=e"), apart), says(&[cut, place]), "{apart}");
            assert_eq!(tips(&patch(""), apart), says(&[place, trim]), "{apart}");
            // Something in the same thread before it.
            assert_eq!(
                tips(&format!("{dot}{}", patch("_material=1")), apart),
                says(&["Put the appliqué fabric in", cut, place, trim]),
                "{apart}"
            );
            assert_eq!(tips(&format!("{dot}{}", patch("")), false), says(&[place, trim]));
        }
    }

    #[test]
    fn pointing_at_the_bar_shows_the_stop() {
        let mut h = studio();
        let bar = h.get_by_label("Stitch position").rect();
        let at = eframe::egui::pos2(bar.left() + 10.0, bar.center().y);
        // (At once: no waiting for the pointer to rest. The Threads
        // panel names the thread too: the tooltip is one more.)
        let thread = {
            let s = h.state();
            s.thread_name(s.ed.design.blocks[s.stop_blocks()[0]].color)
        };
        let before = h.query_all_by_label(&thread).count();
        h.hover_at(at);
        h.run_steps(2);
        assert_eq!(
            h.query_all_by_label(&thread).count(),
            before + 1,
            "a tooltip naming the thread"
        );
        // Above the bar, not over it.
        let tip = h
            .query_all_by_label(&thread)
            .map(|n| n.rect())
            .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
            .unwrap();
        assert!(tip.bottom() <= bar.top(), "{tip:?} over {bar:?}");
    }

    #[test]
    fn the_tooltip_shows_while_scrubbing_too() {
        let mut h = studio();
        let bar = h.get_by_label("Stitch position").rect();
        let at = eframe::egui::pos2(bar.left() + 10.0, bar.center().y);
        let thread = {
            let s = h.state();
            s.thread_name(s.ed.design.blocks[s.stop_blocks()[0]].color)
        };
        let before = h.query_all_by_label(&thread).count();
        h.drag_at(at);
        h.run_steps(2);
        assert_eq!(h.query_all_by_label(&thread).count(), before + 1, "shown while pressed");
        h.drop_at(at);
        h.run_steps(1);
    }

    #[test]
    fn a_tooltip_that_grows_a_line_never_hangs_over_the_bar() {
        let mut h = studio();
        let s = h.state();
        let (blocks, stops) = (s.stop_blocks(), s.stops());
        let total = *stops.last().unwrap();
        let j = (1..blocks.len())
            .find(|&j| s.ed.design.blocks[blocks[j - 1]].color != s.ed.design.blocks[blocks[j]].color)
            .unwrap();
        let names = [
            s.thread_name(s.ed.design.blocks[blocks[j - 1]].color),
            s.thread_name(s.ed.design.blocks[blocks[j]].color),
        ];
        let bar = h.get_by_label("Stitch position").rect();
        let inner = bar.width() - 2.0 * super::INSET;
        let x_of = |i: usize| bar.left() + super::INSET + inner * i as f32 / total as f32;
        // On the stretch before the break (one line), then on the break
        // (two): every frame, the tooltip is above the bar.
        h.hover_at(eframe::egui::pos2((x_of(stops[j - 1]) + x_of(stops[j])) / 2.0, bar.center().y));
        h.run_steps(2);
        h.hover_at(eframe::egui::pos2(x_of(stops[j]), bar.center().y));
        for _ in 0..3 {
            h.run_steps(1);
            for n in &names {
                for r in h.query_all_by_label(n).map(|n| n.rect()) {
                    // (The Threads panel's name too: nowhere near the bar.)
                    assert!(!r.intersects(bar), "{n} over the bar: {r:?}");
                }
            }
        }
    }

    #[test]
    fn a_change_shows_both_threads_one_over_the_other() {
        let mut h = studio();
        let s = h.state();
        let (blocks, stops) = (s.stop_blocks(), s.stops());
        let total = *stops.last().unwrap();
        // The first break between two different threads.
        let j = (1..blocks.len())
            .find(|&j| s.ed.design.blocks[blocks[j - 1]].color != s.ed.design.blocks[blocks[j]].color)
            .expect("the badge changes thread");
        let (from, to) = (
            s.thread_name(s.ed.design.blocks[blocks[j - 1]].color),
            s.thread_name(s.ed.design.blocks[blocks[j]].color),
        );
        let bar = h.get_by_label("Stitch position").rect();
        let inner = bar.width() - 2.0 * super::INSET;
        let x = bar.left() + super::INSET + inner * stops[j] as f32 / total as f32;
        let lowest = |h: &Harness<'_, Studio>, name: &str| {
            h.query_all_by_label(name)
                .map(|n| n.rect())
                .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
                .unwrap()
        };
        h.hover_at(eframe::egui::pos2(x, bar.center().y));
        h.run_steps(2);
        let (a, b) = (lowest(&h, &from), lowest(&h, &to));
        assert!(b.bottom() <= bar.top(), "above the bar: {b:?}");
        assert!(a.bottom() < b.top(), "{from} over {to}: {a:?} {b:?}");
    }

    #[test]
    fn what_follows_the_count_stays_put() {
        let mut h = studio();
        let at = |h: &Harness<'_, Studio>| h.get_by_label("Stitch Lines").rect().left();
        h.state_mut().player = None;
        h.run_steps(2);
        let full = at(&h);
        h.state_mut().player = Some(0);
        h.run_steps(2);
        assert_eq!(at(&h), full, "0 / … takes the room 13,250 / … does");
    }

    #[test]
    fn stop_edges_stays_monotonic_without_gaps_on_fractional_bar() {
        use eframe::egui::{Pos2, Rect};
        let stops: Vec<usize> = (0..=40).map(|k| if k == 0 { 0 } else { 1 + k * 100 }).collect();
        let bar = Rect::from_min_max(Pos2::new(100.3, 0.0), Pos2::new(308.7, 10.0));
        let edges = super::stop_edges(&stops, bar, 0.0, 1.0);
        assert_eq!(edges.first(), Some(&bar.left()));
        assert_eq!(edges.last(), Some(&bar.right()));
        assert!(edges.windows(2).all(|w| w[0] <= w[1]), "{edges:?}");
    }
}
