//! What a shop's pre-flight check makes of what ZigZag's tools sew with
//! their defaults: objects drawn the way each tool draws them, at the
//! sizes people draw them, planned with a new document's settings, written
//! as a DST and read back, then measured as a stitch-file checker measures
//! (short and long stitches, uncut jumps, needle holes per square
//! millimetre, thread changes and trims) besides ZigZag's own checks.
//!
//!     ZIGZAG_FONT_DIR=fonts cargo run --profile trial --example preflight_defaults [-- --all]
//!
//! (`PF_MIN=0.3` plans with that shortest stitch, mm, in place of the
//! document's; `PF_DEBUG=NAME` lists the short stitches of the samples
//! whose names start so.)
//!
//! One line a sample; a sample with nothing to say is "clean". `--all`
//! lists ZigZag's info notes too.

use zigzag::checks::{self, Level};
use zigzag::design::Design;
use zigzag::document::Document;
use zigzag::document::TextSpec;
use zigzag::geom::P;
use zigzag::params::Kind;

/// What stitch-file checkers flag (Stitch Toolbox's published limits).
const SHORT: f64 = 3.0; // under 0.3 mm
const LONG: f64 = 121.0; // over 12.1 mm
const JUMP: f64 = 120.0; // over 12 mm, uncut
const HOLES_RED: u32 = 6; // needle points in one 1 mm square
const CHANGES: usize = 12;

#[derive(Default)]
struct Measured {
    stitches: usize,
    short: usize,
    shortest: f64,
    long: usize,
    jumps: usize,
    holes_peak: u32,
    holes_red: usize,
    cells: usize,
    changes: usize,
    trims: usize,
}

fn measure(d: &Design) -> Measured {
    let mut m = Measured { shortest: f64::INFINITY, ..Default::default() };
    let mut cells: std::collections::HashMap<(i64, i64), u32> = Default::default();
    m.changes = d.blocks.len().saturating_sub(1);
    for b in &d.blocks {
        let mut prev: Option<P> = None;
        for r in &b.runs {
            if r.trim_before {
                m.trims += 1;
            }
            if let (Some(q), Some(&first)) = (prev, r.pts.first())
                && !r.trim_before
                && q.dist(first) > JUMP
            {
                m.jumps += 1;
            }
            // (A run's first point is where a jump lands; the needle comes
            // down there with the stitch that repeats it, the first
            // needle-down, not a stitch of no length.)
            let skip = usize::from(r.pts.len() > 1 && r.pts[0] == r.pts[1]);
            for s in r.pts[skip..].windows(2) {
                let l = s[0].dist(s[1]);
                m.stitches += 1;
                if l < SHORT {
                    m.short += 1;
                    m.shortest = m.shortest.min(l);
                }
                if l > LONG {
                    m.long += 1;
                }
            }
            for p in &r.pts[skip..] {
                *cells.entry(((p.x / 10.0).floor() as i64, (p.y / 10.0).floor() as i64)).or_default() += 1;
            }
            prev = r.pts.last().copied().or(prev);
        }
    }
    m.holes_peak = cells.values().copied().max().unwrap_or(0);
    m.cells = cells.len();
    m.holes_red = cells.values().filter(|&&n| n >= HOLES_RED).count();
    m
}

/// A sample: a name and the document it's in.
struct Sample {
    name: String,
    doc: Document,
}

fn svg(name: &str, body: &str) -> Sample {
    let xml = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="-100 -100 200 200">{body}</svg>"#
    );
    Sample { name: name.into(), doc: Document::from_svg(&xml, name, None).expect(name) }
}

fn text(name: &str, spec: TextSpec) -> Sample {
    let mut doc = Document::empty();
    doc.add_lettering(&spec, (0.0, 0.0)).expect(name);
    Sample { name: name.into(), doc }
}

fn star(r: f64, inner: f64, n: usize) -> String {
    let mut d = String::new();
    for k in 0..n * 2 {
        let a = std::f64::consts::PI * k as f64 / n as f64 - std::f64::consts::FRAC_PI_2;
        let rr = if k % 2 == 0 { r } else { inner };
        d += &format!("{}{:.3},{:.3} ", if k == 0 { "M" } else { "L" }, rr * a.cos(), rr * a.sin());
    }
    d + "Z"
}

fn samples() -> Vec<Sample> {
    let mut out = Vec::new();
    // Rectangle, Ellipse, Polygon, Star: filled shapes, sewn as Fill.
    for (w, h) in [(6.0, 6.0), (20.0, 15.0), (60.0, 40.0), (120.0, 90.0)] {
        out.push(svg(
            &format!("rect {w}x{h} fill"),
            &format!(r##"<rect id="fill" x="{}" y="{}" width="{w}" height="{h}" fill="#336699"/>"##, -w / 2.0, -h / 2.0),
        ));
    }
    for r in [3.0, 10.0, 35.0] {
        out.push(svg(
            &format!("ellipse r{r} fill"),
            &format!(r##"<circle id="fill" cx="0" cy="0" r="{r}" fill="#993333"/>"##),
        ));
    }
    out.push(svg("star 30 fill", &format!(r##"<path id="fill" d="{}" fill="#cc9900"/>"##, star(15.0, 6.0, 5))));
    out.push(svg("star 60 fill", &format!(r##"<path id="fill" d="{}" fill="#cc9900"/>"##, star(30.0, 12.0, 5))));
    // Line tool, Pen (open): running stitch.
    out.push(svg("line 50 run", r##"<path id="run" d="M-25,0 L25,0" stroke="#000" fill="none"/>"##));
    out.push(svg(
        "pen curve run",
        r##"<path id="run" d="M-30,0 C-20,-25 0,25 10,0 S30,-20 35,5" stroke="#000" fill="none"/>"##,
    ));
    out.push(svg("spiral run", r##"<path id="run" d="M0,0 a2,2 0 1,1 4,0 a4,4 0 1,1 -8,0 a6,6 0 1,1 12,0 a8,8 0 1,1 -16,0" stroke="#000" fill="none"/>"##));
    // Brush: a 2 mm satin line, gentle, tight, and a small loop.
    for (name, d) in [
        ("brush S satin", "M-30,10 C-20,-20 0,30 10,0 S30,-20 35,5"),
        ("brush zigzag satin", "M-20,0 L-10,-10 L0,0 L10,-10 L20,0"),
        ("brush loop satin", "M0,-4 a4,4 0 1,1 -0.01,0"),
    ] {
        out.push(svg(name, &format!(r##"<path id="satin" d="{d}" stroke="#000" stroke-width="2" fill="none"/>"##)));
    }
    // Satin columns (Column tool) at widths people draw.
    for w in [1.5, 4.0, 8.0] {
        out.push(svg(
            &format!("column {w} satin"),
            &format!(r##"<path id="satin" d="M-25,0 C-10,-15 10,15 25,0" stroke="#000" stroke-width="{w}" fill="none"/>"##),
        ));
    }
    // A filled shape set to Satin (a ring and a bar).
    out.push(svg(
        "ring satin",
        r##"<path id="satin" fill-rule="evenodd" d="M0,-15 a15,15 0 1,0 0.01,0 Z M0,-11 a11,11 0 1,0 0.01,0 Z" fill="#000"/>"##,
    ));
    // Stacked: a badge of a disc, a ring on it and a star on that.
    out.push(svg(
        "stacked badge",
        &format!(
            r##"<circle id="fill" cx="0" cy="0" r="30" fill="#336699"/><path id="satin" fill-rule="evenodd" d="M0,-30 a30,30 0 1,0 0.01,0 Z M0,-26 a26,26 0 1,0 0.01,0 Z" fill="#ffcc00"/><path id="fill" d="{}" fill="#ffffff"/>"##,
            star(18.0, 7.0, 5)
        ),
    ));
    // Contour and the other fills at a middling size.
    for k in ["contour", "meander", "ripple", "cross", "blanket", "applique"] {
        out.push(svg(&format!("ellipse r20 {k}"), &format!(r##"<circle id="{k}" cx="0" cy="0" r="20" fill="#448844"/>"##)));
    }
    // Text, as the Text tool sets it (8 mm, bold, satin), in each bundled
    // font; and smaller and bigger in the default one.
    let fonts = [
        "Bebas Neue", "Cookie", "Dancing Script", "Fredoka", "Graduate", "Oswald", "Righteous",
        "Sacramento", "Satisfy", "Staatliches", "Yellowtail", "EMS Allure", "EMS Readability", "EMS Tech",
        "Hershey Sans", "Hershey Script", "Relief SingleLine",
    ];
    for f in fonts {
        out.push(text(
            &format!("text 8mm {f}"),
            TextSpec { text: "Happy Birthday 2026".into(), font: f.into(), ..TextSpec::default() },
        ));
    }
    for size in [5.0, 8.0, 15.0, 30.0] {
        out.push(text(
            &format!("text {size}mm default"),
            TextSpec { text: if size > 20.0 { "Hello" } else { "Hello ZigZag" }.into(), size_mm: size, ..TextSpec::default() },
        ));
    }
    out.push(text(
        "text 25mm fill",
        TextSpec { text: "Bold".into(), size_mm: 25.0, kind: Kind::Fill, ..TextSpec::default() },
    ));
    out
}

fn main() {
    let all = std::env::args().any(|a| a == "--all");
    let mut clean = 0;
    let samples = samples();
    let n = samples.len();
    let min: Option<f64> = std::env::var("PF_MIN").ok().and_then(|v| v.parse().ok());
    for mut s in samples {
        if let Some(m) = min {
            s.doc.settings.min_stitch_mm = m;
        }
        let opt = s.doc.plan_options();
        let design = s.doc.plan();
        let ours: Vec<_> = checks::check(&s.doc.shapes, &design, &opt, Some(zigzag::hoop::Hoop::rect(200.0, 200.0)), opt.cloth)
            .into_iter()
            .filter(|i| all || i.level > Level::Info)
            .collect();
        let dst = zigzag::formats::write_format_with(&design, "dst", &s.doc.settings.export_options()).expect("dst");
        let back = zigzag::formats::repair::check(&dst, "dst").expect("read back");
        let m = measure(&back.original);
        if std::env::var("PF_DEBUG").is_ok_and(|v| s.name.starts_with(&v)) {
            let pre = measure(&design);
            eprintln!("pre-export: {} stitches, {} short, {} red", pre.stitches, pre.short, pre.holes_red);
            for (name, d) in [("planned", &design), ("read back", &back.original)] {
                for b in &d.blocks {
                    for r in &b.runs {
                        let shorts: Vec<String> = r.pts.windows(2).enumerate().filter(|(_, s)| s[0].dist(s[1]) < SHORT)
                            .map(|(k, s)| format!("#{k}/{} {:.2}", r.pts.len(), s[0].dist(s[1]) / 10.0)).collect();
                        eprintln!("  {name} run trim={} {} pts; short: {}", r.trim_before, r.pts.len(), shorts.join(" "));
                    }
                }
            }
        }
        let mut theirs = Vec::new();
        if m.short > 0 {
            theirs.push(format!("{} short (<0.3 mm, least {:.2})", m.short, m.shortest / 10.0));
        }
        if m.long > 0 {
            theirs.push(format!("{} long (>12.1 mm)", m.long));
        }
        if m.jumps > 0 {
            theirs.push(format!("{} uncut jumps >12 mm", m.jumps));
        }
        if m.holes_red > 0 {
            theirs.push(format!(
                "{} mm² with ≥{HOLES_RED} holes, {:.1}% of the stitched area (peak {})",
                m.holes_red,
                100.0 * m.holes_red as f64 / m.cells.max(1) as f64,
                m.holes_peak
            ));
        }
        if m.changes > CHANGES {
            theirs.push(format!("{} thread changes", m.changes));
        }
        if m.trims > 0 && m.trims * 150 > m.stitches {
            theirs.push(format!("{} trims in {} stitches", m.trims, m.stitches));
        }
        if ours.is_empty() && theirs.is_empty() {
            clean += 1;
            println!("{:<34} clean ({} stitches, {} trims, peak {} holes/mm²)", s.name, m.stitches, m.trims, m.holes_peak);
            continue;
        }
        println!("{:<34} {} stitches, {} trims", s.name, m.stitches, m.trims);
        for t in theirs {
            println!("    checker: {t}");
        }
        for i in ours {
            println!("    zigzag {:?}: {}", i.level, checks::brief(&i.message));
        }
    }
    println!("\n{clean} of {n} samples clean");
}
