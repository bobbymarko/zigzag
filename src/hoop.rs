//! Hoop shapes: the sewing field a hoop really has, and how a design sits in
//! one.
//!
//! A hoop's size is its sewing field in mm, width by height, centred on the
//! design's origin. A hoop that isn't a plain rectangle says so with its
//! [`HoopShape`]: a circle (a round hoop, whose width and height are its
//! diameter) or a rectangle whose corners are rounded off. The area outside
//! the shape is the frame, and isn't sewn.
//!
//! Which shape a hoop is comes from the hoop itself:
//! - a Mighty Hoop preset ([`preset_shape`]), rounded corners from HoopMaster's
//!   frame maps, or a circle for the round 4.375″ hoop;
//! - a machine profile's round hoops ([`crate::machine::profile::Profile::hoop_shape`]);
//! - anything else, a custom hoop included, a plain rectangle.

/// The outline of a hoop's sewing field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoopShape {
    /// A plain rectangle: the whole sewing field is sewable.
    Rect,
    /// A rectangle with corners rounded off by this radius, mm.
    Rounded { radius: f64 },
    /// A circle, the smaller of the hoop's two sides across.
    Round,
}

/// A hoop's sewing field: its size and its shape, in mm, centred on the
/// design's origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hoop {
    /// Width, mm.
    pub w: f64,
    /// Height, mm.
    pub h: f64,
    pub shape: HoopShape,
}

/// A corner this close counts as inside: floating-point slack, mm.
const SLACK: f64 = 1e-6;

/// The gutter between a hoop's sewing field and its inner edge, mm, and so
/// how wide the frame is drawn around the sewing field: about 10 mm (a
/// Mighty Hoop 10×10 is 245 × 245 mm inside for a 225 × 225 mm sewing area;
/// the frame maps put the rim at 9–12.5 mm).
pub const FRAME_MM: f64 = 10.0;

/// How thick the hoop's plastic body is drawn outside its opening, mm: the
/// frame maps' outer outline is a few millimetres wider than the opening.
pub const WALL_MM: f64 = 5.0;

impl Hoop {
    pub fn new(w: f64, h: f64, shape: HoopShape) -> Hoop {
        Hoop { w, h, shape }
    }

    /// A plain rectangular hoop.
    pub fn rect(w: f64, h: f64) -> Hoop {
        Hoop::new(w, h, HoopShape::Rect)
    }

    /// The hoop itself, for drawing: its frame `rim` mm wide around the
    /// sewing field, in the same shape (a circle stays a circle).
    pub fn frame(&self, rim: f64) -> Hoop {
        let shape = match self.shape {
            HoopShape::Rect => HoopShape::Rect,
            HoopShape::Rounded { radius } => HoopShape::Rounded { radius: radius + rim },
            HoopShape::Round => HoopShape::Round,
        };
        Hoop::new(self.w + 2.0 * rim, self.h + 2.0 * rim, shape)
    }

    /// The corner radius in mm: 0 for a plain rectangle, half the smaller
    /// side for a circle (and for a rounded hoop whose radius asks for more
    /// than that, a stadium).
    pub fn corner_radius(&self) -> f64 {
        let half = self.w.min(self.h) / 2.0;
        match self.shape {
            HoopShape::Rect => 0.0,
            HoopShape::Rounded { radius } => radius.clamp(0.0, half),
            HoopShape::Round => half,
        }
    }

    /// How far the point `(x, y)` mm from the hoop's centre is inside the
    /// sewing field: positive inside, 0 on the edge, negative outside. For a
    /// circle this is the distance to the rim; for a rounded hoop, the
    /// distance to the nearest edge or to the rounded corner.
    pub fn clearance(&self, x: f64, y: f64) -> f64 {
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        if self.shape == HoopShape::Round {
            return a.min(b) - (x * x + y * y).sqrt();
        }
        let r = self.corner_radius();
        let dx = (x.abs() - (a - r)).max(0.0);
        let dy = (y.abs() - (b - r)).max(0.0);
        if dx > 0.0 && dy > 0.0 {
            r - (dx * dx + dy * dy).sqrt()
        } else {
            (a - x.abs()).min(b - y.abs())
        }
    }

    /// Whether the point `(x, y)` mm from the centre is in the sewing field.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.clearance(x, y) >= -SLACK
    }

    /// The least room between the box `(min, max)` mm from the centre and
    /// the sewing field's edge: negative if any part of the box is outside.
    pub fn room(&self, min: (f64, f64), max: (f64, f64)) -> f64 {
        [
            (min.0, min.1),
            (max.0, min.1),
            (min.0, max.1),
            (max.0, max.1),
        ]
        .into_iter()
        .map(|(x, y)| self.clearance(x, y))
        .fold(f64::INFINITY, f64::min)
    }

    /// The least clearance of any of `pts` (mm from the centre) from the
    /// sewing field: negative if any point is outside. `INFINITY` if none.
    pub fn room_over<I: IntoIterator<Item = (f64, f64)>>(&self, pts: I) -> f64 {
        pts.into_iter()
            .map(|(x, y)| self.clearance(x, y))
            .fold(f64::INFINITY, f64::min)
    }

    /// Whether the box `(min, max)` mm from the centre is wholly in the
    /// sewing field.
    pub fn fits(&self, min: (f64, f64), max: (f64, f64)) -> bool {
        self.room(min, max) >= -SLACK
    }

    /// Whether a design `w` × `h` mm, centred on the hoop, fits: with the
    /// shape as it is, or with `turn`, a quarter turn round.
    pub fn fits_size(&self, w: f64, h: f64, turn: bool) -> bool {
        let centred = |w: f64, h: f64| {
            self.fits((-w / 2.0, -h / 2.0), (w / 2.0, h / 2.0))
        };
        centred(w, h) || (turn && centred(h, w))
    }

    /// The largest fraction of a design `bw` × `bh` mm, centred, that fits
    /// the sewing field with `margin` mm to spare all round (1.0 if it
    /// already does). Never more than 1.0.
    pub fn fit_scale(&self, bw: f64, bh: f64, margin: f64) -> f64 {
        if bw <= 0.0 || bh <= 0.0 {
            return 1.0;
        }
        let fits = |k: f64| {
            self.room((-k * bw / 2.0, -k * bh / 2.0), (k * bw / 2.0, k * bh / 2.0)) >= margin
        };
        if fits(1.0) {
            return 1.0;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..48 {
            let mid = (lo + hi) / 2.0;
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// The outline as a closed polygon of points mm from the centre, going
    /// clockwise from the right-hand side: `steps` points to each quarter, at
    /// least one per corner.
    pub fn outline(&self, steps: usize) -> Vec<(f64, f64)> {
        use std::f64::consts::FRAC_PI_2;
        let steps = steps.max(1);
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        if self.shape == HoopShape::Round {
            let r = a.min(b);
            let n = steps * 4;
            return (0..n)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n as f64;
                    (r * t.cos(), r * t.sin())
                })
                .collect();
        }
        let r = self.corner_radius();
        if r <= 0.0 {
            return vec![(a, -b), (a, b), (-a, b), (-a, -b)];
        }
        // Each corner: an arc of the circle centred `r` inside the corner.
        let corners = [
            (a - r, -(b - r), -FRAC_PI_2, 0.0),
            (a - r, b - r, 0.0, FRAC_PI_2),
            (-(a - r), b - r, FRAC_PI_2, std::f64::consts::PI),
            (-(a - r), -(b - r), std::f64::consts::PI, 3.0 * FRAC_PI_2),
        ];
        let mut out = Vec::with_capacity(4 * (steps + 1));
        for (cx, cy, from, to) in corners {
            for i in 0..=steps {
                let t = from + (to - from) * i as f64 / steps as f64;
                out.push((cx + r * t.cos(), cy + r * t.sin()));
            }
        }
        out
    }
}

/// The sewing-field shape of a Mighty Hoop preset id (e.g. `mighty-111x111`).
///
/// The corner radii are HoopMaster's own frames: the HappyJapan/Melco frame
/// maps give each frame's outline as ten measurements from the centre to the
/// frame, every 10° from 0° to 90°. Each map fits a rounded rectangle to
/// within 1 mm (rms); the sewing field is that frame inset by the rim, so the
/// field's corner radius is the frame's less the rim (see [`MIGHTY_FIELD_RADII`]).
/// The round 4.375″ hoop is a circle.
pub fn preset_shape(preset: &str) -> Option<HoopShape> {
    if preset == "mighty-85.72x85.72" {
        return Some(HoopShape::Round);
    }
    MIGHTY_FIELD_RADII
        .iter()
        .find(|(id, _)| *id == preset)
        .map(|&(_, radius)| {
            if radius > 0.0 {
                HoopShape::Rounded { radius }
            } else {
                HoopShape::Rect
            }
        })
}

/// The corner radius of each Mighty Hoop's sewing field, mm, from the
/// frame maps (frame radius less the rim; see [`preset_shape`]). Holes are
/// hoops whose frame map HoopMaster doesn't publish: their frames follow the
/// standard Mighty Hoop corner (about 18 mm at the sewing field).
pub const MIGHTY_FIELD_RADII: &[(&str, f64)] = &[
    ("mighty-79x79", 19.0),
    ("mighty-82x132", 18.5),
    ("mighty-47.4x197.4", 18.0),
    ("mighty-111x111", 17.0),
    ("mighty-58.2x280.2", 18.5),
    ("mighty-205x88", 18.0),
    ("mighty-140.6x140.6", 18.0),
    ("mighty-109.47x201.68", 18.0),
    ("mighty-107x243", 20.5),
    ("mighty-138x189", 18.0),
    ("mighty-205x132", 19.5),
    ("mighty-160.53x160.53", 18.5),
    ("mighty-85.09x306.83", 19.5),
    ("mighty-85x392", 18.0),
    ("mighty-207x187.5", 18.0),
    ("mighty-170x259", 18.0),
    ("mighty-223.52x223.52", 19.0),
    ("mighty-174x305", 18.5),
    ("mighty-300.99x171.45", 18.5),
    ("mighty-254x305", 19.5),
    ("mighty-291x268", 19.5),
    ("mighty-235x387", 18.0),
    ("mighty-421x256", 18.0),
    ("mighty-234x463", 21.0),
    ("mighty-298x380", 57.0),
    ("mighty-378.46x294.64", 57.0),
    ("mighty-380.8x302.8", 20.5),
    ("mighty-377.4x353.4", 0.0),
    ("mighty-393.8x413.8", 93.5),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_rectangle_is_its_bounding_box() {
        let h = Hoop::rect(100.0, 60.0);
        assert!(h.contains(49.0, 29.0));
        assert!(!h.contains(51.0, 0.0));
        assert!((h.clearance(40.0, 20.0) - 10.0).abs() < 1e-9);
        assert!(h.fits((-50.0, -30.0), (50.0, 30.0)));
        assert!(!h.fits((-50.0, -30.0), (50.5, 30.0)));
    }

    #[test]
    fn a_round_hoop_is_a_circle_and_its_corners_are_not_sewn() {
        let h = Hoop::new(91.0, 91.0, HoopShape::Round);
        // An 80 mm square centred: its corner is 56.6 mm out, past the 45.5 mm rim.
        assert!(!h.fits((-40.0, -40.0), (40.0, 40.0)));
        // Side 64 mm: corner 45.25 mm out, inside.
        assert!(h.fits((-32.0, -32.0), (32.0, 32.0)));
        assert!(h.contains(45.0, 0.0));
        assert!(!h.contains(33.0, 33.0));
        // Turned a quarter: a circle doesn't care.
        assert!(!h.fits_size(80.0, 80.0, true));
        // Its outline stays on the circle.
        for (x, y) in h.outline(8) {
            assert!((x * x + y * y).sqrt() - 45.5 < 1e-6, "{x},{y}");
        }
    }

    #[test]
    fn a_rounded_hoop_cuts_its_corners_by_the_radius() {
        let h = Hoop::new(100.0, 100.0, HoopShape::Rounded { radius: 20.0 });
        // The sharp corner is gone; the middle of each side is intact.
        assert!(!h.contains(49.0, 49.0));
        assert!(h.contains(49.0, 29.0));
        assert!(h.contains(30.0, 30.0));
        assert!(h.clearance(49.0, 29.0) > 0.0);
        assert!(h.clearance(50.0, 30.0).abs() < 1e-9);
        // (45, 45) is 21.21 mm from the corner arc's centre at (30, 30),
        // just past its 20 mm radius: outside by 1.21 mm.
        assert!((h.clearance(45.0, 45.0) + 1.213_203_440_241_6).abs() < 1e-6);
        // A design filling the box has its corners outside.
        assert!(!h.fits((-50.0, -50.0), (50.0, 50.0)));
        assert!(h.fits((-30.0, -30.0), (30.0, 30.0)));
    }

    #[test]
    fn the_frame_sits_outside_the_field_in_the_same_shape() {
        let r = Hoop::new(100.0, 60.0, HoopShape::Rounded { radius: 14.0 }).frame(12.0);
        assert_eq!((r.w, r.h), (124.0, 84.0));
        assert_eq!(r.shape, HoopShape::Rounded { radius: 26.0 });
        assert!(!r.contains(62.5, 0.0));
        assert!(r.contains(61.5, 0.0));
        // The frame's corners are rounded too: its sharp corner is outside.
        assert!(!r.contains(61.0, 41.0));
        assert!(r.contains(60.0, 0.0));
        let c = Hoop::new(91.0, 91.0, HoopShape::Round).frame(12.0);
        assert_eq!((c.w, c.h), (115.0, 115.0));
        assert_eq!(c.corner_radius(), 57.5);
        assert!(c.contains(57.0, 0.0));
        assert!(!c.contains(58.0, 0.0));
    }

    #[test]
    fn every_mighty_hoop_preset_has_a_shape() {
        for (id, radius) in MIGHTY_FIELD_RADII {
            let shape = preset_shape(id).unwrap_or_else(|| panic!("{id} has no shape"));
            if *radius > 0.0 {
                assert_eq!(shape, HoopShape::Rounded { radius: *radius }, "{id}");
            } else {
                assert_eq!(shape, HoopShape::Rect, "{id}");
            }
        }
        assert_eq!(preset_shape("mighty-85.72x85.72"), Some(HoopShape::Round));
        assert_eq!(preset_shape("custom"), None);
    }
}
