//! Stitch previews: an SVG drawing of the plan (thread-colored stitches, dashed
//! jumps, hoop outline) and a PNG rendering of it. Units are millimetres.

use crate::design::Design;
use crate::geom::{Bounds, FillRule, P, Polyline};
use anyhow::{Context, Result};
use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct PreviewOptions {
    /// Hoop (width, height) in mm to outline, centered on the origin.
    pub hoop_mm: Option<(f64, f64)>,
    /// The hoop's shape, drawn with its outline (straight corners by default).
    pub hoop_shape: crate::hoop::HoopShape,
    /// Fabric color behind the stitches.
    pub background: [u8; 3],
    pub show_jumps: bool,
    /// Drawn thread thickness, mm.
    pub thread_mm: f64,
    /// Marks drawn over the stitches: the notes someone pinned on
    /// the canvas for an agent to read.
    pub marks: Vec<Mark>,
    /// Frame exactly this area (design units) instead of the whole
    /// design or hoop: a close-up.
    pub region: Option<Bounds>,
    /// Draw this artwork (the shapes as drawn) instead of the stitches.
    pub art: Option<Vec<Art>>,
}

/// A shape of the artwork as drawn, before it's stitched (design units).
#[derive(Clone, Debug)]
pub enum Art {
    Fill {
        rings: Vec<Polyline>,
        rule: FillRule,
        color: [u8; 3],
    },
    Stroke {
        lines: Vec<(Polyline, bool)>,
        width: f64,
        color: [u8; 3],
    },
}

impl Art {
    fn points(&self) -> impl Iterator<Item = &P> {
        let (rings, lines): (&[Polyline], &[(Polyline, bool)]) = match self {
            Art::Fill { rings, .. } => (rings, &[]),
            Art::Stroke { lines, .. } => (&[], lines),
        };
        rings
            .iter()
            .flatten()
            .chain(lines.iter().flat_map(|(l, _)| l))
    }
}

/// A mark on a preview: a pin at `at`, or a box from `at` to `to` with
/// the pin at its corner (design units). `number` is the note's, for
/// whoever reads the marks; it isn't drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub number: u32,
    pub at: crate::geom::P,
    pub to: Option<crate::geom::P>,
}

/// The color marks are drawn in (the studio's blue, as on its canvas).
pub const MARK_RGB: [u8; 3] = [0, 122, 255];

impl Default for PreviewOptions {
    fn default() -> Self {
        PreviewOptions {
            hoop_mm: Some((100.0, 100.0)),
            hoop_shape: crate::hoop::HoopShape::Rect,
            background: [244, 241, 234],
            show_jumps: true,
            thread_mm: 0.32,
            marks: Vec::new(),
            region: None,
            art: None,
        }
    }
}

/// Fixed two-decimal millimetres, as in `{:.2}`. Multiplication by
/// 100 can round a value onto a half-cent boundary. Leave those ties
/// (and unusual values) to the standard formatter.
fn coordinate(out: &mut String, units: f64) {
    let mm = units / 10.0;
    let scaled = mm.abs() * 100.0;
    if !scaled.is_finite() || scaled >= 1_000_000.0 || scaled.fract() == 0.5 {
        let _ = write!(out, "{mm:.2}");
        return;
    }
    if mm.is_sign_negative() {
        out.push('-');
    }
    let n = scaled.round() as u32;
    let digit = |x: u32| char::from(b'0' + (x % 10) as u8);
    if n >= 1_000_000 {
        out.push('1');
    }
    if n >= 100_000 {
        out.push(digit(n / 100_000));
    }
    if n >= 10_000 {
        out.push(digit(n / 10_000));
    }
    if n >= 1_000 {
        out.push(digit(n / 1_000));
    }
    out.push(digit(n / 100));
    out.push('.');
    out.push(digit(n / 10));
    out.push(digit(n));
}

pub fn write_svg(d: &Design, opt: &PreviewOptions) -> String {
    svg_layer(d, opt, true)
}

fn svg_layer(d: &Design, opt: &PreviewOptions, background: bool) -> String {
    let b = match &opt.art {
        Some(art) => {
            let mut b = Bounds::empty();
            art.iter().flat_map(Art::points).for_each(|&p| b.add(p));
            b
        }
        None => d.bounds(),
    };
    let pad = 30.0;
    let (mut x0, mut y0, mut x1, mut y1) = if b.is_empty() {
        (-pad, -pad, pad, pad)
    } else {
        (b.min.x - pad, b.min.y - pad, b.max.x + pad, b.max.y + pad)
    };
    for m in &opt.marks {
        for p in std::iter::once(m.at).chain(m.to) {
            x0 = x0.min(p.x - pad);
            y0 = y0.min(p.y - pad);
            x1 = x1.max(p.x + pad);
            y1 = y1.max(p.y + pad);
        }
    }
    if let Some((hw, hh)) = opt.hoop_mm {
        x0 = x0.min(-hw * 5.0 - pad);
        y0 = y0.min(-hh * 5.0 - pad);
        x1 = x1.max(hw * 5.0 + pad);
        y1 = y1.max(hh * 5.0 + pad);
    }
    // The marks are sized to the picture; then room for each pin's head,
    // which stands above its point and a little to each side.
    let mut k = ((x1 - x0).max(y1 - y0) / 1000.0).clamp(0.4, 4.0);
    for m in &opt.marks {
        x0 = x0.min(m.at.x - PIN_HALF * k * 10.0 - pad);
        x1 = x1.max(m.at.x + PIN_HALF * k * 10.0 + pad);
        y0 = y0.min(m.at.y - PIN_TALL * k * 10.0 - pad);
    }
    // A close-up frames just its area (marks outside it are cut off),
    // with the marks sized to it.
    if let Some(r) = opt.region.filter(|r| !r.is_empty()) {
        (x0, y0, x1, y1) = (r.min.x, r.min.y, r.max.x, r.max.y);
        k = ((x1 - x0).max(y1 - y0) / 1000.0).clamp(0.02, 4.0);
    }
    let (w, h) = ((x1 - x0) / 10.0, (y1 - y0) / 10.0);
    let mut s = String::with_capacity(d.stitch_count() * 14 + 1024);
    let _ = write!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.1}mm" height="{h:.1}mm" viewBox="{:.1} {:.1} {:.1} {:.1}">"#,
        x0 / 10.0,
        y0 / 10.0,
        w,
        h
    );
    if background {
        let [r, g, bl] = opt.background;
        let _ = write!(
            s,
            r##"<rect x="{:.1}" y="{:.1}" width="{w:.1}" height="{h:.1}" fill="#{r:02x}{g:02x}{bl:02x}"/>"##,
            x0 / 10.0,
            y0 / 10.0
        );
    }
    if let Some((hw, hh)) = opt.hoop_mm {
        const LINE: &str = r##"fill="none" stroke="#9a9488" stroke-width="0.3" stroke-dasharray="2 1"/>"##;
        let (x, y) = (-hw / 2.0, -hh / 2.0);
        let _ = match opt.hoop_shape {
            crate::hoop::HoopShape::Round => write!(s, r#"<circle cx="0" cy="0" r="{:.1}" {LINE}"#, hw.min(hh) / 2.0),
            crate::hoop::HoopShape::Oval => write!(s, r#"<ellipse cx="0" cy="0" rx="{:.1}" ry="{:.1}" {LINE}"#, -x, -y),
            // (A plain one with corners just softened, as it's always been.)
            crate::hoop::HoopShape::Rect => write!(s, r#"<rect x="{x:.1}" y="{y:.1}" width="{hw:.1}" height="{hh:.1}" rx="4" {LINE}"#),
            shape => {
                let r = crate::hoop::Hoop::new(hw, hh, shape).corner_radius();
                write!(s, r#"<rect x="{x:.1}" y="{y:.1}" width="{hw:.1}" height="{hh:.1}" rx="{r:.1}" {LINE}"#)
            }
        };
    }
    if let Some(art) = &opt.art {
        write_art(&mut s, art);
        write_marks(&mut s, &opt.marks, k);
        s.push_str("</svg>\n");
        return s;
    }
    let mut last: Option<crate::geom::P> = None;
    for blk in &d.blocks {
        let color = format!(
            "#{:02x}{:02x}{:02x}",
            blk.color[0], blk.color[1], blk.color[2]
        );
        for run in &blk.runs {
            if opt.show_jumps
                && let (Some(a), Some(&b)) = (last, run.pts.first())
            {
                let _ = write!(
                    s,
                    r##"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="#888" stroke-width="0.08" stroke-dasharray="0.4 0.4"/>"##,
                    a.x / 10.0,
                    a.y / 10.0,
                    b.x / 10.0,
                    b.y / 10.0
                );
            }
            let _ = write!(
                s,
                r#"<polyline fill="none" stroke-linejoin="round" stroke-linecap="round" stroke-width="{:.2}" stroke="{color}" points=""#,
                opt.thread_mm
            );
            for p in &run.pts {
                coordinate(&mut s, p.x);
                s.push(',');
                coordinate(&mut s, p.y);
                s.push(' ');
            }
            s.push_str(r#""/>"#);
            last = run.pts.last().copied();
        }
    }
    write_marks(&mut s, &opt.marks, k);
    s.push_str("</svg>\n");
    s
}

/// Draw the artwork as drawn: fills in their color, strokes at their width.
fn write_art(s: &mut String, art: &[Art]) {
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let path = |s: &mut String, pts: &[P], closed: bool| {
        for (i, p) in pts.iter().enumerate() {
            let _ = write!(
                s,
                "{}{:.2},{:.2} ",
                if i == 0 { 'M' } else { 'L' },
                p.x / 10.0,
                p.y / 10.0
            );
        }
        if closed {
            s.push('Z');
        }
    };
    for a in art {
        match a {
            Art::Fill { rings, rule, color } => {
                s.push_str(r#"<path d=""#);
                for r in rings {
                    path(s, r, true);
                }
                let rule = match rule {
                    FillRule::NonZero => "nonzero",
                    FillRule::EvenOdd => "evenodd",
                };
                let _ = write!(s, r#"" fill="{}" fill-rule="{rule}"/>"#, hex(*color));
            }
            Art::Stroke {
                lines,
                width,
                color,
            } => {
                s.push_str(r#"<path d=""#);
                for (l, closed) in lines {
                    path(s, l, *closed);
                }
                // (A hairline is drawn thin, not left out.)
                let _ = write!(
                    s,
                    r#"" fill="none" stroke="{}" stroke-width="{:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                    hex(*color),
                    (width / 10.0).max(0.1)
                );
            }
        }
    }
}

/// How far a pin's head stands above its point, and reaches to each side
/// (mm, in a 100 mm picture).
const PIN_TALL: f64 = 6.6;
const PIN_HALF: f64 = 2.4;

/// Draw `marks` (see [`Mark`]) at `k` times their size for a 100 mm picture.
fn write_marks(s: &mut String, marks: &[Mark], k: f64) {
    let [r, g, b] = MARK_RGB;
    let c = format!("#{r:02x}{g:02x}{b:02x}");
    for m in marks {
        let (x, y) = (m.at.x / 10.0, m.at.y / 10.0);
        if let Some(to) = m.to {
            let (x1, y1) = (to.x / 10.0, to.y / 10.0);
            let _ = write!(
                s,
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{c}" fill-opacity="0.08" stroke="{c}" stroke-width="{:.2}" stroke-dasharray="{:.2} {:.2}"/>"#,
                x.min(x1),
                y.min(y1),
                (x1 - x).abs(),
                (y1 - y).abs(),
                0.35 * k,
                1.2 * k,
                0.8 * k
            );
        }
        // A pin: its point on the spot, its head above. (No number in
        // it: which note is which is told by where each one is.)
        let (hr, hy) = (PIN_HALF * k, y - (PIN_TALL - PIN_HALF) * k);
        let _ = write!(
            s,
            r#"<path d="M{x:.2},{y:.2} L{:.2},{:.2} A{hr:.2},{hr:.2} 0 1 1 {:.2},{:.2} Z" fill="{c}" stroke="white" stroke-width="{:.2}"/>"#,
            x - hr * 0.7,
            hy + hr * 0.7,
            x + hr * 0.7,
            hy + hr * 0.7,
            0.3 * k
        );
    }
}

/// Render the preview to a PNG `width_px` wide.
pub fn render_png(d: &Design, opt: &PreviewOptions, width_px: u32) -> Result<Vec<u8>> {
    encode_png(render_pixmap(d, opt, width_px)?)
}

/// A picture as a PNG, packed for speed: the default settings take longer
/// over it than drawing the design does. With nothing see-through in it,
/// it's written without the alpha, which is less to pack.
pub fn encode_png(picture: resvg::tiny_skia::Pixmap) -> Result<Vec<u8>> {
    let (w, h) = (picture.width(), picture.height());
    let opaque = picture.data().chunks_exact(4).all(|p| p[3] == 255);
    let mut pixels = picture.take_demultiplied();
    if opaque {
        let n = pixels.len() / 4;
        for i in 0..n {
            pixels.copy_within(i * 4..i * 4 + 3, i * 3);
        }
        pixels.truncate(n * 3);
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().context("encoding PNG")?;
    writer.write_image_data(&pixels).context("encoding PNG")?;
    writer.finish().context("encoding PNG")?;
    Ok(out)
}

/// The preview's pixels `width_px` wide: (width, height, RGBA, premultiplied).
pub fn render_rgba(d: &Design, opt: &PreviewOptions, width_px: u32) -> Result<(u32, u32, Vec<u8>)> {
    let p = render_pixmap(d, opt, width_px)?;
    Ok((p.width(), p.height(), p.take()))
}

fn render_pixmap(
    d: &Design,
    opt: &PreviewOptions,
    width_px: u32,
) -> Result<resvg::tiny_skia::Pixmap> {
    render_layer(d, opt, width_px, None)
}

/// Draw onto the preceding worksheet steps in the same fixed frame.
pub(super) fn render_layer(
    d: &Design,
    opt: &PreviewOptions,
    width_px: u32,
    base: Option<resvg::tiny_skia::Pixmap>,
) -> Result<resvg::tiny_skia::Pixmap> {
    let svg = svg_layer(d, opt, base.is_none());
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).context("preview SVG")?;
    let size = tree.size();
    // (A tall close-up is held to a picture that size high, too.)
    let scale = (width_px.clamp(64, 4096) as f32 / size.width()).min(4096.0 / size.height());
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = match base {
        Some(p) => {
            anyhow::ensure!((p.width(), p.height()) == (w, h), "preview frame changed");
            p
        }
        None => resvg::tiny_skia::Pixmap::new(w, h).context("allocating preview")?,
    };
    // Bands of it at once, each drawn as the whole picture moved up, with
    // some of its neighbours round it: a line is cut off at the edge of
    // what it's drawn on, and the cut mustn't show.
    const ROUND: u32 = 16;
    let cores = std::thread::available_parallelism().map_or(1, |c| c.get()) as u32;
    let band = h.div_ceil(cores).max(64);
    let row = w as usize * 4;
    let whole = pixmap.as_ref();
    let bands: Vec<u32> = (0..h).step_by(band as usize).collect();
    let drawn = crate::design::in_parallel(bands, |top| {
        let (from, to) = (top.saturating_sub(ROUND), (top + band + ROUND).min(h));
        let mut part = resvg::tiny_skia::Pixmap::new(w, to - from)?;
        part.data_mut().copy_from_slice(&whole.data()[from as usize * row..to as usize * row]);
        let at = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(0.0, -(from as f32));
        resvg::render(&tree, at, &mut part.as_mut());
        Some((top, top - from, part))
    });
    for part in drawn {
        let (top, skip, part) = part.context("allocating preview")?;
        let high = band.min(h - top) as usize * row;
        let (to, from) = (top as usize * row, skip as usize * row);
        pixmap.data_mut()[to..to + high].copy_from_slice(&part.data()[from..from + high]);
    }
    Ok(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::P;

    #[test]
    fn stitch_coordinates_match_fixed_precision_including_rounding_boundaries() {
        let check = |x: f64| {
            let mut s = String::new();
            coordinate(&mut s, x);
            assert_eq!(s, format!("{:.2}", x / 10.0), "{x:?}");
        };
        for x in [-0.0, 0.0, 99999.99, -100000.0, 1e20, f64::INFINITY, f64::NAN] {
            check(x);
        }
        for i in -10000..10000 {
            let x = (i as f64 + 0.5) / 10.0;
            check(x.next_down());
            check(x);
            check(x.next_up());
        }
    }

    /// `ZIGZAG_DESIGNS=<folder>` looks at every .svg in it as well.
    #[test]
    fn a_preview_drawn_in_bands_is_the_one_drawn_whole() {
        let here = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
        let mut files = vec![std::path::PathBuf::from(here).join("mosaic.svg")];
        if let Some(dir) = std::env::var_os("ZIGZAG_DESIGNS") {
            files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "svg")));
        }
        let mut off = Vec::new();
        for file in files {
            let Ok(doc) = crate::document::Document::open(&file) else { continue };
            let (d, opt) = (doc.plan(), PreviewOptions::default());
            let png = render_png(&d, &opt, 1024).unwrap();
            let bands = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
            let tree = usvg::Tree::from_str(&write_svg(&d, &opt), &usvg::Options::default()).unwrap();
            let mut whole = resvg::tiny_skia::Pixmap::new(bands.width(), bands.height()).unwrap();
            let scale = (1024.0 / tree.size().width()).min(4096.0 / tree.size().height());
            resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut whole.as_mut());
            let apart: Vec<u8> = bands.data().iter().zip(whole.data()).map(|(a, b)| a.abs_diff(*b)).filter(|&d| d > 0).collect();
            let most = apart.iter().max().copied().unwrap_or(0);
            println!("{}: {} of {} apart, at most {most}; {} KB, was {} KB", file.file_stem().unwrap().to_string_lossy(), apart.len(), whole.data().len(), png.len() / 1024, whole.encode_png().unwrap().len() / 1024);
            // (A band is drawn from its own top: here and there an edge
            // rounds to the next sixteenth of a pixel over, and again
            // where threads cross. Not a line of them, as a seam would be.)
            if most > 40 || apart.len() * 1000 > whole.data().len() {
                off.push(file);
            }
        }
        assert!(off.is_empty(), "{off:?}");
    }

    #[test]
    fn a_close_up_of_the_artwork_frames_its_region_and_draws_shapes_not_stitches() {
        let square = vec![
            P::new(0.0, 0.0),
            P::new(100.0, 0.0),
            P::new(100.0, 100.0),
            P::new(0.0, 100.0),
        ];
        let opt = PreviewOptions {
            hoop_mm: None,
            region: Some(Bounds {
                min: P::new(-20.0, -10.0),
                max: P::new(40.0, 50.0),
            }),
            art: Some(vec![
                Art::Fill {
                    rings: vec![square.clone()],
                    rule: FillRule::EvenOdd,
                    color: [255, 0, 0],
                },
                Art::Stroke {
                    lines: vec![(square, false)],
                    width: 0.5,
                    color: [0, 0, 255],
                },
            ]),
            ..Default::default()
        };
        let svg = write_svg(&Design::default(), &opt);
        assert!(svg.contains(r#"viewBox="-2.0 -1.0 6.0 6.0""#), "{svg}");
        assert!(svg.contains(r##"fill="#ff0000" fill-rule="evenodd""##));
        // A hairline is drawn thin rather than left out.
        assert!(svg.contains(r##"stroke="#0000ff" stroke-width="0.10""##));
        assert!(!svg.contains("<polyline"));
        let png = render_png(&Design::default(), &opt, 300).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn the_hoops_shape_is_drawn_with_its_outline() {
        use crate::hoop::HoopShape;
        let round = write_svg(
            &Design::default(),
            &PreviewOptions {
                hoop_mm: Some((91.0, 91.0)),
                hoop_shape: HoopShape::Round,
                ..Default::default()
            },
        );
        assert!(round.contains(r##"<circle cx="0" cy="0" r="45.5""##), "{round}");
        assert!(!round.contains("<rect x=\"-45.5\""), "{round}");
        let rounded = write_svg(
            &Design::default(),
            &PreviewOptions {
                hoop_mm: Some((100.0, 60.0)),
                hoop_shape: HoopShape::Rounded { radius: 12.0 },
                ..Default::default()
            },
        );
        assert!(rounded.contains(r##"rx="12.0""##), "{rounded}");
        // A plain hoop, as it was before there were shapes.
        let rect = write_svg(
            &Design::default(),
            &PreviewOptions {
                hoop_mm: Some((100.0, 60.0)),
                ..Default::default()
            },
        );
        assert!(rect.contains(r##"rx="4""##), "{rect}");
    }

    #[test]
    fn a_pins_head_is_inside_the_picture_however_big_it_is_drawn() {
        // A big hoop: the marks are drawn big, and one at the very top
        // needs that much room above it.
        for hoop in [(100.0, 100.0), (360.0, 200.0)] {
            let opt = PreviewOptions {
                hoop_mm: Some(hoop),
                marks: vec![Mark {
                    number: 1,
                    at: P::new(0.0, -hoop.1 * 5.0),
                    to: None,
                }],
                ..Default::default()
            };
            let svg = write_svg(&Design::default(), &opt);
            let view: Vec<f64> = svg
                .split("viewBox=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap()
                .split(' ')
                .map(|v| v.parse().unwrap())
                .collect();
            let k = (view[2].max(view[3]) / 100.0).min(4.0);
            let top = -hoop.1 / 2.0 - PIN_TALL * k.min(4.0);
            // (The picture grew for the head after its size was settled,
            // so the head is no bigger than this.)
            assert!(view[1] <= top + 0.5 * k, "{hoop:?}: {view:?} {top}");
            assert!(!svg.contains("<text"));
        }
    }
}
