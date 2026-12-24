use super::*;
use crate::{document::TextSpec, formats::{bx, pes}, geom::scale_about};

/// A machine file's bytes, as [`Document::open`] reads them.
fn opened(bytes: &[u8], ext: &str) -> Document {
    let file = crate::formats::read::read_stitch_file(bytes, ext).unwrap();
    let svg = crate::formats::read::import_svg(&file, ext, None);
    Document::from_svg(&svg, "machine", None).unwrap()
}

fn machine(xml: &str) -> Document {
    let source = Document::from_svg(xml, "source", None).unwrap();
    opened(&pes::write_pes(&source.plan()).unwrap(), "pes")
}

#[test]
fn primitives_survive_pes_trace_edit_and_save() {
    // Only the machine file is passed back in. Include rotated shapes,
    // rounded corners and a notch that must disqualify a rectangle.
    let xml = include_str!("../../../examples/recognize/geometry.svg");
    let source = Document::from_svg(xml, "source", None).unwrap();
    let raw = machine(xml);
    let original = raw.to_svg().unwrap();
    let mut traced = raw.trace_stitches().unwrap().doc;
    assert_eq!(original, raw.to_svg().unwrap());
    assert!(traced.path.is_none());
    assert_eq!(traced.shapes.len(), 8);
    let saved = traced.to_svg().unwrap();
    let tree = roxmltree::Document::parse(&saved).unwrap();
    let tags: Vec<_> = tree
        .root_element()
        .children()
        .filter(|n| n.is_element())
        .collect();
    for (i, tag) in [
        "rect", "rect", "rect", "circle", "ellipse", "rect", "rect", "path",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(tags[i].tag_name().name(), *tag, "shape {}", i + 1);
        let shape = &traced.shapes[i];
        assert_eq!(shape.params.kind, Some(Kind::Fill));
        assert_eq!(shape.color, raw.shapes[i].color);
        let expected = svg::shapes_bounds(&source.shapes[i..=i]);
        let got = svg::shapes_bounds(&traced.shapes[i..=i]);
        assert!(
            got.min.dist(expected.min) < 3.5 && got.max.dist(expected.max) < 3.5,
            "{i}: {expected:?} {got:?}"
        );
        if i < 7 {
            let nodes = traced.edit_path(i).unwrap()[0].anchors.len();
            assert_eq!(nodes, if i == 5 { 8 } else { 4 });
        }
    }
    for i in [0, 2, 5] {
        assert_eq!(tags[i].attribute("width"), tags[i].attribute("height"));
    }
    assert!(tags[5].attribute("rx").unwrap().parse::<f64>().unwrap() > 25.);
    let before = traced.plan();
    assert!(before.per_shape.iter().all(|&n| n > 0));
    let c = svg::shapes_bounds(&traced.shapes[3..4]).center();
    traced.transform(&[3], scale_about(c, 1.25, 1.25)).unwrap();
    let edited = traced.to_svg().unwrap();
    let reopened = Document::from_svg(&edited, "edited", None).unwrap();
    assert!(edited.contains("<circle"));
    assert_eq!(
        reopened.shapes[3].params.spacing,
        traced.shapes[3].params.spacing
    );
    assert!(reopened.plan().per_shape[3] > before.per_shape[3] * 13 / 10);
}

#[test]
fn machine_formats_share_the_same_tracer() {
    let xml = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24mm" height="24mm" viewBox="0 0 24 24">
        <circle id="face_fill_a=30_pc=0" cx="12" cy="12" r="9" fill="#e18c30"/></svg>"##;
    let plan = Document::from_svg(xml, "disc", None).unwrap().plan();
    for ext in ["pes", "pec", "dst", "exp", "jef", "vp3"] {
        let raw = opened(&crate::formats::write_format(&plan, ext).unwrap(), ext);
        let traced = raw.trace_stitches().unwrap().doc;
        assert_eq!(traced.shapes.len(), 1, "{ext}");
        assert!(traced.to_svg().unwrap().contains("<circle "), "{ext}");
    }
}

#[test]
fn one_run_can_contain_separate_fills() {
    // The two blocks are connected by a single walk with no trim or jump.
    let mut pts = Vec::new();
    for x in [120., 0.] {
        for i in 0..=20 {
            for j in 0..=4 {
                let col = if i % 2 == 0 { 4 - j } else { j };
                pts.push(P::new(x + col as f64 * 20., i as f64 * 4.));
            }
        }
    }
    let objects = infer(&[&pts[..]]).unwrap();
    assert_eq!(objects.len(), 2);
    assert!(objects.iter().all(|o| o.params.kind == Some(Kind::Fill)));
}

#[test]
fn closed_satin_and_run_become_circles() {
    let doc = machine(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="30mm" viewBox="0 0 30 30">
    <circle id="rim_satin" fill="none" stroke="#333366" stroke-width="2.4" cx="15" cy="15" r="12"/>
    <circle id="edge_run_r=3" fill="none" stroke="#e18c30" stroke-width="0.3" cx="15" cy="15" r="8"/></svg>"##,
    );
    let trace = doc.trace_stitches().unwrap().doc;
    assert_eq!(trace.shapes[0].params.kind, Some(Kind::Satin));
    assert_eq!(trace.shapes[1].params.kind, Some(Kind::Run));
    assert_eq!(trace.shapes[1].params.repeats, Some(3));
    assert_eq!(trace.to_svg().unwrap().matches("<circle ").count(), 2);
}

#[test]
fn unrecognized_stitches_stay_in_sequence_and_empty_trace_is_refused() {
    let mut raw = Document::from_svg(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
    <path id="a_manual_stop" data-zigzag-thread="#333366" stroke="#333366" fill="none" d="M1 5H3 5 7 9 11 13 15"/>
    <path id="b_manual_trim" data-zigzag-thread="#333366" stroke="#333366" fill="none" d="M15 5L16 4L16 6"/></svg>"##,
        "raw",
        None,
    )
    .unwrap();
    let result = raw.trace_stitches().unwrap().doc;
    assert_eq!(result.shapes[0].params.stop, Some(true));
    assert_eq!(result.shapes[1].params.trim, Some(true));
    assert_eq!(result.shapes[1].params.kind, Some(Kind::Manual));
    assert_eq!(result.edit_path(1).unwrap()[0].anchors.len(), 3);
    assert!(!result.can_trace_stitches());
    raw.shapes.remove(0);
    assert!(raw.trace_stitches().is_err());
    assert!(!Document::empty().can_trace_stitches());
}

#[test]
fn compound_fill_keeps_its_hole() {
    let raw = machine(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
    <path id="window_fill_u=0_a=0" fill="#922323" fill-rule="evenodd" d="M1 1H19V19H1Z M7 7H13V13H7Z"/></svg>"##,
    );
    let trace = raw.trace_stitches().unwrap().doc;
    assert!(
        trace
            .shapes
            .iter()
            .all(|s| s.params.kind == Some(Kind::Fill))
    );
    for s in &trace.shapes {
        let Geometry::Fill { rings, rule } = &s.geometry else {
            panic!()
        };
        assert!(!crate::geom::point_inside(rings, *rule, P::default()));
    }
}

/// Each run's needle points, as they're drawn: nothing may move them.
fn points(d: &Document, i: usize) -> Vec<P> {
    d.run_points(i).unwrap().to_vec()
}

fn run_as(raw: &Document, i: usize, reading: Reading) -> Document {
    let objects = match reading {
        Reading::Original => vec![raw.kept(i)],
        _ => read_as(&[raw.run_points(i).unwrap()], reading).unwrap(),
    };
    raw.drawn(vec![(i, objects)]).unwrap()
}

const TWO_PARTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
    <rect id="left_fill_a=0" x="2" y="4" width="18" height="12" fill="#e18c30"/>
    <circle id="middle_fill_a=40" cx="32" cy="14" r="7" fill="#333366"/>
    <rect id="right_fill_a=0" x="44" y="4" width="12" height="20" fill="#922323"/></svg>"##;

#[test]
fn clear_shapes_are_not_in_doubt_and_stay_where_they_were() {
    let raw = machine(TWO_PARTS);
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.runs.len(), raw.shapes.len());
    let doubts: Vec<_> = t.runs.iter().map(|r| r.doubt).collect();
    assert_eq!(doubts, [None; 3]);
    let (a, b) = (svg::shapes_bounds(&raw.shapes), svg::shapes_bounds(&t.doc.shapes));
    assert!(a.min.dist(b.min) < 5. && a.max.dist(b.max) < 5., "{a:?} {b:?}");
}

#[test]
fn a_run_read_another_way_takes_its_place_in_the_sewing_order() {
    let raw = machine(TWO_PARTS);
    let mut doc = raw.trace_stitches().unwrap().doc;
    let colors: Vec<_> = doc.shapes.iter().map(|s| s.color).collect();
    let others = (doc.shapes[0].uid, doc.shapes[2].uid);
    for (reading, kind) in [
        (Reading::Satin, Kind::Satin),
        (Reading::Original, Kind::Manual),
        (Reading::Fill, Kind::Fill),
    ] {
        let with = run_as(&raw, 1, reading).copy(&[0]).unwrap();
        let at = doc.replace_objects(&[1], &with).unwrap();
        assert_eq!(at, 1..2);
        assert_eq!(doc.shapes[1].params.kind, Some(kind));
        assert_eq!((doc.shapes[0].uid, doc.shapes[2].uid), others);
        if reading == Reading::Original {
            // Exactly as sewn, exactly where it was.
            let (was, now) = (points(&raw, 1), points(&doc, 1));
            assert_eq!(was.len(), now.len());
            assert!(was.iter().zip(&now).all(|(a, b)| a.dist(*b) < 0.06));
        }
        // Saved and opened again, it's still sewn in that order.
        let again = Document::from_svg(&doc.to_svg().unwrap(), "again", None).unwrap();
        assert_eq!(again.shapes.iter().map(|s| s.color).collect::<Vec<_>>(), colors);
        assert_eq!(again.shapes[1].params.kind, Some(kind));
    }
}

#[test]
fn the_files_threads_stay_with_what_its_stitches_became() {
    let raw = machine(TWO_PARTS);
    let mut doc = raw.trace_stitches().unwrap().doc;
    assert!((0..3).all(|i| doc.original_thread(i) == raw.original_thread(i)));
    doc.shapes[1].color = [1, 2, 3];
    assert_eq!(doc.restore_original_colors(), 1);
    let with = run_as(&raw, 1, Reading::Satin).copy(&[0]).unwrap();
    doc.replace_objects(&[1], &with).unwrap();
    assert_eq!(doc.original_thread(1), raw.original_thread(1));
}

#[test]
fn stitches_without_a_clear_shape_are_kept_and_said_to_be() {
    // A scribble too open to have an outline, beside a clear fill.
    let mut d = String::from("M250 0");
    for i in 1..40 {
        let (x, y) = (250 + (i * 37) % 200, (i * 91) % 170);
        write!(d, "L{x} {y}").unwrap();
    }
    let fill: String = (0..=30)
        .flat_map(|i| (0..=4).map(move |j| (if i % 2 == 0 { j } else { 4 - j }, i)))
        .map(|(x, y)| format!("L{} {}", x * 30, y * 4))
        .collect();
    let raw = Document::from_svg(
        &format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 500 200">
            <path id="a_manual" data-zigzag-thread="none" fill="none" stroke="#333366" d="M0 0{fill}"/>
            <path id="b_manual" data-zigzag-thread="none" fill="none" stroke="#922323" d="{d}"/></svg>"##
        ),
        "raw",
        None,
    )
    .unwrap();
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.runs[0].doubt, None);
    assert_eq!(t.runs[1].doubt, Some(Doubt::Kept));
    assert!(t.runs[1].readings.iter().any(|(k, _)| *k == Reading::Original));
    assert_eq!(t.doc.shapes[t.runs[1].objects.start].params.kind, Some(Kind::Manual));
}

#[test]
fn stitches_drawn_in_a_design_of_ones_own_are_not_a_files() {
    let own = Document::from_svg(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
        <path id="line_manual" stroke="#333366" fill="none" d="M1 5H3 5 7 9 11 13 15"/></svg>"##,
        "own",
        None,
    )
    .unwrap();
    assert!(!own.can_trace_stitches());
}

#[test]
fn designs_differ_where_the_stitches_lie_another_way() {
    let raw = machine(TWO_PARTS);
    let was = raw.plan();
    let (none, all) = differing_cells(&was, &was);
    assert!(none.is_empty() && all > 0);
    let mut doc = raw.trace_stitches().unwrap().doc;
    doc.shapes[0].params.angle = Some(90.);
    let there = svg::shapes_bounds(&doc.shapes[..1]);
    let (cells, _) = differing_cells(&was, &doc.plan());
    let inside = cells.iter().filter(|c| (c.0 as f64) * CELL < there.max.x).count();
    assert!(inside > 300, "{inside} of {}", cells.len());
    assert!(cells.len() - inside < inside / 4, "{inside} of {}", cells.len());
}

#[test]
fn a_round_satin_is_sewn_the_way_the_file_has_it() {
    // A dot, its satin at 40°: by itself, a circle's lies level or upright.
    let (sin, cos) = 40f64.to_radians().sin_cos();
    let mut pts = Vec::new();
    for i in 0..=48 {
        let across = -19. + i as f64 * 38. / 48.;
        let half = (20f64 * 20. - across * across).sqrt() * if i % 2 == 0 { 1. } else { -1. };
        pts.push(P::new(half * cos - across * sin, half * sin + across * cos));
    }
    let d: String = pts.iter().enumerate().map(|(i, p)| format!("{}{:.1} {:.1}", if i == 0 { "M" } else { "L" }, p.x, p.y)).collect();
    let raw = Document::from_svg(
        &format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="6mm" height="6mm" viewBox="-30 -30 60 60">
            <path id="a_manual" data-zigzag-thread="none" fill="none" stroke="#333366" d="{d}"/></svg>"##
        ),
        "raw",
        None,
    )
    .unwrap();
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.runs[0].doubt, None);
    let s = &t.doc.shapes[0];
    assert_eq!(s.params.kind, Some(Kind::Satin));
    let plan = t.doc.plan();
    let sewn: Vec<P> = plan.blocks.iter().flat_map(|b| &b.runs).flat_map(|r| r.pts.clone()).collect();
    let (angle, _) = axis(&sewn).unwrap();
    assert!((angle - 40.).abs() < 8., "{angle}");
    // And still after it's saved and opened again.
    let again = Document::from_svg(&t.doc.to_svg().unwrap(), "again", None).unwrap();
    assert_eq!(again.plan().stitch_count(), plan.stitch_count());
}

#[test]
fn underlay_sewn_as_a_run_of_its_own_goes_with_its_shape() {
    let rows = |step: i32, across: bool| -> String {
        (0..=200 / step)
            .flat_map(|i| (0..=8).map(move |j| (if i % 2 == 0 { j } else { 8 - j }, i)))
            .map(|(a, i)| if across { (i * step, a * 25) } else { (a * 25, i * step) })
            .map(|(x, y)| format!("L{x} {y}"))
            .collect()
    };
    let file = |under: &str| {
        let xml = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 200 200">
            <path id="a_manual" data-zigzag-thread="none" fill="none" stroke="{under}" d="M10 10H40 70 100 130 160 190V40 70 100 130 160 190H160 130 100 70 40 10V160 130 100 70 40 10"/>
            <path id="b_manual" data-zigzag-thread="none" fill="none" stroke="{under}" d="M0 0{}"/>
            <path id="c_manual" data-zigzag-thread="none" fill="none" stroke="#922323" d="M0 0{}"/></svg>"##,
            rows(25, true),
            rows(4, false)
        );
        Document::from_svg(&xml, "raw", None).unwrap()
    };
    let t = file("#922323").trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 1);
    assert_eq!(t.doc.shapes[0].params.kind, Some(Kind::Fill));
    assert!(t.runs.iter().all(|r| r.doubt.is_none()));
    assert!(t.runs[0].objects.is_empty() && t.runs[1].objects.is_empty());
    // In another thread it's not underlay: it was sewn to be there.
    let t = file("#333366").trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 3);
}

#[test]
fn a_shape_sewn_in_two_runs_is_one_shape() {
    // The lemon: all of its underlay and what's between the leaf and the
    // highlight on it, then the rest.
    let raw = opened(include_bytes!("../../../examples/conversion/lemon_patch.pes"), "pes");
    assert_eq!(raw.shapes.len(), 11);
    let t = raw.trace_stitches().unwrap();
    assert!(t.runs[6].objects.is_empty(), "{:?}", t.runs[6].doubt);
    let original = raw.read_runs_as(t.runs_in(7), Reading::Original, false).unwrap();
    assert_eq!(original.shapes.len(), 2);
    let (before, after) = (raw.plan(), original.plan());
    let (_, was, restored) = raw.compare_runs(t.runs_in(7), &after);
    assert_eq!(was.stitches, 2700);
    assert_eq!(restored.stitches, after.stitch_count());
    for k in 0..2 {
        let a = raw.run_points(6 + k).unwrap();
        let b = original.run_points(k).unwrap();
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(b).all(|(p, q)| p.dist(*q) < 0.01));
        assert_eq!(original.shapes[k].params.trim, raw.shapes[k + 6].params.trim);
        let a = before.shape_stitches(k + 6);
        let b = after.shape_stitches(k);
        assert_eq!(a.len(), b.len());
        for (run, restored) in a.iter().zip(b) {
            assert_eq!(run.len(), restored.len());
            assert!(run.iter().zip(restored).all(|(p, q)| p.dist(q) < 0.01));
        }
    }
    assert_eq!(t.runs.iter().filter(|r| !r.objects.is_empty()).count(), 10);
    let yellow = t.doc.shapes.iter().filter(|s| s.color == raw.shapes[7].color).count();
    assert_eq!(yellow, 1);
    let (was, now) = (raw.plan().stitch_count(), t.doc.plan().stitch_count());
    assert!(now.abs_diff(was) * 20 < was, "{was} stitches became {now}");
    // Nothing yellow went missing between them.
    let there = |d: &Design| {
        let block = d.blocks.iter().filter(|b| b.color == raw.shapes[7].color);
        cells(block.flat_map(|b| &b.runs).map(|r| r.pts.as_slice()))
    };
    let (was, now) = (there(&raw.plan()), there(&t.doc.plan()));
    let gone = was
        .keys()
        .filter(|(x, y)| !(-2..=2).any(|dx| (-2..=2).any(|dy| now.contains_key(&(x + dx, y + dy)))))
        .count();
    assert!(gone * 100 < was.len(), "{gone} of {}", was.len());
}

#[test]
fn a_line_sewn_before_a_shape_in_its_thread_is_not_left_out() {
    // A wire across the middle of a wide frame: a sliver of what's sewn.
    let side = |x0: f64, y0: f64, dx: f64, dy: f64| -> Vec<P> {
        (0..=125)
            .map(|i| {
                let across = if i % 2 == 0 { 0. } else { 30. };
                P::new(x0 + dx * i as f64 * 4. + dy * across, y0 + dy * i as f64 * 4. + dx * across)
            })
            .collect()
    };
    let frame = [side(0., 0., 1., 0.), side(470., 0., 0., 1.), side(0., 470., 1., 0.), side(0., 0., 0., 1.)];
    let d = |pts: &[P]| -> String {
        pts.iter().enumerate().map(|(i, p)| format!("{}{} {}", if i == 0 { "M" } else { "L" }, p.x, p.y)).collect()
    };
    // There and back, on other needle points: no line ZigZag knows.
    let wire: Vec<P> = (0..=22)
        .map(|i| P::new(40. + i as f64 * 19., 250.))
        .chain((0..=17).map(|i| P::new(450. - i as f64 * 24., 251.)))
        .collect();
    let paths: String = std::iter::once(&wire)
        .chain(&frame)
        .map(|p| format!(r##"<path id="a_manual" data-zigzag-thread="none" fill="none" stroke="#5588aa" d="{}"/>"##, d(p)))
        .collect();
    let xml = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="52mm" height="52mm" viewBox="0 0 520 520">{paths}</svg>"##
    );
    let raw = Document::from_svg(&xml, "raw", None).unwrap();
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 5);
    // (Not a satin as wide as its thread, either.)
    assert_eq!(t.doc.shapes[0].params.kind, Some(Kind::Manual));
    let was = cells(raw.run_points(0));
    let plan = t.doc.plan();
    let now = cells(plan.blocks.iter().flat_map(|b| &b.runs).map(|r| r.pts.as_slice()));
    assert!(was.keys().all(|k| now.contains_key(k)));
}

#[test]
fn stitches_sewn_over_again_are_one_line_with_its_passes() {
    let at = |i: i32| P::new(i as f64 * 25., 0.);
    let tie = |x: f64, d: f64| [0., 10., 20., 10.].map(|o| P::new(x + o * d, 0.));
    let triple: Vec<P> = (0..12).flat_map(|i| [at(i), at(i + 1), at(i)]).chain([at(12)]).collect();
    let tied: Vec<P> =
        tie(0., 1.).into_iter().chain(triple.iter().copied()).chain(tie(300., -1.)).chain([at(12)]).collect();
    let double: Vec<P> = (0..=12).chain((0..12).rev()).map(at).collect();
    for (pts, passes) in [(triple, 3), (tied, 3), (double, 2)] {
        let line = running(&pts).unwrap();
        assert_eq!(line.params.repeats, Some(passes));
        assert_eq!(line.params.len, Some(2.5));
        let Drawing::Path(path) = &line.drawing else { panic!() };
        let (a, b) = (path[0].anchors[0].p, path[0].anchors.last().unwrap().p);
        assert!(a.dist(at(0)) < 1. && b.dist(at(12)) < 1., "{a:?} {b:?}");
    }
}

/// A stitch file with one run in it.
fn file_of(pts: &[P]) -> Document {
    let d: Vec<String> = pts.iter().map(|p| format!("{} {}", p.x, p.y)).collect();
    let xml = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 400 400">
        <path id="a_manual" data-zigzag-thread="none" fill="none" stroke="#922323" d="M{}"/></svg>"##,
        d.join("L")
    );
    Document::from_svg(&xml, "raw", None).unwrap()
}

/// Satin between edges `a` and `b`, 0.4 mm on at a time.
fn satin_between(a: impl Fn(f64) -> P, b: impl Fn(f64) -> P, long: f64) -> Vec<P> {
    let n = (long / 4.0) as usize;
    (0..=n).flat_map(|k| [a(k as f64 / n as f64), b(k as f64 / n as f64)]).collect()
}

/// The columns `t` is sewn in, and the ones in the file it's from.
fn sewn_columns(t: &StitchTrace, raw: &Document) -> (Vec<Column>, Vec<Column>) {
    let of = |d: &Document| -> Vec<Column> {
        d.plan().blocks.iter().flat_map(|b| &b.runs).flat_map(|r| columns::columns(&r.pts)).collect()
    };
    (of(&t.doc), of(raw))
}

#[test]
fn a_small_satins_stitches_lie_as_the_files_do() {
    // Across, up and down, and on the slant; a square, and a round dot:
    // satin by itself sews neither all these ways.
    for turn in [0.0_f64, 35.0, 90.0, 120.0] {
        let (sin, cos) = turn.to_radians().sin_cos();
        let at = |x: f64, y: f64| P::new(200.0 + x * cos - y * sin, 200.0 + x * sin + y * cos);
        let wide = |t: f64| 24.0 * (1.0 - (2.0 * t - 1.0).powi(2) * 0.9).sqrt();
        let square = satin_between(|t| at(-22.0, 40.0 * t - 20.0), |t| at(22.0, 40.0 * t - 20.0), 40.0);
        let dot = satin_between(|t| at(-wide(t), 48.0 * t - 24.0), |t| at(wide(t), 48.0 * t - 24.0), 48.0);
        for pts in [square, dot] {
            let raw = file_of(&pts);
            let t = raw.trace_stitches().unwrap();
            assert!(t.doc.shapes.iter().all(|s| s.params.kind == Some(Kind::Satin)), "at {turn}");
            assert_eq!(t.runs[0].doubt, None, "at {turn}");
            let (new, _) = sewn_columns(&t, &raw);
            assert_eq!(new.len(), 1, "at {turn}");
            let off = |[a, b]: &[P; 2]| {
                let v = *b - *a;
                ((v.y.atan2(v.x).to_degrees() - turn + 90.0).rem_euclid(180.0) - 90.0).abs()
            };
            // (The stitch that ends it can run off to a corner.)
            let far: Vec<f64> = new[0].across.iter().map(off).filter(|d| *d > 20.0).collect();
            assert!(far.len() <= 2, "{far:?} degrees off at {turn}");
        }
    }
}

#[test]
fn a_satin_breaks_where_the_file_does() {
    // An L in two strokes: the upright right down to the foot, then the
    // foot out from its side.
    let mut pts = satin_between(|t| P::new(100.0, 100.0 + 200.0 * t), |t| P::new(135.0, 100.0 + 200.0 * t), 200.0);
    pts.extend([P::new(125.0, 285.0), P::new(137.0, 283.0)]);
    pts.extend(satin_between(|t| P::new(137.0 + 110.0 * t, 265.0), |t| P::new(137.0 + 110.0 * t, 300.0), 110.0));
    let raw = file_of(&pts);
    let t = raw.trace_stitches().unwrap();
    assert!(t.doc.shapes.iter().all(|s| s.params.kind == Some(Kind::Satin)));
    assert_eq!(t.runs[0].doubt, None);
    let (new, was) = sewn_columns(&t, &raw);
    assert_eq!((new.len(), was.len()), (2, 2));
    assert_eq!(columns::breaks_apart(&new, &was), 0);
    // One satin still, to select and move: its columns are in a group.
    assert!(t.doc.shapes.iter().all(|s| s.groups == t.doc.shapes[0].groups && !s.groups.is_empty()));
}

#[test]
fn a_small_fill_stays_a_fill() {
    // Rows a stitch long, stepping along the edge between one and the next.
    let pts: Vec<P> = (0..14)
        .flat_map(|k| {
            let y = 200.0 + 4.0 * k as f64;
            let row = [P::new(200.0, y), P::new(222.0, y), P::new(244.0, y)];
            if k % 2 == 0 { row } else { [row[2], row[1], row[0]] }
        })
        .collect();
    let t = file_of(&pts).trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 1);
    assert_eq!(t.doc.shapes[0].params.kind, Some(Kind::Fill));
}

#[test]
fn a_split_satin_is_still_one_column() {
    // 12 mm wide, each stitch across it in two, the split moving about.
    let mut pts = Vec::new();
    for k in 0..40 {
        let (y, split) = (100.0 + 4.0 * k as f64, 150.0 + 7.0 * (k % 3) as f64);
        let row = [P::new(100.0, y), P::new(split, y + 1.0), P::new(220.0, y + 2.0)];
        pts.extend(row);
        pts.push(P::new(split + 11.0, y + 3.0));
    }
    let found = columns::columns(&pts);
    assert_eq!(found.len(), 1);
    assert!(found[0].across.iter().all(|[a, b]| a.dist(*b) > 110.0));
    assert!((found[0].spacing() - 4.0).abs() < 0.3, "{}", found[0].spacing());
}

/// Satin rows straight across, from `left` to `right` in each, 0.4 mm apart.
fn rows(edges: &[(f64, f64)]) -> Vec<P> {
    edges.iter().enumerate().flat_map(|(k, &(l, r))| [P::new(l, 80.0 + 4.0 * k as f64), P::new(r, 82.0 + 4.0 * k as f64)]).collect()
}

#[test]
fn a_satin_is_followed_past_a_step_in_its_edge() {
    // An ear that ends in a brow, the brow in two rows, then a face that
    // rounds in to a point.
    let mut edges = vec![(100.0, 140.0); 8];
    edges.extend([(100.0, 280.0); 2]);
    edges.extend((0..20).map(|k| (150.0 + 2.0 * k as f64, 230.0 - 2.0 * k as f64)));
    let pts = rows(&edges);
    let across = |c: &[Column]| c.iter().map(|c| c.across.len()).sum::<usize>();
    let found = columns::followed(&pts);
    assert_eq!(across(&found), 2 * edges.len() - 1, "a row went missing");
    assert!(across(&columns::columns(&pts)) < across(&found) - 2, "the brow was never left out");
    // (Each of them enough to be a satin.)
    assert!(found.iter().all(|c| c.across.len() >= 5));
    let raw = file_of(&pts);
    let t = raw.trace_stitches().unwrap();
    let (apart, ..) = raw.compare_runs(0..1, &t.doc.plan());
    assert!(apart.lost < LOST, "{apart:?}");
    assert_eq!(t.runs[0].doubt, None);
}

#[test]
fn an_open_zigzag_is_not_followed_as_satin() {
    let pts: Vec<P> = (0..20).map(|k| P::new(if k % 2 == 0 { 100.0 } else { 160.0 }, 100.0 + 10.0 * k as f64)).collect();
    assert!(columns::followed(&pts).is_empty());
}

#[test]
fn whats_left_out_counts_only_in_pieces() {
    // The way from one part to the next is a line, however long.
    let line: HashSet<(i32, i32)> = (0..60).map(|x| (x, x / 3)).collect();
    assert_eq!(in_pieces(&line), 0);
    let mut both = line;
    both.extend((0..5).flat_map(|x| (100..104).map(move |y| (x, y))));
    assert_eq!(in_pieces(&both), 20);
}

#[test]
fn a_piece_that_cant_be_satin_is_a_fill_beside_one_that_is() {
    let mut pts = rows(&[(100.0, 180.0); 30]);
    pts.extend(satin_between(|t| P::new(230.0 + 90.0 * t, 100.0), |t| P::new(230.0 + 90.0 * t, 140.0), 90.0));
    let objects = some_filled(&[&pts], &[0]).unwrap();
    let kinds: Vec<_> = objects.iter().map(|o| o.params.kind).collect();
    assert_eq!(kinds, [Some(Kind::Fill), Some(Kind::Satin)]);
    // (Its rows the way its own stitches lie, whatever the other's do.)
    assert!(objects[0].params.angle.unwrap().abs() < 5.0, "{:?}", objects[0].params.angle);
}

#[test]
fn a_part_with_a_piece_missing_is_marked_to_check() {
    // A long satin, and a small one beside it that a reading leaves out: a
    // few percent of the part, and it shows.
    let long = satin_between(|t| P::new(100.0, 60.0 + 280.0 * t), |t| P::new(160.0, 60.0 + 280.0 * t), 280.0);
    let small = satin_between(|t| P::new(200.0, 100.0 + 12.0 * t), |t| P::new(212.0, 100.0 + 12.0 * t), 12.0);
    let both = [&long[..], &small].concat();
    let left_out = Apart::of(&[&both], &[&long]);
    assert!(left_out.difference < 0.05 && left_out.lost >= LOST, "{left_out:?}");
    assert!(left_out.shows());
    assert!(!Apart::of(&[&both], &[&both]).shows());
    // A line to it is only the way there.
    let there = [&long[..], &[P::new(300.0, 300.0)]].concat();
    assert!(!Apart::of(&[&there], &[&long]).shows());
}

#[test]
fn a_strip_left_bare_is_marked_to_check() {
    // A satin with a few of its stitches gone, too few to be a piece of it.
    let whole = satin_between(|t| P::new(100.0, 60.0 + 280.0 * t), |t| P::new(180.0, 60.0 + 280.0 * t), 280.0);
    let without = |rows: usize| -> Vec<Vec<P>> { vec![whole[..60].to_vec(), whole[60 + 2 * rows..].to_vec()] };
    let compared = |rows: usize| {
        let left = without(rows);
        Apart::of(&[&whole], &left.iter().map(|r| &r[..]).collect::<Vec<_>>())
    };
    let gone = compared(3);
    assert!(gone.lost < LOST && gone.difference < 0.05, "{gone:?}");
    assert!((6.0..=9.0).contains(&gone.strips), "8 mm across: {gone:?}");
    assert!(gone.shows());
    // One gone is a gap no wider than some satins' own.
    assert_eq!(compared(1).strips, 0.0);
    assert!(!compared(1).shows());
    // The same satin more open, its stitches all elsewhere, has none.
    let open: Vec<P> = (0..=35).flat_map(|k| [100.0, 180.0].map(|x| P::new(x, 60.0 + 8.0 * k as f64))).collect();
    assert_eq!(Apart::of(&[&whole], &[&open]).strips, 0.0);
    // Nor is a line of thread left out, across the cloth or beside it, one.
    let there = [&whole[..], &[P::new(300.0, 100.0), P::new(300.0, 300.0)]].concat();
    assert_eq!(Apart::of(&[&there], &[&whole]).strips, 0.0);
}

#[test]
fn a_part_that_cuts_the_thread_again_and_again_is_marked_to_check() {
    // Bars of satin well apart, sewn without a cut: the thread goes from one
    // to the next in the open, and nothing they become does.
    let bars = |n: usize| -> Vec<P> {
        (0..n)
            .flat_map(|k| {
                let x = 40.0 + 70.0 * k as f64;
                let mut bar = satin_between(|t| P::new(x, 100.0 + 120.0 * t), |t| P::new(x + 25.0, 100.0 + 120.0 * t), 120.0);
                if k % 2 == 1 {
                    bar.reverse();
                }
                bar
            })
            .collect()
    };
    for (n, doubt) in [(2, None), (5, Some(Doubt::Differs))] {
        let raw = file_of(&bars(n));
        assert_eq!(raw.plan().trim_count(), 0);
        let t = raw.trace_stitches().unwrap();
        let now = t.doc.plan();
        assert_eq!(now.trim_count(), n - 1);
        assert_eq!(t.runs[0].doubt, doubt, "{n} bars");
        let (apart, ..) = raw.compare_runs(0..1, &now);
        assert_eq!(apart.cuts, n - 1);
        assert!(apart.difference < CLOSE, "{apart:?}");
        // The file's own stitches are there to go back to.
        assert_eq!(t.runs[0].readings.iter().any(|r| r.0 == Reading::Original), n == 5);
    }
}

#[test]
fn many_more_stitches_or_cuts_count_against_a_reading() {
    let pts = satin_between(|t| P::new(100.0, 60.0 + 280.0 * t), |t| P::new(160.0, 60.0 + 280.0 * t), 280.0);
    let raw = file_of(&pts);
    let sewn: [&[P]; 1] = [&pts];
    let mut t = raw.try_out(0, infer(&sewn).unwrap(), &sewn).unwrap();
    assert!(t.apart.sews_on() && !t.apart.shows(), "{:?}", t.apart);
    let was = t.rank();
    t.apart.cuts = CUTS;
    assert!(t.rank() > was + WORTH && t.apart.shows());
    (t.apart.cuts, t.apart.grown) = (0, 4.0);
    assert!(t.rank() > was + 0.5 && t.apart.shows());
}

/// A fill's rows across a square, `apart` from one to the next.
fn filled(apart: f64) -> Vec<P> {
    (0..(160.0 / apart) as usize)
        .flat_map(|k| {
            let (y, on) = (100.0 + apart * k as f64, 8.0 * (k % 3) as f64);
            let mut row = vec![P::new(100.0, y)];
            row.extend((0..5).map(|i| P::new(115.0 + on + 25.0 * i as f64, y)));
            row.push(P::new(260.0, y));
            if k % 2 == 1 {
                row.reverse();
            }
            row
        })
        .collect()
}

#[test]
fn a_design_takes_stitches_as_short_as_its_files() {
    let shortest = |raw: Document| raw.trace_stitches().unwrap().doc.settings.min_stitch_mm;
    // Rows 0.4 mm apart have no use for a stitch under the usual shortest.
    assert_eq!(shortest(file_of(&filled(4.0))), crate::document::DEFAULT_MIN_STITCH_MM);
    // 0.2 mm apart, they turn with one: kept to the usual, the fill's edges
    // would be ragged.
    let raw = file_of(&filled(2.0));
    let mut fine = raw.trace_stitches().unwrap().doc;
    assert_eq!(fine.settings.min_stitch_mm, FINE);
    // How many times a row turns right at the sides.
    let at_edge = |d: &Document| {
        let b = svg::shapes_bounds(&d.shapes);
        let plan = d.plan();
        let runs = runs_of(&plan);
        let turns = runs.iter().flat_map(|r| r.windows(3)).filter(|w| (w[1].x - w[0].x) * (w[2].x - w[1].x) <= 0.0);
        turns.filter(|w| (w[1].x - b.min.x).min(b.max.x - w[1].x) < 1.5).count()
    };
    let smooth = at_edge(&fine);
    fine.settings.min_stitch_mm = crate::document::DEFAULT_MIN_STITCH_MM;
    let ragged = at_edge(&fine);
    assert!(ragged * 3 < smooth * 2, "{smooth} at the edge, then {ragged}");
}

/// What's dark in a picture, said to be `text`.
fn says(p: &Picture, text: &str) -> Vec<SeenText> {
    let dark = |x: usize, y: usize| p.gray[y * p.width + x] < 128;
    let mut b = crate::geom::Bounds::empty();
    for y in 0..p.height {
        (0..p.width).filter(|&x| dark(x, y)).for_each(|x| b.add(P::new(x as f64, y as f64)));
    }
    let corners = [b.min, P::new(b.max.x, b.min.y), b.max, P::new(b.min.x, b.max.y)];
    vec![SeenText { guesses: vec![text.into()], sure: 1.0, corners }]
}

const BUNDLED: [&str; 4] = ["Righteous", "Fredoka", "Oswald", "Staatliches"];

fn lettered(spec: &TextSpec) -> (Document, Document) {
    let mut d = Document::empty();
    d.add_lettering(spec, (0.0, 0.0)).unwrap();
    let file = opened(&pes::write_pes(&d.plan()).unwrap(), "pes");
    (d, file)
}

fn text_of(file: &Document, says: &TextReader<'_>, more: &str) -> Vec<TracedText> {
    let t = file.trace_stitches().unwrap();
    file.trace_text_in(&t, by(says), |f| BUNDLED.contains(&f) || f == more)
}

/// Read from pictures alone.
fn by<'a>(picture: &'a TextReader<'a>) -> TextReaders<'a> {
    TextReaders { picture: Some(picture), stitches: None }
}

/// All the needle points of a piece, said to be `text` on a level line.
fn all_say(n: &[Needle], text: &str) -> Vec<SewnText> {
    let of = |v: fn(&Needle) -> i32| n.iter().map(v).fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let ((left, right), (_, foot)) = (of(|p| p.0), of(|p| p.1));
    let baseline = [left, right].map(|x| P::new(x as f64, foot as f64)).to_vec();
    vec![SewnText { guesses: vec![text.into()], baseline, points: vec![0..n.len()] }]
}

#[test]
fn letters_read_from_needle_points_become_text() {
    for arc in [0.0, 60.0] {
        let spec = TextSpec { text: "OLIVER".into(), font: "Righteous".into(), size_mm: 14.0, arc_mm: arc, ..Default::default() };
        let (_, file) = lettered(&spec);
        let t = file.trace_stitches().unwrap();
        let read = |picture: Option<&TextReader<'_>>, says: &str| {
            let readers = TextReaders { picture, stitches: Some(&|n| all_say(n, says)) };
            file.trace_text_in(&t, readers, |f| BUNDLED.contains(&f))
        };
        let found = read(None, "OLIVER");
        let [t] = &found[..] else { panic!("{arc}: {} lines", found.len()) };
        assert_eq!((t.spec.text.as_str(), t.spec.font.as_str()), ("OLIVER", "Righteous"));
        assert!(t.sure && (t.spec.arc_mm - arc).abs() < 9.0, "{arc}: {:.2} {:?} {:?}", t.alike, t.apart, t.spec);
        // One reader right and the other wrong: what sews like the file is
        // what it says, whichever it came from.
        for (seen, sewn) in [("OLIVER", "GRAVEL"), ("GRAVEL", "OLIVER")] {
            let found = read(Some(&|p| says(p, seen)), sewn);
            assert_eq!(found.iter().map(|t| t.spec.text.as_str()).collect::<Vec<_>>(), ["OLIVER"]);
        }
    }
}

#[test]
fn bars_that_look_like_letters_are_only_offered() {
    // The strokes of a scroll, or a fence: they sew just as an I does.
    let spec = |text: &str| TextSpec { text: text.into(), font: "Righteous".into(), size_mm: 14.0, ..Default::default() };
    for (text, sure) in [("IIII", false), ("ILLI", true)] {
        let (_, file) = lettered(&spec(text));
        let t = file.trace_stitches().unwrap();
        let readers = TextReaders { picture: None, stitches: Some(&|n| all_say(n, text)) };
        let found = file.trace_text_in(&t, readers, |f| BUNDLED.contains(&f));
        let [t] = &found[..] else { panic!("{text}: {} lines", found.len()) };
        assert_eq!((t.spec.text.as_str(), t.sure), (text, sure), "{:.2}", t.alike);
    }
}

#[test]
fn a_word_read_a_letter_short_is_only_offered() {
    // (Set wider, the rest can fit: the letter that was missed is still
    // sewn there, and swapped in it would be gone.)
    let spec = |text: &str| TextSpec { text: text.into(), font: "Righteous".into(), size_mm: 14.0, ..Default::default() };
    for (text, read) in [("WILLOW", "WILOW"), ("HILLSIDE", "HILSIDE"), ("MOLLIE", "MOLIE")] {
        let (_, file) = lettered(&spec(text));
        let t = file.trace_stitches().unwrap();
        let readers = TextReaders { picture: None, stitches: Some(&|n| all_say(n, read)) };
        let found = file.trace_text_in(&t, readers, |f| BUNDLED.contains(&f));
        assert!(found.iter().all(|t| !t.sure || t.spec.text == text), "{text}: {:?}", found.iter().map(|t| (&t.spec.text, t.alike)).collect::<Vec<_>>());
    }
}

#[test]
fn a_patchs_words_are_read_one_at_a_time() {
    let mut d = Document::empty();
    for (text, y) in [("LIVE BIKE", 0.0), ("RIDE", 40.0)] {
        let spec = TextSpec { text: text.into(), font: "Righteous".into(), size_mm: 14.0, ..Default::default() };
        d.add_lettering(&spec, (0.0, y)).unwrap();
    }
    let file = opened(&pes::write_pes(&d.plan()).unwrap(), "pes");
    let t = file.trace_stitches().unwrap();
    // (By how wide each is, and nothing for what's more than a word.)
    let seen = std::sync::Mutex::new(Vec::new());
    let stitches = |n: &[Needle]| {
        let (a, b) = n.iter().fold((i32::MAX, i32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let gaps = n.iter().filter(|p| p.2 != 0).count();
        seen.lock().unwrap().push((b - a, gaps));
        Vec::new()
    };
    file.trace_text_in(&t, TextReaders { picture: None, stitches: Some(&stitches) }, |_| false);
    let seen = seen.into_inner().unwrap();
    let wide = |text: &str| {
        let mut d = Document::empty();
        let spec = TextSpec { text: text.into(), font: "Righteous".into(), size_mm: 14.0, ..Default::default() };
        d.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let b = svg::shapes_bounds(&d.shapes);
        b.width() as i32
    };
    for word in ["LIVE", "BIKE", "RIDE"] {
        assert!(seen.iter().any(|s| (s.0 - wide(word)).abs() < 12), "{word} is {} wide: {seen:?}", wide(word));
    }
}

#[test]
fn letters_are_read_back_as_text_in_their_font() {
    let spec = TextSpec { text: "OLIVER".into(), font: "Righteous".into(), size_mm: 20.0, spacing_mm: 1.0, ..Default::default() };
    let (drawn, file) = lettered(&spec);
    // (One letter read wrong: the font's own says which it is.)
    let found = text_of(&file, &|p| says(p, "OLJVER"), "");
    let [t] = &found[..] else { panic!("{} lines", found.len()) };
    assert_eq!((t.spec.text.as_str(), t.spec.font.as_str()), ("OLIVER", "Righteous"));
    assert!((t.spec.size_mm - 20.0).abs() < 0.6 && (t.spec.spacing_mm - 1.0).abs() < 0.3, "{:?}", t.spec);
    assert!(t.sure, "{:.2} {:?}", t.alike, t.apart);
    assert_eq!(t.parts.len(), file.trace_stitches().unwrap().runs.iter().filter(|r| !r.objects.is_empty()).count());
    // It's where the letters were, and text to change.
    let was = svg::shapes_bounds(&file.shapes);
    let mut now = t.doc.clone();
    assert!(was.center().dist(svg::shapes_bounds(&now.shapes).center()) < 3.0);
    let i = now.shapes.iter().position(|s| !s.id.is_empty()).unwrap();
    assert!(now.is_lettering(i));
    now.set_lettering(i, &TextSpec { text: "OLIVIA".into(), ..t.spec.clone() }).unwrap();
    // Its thread is the file's.
    let whole: Vec<usize> = (0..t.doc.shapes.len()).collect();
    let copied = t.doc.clone().copy(&whole).unwrap();
    let mut into = Document::empty();
    let at = into.paste(&copied, P::default()).unwrap();
    assert!(into.is_lettering(at[0]));
    assert_eq!(into.original_thread(at[0]), file.original_thread(0));
    assert!(file.original_thread(0).is_some());
    drop(drawn);
}

#[test]
fn letters_on_an_arc_are_read_back_as_text_on_one() {
    for arc in [60.0, -60.0] {
        let spec = TextSpec { text: "OLIVER".into(), font: "Righteous".into(), size_mm: 14.0, arc_mm: arc, ..Default::default() };
        let (_, file) = lettered(&spec);
        let found = text_of(&file, &|p| says(p, "OLIVER"), "");
        let [t] = &found[..] else { panic!("{} lines", found.len()) };
        assert_eq!((t.spec.text.as_str(), t.spec.font.as_str()), ("OLIVER", "Righteous"));
        assert!((t.spec.arc_mm - arc).abs() < 9.0, "{arc}: {:?}", t.spec);
        assert!(t.sure, "{arc}: {:.2} {:?}", t.alike, t.apart);
    }
}

#[test]
fn a_bx_fonts_letters_are_read_back_stitch_for_stitch() {
    let font = bx::insert_font(bx::test_font("Traced Bars"));
    let spec = TextSpec { text: "HOTEL".into(), font: font.name.clone(), size_mm: 20.0, spacing_mm: 0.0, ..Default::default() };
    let (_, file) = lettered(&spec);
    let found = text_of(&file, &|p| says(p, "HOTEL"), "Traced Bars");
    let [t] = &found[..] else { panic!("{} lines", found.len()) };
    assert_eq!((t.spec.text.as_str(), t.spec.font.as_str()), ("HOTEL", "Traced Bars"));
    assert_eq!(t.spec.size_mm, 20.0);
    assert!(t.sure && t.apart.difference < 0.02, "{:.2} {:?}", t.alike, t.apart);
    assert!(t.doc.shapes.iter().any(|s| s.stitches.is_some()), "its own stitches");
}

#[test]
fn what_isnt_text_stays_shapes() {
    // Read as a word, but nothing like one in any font.
    let raw = machine(include_str!("../../../examples/recognize/geometry.svg"));
    let t = raw.trace_stitches().unwrap();
    for word in ["DO", "WAGON"] {
        let found = raw.trace_text_in(&t, by(&|p| says(p, word)), |f| BUNDLED.contains(&f));
        assert!(found.iter().all(|t| !t.sure), "{word}: {:?}", found.iter().map(|t| (&t.spec.text, &t.spec.font, t.alike, t.apart, &t.parts)).collect::<Vec<_>>());
    }
    // Hardly read at all, or in no letters there's a font for.
    let unsure = |p: &Picture| says(p, "DO").into_iter().map(|s| SeenText { sure: 0.3, ..s }).collect::<Vec<_>>();
    assert!(raw.trace_text_in(&t, by(&unsure), |f| BUNDLED.contains(&f)).is_empty());
    assert!(raw.trace_text_in(&t, by(&|p| says(p, "茶")), |f| BUNDLED.contains(&f)).is_empty());
}

/// Rows across a block from `x.0` to `x.1` and down from `y.0` to `y.1`,
/// `apart` from one to the next and turned by `degrees`.
fn block(x: (f64, f64), y: (f64, f64), apart: f64, degrees: f64) -> Vec<P> {
    let about = P::new((x.0 + x.1) / 2.0, (y.0 + y.1) / 2.0);
    let (sin, cos) = degrees.to_radians().sin_cos();
    (0..((y.1 - y.0) / apart) as usize)
        .flat_map(|k| {
            let at = y.0 + apart * k as f64;
            let n = ((x.1 - x.0) / 25.0).ceil();
            let mut row: Vec<P> = (0..=n as usize).map(|i| P::new(x.0 + (x.1 - x.0) * i as f64 / n, at)).collect();
            if k % 2 == 1 {
                row.reverse();
            }
            row
        })
        .map(|p| p - about)
        .map(|p| about + P::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos))
        .collect()
}

/// A stitch file of several runs, each in its thread.
fn file_of_runs(runs: &[(&str, Vec<P>)]) -> Document {
    let paths: String = runs
        .iter()
        .map(|(thread, pts)| {
            let d: Vec<String> = pts.iter().map(|p| format!("{} {}", p.x, p.y)).collect();
            format!(r##"<path id="a_manual" data-zigzag-thread="none" fill="none" stroke="{thread}" d="M{}"/>"##, d.join("L"))
        })
        .collect();
    let xml = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 400 400">{paths}</svg>"##);
    Document::from_svg(&xml, "raw", None).unwrap()
}

const RED: &str = "#922323";

#[test]
fn comparison_does_not_hide_missing_stitches_under_a_later_source_run() {
    let first = block((70.0, 230.0), (70.0, 230.0), 4.0, 0.0);
    let later = block((50.0, 250.0), (50.0, 250.0), 4.0, 90.0);
    let file = file_of_runs(&[(RED, first), (RED, later)]);
    // Keep the first run in exactly the same place when the cover goes.
    let mut alone = file.clone();
    alone.shapes.truncate(1);
    let small = file_of_runs(&[(RED, block((110.0, 190.0), (110.0, 190.0), 4.0, 0.0))]).plan();
    let (apart, ..) = file.compare_runs(0..1, &small);
    assert!(apart.bare > 0.5, "{apart:?}");
    assert_eq!(apart.bare, alone.compare_runs(0..1, &small).0.bare);
    let mut recolored = file.clone();
    recolored.shapes[1].color = [0, 0, 255];
    assert_eq!(apart.bare, recolored.compare_runs(0..1, &small).0.bare);
}

#[test]
fn a_fill_sewn_in_sections_is_one_shape() {
    // Round a hole: over it, down one side, down the other, and under it.
    let raw = file_of_runs(&[
        (RED, block((50.0, 250.0), (50.0, 110.0), 4.0, 0.0)),
        (RED, block((50.0, 110.0), (110.0, 190.0), 4.0, 0.0)),
        (RED, block((190.0, 250.0), (110.0, 190.0), 4.0, 0.0)),
        (RED, block((50.0, 250.0), (190.0, 250.0), 4.0, 0.0)),
    ]);
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 1);
    assert_eq!(t.doc.shapes[0].params.kind, Some(Kind::Fill));
    let Geometry::Fill { rings, .. } = &t.doc.shapes[0].geometry else { panic!("no fill") };
    assert_eq!(rings.len(), 2, "the hole was sewn over");
    // It stands for all four, and none of them needs a look.
    assert_eq!(t.runs.len(), 4);
    assert_eq!(t.runs_in(3), 0..4);
    assert!(t.runs[..3].iter().all(|r| r.objects.is_empty()));
    assert!(t.runs.iter().all(|r| r.doubt.is_none()));
    let (apart, ..) = raw.compare_runs(0..4, &t.doc.plan());
    assert!(!apart.shows() && apart.difference < CLOSE, "{apart:?}");
}

#[test]
fn a_section_that_makes_no_sense_alone_goes_with_the_rest() {
    // The underlay of a whole block with the rows of its first part, then
    // the rows of the rest.
    let mut first = block((60.0, 240.0), (60.0, 240.0), 25.0, 90.0);
    first.extend(block((50.0, 250.0), (50.0, 100.0), 4.0, 0.0));
    let raw = file_of_runs(&[
        (RED, first),
        (RED, block((50.0, 250.0), (100.0, 170.0), 4.0, 0.0)),
        (RED, block((50.0, 250.0), (170.0, 250.0), 4.0, 0.0)),
    ]);
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 1);
    assert_eq!(t.runs_in(2), 0..3);
    assert!(t.runs.iter().all(|r| r.doubt.is_none()));
}

#[test]
fn shapes_side_by_side_are_not_sections() {
    let first = || block((50.0, 250.0), (50.0, 130.0), 4.0, 0.0);
    let shapes = |a: (&str, Vec<P>), b: (&str, Vec<P>)| file_of_runs(&[a, b]).trace_stitches().unwrap().doc.shapes.len();
    let next = |then: Vec<P>| shapes((RED, first()), (RED, then));
    // On from it, one shape. (So it's what's different below that counts.)
    assert_eq!(next(block((50.0, 250.0), (130.0, 210.0), 4.0, 0.0)), 1);
    // In another thread:
    assert_eq!(shapes((RED, first()), ("#333366", block((50.0, 250.0), (130.0, 210.0), 4.0, 0.0))), 2);
    // With a gap between them, narrow as it is:
    assert_eq!(next(block((50.0, 250.0), (134.5, 214.5), 4.0, 0.0)), 2);
    // Another way:
    assert_eq!(next(block((50.0, 250.0), (140.0, 220.0), 4.0, 10.0)), 2);
    // Twice as close together:
    assert_eq!(next(block((50.0, 250.0), (130.0, 210.0), 2.0, 0.0)), 2);
    // Touching by a corner:
    assert_eq!(next(block((220.0, 380.0), (130.0, 210.0), 4.0, 0.0)), 2);
    // And one on top of the other:
    assert_eq!(next(block((100.0, 200.0), (70.0, 122.0), 4.0, 0.0)), 2);
}

#[test]
fn sections_are_not_joined_past_a_stop() {
    let mut raw = file_of_runs(&[
        (RED, block((50.0, 250.0), (50.0, 130.0), 4.0, 0.0)),
        (RED, block((50.0, 250.0), (130.0, 210.0), 4.0, 0.0)),
    ]);
    raw.shapes[0].params.stop = Some(true);
    assert_eq!(raw.trace_stitches().unwrap().doc.shapes.len(), 2);
}

#[test]
fn a_section_can_share_a_run_with_another_shape() {
    // Most of a head, then a run with the last of it and the body, whose
    // rows lie another way. There's no gap between any of them.
    let mut rest = block((50.0, 250.0), (130.0, 180.0), 4.0, 0.0);
    rest.extend(block((40.0, 260.0), (190.0, 340.0), 4.0, 13.0));
    let raw = file_of_runs(&[(RED, block((50.0, 250.0), (50.0, 130.0), 4.0, 0.0)), (RED, rest)]);
    let t = raw.trace_stitches().unwrap();
    let ways: Vec<f64> = t.doc.shapes.iter().map(|s| s.params.angle.unwrap()).collect();
    assert!(ways.len() == 2 && ways[0].abs() < 1.0 && (ways[1] - 13.0).abs() < 1.0, "{ways:?}");
    let b = svg::shapes_bounds(&t.doc.shapes[..1]);
    assert!(b.height() > 120.0, "the head ends at {b:?}");
    assert_eq!(t.runs_in(1), 0..2);
    assert!(t.runs.iter().all(|r| r.doubt.is_none()));
}

#[test]
fn an_underlay_in_a_run_of_its_own_goes_with_its_shape() {
    let over = || block((50.0, 250.0), (50.0, 250.0), 2.5, 0.0);
    let raw = file_of_runs(&[(RED, block((55.0, 245.0), (55.0, 245.0), 6.0, 90.0)), (RED, over())]);
    let t = raw.trace_stitches().unwrap();
    assert_eq!(t.doc.shapes.len(), 1);
    assert_eq!(t.runs_in(1), 0..2);
    assert!(t.doc.shapes[0].params.angle.unwrap().abs() < 1.0);
    // Much more than what's over it is a shape that shows.
    let raw = file_of_runs(&[(RED, block((55.0, 395.0), (55.0, 245.0), 6.0, 90.0)), (RED, over())]);
    assert_eq!(raw.trace_stitches().unwrap().doc.shapes.len(), 2);
}

#[test]
fn a_line_drawn_between_two_shapes_keeps_them_apart() {
    let two = [
        (RED, block((50.0, 250.0), (50.0, 130.0), 4.0, 0.0)),
        (RED, block((50.0, 250.0), (130.0, 210.0), 4.0, 0.0)),
    ];
    let line: Vec<P> = (0..=12).map(|k| P::new(40.0 + 18.0 * k as f64, 128.0)).collect();
    let mut drawn = two.to_vec();
    drawn.push(("#000000", line));
    let shapes = |runs: &[(&str, Vec<P>)]| {
        let t = file_of_runs(runs).trace_stitches().unwrap();
        t.doc.shapes.iter().filter(|s| s.params.kind == Some(Kind::Fill)).count()
    };
    assert_eq!((shapes(&two), shapes(&drawn)), (1, 2));
    // Another shape sewn over where they meet doesn't.
    let mut covered = two.to_vec();
    covered.push(("#000000", block((40.0, 260.0), (90.0, 170.0), 4.0, 0.0)));
    assert_eq!(shapes(&covered), 2, "the two as one, and what's over them");
}

/// A block, as [`block`] has it, with its rows and not the block turned.
fn strip(x: (f64, f64), y: (f64, f64), apart: f64, degrees: f64) -> Vec<P> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mid = P::new((x.0 + x.1) / 2.0, (y.0 + y.1) / 2.0);
    let mut out = Vec::new();
    let mut back = false;
    for k in -200..200 {
        let on = mid + P::new(-sin, cos) * (apart * k as f64);
        // Where a row is inside, each way.
        let within = |at: f64, way: f64, (lo, hi): (f64, f64)| {
            if way.abs() < 1e-9 {
                return if (lo..hi).contains(&at) { (-1e9, 1e9) } else { (1.0, -1.0) };
            }
            let (a, b) = ((lo - at) / way, (hi - at) / way);
            (a.min(b), a.max(b))
        };
        let (a, b) = (within(on.x, cos, x), within(on.y, sin, y));
        let (from, to) = (a.0.max(b.0), a.1.min(b.1));
        if to - from < 5.0 {
            continue;
        }
        let n = ((to - from) / 25.0).ceil();
        let mut row: Vec<P> =
            (0..=n as usize).map(|i| on + P::new(cos, sin) * (from + (to - from) * i as f64 / n)).collect();
        if back {
            row.reverse();
        }
        back = !back;
        out.extend(row);
    }
    out
}

#[test]
fn strips_that_fan_out_are_one_shape() {
    // Foil: strips side by side, each turned a little from the last.
    let strips = |ways: &[f64]| {
        let at = |k: usize| 40.0 + 60.0 * k as f64;
        let runs: Vec<_> =
            ways.iter().enumerate().map(|(k, w)| (RED, strip((50.0, 300.0), (at(k), at(k + 1)), 3.0, *w))).collect();
        file_of_runs(&runs).trace_stitches().unwrap()
    };
    let foil = strips(&[-20.0, -5.0, 10.0, 25.0]);
    assert_eq!(foil.doc.shapes.len(), 1);
    assert_eq!(foil.runs_in(3), 0..4);
    // Sewn the way that's nearest to all of theirs, as close together.
    let p = &foil.doc.shapes[0].params;
    assert!((p.angle.unwrap() - 2.5).abs() < 1.0 && (p.spacing.unwrap() - 0.3).abs() < 0.03, "{p:?}");
    // Two could be two shapes. Turned further, they're sewn to be told
    // apart. And so far round in all, one way would look like none of them.
    assert_eq!(strips(&[0.0, 15.0]).doc.shapes.len(), 2);
    assert_eq!(strips(&[-35.0, 0.0, 35.0]).doc.shapes.len(), 3);
    assert!(strips(&[-45.0, -27.0, -9.0, 9.0, 27.0, 45.0]).doc.shapes.len() > 1);
}
