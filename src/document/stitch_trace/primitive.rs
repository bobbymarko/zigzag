//! Prefer an editable SVG primitive only when the entire boundary fits.
//! The tolerances are in needle-grid units, independent of the hoop/zoom.

use crate::boolean::ring_area;
use crate::geom::{Bounds, P};
use std::f64::consts::PI;

#[derive(Clone, Copy)]
pub(super) enum Primitive {
    Circle(P, f64),
    Ellipse(Frame),
    Rect(Frame, f64),
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    center: P,
    half: P,
    angle: f64,
}

impl Primitive {
    pub(super) fn svg(self) -> (&'static str, String) {
        let (frame, radius) = match self {
            Self::Circle(c, r) => {
                return (
                    "Circle",
                    format!(r#"circle cx="{:.2}" cy="{:.2}" r="{r:.2}""#, c.x, c.y),
                );
            }
            Self::Ellipse(f) => (f, None),
            Self::Rect(f, r) => (f, Some(r)),
        };
        let Frame {
            center: c,
            half: h,
            angle,
        } = frame;
        let transform = if angle == 0.0 {
            String::new()
        } else {
            format!(
                r#" transform="rotate({:.3} {:.2} {:.2})""#,
                angle.to_degrees(),
                c.x,
                c.y
            )
        };
        if let Some(r) = radius {
            let name = if h.x == h.y { "Square" } else { "Rectangle" };
            (
                name,
                format!(
                    r#"rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{r:.2}"{transform}"#,
                    c.x - h.x,
                    c.y - h.y,
                    h.x * 2.,
                    h.y * 2.
                ),
            )
        } else {
            (
                "Ellipse",
                format!(
                    r#"ellipse cx="{:.2}" cy="{:.2}" rx="{:.2}" ry="{:.2}"{transform}"#,
                    c.x, c.y, h.x, h.y
                ),
            )
        }
    }
}

fn frame(pts: &[P], angle: f64) -> Frame {
    let (s, c) = angle.sin_cos();
    let mut bounds = Bounds::empty();
    for &p in pts {
        bounds.add(p.rotate(c, -s));
    }
    Frame {
        center: bounds.center().rotate(c, s),
        half: (bounds.max - bounds.min) * 0.5,
        angle,
    }
}

// Both a small average error and a bound on outliers. The latter prevents
// rounding away notches that are short relative to the perimeter.
fn matches(pts: &[P], error: impl Fn(P) -> f64, limit: f64) -> bool {
    let mut sum = 0.;
    for &p in pts {
        let d = error(p).abs();
        if d > limit {
            return false;
        }
        sum += d * d;
    }
    sum <= pts.len() as f64 * (limit * 0.45).powi(2)
}

pub(super) fn circle(pts: &[P]) -> Option<(P, f64)> {
    if pts.len() < 12 {
        return None;
    }
    let c = frame(pts, 0.).center;
    let r = (ring_area(pts) / PI).sqrt();
    let tol = (0.04 * r).clamp(1.5, 4.);
    (r >= 12. && matches(pts, |p| p.dist(c) - r, tol)).then_some((c, r))
}

/// The center of the area inside `pts`, and its spread about it (xx, yy,
/// xy). Unlike the outermost points, a rough row end hardly moves them.
fn spread(pts: &[P]) -> Option<(P, [f64; 3])> {
    // (About a point nearby, or the squares lose the difference.)
    let near = pts.first().copied()?;
    let (mut twice, mut first, mut second) = (0., P::default(), [0.; 3]);
    let mut a = *pts.last()? - near;
    for &b in pts {
        let b = b - near;
        let cross = a.x * b.y - b.x * a.y;
        twice += cross;
        first = first + (a + b) * cross;
        second[0] += cross * (a.x * a.x + a.x * b.x + b.x * b.x);
        second[1] += cross * (a.y * a.y + a.y * b.y + b.y * b.y);
        second[2] += cross * (a.x * b.y + 2. * (a.x * a.y + b.x * b.y) + b.x * a.y);
        a = b;
    }
    if twice.abs() < 1e-6 {
        return None;
    }
    let c = first * (1. / (3. * twice));
    Some((
        c + near,
        [
            second[0] / (6. * twice) - c.x * c.x,
            second[1] / (6. * twice) - c.y * c.y,
            second[2] / (12. * twice) - c.x * c.y,
        ],
    ))
}

fn ellipse(pts: &[P], area: f64) -> Option<Primitive> {
    let (center, [xx, yy, xy]) = spread(pts)?;
    let angle = 0.5 * (2. * xy).atan2(xx - yy);
    for a in [0., angle] {
        let (s, c) = a.sin_cos();
        // An ellipse's half axes are twice its spread along them.
        let along = xx * c * c + yy * s * s + 2. * xy * s * c;
        let across = xx * s * s + yy * c * c - 2. * xy * s * c;
        let h = P::new(2. * along.max(0.).sqrt(), 2. * across.max(0.).sqrt());
        if h.x.min(h.y) < 9. || (area / (PI * h.x * h.y) - 1.).abs() > 0.05 {
            continue;
        }
        if matches(
            pts,
            |p| {
                let d = (p - center).rotate(c, -s);
                let norm = (d.x / h.x).hypot(d.y / h.y);
                if norm < 1e-6 {
                    return f64::INFINITY;
                }
                d.len() * (1. - 1. / norm)
            },
            (h.x.min(h.y) * 0.05).clamp(1.4, 3.5),
        ) {
            return Some(Primitive::Ellipse(Frame { center, half: h, angle: a }));
        }
    }
    None
}

fn rectangle(pts: &[P], area: f64) -> Option<Primitive> {
    // Minimize the enclosing box instead of assuming its sides follow
    // the stitch angle. Works for squares where PCA has no preferred axis.
    let mut best = frame(pts, 0.);
    for step in [1.0_f64, 0.1] {
        let middle = best.angle;
        let count = if step == 1. { 45 } else { 9 };
        for i in -count..=count {
            let f = frame(pts, middle + (step * i as f64).to_radians());
            if f.half.x * f.half.y < best.half.x * best.half.y {
                best = f;
            }
        }
    }
    let mut h = best.half;
    if h.x.min(h.y) < 5. || area < 0.82 * 4. * h.x * h.y {
        return None;
    }
    let (s, c) = best.angle.sin_cos();
    let local: Vec<P> = pts
        .iter()
        .map(|&p| {
            let d = (p - best.center).rotate(c, -s);
            P::new(d.x.abs(), d.y.abs())
        })
        .collect();
    let limit = (h.x.min(h.y) * 0.08).clamp(1.8, 3.8);
    if (h.x - h.y).abs() <= 2.5 {
        let side = (h.x + h.y) / 2.;
        h = P::new(side, side);
        best.half = h;
    }
    // A round corner cuts (2 - sqrt(2)) * radius off the diagonal support.
    let inset = local
        .iter()
        .map(|p| h.x + h.y - p.x - p.y)
        .fold(f64::INFINITY, f64::min);
    let radius = (inset / (2. - 2f64.sqrt())).clamp(0., h.x.min(h.y));
    for r in [0., radius] {
        if r > 0. && r < 5. {
            continue;
        }
        let expected = 4. * h.x * h.y - (4. - PI) * r * r;
        if (area / expected - 1.).abs() > 0.06 {
            continue;
        }
        if matches(
            &local,
            |p| {
                let q = p - h + P::new(r, r);
                q.x.max(0.).hypot(q.y.max(0.)) + q.x.max(q.y).min(0.) - r
            },
            limit,
        ) && inset <= (2. - 2f64.sqrt()) * r + limit * 1.4
        {
            return Some(Primitive::Rect(best, r));
        }
    }
    None
}

pub(super) fn fit(pts: &[P]) -> Option<Primitive> {
    if let Some((c, r)) = circle(pts) {
        return Some(Primitive::Circle(c, r));
    }
    let area = ring_area(pts);
    ellipse(pts, area).or_else(|| rectangle(pts, area))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ellipse's outline, one point in `every` pushed out by `bump`.
    fn outline(center: P, half: P, degrees: f64, bump: f64, every: usize) -> Vec<P> {
        let (s, c) = degrees.to_radians().sin_cos();
        (0..240)
            .map(|i| {
                let t = i as f64 / 240. * 2. * PI;
                let out = if i % every == 0 { bump } else { 0. };
                center + P::new((half.x + out) * t.cos(), (half.y + out) * t.sin()).rotate(c, s)
            })
            .collect()
    }

    #[test]
    fn an_ellipse_is_found_whichever_way_it_lies_and_with_rough_ends() {
        let (center, half) = (P::new(310., -120.), P::new(100., 60.));
        for degrees in [0., 34., 90., -20.] {
            for (bump, every) in [(0., 1), (2., 20)] {
                let pts = outline(center, half, degrees, bump, every);
                let Some(Primitive::Ellipse(f)) = fit(&pts) else {
                    panic!("no ellipse at {degrees}°, {bump} rough");
                };
                assert!(f.center.dist(center) < 1., "{degrees}: {:?}", f.center);
                let (long, short) = (f.half.x.max(f.half.y), f.half.x.min(f.half.y));
                assert!((long - 100.).abs() < 1.5 && (short - 60.).abs() < 1.5, "{:?}", f.half);
            }
        }
    }

    #[test]
    fn a_shape_with_a_notch_is_no_ellipse() {
        let mut pts = outline(P::default(), P::new(100., 60.), 0., 0., 1);
        for p in &mut pts[55..65] {
            p.y -= 12.;
        }
        assert!(fit(&pts).is_none());
    }
}
