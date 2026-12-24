//! Compare coverage in the two centered stitch previews. A useful check
//! for missing regions, independent of travel direction and stitch count.
use anyhow::{Result, ensure};
use std::collections::HashMap;
use zigzag::{design::Design, geom::P};

type Mask = HashMap<(i32, i32), [u8; 3]>;

fn footprint(design: &Design) -> Result<Mask> {
    let mut mask = Mask::new();
    // 0.1 mm grid, 0.4 mm thread. Use the SVG preview's 0.01 mm precision.
    let rounded = |p: P| P::new((p.x * 10.).round() / 10., (p.y * 10.).round() / 10.);
    let mut budget = 100_000_000usize;
    for block in &design.blocks {
        for run in &block.runs {
            for pair in run.pts.windows(2) {
                let a = rounded(pair[0]);
                let b = rounded(pair[1]);
                let v = b - a;
                let range =
                    |a: f64, b: f64| (a.min(b) - 2.).floor() as i32..=(a.max(b) + 2.).ceil() as i32;
                let xs = range(a.x, b.x);
                let ys = range(a.y, b.y);
                let cost = xs.clone().count().saturating_mul(ys.clone().count());
                ensure!(
                    cost <= budget && mask.len() < 5_000_000,
                    "Design too large for preview comparison"
                );
                budget -= cost;
                for x in xs {
                    for y in ys.clone() {
                        let q = P::new(x as f64, y as f64) - a;
                        let t = (q.dot(v) / v.dot(v).max(1e-9)).clamp(0., 1.);
                        if q.dist(v * t) <= 2.0 + 1e-7 {
                            mask.insert((x, y), block.color);
                        }
                    }
                }
            }
        }
    }
    Ok(mask)
}

pub fn report(input: &Design, traced: &Design) -> Result<()> {
    let a = footprint(input)?;
    let b = footprint(traced)?;
    let mut both = 0;
    let mut same_color = 0;
    for (point, color) in &a {
        if let Some(other) = b.get(point) {
            both += 1;
            same_color += usize::from(color == other);
        }
    }
    let union = a.len() + b.len() - both;
    ensure!(union > 0, "No sewn segments to compare");
    println!(
        "Simulated thread footprint (including manual runs): {:.2}% overlap, {:.2}% with matching top color",
        100. * both as f64 / union as f64,
        100. * same_color as f64 / union as f64
    );
    Ok(())
}
