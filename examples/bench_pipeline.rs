//! Run with cargo run --profile trial --features editor --example bench_pipeline
//! Pass design paths as arguments to compare other workloads.
use std::hash::{DefaultHasher, Hasher};
use std::{hint::black_box, path::Path, time::Instant};
use zigzag::{
    checks,
    document::Document,
    formats::{bundle, dst, pes, preview},
};

fn time<T>(name: &str, mut run: impl FnMut() -> T) {
    let start = Instant::now();
    black_box(run());
    let count = (0.015 / start.elapsed().as_secs_f64()).clamp(1., 500.) as u32;
    let mut samples = [0.; 9];
    for t in &mut samples {
        let start = Instant::now();
        for _ in 0..count {
            black_box(run());
        }
        *t = start.elapsed().as_secs_f64() * 1000. / f64::from(count);
    }
    samples.sort_by(f64::total_cmp);
    println!("  {name:18} {:9.3} ms", samples[4]);
}

fn main() -> anyhow::Result<()> {
    let mut files: Vec<_> = std::env::args().skip(1).collect();
    if files.is_empty() {
        files = [
            "examples/bench-grid.svg",
            "examples/agent-badge-preview.png",
            "examples/badge.svg",
        ]
        .map(String::from)
        .to_vec();
    }
    for file in files {
        let mut doc = Document::open(Path::new(&file))?;
        let mut cache = Default::default();
        let d = doc.plan_cached(&mut cache);
        let opt = doc.plan_options();
        let preview = preview::PreviewOptions::default();
        let check = || checks::check(&doc.shapes, &d, &opt, None, doc.settings.cloth);
        let files =
            || bundle::files(&d, "sample", &Default::default(), Default::default()).unwrap();
        let svg = || preview::write_svg(&d, &preview);
        let png = || preview::render_png(&d, &preview, 1024).unwrap();
        println!(
            "{file} ({} shapes, {} stitches)",
            doc.shapes.len(),
            d.stitch_count()
        );
        // Include exact stitch coordinates, command bytes, checks and pixels.
        let mut hash = DefaultHasher::new();
        hash.write(format!("{d:?}{:?}", check()).as_bytes());
        hash.write(&dst::write_dst(&d));
        hash.write(&pes::write_pes(&d).unwrap());
        for (name, bytes) in files() {
            hash.write(name.as_bytes());
            hash.write(&bytes);
        }
        hash.write(svg().as_bytes());
        hash.write(&png());
        println!("  output {:016x}", hash.finish());
        time("plan", || doc.plan_cached(&mut Default::default()));
        time("checks", check);
        #[cfg(feature = "editor")]
        {
            use zigzag::editor::{
                stitches::{DrawOptions, StitchFrames, StitchLook},
                tools::canvas::StitchView,
            };
            let rect = epaint::Rect::from_min_size(epaint::Pos2::ZERO, epaint::vec2(1600., 1000.));
            let draw = DrawOptions {
                show_jumps: true,
                limit: usize::MAX,
                thread_mm: 0.32,
                view: StitchView::Thread,
                background: preview.background,
                moving: None,
                copy: false,
                hidden: None,
                faded: false,
            };
            let look = StitchLook {
                frame: 1,
                pixels_per_point: 2.,
                detail: 1.,
                clip: rect,
                realistic: true,
            };
            time("canvas new plan", || {
                StitchFrames::default().plan(rect, &Default::default(), &d, &draw, 0, 1, &look)
            });
        }
        time("DST", || dst::write_dst(&d));
        time("PES", || pes::write_pes(&d).unwrap());
        time("all formats", files);
        time("SVG preview", svg);
        time("PNG preview", png);
        if let Some(i) = d.per_shape.iter().position(|&n| n > 0) {
            let mut spacing = Some(0.35);
            time("edit + replan", || {
                std::mem::swap(&mut doc.shapes[i].params.spacing, &mut spacing);
                doc.plan_cached(&mut cache)
            });
        }
    }
    Ok(())
}
