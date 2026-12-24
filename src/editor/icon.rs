//! The icons the editor names (on a tool's bar, in a cursor), by what
//! they show, and how they're drawn: small line drawings in the spirit of
//! SF Symbols ([`draw`], into an overlay), crisp at any scale and in any
//! color. Every window draws the same ones (the studio with egui's
//! painter, a native app with its own paths).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Select,
    /// Illustrator's white arrow: an outline arrow with a point square.
    Direct,
    Hand,
    Pen,
    Text,
    TypeOnPath,
    Angle,
    Measure,
    Play,
    Pause,
    /// A filled square: stop.
    Stop,
    /// An embroidery machine: arm, pillar, bed and needle.
    Machine,
    /// [`Icon::Machine`] without the needle, for drawing it moving.
    MachineFrame,
    /// A plug: agents connected over MCP.
    Mcp,
    Share,
    Send,
    ViewOptions,
    Plus,
    Minus,
    ArrowUp,
    ArrowDown,
    /// An arrow down onto a tray: to download (a font from the catalogue).
    Download,
    /// Your designs kept online (Cloud Designs).
    Cloud,
    /// The files on this computer (File › Browse…).
    Computer,
    Warning,
    Info,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Link,
    FlipH,
    FlipV,
    RotateLeft,
    RotateRight,
    /// The Rotate tool, as VectorCraft draws it (Lucide's rotate-ccw):
    /// most of a circle, round to an arrowhead at the top left.
    RotateTool,
    /// Look again (Lucide's rotate-cw): the Rotate tool's arrow, mirrored.
    Refresh,
    /// Send (Lucide's send): a paper airplane, flying up and right.
    PaperPlane,
    Target,
    LeftPanel,
    RightPanel,
    ZoomFit,
    /// Opposing diagonal arrows for fitting the repeat to the motif.
    FitRepeat,
    Duplicate,
    /// Three lines: a panel's menu.
    Menu,
    /// An ×, to close.
    Close,
    /// An eye: shown (the Layers list's visibility column).
    Eye,
    /// A padlock: locked.
    Lock,
    /// Public: anyone can see it.
    Globe,
    /// A gear: more settings.
    Gear,
    /// Rename.
    Pencil,
    /// Panels, for the icon strip: stacked layers, a zigzag, a transform
    /// box, swatches, a page.
    Layers,
    Stitch,
    Transform,
    Swatches,
    /// Swatches as a list: a small square and a line, three times.
    SwatchList,
    /// A magnifying glass.
    Search,
    /// Books on a shelf, the last one leaning.
    FontExplorer,
    /// A folder with a plus in it: files, or a folder of them, to add.
    FolderPlus,
    Page,
    /// A spool of thread (the Threads panel).
    Spool,
    /// A design's page, with its hoop on it (the Document panel).
    Document,
    /// » and «: collapse or expand a dock.
    ChevronsRight,
    ChevronsLeft,
    /// Pathfinder: two squares merged, the back one cut, the overlap, the rest.
    PathUnite,
    PathMinusFront,
    PathIntersect,
    PathExclude,
    /// The Pathfinders row: the parts cut apart, the back one trimmed,
    /// trimmed and joined, cropped to the front one, the edges, the front
    /// one less the back.
    PathDivide,
    PathTrim,
    PathMerge,
    PathCrop,
    PathOutline,
    PathMinusBack,
    /// A paintbrush.
    Brush,
    /// Illustrator's Anchor Point tool: a caret over a point.
    AnchorPoint,
    /// Three dots: more.
    More,
    /// A four-point sparkle: the agent.
    Sparkle,
    /// The Pen with a + or a −: Add and Delete Anchor Point.
    PenAdd,
    PenDelete,
    /// A check mark: all clear.
    Check,
    /// An open book: a guide, getting started.
    Book,
    /// A mortarboard: teaching mode, a lesson.
    Teach,
    /// A clock face: earlier chats.
    History,
    /// A rounded corner.
    RoundCorner,
    /// A shape inside a heavy edge: Add Outline.
    AddOutline,
    /// An empty outline with a line struck through it: no outline
    /// (Remove Outline), as "none" is drawn for a stroke in Illustrator.
    NoOutline,
    /// The Brush group's clean-up tools: a brush over a smooth wave, an
    /// eraser cutting a line, two lines meeting at a point.
    Smooth,
    PathEraser,
    /// A smooth curve through three points: Simplify.
    Simplify,
    Join,
    /// The Pen's modes: a curve between two anchor points (a shape or
    /// line), and needle points joined by stitches (manual stitches).
    PenPath,
    NeedlePoints,
    /// Paragraph alignment: lines of text, left, centered, right.
    AlignLeft,
    AlignCenter,
    AlignRight,
    /// The Shape tools.
    ShapeRect,
    ShapeEllipse,
    ShapePolygon,
    ShapeStar,
    ShapeLine,
    /// A lesson's bar: back a step and on a step (a triangle against a
    /// bar), the canvas in two halves, a film camera.
    StepBack,
    StepForward,
    Split,
    Video,
    /// A loop of rope with its tail: the Lasso.
    Lasso,
    /// The Pen's nib over a curve through round points: Curvature.
    Curvature,
    /// Two rails bending together with rungs across: the Satin Column.
    Column,
    /// A pipette: the Eyedropper.
    Eyedropper,
    /// A blade on a handle: the Knife.
    Knife,
    /// Open scissors: the Scissors.
    Scissors,
    /// A block eraser leaning on the line it has rubbed out: the Eraser.
    Eraser,
    /// Two rings overlapping, where they overlap filled: the Shape Builder.
    ShapeBuilder,
    /// A bucket tipped over, paint pouring from its lip: the Paint Bucket.
    PaintBucket,
    /// A square, solid on the left and gone by the right.
    Gradient,
    /// A brush over the blob it has painted: the Blob Brush.
    BlobBrush,
    /// A speech bubble with one pointed corner: comment on the canvas for
    /// the agent (its marker there is the same shape).
    Comment,
    /// A paperclip: attach a file.
    Paperclip,
    /// An eye struck through: hide.
    EyeOff,
    /// One preview pane, a frame split down the middle, a frame with spots
    /// marked in it (what differs between two), or one with a curve and its
    /// points in it (a design to edit).
    SinglePane,
    Compare,
    Differences,
    Editable,
    /// A bin: delete.
    Trash,
    /// A frame with its left half filled: before; its right: after.
    BeforeHalf,
    AfterHalf,
    /// A rocket, off up and to the right: relaunch into an update.
    Rocket,
    /// A wrapped present: what's new in a version.
    Gift,
    /// The Stitch panel's Row Shape menu: two of a fill's rows as that shape
    /// lays them, turned over (`true`) where its line bulges the other way.
    Rows(Rows, bool),
}

impl Icon {
    /// The icon of this name (its variant's, as written here: "Brush",
    /// "BlobBrush"), for a window that names them in its own language.
    pub fn named(name: &str) -> Option<Icon> {
        Some(match name {
            "Select" => Icon::Select,
            "Direct" => Icon::Direct,
            "Hand" => Icon::Hand,
            "Pen" => Icon::Pen,
            "Text" => Icon::Text,
            "TypeOnPath" => Icon::TypeOnPath,
            "Angle" => Icon::Angle,
            "Measure" => Icon::Measure,
            "Play" => Icon::Play,
            "Pause" => Icon::Pause,
            "Stop" => Icon::Stop,
            "Machine" => Icon::Machine,
            "MachineFrame" => Icon::MachineFrame,
            "Mcp" => Icon::Mcp,
            "Share" => Icon::Share,
            "Send" => Icon::Send,
            "ViewOptions" => Icon::ViewOptions,
            "Plus" => Icon::Plus,
            "Minus" => Icon::Minus,
            "ArrowUp" => Icon::ArrowUp,
            "ArrowDown" => Icon::ArrowDown,
            "Download" => Icon::Download,
            "Cloud" => Icon::Cloud,
            "Computer" => Icon::Computer,
            "Warning" => Icon::Warning,
            "Info" => Icon::Info,
            "ChevronDown" => Icon::ChevronDown,
            "ChevronRight" => Icon::ChevronRight,
            "ChevronLeft" => Icon::ChevronLeft,
            "Link" => Icon::Link,
            "FlipH" => Icon::FlipH,
            "FlipV" => Icon::FlipV,
            "RotateLeft" => Icon::RotateLeft,
            "RotateRight" => Icon::RotateRight,
            "RotateTool" => Icon::RotateTool,
            "Refresh" => Icon::Refresh,
            "PaperPlane" => Icon::PaperPlane,
            "Target" => Icon::Target,
            "LeftPanel" => Icon::LeftPanel,
            "RightPanel" => Icon::RightPanel,
            "ZoomFit" => Icon::ZoomFit,
            "FitRepeat" => Icon::FitRepeat,
            "Duplicate" => Icon::Duplicate,
            "Menu" => Icon::Menu,
            "Close" => Icon::Close,
            "Eye" => Icon::Eye,
            "Lock" => Icon::Lock,
            "Globe" => Icon::Globe,
            "Gear" => Icon::Gear,
            "Pencil" => Icon::Pencil,
            "Layers" => Icon::Layers,
            "Stitch" => Icon::Stitch,
            "Transform" => Icon::Transform,
            "Swatches" => Icon::Swatches,
            "SwatchList" => Icon::SwatchList,
            "Search" => Icon::Search,
            "FontExplorer" => Icon::FontExplorer,
            "FolderPlus" => Icon::FolderPlus,
            "Page" => Icon::Page,
            "Spool" => Icon::Spool,
            "Document" => Icon::Document,
            "ChevronsRight" => Icon::ChevronsRight,
            "ChevronsLeft" => Icon::ChevronsLeft,
            "PathUnite" => Icon::PathUnite,
            "PathMinusFront" => Icon::PathMinusFront,
            "PathIntersect" => Icon::PathIntersect,
            "PathExclude" => Icon::PathExclude,
            "PathDivide" => Icon::PathDivide,
            "PathTrim" => Icon::PathTrim,
            "PathMerge" => Icon::PathMerge,
            "PathCrop" => Icon::PathCrop,
            "PathOutline" => Icon::PathOutline,
            "PathMinusBack" => Icon::PathMinusBack,
            "Brush" => Icon::Brush,
            "AnchorPoint" => Icon::AnchorPoint,
            "More" => Icon::More,
            "Sparkle" => Icon::Sparkle,
            "PenAdd" => Icon::PenAdd,
            "PenDelete" => Icon::PenDelete,
            "Check" => Icon::Check,
            "Book" => Icon::Book,
            "Teach" => Icon::Teach,
            "History" => Icon::History,
            "RoundCorner" => Icon::RoundCorner,
            "AddOutline" => Icon::AddOutline,
            "NoOutline" => Icon::NoOutline,
            "Smooth" => Icon::Smooth,
            "PathEraser" => Icon::PathEraser,
            "Simplify" => Icon::Simplify,
            "Join" => Icon::Join,
            "PenPath" => Icon::PenPath,
            "NeedlePoints" => Icon::NeedlePoints,
            "AlignLeft" => Icon::AlignLeft,
            "AlignCenter" => Icon::AlignCenter,
            "AlignRight" => Icon::AlignRight,
            "ShapeRect" => Icon::ShapeRect,
            "ShapeEllipse" => Icon::ShapeEllipse,
            "ShapePolygon" => Icon::ShapePolygon,
            "ShapeStar" => Icon::ShapeStar,
            "ShapeLine" => Icon::ShapeLine,
            "StepBack" => Icon::StepBack,
            "StepForward" => Icon::StepForward,
            "Split" => Icon::Split,
            "Video" => Icon::Video,
            "Lasso" => Icon::Lasso,
            "Curvature" => Icon::Curvature,
            "Column" => Icon::Column,
            "Eyedropper" => Icon::Eyedropper,
            "Knife" => Icon::Knife,
            "Scissors" => Icon::Scissors,
            "Eraser" => Icon::Eraser,
            "ShapeBuilder" => Icon::ShapeBuilder,
            "PaintBucket" => Icon::PaintBucket,
            "Gradient" => Icon::Gradient,
            "BlobBrush" => Icon::BlobBrush,
            "Comment" => Icon::Comment,
            "Paperclip" => Icon::Paperclip,
            "EyeOff" => Icon::EyeOff,
            "SinglePane" => Icon::SinglePane,
            "Compare" => Icon::Compare,
            "Differences" => Icon::Differences,
            "Editable" => Icon::Editable,
            "Trash" => Icon::Trash,
            "BeforeHalf" => Icon::BeforeHalf,
            "AfterHalf" => Icon::AfterHalf,
            "Rocket" => Icon::Rocket,
            "Gift" => Icon::Gift,
            _ => return None,
        })
    }
}

/// The shapes a fill's rows can be laid in from the Stitch panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// Straight, at the fill's angle: no line.
    Straight,
    /// The way the shape goes (Follow Shape): a row in a bent band.
    Follow,
    Arc,
    Peak,
    Wave,
}

// ---------------------------------------------------------------- drawing

use super::overlay::Overlay;
use epaint::emath::{Pos2, Rect, Vec2};
use epaint::{Color32, Shape, Stroke};

/// What [`draw`] draws with: an overlay that can be drawn into through a
/// shared reference (the icons hand their drawing helpers about as `Fn`s),
/// added to the one asked for when done.
struct Pen<'a> {
    out: std::cell::RefCell<&'a mut Overlay>,
}

impl<'a> Pen<'a> {
    fn new(out: &'a mut Overlay) -> Self {
        Pen { out: std::cell::RefCell::new(out) }
    }

    fn add(&self, shape: impl Into<Shape>) {
        self.out.borrow_mut().add(shape);
    }

    fn line_segment(&self, points: [Pos2; 2], stroke: impl Into<Stroke>) {
        self.out.borrow_mut().line_segment(points, stroke);
    }

    fn circle_filled(&self, center: Pos2, radius: f32, fill: impl Into<Color32>) {
        self.out.borrow_mut().circle_filled(center, radius, fill);
    }

    fn circle_stroke(&self, center: Pos2, radius: f32, stroke: impl Into<Stroke>) {
        self.out.borrow_mut().circle_stroke(center, radius, stroke);
    }

    fn rect_filled(&self, rect: Rect, radius: impl Into<epaint::CornerRadius>, fill: impl Into<Color32>) {
        self.out.borrow_mut().rect_filled(rect, radius, fill);
    }

    fn rect_stroke(
        &self,
        rect: Rect,
        radius: impl Into<epaint::CornerRadius>,
        stroke: impl Into<Stroke>,
        kind: epaint::StrokeKind,
    ) {
        self.out.borrow_mut().rect_stroke(rect, radius, stroke, kind);
    }

    /// Another icon, inside this one.
    fn icon(&self, r: Rect, icon: Icon, c: Color32, ppp: f32) {
        draw(&mut self.out.borrow_mut(), r, icon, c, ppp);
    }
}

/// A stitch type's picture (the Layers and Sequence rows', the Stitch
/// panel's), in `r`.
pub fn draw_kind(out: &mut Overlay, r: Rect, k: crate::params::Kind, c: Color32, pixels_per_point: f32) {
    use crate::params::Kind;
    let p = &Pen::new(out);
    let s = kind_stroke(pixels_per_point, c);
    let at = |x: f32, y: f32| Pos2::new(r.left() + x * r.width(), r.top() + y * r.height());
    match k {
        Kind::Fill => {
            // Staggered tatami rows.
            for row in 0..5 {
                let y = 0.1 + row as f32 * 0.2;
                let off = (row % 3) as f32 * 0.12;
                let mut x = 0.0;
                let mut pts = vec![at(0.0, y)];
                while x < 1.0 {
                    x = (x + 0.36 + if pts.len() == 1 { off - 0.12 } else { 0.0 }).min(1.0);
                    pts.push(at(x, y));
                }
                for w in pts.windows(2) {
                    p.line_segment([w[0] + Vec2::new(1.0, 0.0), w[1] - Vec2::new(1.0, 0.0)], s);
                }
            }
        }
        Kind::Satin => {
            let n = 9;
            let pts: Vec<Pos2> = (0..n)
                .map(|i| {
                    at(
                        i as f32 / (n - 1) as f32,
                        if i % 2 == 0 { 0.15 } else { 0.85 },
                    )
                })
                .collect();
            p.add(Shape::line(pts, s));
        }
        Kind::Run => {
            let pts: Vec<Pos2> = (0..=4)
                .map(|i| at(i as f32 / 4.0, 0.5 + 0.25 * ((i as f32) * 1.3).sin()))
                .collect();
            for w in pts.windows(2) {
                p.line_segment([w[0].lerp(w[1], 0.12), w[1].lerp(w[0], 0.12)], s);
            }
            for q in pts {
                p.circle_filled(q, 1.5, c);
            }
        }
        Kind::Skip => {
            let cen = r.center();
            let rad = r.height().min(r.width()) * 0.4;
            p.circle_stroke(cen, rad, s);
            let d = Vec2::splat(rad * std::f32::consts::FRAC_1_SQRT_2);
            p.line_segment([cen - d, cen + d], s);
        }
        Kind::Contour => {
            for k in 0..3 {
                let inset = k as f32 * r.height().min(r.width()) * 0.16;
                p.rect_stroke(
                    r.shrink(inset + 1.0),
                    8.0 - k as f32 * 2.5,
                    s,
                    epaint::StrokeKind::Inside,
                );
            }
        }
        Kind::Blanket => {
            p.line_segment([at(0.0, 0.8), at(1.0, 0.8)], s);
            for i in 0..5 {
                let x = 0.1 + i as f32 * 0.2;
                p.line_segment([at(x, 0.8), at(x, 0.2)], s);
            }
        }
        Kind::Couching => {
            // A line with three triangles on it, pointing the way it's sewn.
            p.line_segment([at(0.0, 0.5), at(1.0, 0.5)], s);
            for i in 0..3 {
                let x = 0.08 + i as f32 * 0.32;
                p.line_segment([at(x + 0.2, 0.5), at(x, 0.25)], s);
                p.line_segment([at(x, 0.25), at(x, 0.75)], s);
                p.line_segment([at(x, 0.75), at(x + 0.2, 0.5)], s);
            }
        }
        Kind::Applique => {
            let inner = r.shrink(5.0);
            let dash = Stroke::new(1.0, c.gamma_multiply(0.7));
            p.add(Shape::dashed_line(
                &[
                    inner.left_top(),
                    inner.right_top(),
                    inner.right_bottom(),
                    inner.left_bottom(),
                    inner.left_top(),
                ],
                dash,
                3.0,
                2.0,
            ));
            p.rect_stroke(
                r.shrink(1.0),
                3.0,
                Stroke::new(3.0, c),
                epaint::StrokeKind::Inside,
            );
        }
        Kind::Meander => {
            // A wandering line.
            let pts = [
                at(0.05, 0.85),
                at(0.1, 0.3),
                at(0.3, 0.25),
                at(0.35, 0.7),
                at(0.5, 0.75),
                at(0.55, 0.2),
                at(0.75, 0.15),
                at(0.8, 0.6),
                at(0.95, 0.65),
            ];
            let mut smooth = vec![pts[0]];
            for w in pts.windows(2) {
                smooth.push(w[0].lerp(w[1], 0.3));
                smooth.push(w[0].lerp(w[1], 0.7));
            }
            smooth.push(pts[pts.len() - 1]);
            p.add(Shape::line(smooth, s));
        }
        Kind::Ripple => {
            // Parallel waves distinguish open rows from closed contours.
            for y in [0.24, 0.5, 0.76] {
                let row = (0..=16).map(|i| {
                    let x = i as f32 / 16.;
                    at(x, y - 0.12 * (x * std::f32::consts::TAU).sin())
                }).collect();
                p.add(Shape::line(row, s));
            }
        }
        Kind::Cross => {
            for (x, y) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let d = 0.17;
                p.line_segment([at(x - d, y - d), at(x + d, y + d)], s);
                p.line_segment([at(x - d, y + d), at(x + d, y - d)], s);
            }
        }
        Kind::Tartan => {
            // Two bands each way, woven: each goes over the first band it
            // crosses and under the next. (Lines on whole pixels, to be crisp.)
            let band = [0.25f32, 5.0 / 12.0, 7.0 / 12.0, 0.75];
            let xs = band.map(|v| on_pixel(at(v, 0.0).x, s.width, pixels_per_point));
            let ys = band.map(|v| on_pixel(at(0.0, v).y, s.width, pixels_per_point));
            let (from, to) = (at(0.05, 0.05), at(0.95, 0.95));
            for i in 0..4 {
                // An upright band goes under the other level band; a level
                // one, under the upright band of its own number.
                let (under, own) = (2 * (1 - i / 2), 2 * (i / 2));
                let x = xs[i];
                p.line_segment([Pos2::new(x, from.y), Pos2::new(x, ys[under])], s);
                p.line_segment([Pos2::new(x, ys[under + 1]), Pos2::new(x, to.y)], s);
                let y = ys[i];
                p.line_segment([Pos2::new(from.x, y), Pos2::new(xs[own], y)], s);
                p.line_segment([Pos2::new(xs[own + 1], y), Pos2::new(to.x, y)], s);
            }
        }
        Kind::Motif => {
            // A little diamond, repeated: each row half a step along from
            // the one above. (Nothing like Satin's zigzag.)
            let d = 0.145;
            for (x, y) in [(0.25, 0.25), (0.75, 0.25), (0.5, 0.5), (0.25, 0.75), (0.75, 0.75)] {
                let pts = vec![at(x, y - d), at(x + d, y), at(x, y + d), at(x - d, y)];
                p.add(Shape::closed_line(pts, s));
            }
        }
        Kind::Photo => {
            // Rows that swell where the picture is dark.
            for (row, wide) in [(0.2f32, 0.0f32), (0.5, 0.16), (0.8, 0.08)] {
                let pts: Vec<Pos2> = (0..=8)
                    .map(|i| {
                        let x = i as f32 / 8.0;
                        let swell = wide * (1.0 - (2.0 * x - 1.0).abs());
                        at(x, row + if i % 2 == 0 { -swell } else { swell })
                    })
                    .collect();
                p.add(Shape::line(pts, s));
            }
        }
        Kind::Manual => p.icon(r, Icon::NeedlePoints, c, pixels_per_point),
    }
}

/// One step of an appliqué (see [`crate::params::AppliqueStep`]), each its
/// own picture of the piece's edge: the line sewn on the appliqué fabric to
/// cut it out by, the line alone, the zigzag that holds the piece, and the
/// thick edge that covers it.
pub fn draw_step(out: &mut Overlay, r: Rect, step: crate::params::AppliqueStep, c: Color32, pixels_per_point: f32) {
    use crate::params::AppliqueStep;
    let p = &Pen::new(out);
    let s = kind_stroke(pixels_per_point, c);
    let cloth = c.gamma_multiply(0.35);
    let dashed = |r: Rect| {
        let around = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        // (Whole dashes to a side, so every corner has one.)
        let unit = r.width() / 5.0;
        p.add(Shape::dashed_line(&around, s, unit, unit));
    };
    match step {
        AppliqueStep::Material => {
            p.rect_filled(r, 2.0, cloth);
            dashed(r.shrink(r.width() * 0.24));
        }
        AppliqueStep::Placement => dashed(r.shrink(s.width / 2.0 + 0.5)),
        AppliqueStep::TackDown => {
            // The piece, and a zigzag over its edge.
            let edge = r.top() + r.height() * 0.42;
            p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), edge), r.max), 0.0, cloth);
            let (left, wide) = (r.left() + s.width / 2.0, r.width() - s.width);
            let pts: Vec<Pos2> = (0..5)
                .map(|k| {
                    let way = if k % 2 == 0 { 1.0 } else { -1.0 };
                    Pos2::new(left + wide * k as f32 / 4.0, edge + way * r.height() * 0.27)
                })
                .collect();
            p.add(Shape::line(pts, s));
        }
        AppliqueStep::Cover => {
            p.rect_filled(r.shrink(2.0), 0.0, cloth);
            p.rect_stroke(r, 3.0, Stroke::new(r.width() * 0.25, c), epaint::StrokeKind::Inside);
        }
    }
}

/// The line a stitch type's picture is drawn with: whole pixels wide,
/// like the other icons' lines.
pub fn kind_stroke(pixels_per_point: f32, c: Color32) -> Stroke {
    let ppp = pixels_per_point;
    Stroke::new((1.3 * ppp).round().max(1.0) / ppp, c)
}

/// An icon's line weight in a box `side` points across (see
/// [`super::draw::line_width`]).
pub fn line_width(side: f32, pixels_per_point: f32) -> f32 {
    super::draw::line_width(side, pixels_per_point)
}

/// A coordinate (in points) moved to where a level or upright line `width`
/// wide is drawn crisp: an odd number of pixels wide, centered on a pixel;
/// even, between two.
fn on_pixel(v: f32, width: f32, pixels_per_point: f32) -> f32 {
    if !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
        return v;
    }
    if (width * pixels_per_point).round() as i64 % 2 == 1 {
        ((v * pixels_per_point - 0.5).round() + 0.5) / pixels_per_point
    } else {
        (v * pixels_per_point).round() / pixels_per_point
    }
}

/// Level and upright lines of a path moved onto the pixel grid, where a
/// line `width` wide is drawn crisp, as egui does for the rectangles icons
/// are also made of (it leaves paths where they are, and a line that falls
/// between pixels looks thinner than a rectangle's side next to it). Slanted
/// and curved parts stay where they are.
fn on_pixels(pts: &mut [Pos2], closed: bool, width: f32, pixels_per_point: f32) {
    let n = pts.len();
    if n < 2 || !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
        return;
    }
    let snap = |v: f32| on_pixel(v, width, pixels_per_point);
    let first = pts[0];
    let last = pts[n - 1];
    let mut prev = last;
    for i in 0..n {
        let cur = pts[i];
        let before = if i > 0 { Some(prev) } else { closed.then_some(last) };
        let after = if i + 1 < n { Some(pts[i + 1]) } else { closed.then_some(first) };
        for q in [before, after].into_iter().flatten() {
            if q == cur {
                continue;
            }
            if (q.x - cur.x).abs() < 1e-3 {
                pts[i].x = snap(cur.x);
            }
            if (q.y - cur.y).abs() < 1e-3 {
                pts[i].y = snap(cur.y);
            }
        }
        prev = cur;
    }
}

pub fn draw(out: &mut Overlay, r: Rect, icon: Icon, c: Color32, pixels_per_point: f32) {
    // Unit coordinates: (0,0) top-left .. (1,1) bottom-right of a square box.
    let side = r.width().min(r.height());
    let ppp = pixels_per_point;
    if !side.is_finite() || side <= 0.0 || !ppp.is_finite() || ppp <= 0.0 {
        return;
    }
    let p = &Pen::new(out);
    let w = line_width(side, ppp);
    let s = Stroke::new(w, c);
    let o = r.center() - Vec2::splat(side / 2.0);
    let at = |x: f32, y: f32| Pos2::new(o.x + x * side, o.y + y * side);
    let line = |pts: &[(f32, f32)]| {
        let mut v: Vec<Pos2> = pts.iter().map(|&(x, y)| at(x, y)).collect();
        on_pixels(&mut v, false, w, ppp);
        p.add(Shape::line(v, s));
    };
    let closed = |pts: &[(f32, f32)], fill: Option<Color32>| {
        let mut v: Vec<Pos2> = pts.iter().map(|&(x, y)| at(x, y)).collect();
        match fill {
            Some(f) => p.add(Shape::convex_polygon(v, f, Stroke::NONE)),
            None => {
                on_pixels(&mut v, true, w, ppp);
                p.add(Shape::closed_line(v, s))
            }
        };
    };
    let arc = |cx: f32, cy: f32, rad: f32, a0: f32, a1: f32| {
        let n = 16;
        let pts: Vec<Pos2> = (0..=n)
            .map(|k| {
                let a = a0 + (a1 - a0) * k as f32 / n as f32;
                at(cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, s));
    };
    // For icons laid out in whole screen pixels: the line's width, a part of
    // the box, and a level line's height, in pixels.
    let t = (w * ppp).round().max(1.0);
    let whole = |v: f32| (v * side * ppp).round();
    let level = |y: f32| on_pixel(at(0.0, y).y, w, ppp) * ppp;
    use std::f32::consts::PI;
    match icon {
        Icon::Select => {
            closed(
                &[
                    (0.25, 0.08),
                    (0.25, 0.82),
                    (0.43, 0.65),
                    (0.56, 0.95),
                    (0.68, 0.9),
                    (0.55, 0.6),
                    (0.8, 0.6),
                ],
                None,
            );
        }
        Icon::Direct => {
            closed(
                &[
                    (0.18, 0.06),
                    (0.18, 0.7),
                    (0.33, 0.56),
                    (0.44, 0.8),
                    (0.54, 0.76),
                    (0.44, 0.52),
                    (0.64, 0.52),
                ],
                None,
            );
            p.rect_stroke(
                Rect::from_min_max(at(0.66, 0.68), at(0.92, 0.94)),
                0.0,
                s,
                epaint::StrokeKind::Middle,
            );
        }
        Icon::Hand => {
            // An open hand in one outline: four round-tipped fingers side
            // by side (the middle one tallest), the palm rounding down to
            // the wrist, and a thumb out to the upper left. Short lines
            // part the fingers. It fills the box as the other tools do,
            // its lines' outer edges about 0.06 in from each side.
            //
            // The fingers' sides and the palm's foot are put on the pixel
            // grid before the curves are fitted to them (moving them after,
            // as `on_pixels` does, would leave each fingertip a sliver off
            // its sides, and the join a spike).
            let grid_x = |x: f32| (on_pixel(at(x, 0.0).x, w, ppp) - o.x) / side;
            let grid_y = |y: f32| (on_pixel(at(0.0, y).y, w, ppp) - o.y) / side;
            let edges = [0.29, 0.43, 0.57, 0.71, 0.85].map(grid_x);
            let foot = grid_y(0.9);
            let fingers: [(f32, f32, f32); 4] = std::array::from_fn(|i| {
                let tip = [0.3, 0.18, 0.215, 0.33][i];
                (
                    (edges[i] + edges[i + 1]) / 2.0,
                    tip,
                    (edges[i + 1] - edges[i]) / 2.0,
                )
            });
            let arc_pts =
                |cx: f32, cy: f32, r: f32, a0: f32, a1: f32, out: &mut Vec<(f32, f32)>| {
                    let n = 10;
                    for k in 0..=n {
                        let a = a0 + (a1 - a0) * k as f32 / n as f32;
                        out.push((cx + r * a.cos(), cy + r * a.sin()));
                    }
                };
            let cubic = |p: [(f32, f32); 4], out: &mut Vec<(f32, f32)>| {
                let n = 12;
                for k in 1..=n {
                    let t = k as f32 / n as f32;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    out.push((
                        (0..4).map(|i| w[i] * p[i].0).sum(),
                        (0..4).map(|i| w[i] * p[i].1).sum(),
                    ));
                }
            };
            // The thumb's axis, pointing up and left; its sides toward the
            // fingers (inner) and away (outer); its tip.
            let len = (0.42f32 * 0.42 + 0.91 * 0.91).sqrt();
            let d = (-0.42 / len, -0.91 / len);
            let inner = (-d.1, d.0);
            let outer = (d.1, -d.0);
            let (tip, r) = ((0.19, 0.49), 0.07);
            // Where the thumb's inner side meets the index finger.
            let index_left = edges[0];
            let from = (tip.0 + r * inner.0, tip.1 + r * inner.1);
            let join = (index_left, from.1 - d.1 * (index_left - from.0) / -d.0);
            // Where a short finger meets a taller one the outline would run
            // down one side and straight back up the other (a turn egui draws
            // as a spike), so it is drawn as strokes that end on the fingers'
            // shared sides instead. A finger's stroke starts where its left
            // side shows above the finger before it, rounds its tip, and runs
            // down its right side, which parts it from the next one.
            let separator = 0.45;
            let finger = |i: usize, out: &mut Vec<(f32, f32)>| {
                let (x, y, r) = fingers[i];
                if i > 0 && fingers[i - 1].1 > y {
                    out.push((edges[i], fingers[i - 1].1));
                }
                arc_pts(x, y, r, PI, 2.0 * PI, out);
            };
            let stroke = |pts: Vec<(f32, f32)>| {
                p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), s));
            };
            for i in 1..3 {
                let mut pts = Vec::new();
                finger(i, &mut pts);
                pts.push((edges[i + 1], separator));
                stroke(pts);
            }
            // The rest in one stroke: the little finger, down the palm's
            // side, round its foot, up the thumb, and over the index finger.
            let mut pts = Vec::new();
            finger(3, &mut pts);
            let right = edges[4];
            pts.push((right, 0.6));
            cubic(
                [(right, 0.6), (right, 0.8), (0.71, foot), (0.56, foot)],
                &mut pts,
            );
            pts.push((0.45, foot));
            let edge = (tip.0 + r * outer.0, tip.1 + r * outer.1);
            let wrist = (edge.0 - d.0 * 0.22, edge.1 - d.1 * 0.22);
            cubic(
                [
                    (0.45, foot),
                    (0.37, foot),
                    (wrist.0 - d.0 * 0.08, wrist.1 - d.1 * 0.08),
                    wrist,
                ],
                &mut pts,
            );
            let a = outer.1.atan2(outer.0);
            arc_pts(tip.0, tip.1, r, a, a + PI, &mut pts);
            pts.push(join);
            finger(0, &mut pts);
            pts.push((edges[1], separator));
            stroke(pts);
        }
        Icon::Pen => {
            // Fountain-pen nib.
            closed(
                &[
                    (0.5, 0.05),
                    (0.8, 0.45),
                    (0.62, 0.92),
                    (0.38, 0.92),
                    (0.2, 0.45),
                ],
                None,
            );
            line(&[(0.5, 0.05), (0.5, 0.52)]);
            p.circle_stroke(at(0.5, 0.58), side * 0.06, s);
        }
        Icon::Text => {
            line(&[(0.18, 0.12), (0.82, 0.12)]);
            line(&[(0.18, 0.12), (0.18, 0.24)]);
            line(&[(0.82, 0.12), (0.82, 0.24)]);
            line(&[(0.5, 0.12), (0.5, 0.9)]);
            line(&[(0.36, 0.9), (0.64, 0.9)]);
        }
        Icon::TypeOnPath => {
            line(&[(0.3, 0.08), (0.7, 0.08)]);
            line(&[(0.5, 0.08), (0.5, 0.6)]);
            let wave = |k: i32| {
                let x = k as f32 / 12.0;
                (0.06 + 0.88 * x, 0.8 - 0.14 * (x * 2.0 * PI).sin())
            };
            line(&(0..=12).map(wave).collect::<Vec<_>>());
        }
        Icon::Angle => {
            line(&[(0.1, 0.88), (0.92, 0.88)]);
            line(&[(0.1, 0.88), (0.78, 0.2)]);
            arc(0.1, 0.88, 0.45, -PI / 4.0, 0.0);
        }
        Icon::Measure => {
            closed(
                &[(0.05, 0.32), (0.95, 0.32), (0.95, 0.68), (0.05, 0.68)],
                None,
            );
            for (k, x) in [0.22, 0.38, 0.54, 0.7, 0.86].iter().enumerate() {
                line(&[(*x, 0.32), (*x, if k % 2 == 0 { 0.5 } else { 0.44 })]);
            }
        }
        Icon::AnchorPoint => {
            line(&[(0.14, 0.86), (0.5, 0.2), (0.86, 0.86)]);
            p.rect_stroke(
                Rect::from_center_size(at(0.5, 0.2), Vec2::splat(side * 0.2)),
                0.0,
                s,
                epaint::StrokeKind::Middle,
            );
        }
        Icon::Brush => {
            // Handle up-right, ferrule, then the bristles' tip down-left.
            line(&[(0.92, 0.08), (0.52, 0.48)]);
            closed(
                &[(0.5, 0.42), (0.58, 0.5), (0.46, 0.62), (0.38, 0.54)],
                None,
            );
            closed(
                &[
                    (0.38, 0.54),
                    (0.46, 0.62),
                    (0.34, 0.8),
                    (0.12, 0.9),
                    (0.2, 0.68),
                ],
                Some(c),
            );
        }
        Icon::Check => line(&[(0.16, 0.54), (0.4, 0.78), (0.86, 0.24)]),
        Icon::History => {
            // (With room round it: a circle as large as its box looks
            // larger than the icons beside it.)
            p.circle_stroke(at(0.5, 0.5), side * 0.36, s);
            line(&[(0.5, 0.29), (0.5, 0.5), (0.65, 0.6)]);
        }
        Icon::PenAdd | Icon::PenDelete => {
            // The nib, a little smaller and to the right, the sign at top left.
            let nib = Rect::from_min_size(at(0.3, 0.12), Vec2::splat(side * 0.78));
            p.icon(nib, Icon::Pen, c, ppp);
            line(&[(0.04, 0.22), (0.36, 0.22)]);
            if icon == Icon::PenAdd {
                line(&[(0.2, 0.06), (0.2, 0.38)]);
            }
        }
        Icon::Book => {
            // Two pages, open, meeting at the spine.
            closed(&[(0.08, 0.24), (0.47, 0.32), (0.47, 0.86), (0.08, 0.78)], None);
            closed(&[(0.53, 0.32), (0.92, 0.24), (0.92, 0.78), (0.53, 0.86)], None);
        }
        Icon::Teach => {
            // The board from above, the cap under it, and its tassel.
            closed(&[(0.5, 0.2), (0.96, 0.42), (0.5, 0.64), (0.04, 0.42)], None);
            line(&[(0.24, 0.56), (0.24, 0.76), (0.5, 0.88), (0.76, 0.76), (0.76, 0.56)]);
            line(&[(0.96, 0.42), (0.96, 0.7)]);
        }
        Icon::Sparkle => {
            // A four-point star (two thin diamonds) and a small one beside it.
            let star = |cx: f32, cy: f32, r: f32| {
                let t = r * 0.24;
                closed(
                    &[(cx, cy - r), (cx + t, cy), (cx, cy + r), (cx - t, cy)],
                    Some(c),
                );
                closed(
                    &[(cx - r, cy), (cx, cy - t), (cx + r, cy), (cx, cy + t)],
                    Some(c),
                );
            };
            star(0.42, 0.56, 0.4);
            star(0.8, 0.2, 0.17);
        }
        Icon::More => {
            for x in [0.2, 0.5, 0.8] {
                p.circle_filled(at(x, 0.5), side * 0.075, c);
            }
        }
        Icon::Smooth => {
            let brush = Rect::from_min_size(at(0.36, 0.0), Vec2::splat(side * 0.64));
            p.icon(brush, Icon::Brush, c, ppp);
            let wave: Vec<(f32, f32)> = (0..=12)
                .map(|k| {
                    let t = k as f32 / 12.0;
                    (0.06 + 0.6 * t, 0.84 - 0.1 * (t * 2.0 * PI).sin())
                })
                .collect();
            line(&wave);
        }
        Icon::Simplify => {
            arc(0.5, 0.95, 0.42, PI * 1.08, PI * 1.92);
            for (x, y) in [(0.09, 0.85), (0.5, 0.53), (0.91, 0.85)] {
                p.rect_filled(
                    Rect::from_center_size(at(x, y), Vec2::splat(side * 0.14)),
                    0.0,
                    c,
                );
            }
        }
        Icon::PathEraser => {
            // A line, broken where the eraser crosses it.
            line(&[(0.04, 0.86), (0.22, 0.86)]);
            line(&[(0.62, 0.86), (0.96, 0.86)]);
            closed(
                &[(0.62, 0.08), (0.9, 0.36), (0.56, 0.7), (0.28, 0.42)],
                None,
            );
            closed(
                &[(0.28, 0.42), (0.42, 0.56), (0.34, 0.64), (0.2, 0.5)],
                Some(c),
            );
            line(&[(0.42, 0.56), (0.76, 0.22)]);
        }
        Icon::Join => {
            line(&[(0.08, 0.86), (0.5, 0.3)]);
            line(&[(0.92, 0.86), (0.5, 0.3)]);
            p.circle_filled(at(0.5, 0.3), side * 0.09, c);
            p.circle_stroke(at(0.08, 0.86), side * 0.06, s);
            p.circle_stroke(at(0.92, 0.86), side * 0.06, s);
        }
        Icon::PenPath => {
            // A curve, square anchors at its ends, one with its handle.
            let (p0, c1, c2, p3) = ((0.12, 0.84), (0.2, 0.3), (0.62, 0.86), (0.86, 0.3));
            let curve: Vec<(f32, f32)> = (0..=20)
                .map(|k| {
                    let t = k as f32 / 20.0;
                    let u = 1.0 - t;
                    let b = |a: f32, b: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                    };
                    (b(p0.0, c1.0, c2.0, p3.0), b(p0.1, c1.1, c2.1, p3.1))
                })
                .collect();
            line(&curve);
            line(&[(0.86, 0.3), (0.62, 0.08)]);
            p.circle_filled(at(0.62, 0.08), side * 0.07, c);
            for (x, y) in [p0, p3] {
                p.rect_filled(
                    Rect::from_center_size(at(x, y), Vec2::splat(side * 0.2)),
                    0.0,
                    c,
                );
            }
        }
        Icon::NeedlePoints => {
            let pts = [
                at(0.09, 0.8),
                at(0.295, 0.28),
                at(0.5, 0.72),
                at(0.705, 0.2),
                at(0.91, 0.64),
            ];
            // Separate stitches keep sharp joins from poking through the dots.
            let stitch = Stroke::new(side * 0.075, c);
            for &pair in pts.array_windows() {
                p.line_segment(pair, stitch);
            }
            for pt in pts {
                p.circle_filled(pt, side * 0.085, c);
            }
        }
        Icon::AlignLeft | Icon::AlignCenter | Icon::AlignRight => {
            let widths = [0.9, 0.55, 0.75, 0.6];
            for (k, w) in widths.iter().enumerate() {
                let y = 0.2 + k as f32 * 0.2;
                let (x0, x1) = match icon {
                    Icon::AlignLeft => (0.05, 0.05 + w),
                    Icon::AlignCenter => (0.5 - w / 2.0, 0.5 + w / 2.0),
                    _ => (0.95 - w, 0.95),
                };
                line(&[(x0, y), (x1, y)]);
            }
        }
        Icon::RoundCorner => {
            // One line: up, round the corner, across.
            let mut v = vec![(0.15, 0.88)];
            v.extend((0..=16).map(|k| {
                let a = PI + 0.5 * PI * k as f32 / 16.0;
                (0.55 + 0.4 * a.cos(), 0.55 + 0.4 * a.sin())
            }));
            v.push((0.88, 0.15));
            line(&v);
        }
        Icon::AddOutline => {
            // The shape, and the outline round it (at the weight of every
            // other icon's lines).
            p.rect_filled(
                Rect::from_min_max(at(0.25, 0.25), at(0.75, 0.75)),
                side * 0.09,
                c,
            );
            p.rect_stroke(
                Rect::from_min_max(at(0.08, 0.08), at(0.92, 0.92)),
                side * 0.2,
                s,
                epaint::StrokeKind::Middle,
            );
        }
        Icon::NoOutline => {
            p.rect_stroke(
                Rect::from_min_max(at(0.1, 0.1), at(0.9, 0.9)),
                side * 0.2,
                s,
                epaint::StrokeKind::Middle,
            );
            // (Struck through from corner to corner, a little past each.)
            line(&[(0.0, 1.0), (1.0, 0.0)]);
        }
        Icon::ShapeRect => {
            p.rect_stroke(
                Rect::from_min_max(at(0.14, 0.22), at(0.86, 0.78)),
                side * 0.04,
                s,
                epaint::StrokeKind::Middle,
            );
        }
        Icon::ShapeEllipse => {
            p.circle_stroke(at(0.5, 0.5), side * 0.37, s);
        }
        Icon::ShapePolygon => {
            let v: Vec<(f32, f32)> = (0..6)
                .map(|k| {
                    let a = -PI / 2.0 + k as f32 * PI / 3.0;
                    (0.5 + 0.4 * a.cos(), 0.52 + 0.4 * a.sin())
                })
                .collect();
            closed(&v, None);
        }
        Icon::ShapeStar => {
            let v: Vec<(f32, f32)> = (0..10)
                .map(|k| {
                    let a = -PI / 2.0 + k as f32 * PI / 5.0;
                    let r = if k % 2 == 0 { 0.44 } else { 0.19 };
                    (0.5 + r * a.cos(), 0.54 + r * a.sin())
                })
                .collect();
            closed(&v, None);
        }
        Icon::ShapeLine => line(&[(0.16, 0.84), (0.84, 0.16)]),
        Icon::StepBack => {
            p.rect_filled(Rect::from_min_max(at(0.16, 0.16), at(0.3, 0.84)), 1.0, c);
            closed(&[(0.86, 0.14), (0.36, 0.5), (0.86, 0.86)], Some(c));
        }
        Icon::StepForward => {
            p.rect_filled(Rect::from_min_max(at(0.7, 0.16), at(0.84, 0.84)), 1.0, c);
            closed(&[(0.14, 0.14), (0.64, 0.5), (0.14, 0.86)], Some(c));
        }
        Icon::Split => {
            closed(&[(0.08, 0.16), (0.92, 0.16), (0.92, 0.84), (0.08, 0.84)], None);
            line(&[(0.5, 0.16), (0.5, 0.84)]);
        }
        Icon::Video => {
            closed(&[(0.06, 0.24), (0.64, 0.24), (0.64, 0.76), (0.06, 0.76)], None);
            closed(&[(0.64, 0.44), (0.94, 0.26), (0.94, 0.74), (0.64, 0.56)], None);
        }
        Icon::Lasso => {
            // The loop, a little flattened, and the rope's end hanging
            // from where it's tied.
            let n = 28;
            let ring: Vec<Pos2> = (0..n)
                .map(|k| {
                    let a = k as f32 / n as f32 * 2.0 * PI;
                    at(0.5 + 0.42 * a.cos(), 0.4 + 0.28 * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(ring, s));
            p.circle_filled(at(0.3, 0.66), side * 0.07, c);
            line(&[(0.3, 0.66), (0.24, 0.8), (0.34, 0.94)]);
        }
        Icon::Curvature => {
            // The nib, smaller and to the right; under it a curve through
            // three round points.
            let nib = Rect::from_min_size(at(0.34, 0.0), Vec2::splat(side * 0.66));
            p.icon(nib, Icon::Pen, c, ppp);
            let curve: Vec<Pos2> = (0..=16)
                .map(|k| {
                    let t = k as f32 / 16.0;
                    at(0.08 + 0.84 * t, 0.84 - 0.1 * (t * 2.0 * PI).sin())
                })
                .collect();
            p.add(Shape::line(curve, s));
            for x in [0.08, 0.5, 0.92] {
                p.circle_filled(at(x, 0.84), side * 0.075, c);
            }
        }
        Icon::Column => {
            // A ladder that bends: two rails, a quarter turn about the
            // bottom left, and five rungs fanning between them.
            let (cx, cy) = (0.04, 0.96);
            arc(cx, cy, 0.9, -PI / 2.0, 0.0);
            arc(cx, cy, 0.5, -PI / 2.0, 0.0);
            for k in 0..5 {
                let a = -PI / 2.0 + PI / 2.0 * (k as f32 + 0.5) / 5.0;
                line(&[
                    (cx + 0.5 * a.cos(), cy + 0.5 * a.sin()),
                    (cx + 0.9 * a.cos(), cy + 0.9 * a.sin()),
                ]);
            }
        }
        Icon::Eyedropper => {
            // From the top right: the bulb, the collar across, the glass
            // down to its tip at the bottom left.
            closed(
                &[(0.7, 0.06), (0.94, 0.3), (0.82, 0.42), (0.58, 0.18)],
                Some(c),
            );
            line(&[(0.46, 0.2), (0.8, 0.54)]);
            line(&[
                (0.56, 0.3),
                (0.2, 0.66),
                (0.14, 0.86),
                (0.34, 0.8),
                (0.7, 0.44),
            ]);
            line(&[(0.14, 0.86), (0.06, 0.94)]);
        }
        Icon::Knife => {
            // The handle at the top right, the blade down to its point.
            closed(
                &[(0.72, 0.06), (0.94, 0.28), (0.78, 0.44), (0.56, 0.22)],
                Some(c),
            );
            closed(&[(0.56, 0.22), (0.78, 0.44), (0.1, 0.9)], None);
        }
        Icon::Scissors => {
            // Two blades crossing at the pivot, the finger rings below.
            line(&[(0.3, 0.62), (0.86, 0.08)]);
            line(&[(0.7, 0.62), (0.14, 0.08)]);
            p.circle_filled(at(0.5, 0.43), side * 0.04, c);
            p.circle_stroke(at(0.22, 0.79), side * 0.14, s);
            p.circle_stroke(at(0.78, 0.79), side * 0.14, s);
        }
        Icon::Eraser => {
            // The eraser, its rubbing end filled, over the gap it has left.
            closed(
                &[(0.6, 0.06), (0.9, 0.36), (0.42, 0.84), (0.12, 0.54)],
                None,
            );
            closed(
                &[(0.28, 0.38), (0.58, 0.68), (0.42, 0.84), (0.12, 0.54)],
                Some(c),
            );
            line(&[(0.56, 0.94), (0.96, 0.94)]);
        }
        Icon::ShapeBuilder => {
            // Two rings, and the lens where they overlap filled in.
            let ring = |cx: f32| {
                let n = 24;
                let v: Vec<Pos2> = (0..n)
                    .map(|k| {
                        let a = k as f32 / n as f32 * 2.0 * PI;
                        at(cx + 0.3 * a.cos(), 0.5 + 0.3 * a.sin())
                    })
                    .collect();
                p.add(Shape::closed_line(v, s));
            };
            ring(0.34);
            ring(0.66);
            // (The rings cross where cos a = 0.16 / 0.3.)
            let half = (0.16f32 / 0.3).acos();
            let n = 8;
            let lens: Vec<Pos2> = (0..=n)
                .map(|k| {
                    let a = -half + 2.0 * half * k as f32 / n as f32;
                    at(0.34 + 0.3 * a.cos(), 0.5 + 0.3 * a.sin())
                })
                .chain((0..=n).map(|k| {
                    let a = PI - half + 2.0 * half * k as f32 / n as f32;
                    at(0.66 + 0.3 * a.cos(), 0.5 + 0.3 * a.sin())
                }))
                .collect();
            p.add(Shape::convex_polygon(lens, c, Stroke::NONE));
        }
        Icon::Gradient => {
            const BANDS: usize = 8;
            for k in 0..BANDS {
                let x = |k: usize| 0.1 + 0.8 * k as f32 / BANDS as f32;
                let band = Rect::from_min_max(at(x(k), 0.1), at(x(k + 1), 0.9));
                p.rect_filled(band, 0.0, c.gamma_multiply(1.0 - k as f32 / (BANDS - 1) as f32));
            }
            closed(&[(0.1, 0.1), (0.9, 0.1), (0.9, 0.9), (0.1, 0.9)], None);
        }
        Icon::PaintBucket => {
            // The bucket tipped to the right, its handle over the top, and
            // the paint running off its lip into a drop below.
            closed(
                &[(0.12, 0.42), (0.46, 0.1), (0.8, 0.44), (0.46, 0.78)],
                None,
            );
            line(&[(0.29, 0.26), (0.36, 0.06), (0.56, 0.04), (0.63, 0.27)]);
            closed(
                &[(0.8, 0.44), (0.9, 0.56), (0.92, 0.74), (0.84, 0.84), (0.76, 0.74), (0.78, 0.58)],
                Some(c),
            );
        }
        Icon::BlobBrush => {
            // The brush, smaller and to the right; the blob it's painting
            // under its tip.
            let brush = Rect::from_min_size(at(0.3, 0.0), Vec2::splat(side * 0.7));
            p.icon(brush, Icon::Brush, c, ppp);
            let n = 20;
            let blob: Vec<Pos2> = (0..n)
                .map(|k| {
                    let a = k as f32 / n as f32 * 2.0 * PI;
                    at(0.36 + 0.3 * a.cos(), 0.78 + 0.16 * a.sin())
                })
                .collect();
            p.add(Shape::convex_polygon(blob, c, Stroke::NONE));
        }
        Icon::Play => closed(&[(0.25, 0.12), (0.88, 0.5), (0.25, 0.88)], Some(c)),
        Icon::Machine => {
            // Arm across the top, pillar at the right, bed under, the
            // needle bar hanging from the arm's end.
            closed(
                &[
                    (0.1, 0.2),
                    (0.88, 0.2),
                    (0.88, 0.78),
                    (0.66, 0.78),
                    (0.66, 0.4),
                    (0.26, 0.4),
                    (0.26, 0.5),
                    (0.1, 0.5),
                ],
                None,
            );
            line(&[(0.04, 0.86), (0.96, 0.86)]);
            line(&[(0.18, 0.5), (0.18, 0.7)]);
        }
        Icon::Mcp => {
            // Two prongs, the plug body tapering to the cord.
            line(&[(0.38, 0.08), (0.38, 0.28)]);
            line(&[(0.62, 0.08), (0.62, 0.28)]);
            closed(
                &[
                    (0.24, 0.28),
                    (0.76, 0.28),
                    (0.76, 0.5),
                    (0.6, 0.68),
                    (0.4, 0.68),
                    (0.24, 0.5),
                ],
                None,
            );
            line(&[(0.5, 0.68), (0.5, 0.92)]);
        }
        Icon::MachineFrame => {
            // The machine without its needle (drawn moving by the caller).
            closed(
                &[
                    (0.1, 0.2),
                    (0.88, 0.2),
                    (0.88, 0.78),
                    (0.66, 0.78),
                    (0.66, 0.4),
                    (0.26, 0.4),
                    (0.26, 0.5),
                    (0.1, 0.5),
                ],
                None,
            );
            line(&[(0.04, 0.86), (0.96, 0.86)]);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(at(0.2, 0.2), at(0.8, 0.8)), 2.0, c);
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(at(0.22, 0.14), at(0.4, 0.86)), 1.5, c);
            p.rect_filled(Rect::from_min_max(at(0.6, 0.14), at(0.78, 0.86)), 1.5, c);
        }
        // (Share and Send sit between the same top and bottom as the
        // icons beside them in the toolbar, 0.12 to 0.88: Share's tray
        // hung lower than their feet, and the needle rode higher.)
        Icon::Share => {
            line(&[
                (0.32, 0.42),
                (0.18, 0.42),
                (0.18, 0.88),
                (0.82, 0.88),
                (0.82, 0.42),
                (0.68, 0.42),
            ]);
            line(&[(0.5, 0.1), (0.5, 0.64)]);
            line(&[(0.33, 0.26), (0.5, 0.1), (0.67, 0.26)]);
        }
        Icon::Send => {
            // Needle and thread loop.
            line(&[(0.15, 0.88), (0.78, 0.25)]);
            p.circle_stroke(at(0.83, 0.2), side * 0.07, s);
            let b = epaint::CubicBezierShape::from_points_stroke(
                [
                    at(0.78, 0.25),
                    at(0.35, 0.13),
                    at(0.1, 0.48),
                    at(0.45, 0.63),
                ],
                false,
                Color32::TRANSPARENT,
                Stroke::new(w * 0.8, c),
            );
            p.add(b);
        }
        Icon::ViewOptions => {
            for (y, x) in [(0.22, 0.65), (0.5, 0.3), (0.78, 0.6)] {
                line(&[(0.08, y), (0.92, y)]);
                p.circle_filled(at(x, y), side * 0.1, c);
            }
        }
        Icon::Plus => {
            line(&[(0.5, 0.15), (0.5, 0.85)]);
            line(&[(0.15, 0.5), (0.85, 0.5)]);
        }
        Icon::Minus => line(&[(0.15, 0.5), (0.85, 0.5)]),
        Icon::ArrowUp => {
            line(&[(0.5, 0.88), (0.5, 0.15)]);
            line(&[(0.22, 0.42), (0.5, 0.14), (0.78, 0.42)]);
        }
        Icon::ArrowDown => {
            line(&[(0.5, 0.12), (0.5, 0.85)]);
            line(&[(0.22, 0.58), (0.5, 0.86), (0.78, 0.58)]);
        }
        Icon::Download => {
            line(&[(0.5, 0.1), (0.5, 0.66)]);
            line(&[(0.28, 0.44), (0.5, 0.66), (0.72, 0.44)]);
            line(&[(0.16, 0.7), (0.16, 0.88), (0.84, 0.88), (0.84, 0.7)]);
        }
        Icon::Cloud => {
            // Two small bumps either side of a big one, on a flat bottom.
            // Exact circle-circle intersection angles so the three arcs meet
            // seamlessly even when scaled up (e.g. 104 pt signed-out state).
            arc(0.26, 0.6, 0.14, PI / 2.0, 1.5 * PI + 0.0017);
            arc(0.48, 0.47, 0.22, PI + 0.0455, 2.0 * PI - 0.0188);
            arc(0.74, 0.6, 0.14, 1.5 * PI - 0.2901, 2.5 * PI);
            line(&[(0.26, 0.74), (0.74, 0.74)]);
        }
        Icon::Computer => {
            // A screen on a stand.
            closed(&[(0.1, 0.18), (0.9, 0.18), (0.9, 0.66), (0.1, 0.66)], None);
            line(&[(0.5, 0.66), (0.5, 0.82)]);
            line(&[(0.3, 0.84), (0.7, 0.84)]);
        }
        Icon::Warning => {
            closed(&[(0.5, 0.06), (0.96, 0.9), (0.04, 0.9)], Some(c));
            let ink = if c.r() as u32 + c.g() as u32 + c.b() as u32 > 380 {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            p.line_segment([at(0.5, 0.36), at(0.5, 0.62)], Stroke::new(w * 1.1, ink));
            p.circle_filled(at(0.5, 0.76), side * 0.05, ink);
        }
        Icon::Info => {
            p.circle_stroke(at(0.5, 0.5), side * 0.44, s);
            line(&[(0.5, 0.45), (0.5, 0.75)]);
            p.circle_filled(at(0.5, 0.3), side * 0.05, c);
        }
        Icon::ChevronDown => line(&[(0.2, 0.38), (0.5, 0.66), (0.8, 0.38)]),
        Icon::ChevronRight => line(&[(0.38, 0.2), (0.66, 0.5), (0.38, 0.8)]),
        Icon::ChevronLeft => line(&[(0.62, 0.2), (0.34, 0.5), (0.62, 0.8)]),
        Icon::Link => {
            // Two links of a chain, on the diagonal.
            let d = Vec2::new(1.0, -1.0).normalized();
            let n = d.rot90();
            let (half, rad) = (0.13 * side, 0.15 * side);
            let link = |cx: f32, cy: f32| {
                let c = at(cx, cy);
                let k = 10;
                let mut v = Vec::with_capacity(2 * (k + 1));
                for end in [1.0f32, -1.0] {
                    let e = c + d * (half * end);
                    for i in 0..=k {
                        let a = PI * i as f32 / k as f32;
                        v.push(e + (n * a.cos() + d * a.sin()) * (rad * end));
                    }
                }
                p.add(Shape::closed_line(v, s));
            };
            link(0.36, 0.64);
            link(0.64, 0.36);
        }
        Icon::FlipH => {
            line(&[(0.5, 0.05), (0.5, 0.95)]);
            closed(&[(0.4, 0.2), (0.4, 0.8), (0.08, 0.8)], None);
            closed(&[(0.6, 0.2), (0.6, 0.8), (0.92, 0.8)], Some(c));
        }
        Icon::FlipV => {
            line(&[(0.05, 0.5), (0.95, 0.5)]);
            closed(&[(0.2, 0.4), (0.8, 0.4), (0.8, 0.08)], None);
            closed(&[(0.2, 0.6), (0.8, 0.6), (0.8, 0.92)], Some(c));
        }
        Icon::RotateLeft => {
            arc(0.5, 0.55, 0.34, 0.3 * PI, -PI);
            line(&[(0.04, 0.44), (0.16, 0.6), (0.28, 0.44)]);
        }
        Icon::RotateRight => {
            arc(0.5, 0.55, 0.34, 0.7 * PI, 2.0 * PI);
            line(&[(0.72, 0.44), (0.84, 0.6), (0.96, 0.44)]);
        }
        Icon::RotateTool => {
            // From the left, round the bottom, the right and the top, to
            // the corner of an arrowhead at the top left.
            let n = 28;
            let mut pts: Vec<Pos2> = (0..=n)
                .map(|k| {
                    let a = PI - 1.75 * PI * k as f32 / n as f32;
                    at(0.5 + 0.375 * a.cos(), 0.5 + 0.375 * a.sin())
                })
                .collect();
            pts.push(at(0.125, 0.333));
            p.add(Shape::line(pts, s));
            line(&[(0.125, 0.125), (0.125, 0.333), (0.333, 0.333)]);
        }
        Icon::PaperPlane => {
            closed(&[(0.92, 0.08), (0.06, 0.42), (0.42, 0.58), (0.58, 0.94)], None);
            line(&[(0.42, 0.58), (0.92, 0.08)]);
        }
        Icon::Refresh => {
            let n = 28;
            let mut pts: Vec<Pos2> = (0..=n)
                .map(|k| {
                    let a = PI - 1.75 * PI * k as f32 / n as f32;
                    at(0.5 - 0.375 * a.cos(), 0.5 + 0.375 * a.sin())
                })
                .collect();
            pts.push(at(0.875, 0.333));
            p.add(Shape::line(pts, s));
            line(&[(0.875, 0.125), (0.875, 0.333), (0.667, 0.333)]);
        }
        Icon::Target => {
            p.circle_stroke(at(0.5, 0.5), side * 0.3, s);
            line(&[(0.5, 0.0), (0.5, 0.3)]);
            line(&[(0.5, 0.7), (0.5, 1.0)]);
            line(&[(0.0, 0.5), (0.3, 0.5)]);
            line(&[(0.7, 0.5), (1.0, 0.5)]);
        }
        Icon::LeftPanel | Icon::RightPanel => {
            p.rect_stroke(
                Rect::from_min_max(at(0.04, 0.16), at(0.96, 0.84)),
                side * 0.12,
                s,
                epaint::StrokeKind::Middle,
            );
            let x = if icon == Icon::LeftPanel { 0.38 } else { 0.62 };
            line(&[(x, 0.16), (x, 0.84)]);
        }
        Icon::FitRepeat => {
            line(&[(0.55, 0.11), (0.89, 0.11), (0.89, 0.45)]);
            line(&[(0.89, 0.11), (0.57, 0.43)]);
            line(&[(0.11, 0.55), (0.11, 0.89), (0.45, 0.89)]);
            line(&[(0.11, 0.89), (0.43, 0.57)]);
        }
        Icon::ZoomFit => {
            for (a, b, c2) in [
                ((0.08, 0.32), (0.08, 0.08), (0.32, 0.08)),
                ((0.68, 0.08), (0.92, 0.08), (0.92, 0.32)),
                ((0.92, 0.68), (0.92, 0.92), (0.68, 0.92)),
                ((0.32, 0.92), (0.08, 0.92), (0.08, 0.68)),
            ] {
                line(&[a, b, c2]);
            }
        }
        Icon::PathUnite
        | Icon::PathMinusFront
        | Icon::PathIntersect
        | Icon::PathExclude
        | Icon::PathDivide
        | Icon::PathTrim
        | Icon::PathMerge
        | Icon::PathCrop
        | Icon::PathOutline
        | Icon::PathMinusBack => {
            let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
                p.rect_filled(Rect::from_min_max(at(x0, y0), at(x1, y1)), 0.0, c);
            };
            let outline = |x0: f32, y0: f32, x1: f32, y1: f32| {
                p.rect_stroke(
                    Rect::from_min_max(at(x0, y0), at(x1, y1)),
                    0.0,
                    Stroke::new(1.0, c.gamma_multiply(0.6)),
                    epaint::StrokeKind::Middle,
                );
            };
            // Back square (0.1..0.62), front square (0.38..0.9).
            let back = |rect: &dyn Fn(f32, f32, f32, f32)| {
                rect(0.1, 0.1, 0.62, 0.38);
                rect(0.1, 0.38, 0.38, 0.62);
            };
            let front = |rect: &dyn Fn(f32, f32, f32, f32)| {
                rect(0.62, 0.38, 0.9, 0.9);
                rect(0.38, 0.62, 0.62, 0.9);
            };
            match icon {
                Icon::PathUnite => {
                    back(&rect);
                    front(&rect);
                    rect(0.38, 0.38, 0.62, 0.62);
                }
                Icon::PathMinusFront => {
                    back(&rect);
                    outline(0.38, 0.38, 0.9, 0.9);
                }
                Icon::PathIntersect => {
                    outline(0.1, 0.1, 0.62, 0.62);
                    outline(0.38, 0.38, 0.9, 0.9);
                    rect(0.38, 0.38, 0.62, 0.62);
                }
                Icon::PathExclude => {
                    back(&rect);
                    front(&rect);
                }
                _ => {
                    // The back one's part apart from the rest, by a gap.
                    const G: f32 = 0.05;
                    let back_apart = |rect: &dyn Fn(f32, f32, f32, f32)| {
                        rect(0.1, 0.1, 0.62, 0.38 - G);
                        rect(0.1, 0.38 - G, 0.38 - G, 0.62);
                    };
                    let dim = |x0: f32, y0: f32, x1: f32, y1: f32| {
                        p.rect_filled(
                            Rect::from_min_max(at(x0, y0), at(x1, y1)),
                            0.0,
                            c.gamma_multiply(0.55),
                        );
                    };
                    match icon {
                        Icon::PathDivide => {
                            back_apart(&rect);
                            rect(0.38, 0.38, 0.62, 0.62);
                            rect(0.62 + G, 0.38, 0.9, 0.9);
                            rect(0.38, 0.62 + G, 0.62 + G, 0.9);
                        }
                        Icon::PathTrim => {
                            back_apart(&rect);
                            rect(0.38, 0.38, 0.9, 0.9);
                        }
                        Icon::PathMerge => {
                            back(&dim);
                            rect(0.38, 0.38, 0.9, 0.9);
                        }
                        Icon::PathCrop => {
                            outline(0.38, 0.38, 0.9, 0.9);
                            rect(0.38, 0.38, 0.62, 0.62);
                        }
                        Icon::PathOutline => {
                            let edge = Stroke::new(1.2, c);
                            for (x0, y0, x1, y1) in [(0.1, 0.1, 0.62, 0.62), (0.38, 0.38, 0.9, 0.9)]
                            {
                                p.rect_stroke(
                                    Rect::from_min_max(at(x0, y0), at(x1, y1)),
                                    0.0,
                                    edge,
                                    epaint::StrokeKind::Middle,
                                );
                            }
                        }
                        _ => {
                            outline(0.1, 0.1, 0.62, 0.62);
                            front(&rect);
                        }
                    }
                }
            }
        }
        Icon::Layers => {
            closed(&[(0.5, 0.15), (0.9, 0.35), (0.5, 0.55), (0.1, 0.35)], None);
            line(&[(0.1, 0.52), (0.5, 0.72), (0.9, 0.52)]);
            line(&[(0.1, 0.68), (0.5, 0.88), (0.9, 0.68)]);
        }
        Icon::Stitch => {
            line(&[
                (0.08, 0.7),
                (0.22, 0.3),
                (0.36, 0.7),
                (0.5, 0.3),
                (0.64, 0.7),
                (0.78, 0.3),
                (0.92, 0.7),
            ]);
        }
        Icon::Transform => {
            p.rect_stroke(
                Rect::from_min_max(at(0.2, 0.2), at(0.8, 0.8)),
                0.0,
                s,
                epaint::StrokeKind::Middle,
            );
            for (x, y) in [(0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8)] {
                p.rect_filled(
                    Rect::from_center_size(at(x, y), Vec2::splat(side * 0.16)),
                    0.0,
                    c,
                );
            }
        }
        Icon::Search => {
            p.circle_stroke(at(0.42, 0.42), side * 0.3, s);
            line(&[(0.64, 0.64), (0.92, 0.92)]);
        }
        Icon::FontExplorer => {
            // Two books standing, a wall between them, and one leaning.
            let (high, base) = (level(0.14) - t / 2.0, level(0.86) + t / 2.0);
            let left = ((o.x + side / 2.0) * ppp - whole(0.975) / 2.0).round();
            let to = |x: f32, y: f32| Pos2::new((left + x) / ppp, (high + y) / ppp);
            let (thick, tall) = (whole(0.325), base - high);
            for (x, y) in [(0.0, 0.0), (thick - t, whole(0.16))] {
                // (Along the middle of the line, from its outer edge.)
                let (x0, y0) = (x + t / 2.0, y + t / 2.0);
                let (x1, y1) = (x + thick - t / 2.0, tall - t / 2.0);
                p.add(Shape::closed_line(vec![to(x0, y0), to(x1, y0), to(x1, y1), to(x0, y1)], s));
            }
            // (Filled, so that its ends are level with the others.)
            let (x0, x1) = (whole(0.65), whole(0.975));
            let across = t * (1.0 + ((x1 - x0 - t) / tall).powi(2)).sqrt();
            p.add(Shape::convex_polygon(
                vec![to(x0, 0.0), to(x0 + across, 0.0), to(x1, tall), to(x1 - across, tall)],
                c,
                Stroke::NONE,
            ));
        }
        Icon::FolderPlus => {
            // Laid out in whole screen pixels: at this size a plus whose
            // ends fall between them is soft, and one a pixel off center
            // shows. So its sides, and the space it's in, are all odd or
            // all even, as the line's width is.
            let as_line = |v: f32| ((v * side * ppp - t) / 2.0).round().max(0.0) * 2.0 + t;
            // It stands as high as Font Explorer's books, which it's
            // beside, and on the same line.
            let (high, base) = (level(0.14) - t / 2.0, level(0.86) + t / 2.0);
            // The part the plus is in, and the tab above it. (At 1x those
            // are a pixel more than the books' height: the tab's higher.)
            let (wide, tall) = (as_line(1.0), as_line(0.66));
            let tab = (base - high - tall).round().max(t + 1.0);
            let left = ((o.x + side / 2.0) * ppp - wide / 2.0).round();
            let top = (base - tab - tall).round();
            // (Along the middle of the line, from its outer edge.)
            let to = |x: f32, y: f32| Pos2::new((left + x) / ppp, (top + y) / ppp);
            let (near, right, bottom) = (t / 2.0, wide - t / 2.0, tab + tall - t / 2.0);
            let slope = whole(0.36);
            p.add(Shape::closed_line(
                vec![
                    to(near, near),
                    to(slope, near),
                    to(slope + tab, tab + near),
                    to(right, tab + near),
                    to(right, bottom),
                    to(near, bottom),
                ],
                s,
            ));
            let arm = as_line(0.34).min(tall - 2.0 * t - 2.0).max(t);
            let (x, y) = ((wide - arm) / 2.0, tab + (tall - arm) / 2.0);
            let mid = (arm - t) / 2.0;
            p.rect_filled(Rect::from_min_max(to(x, y + mid), to(x + arm, y + mid + t)), 0.0, c);
            p.rect_filled(Rect::from_min_max(to(x + mid, y), to(x + mid + t, y + arm)), 0.0, c);
        }
        Icon::SwatchList => {
            for y in [0.12, 0.42, 0.72] {
                p.rect_filled(
                    Rect::from_min_size(at(0.08, y), Vec2::splat(side * 0.2)),
                    side * 0.04,
                    c,
                );
                line(&[(0.4, y + 0.1), (0.92, y + 0.1)]);
            }
        }
        Icon::Swatches => {
            for (x, y) in [(0.1, 0.1), (0.55, 0.1), (0.1, 0.55), (0.55, 0.55)] {
                p.rect_filled(
                    Rect::from_min_size(at(x, y), Vec2::splat(side * 0.35)),
                    side * 0.06,
                    c,
                );
            }
        }
        Icon::Page => {
            closed(
                &[
                    (0.22, 0.08),
                    (0.62, 0.08),
                    (0.8, 0.26),
                    (0.8, 0.92),
                    (0.22, 0.92),
                ],
                None,
            );
            line(&[(0.62, 0.08), (0.62, 0.26), (0.8, 0.26)]);
            line(&[(0.34, 0.5), (0.68, 0.5)]);
            line(&[(0.34, 0.68), (0.68, 0.68)]);
        }
        Icon::Spool => {
            // The flanges, the barrel between them wound with thread, and
            // its end hanging loose.
            line(&[(0.2, 0.12), (0.8, 0.12)]);
            line(&[(0.2, 0.88), (0.8, 0.88)]);
            line(&[(0.32, 0.12), (0.32, 0.88)]);
            line(&[(0.68, 0.12), (0.68, 0.88)]);
            for y in [0.38, 0.54, 0.7] {
                line(&[(0.32, y), (0.68, y - 0.08)]);
            }
            line(&[(0.68, 0.62), (0.84, 0.7), (0.88, 0.86)]);
        }
        Icon::Document => {
            // A page with its corner turned, and the hoop on it.
            closed(
                &[
                    (0.2, 0.08),
                    (0.6, 0.08),
                    (0.8, 0.28),
                    (0.8, 0.92),
                    (0.2, 0.92),
                ],
                None,
            );
            line(&[(0.6, 0.08), (0.6, 0.28), (0.8, 0.28)]);
            p.circle_stroke(at(0.5, 0.6), side * 0.17, s);
        }
        Icon::ChevronsRight => {
            line(&[(0.2, 0.25), (0.45, 0.5), (0.2, 0.75)]);
            line(&[(0.52, 0.25), (0.77, 0.5), (0.52, 0.75)]);
        }
        Icon::ChevronsLeft => {
            line(&[(0.8, 0.25), (0.55, 0.5), (0.8, 0.75)]);
            line(&[(0.48, 0.25), (0.23, 0.5), (0.48, 0.75)]);
        }
        Icon::Close => {
            line(&[(0.25, 0.25), (0.75, 0.75)]);
            line(&[(0.75, 0.25), (0.25, 0.75)]);
        }
        Icon::Eye => {
            // Two lids meeting at the corners, and the pupil.
            let lid = |up: f32| -> Vec<Pos2> {
                (0..=12)
                    .map(|k| {
                        let t = k as f32 / 12.0;
                        at(0.04 + 0.92 * t, 0.5 + up * 0.34 * (t * PI).sin())
                    })
                    .collect()
            };
            p.add(Shape::line(lid(-1.0), s));
            p.add(Shape::line(lid(1.0), s));
            p.circle_filled(at(0.5, 0.5), side * 0.13, c);
        }
        Icon::Globe => {
            p.circle_stroke(at(0.5, 0.5), 0.4 * side, s);
            // A meridian, and the equator.
            let ring: Vec<Pos2> = (0..=24)
                .map(|k| {
                    let a = k as f32 / 24.0 * 2.0 * PI;
                    at(0.5 + 0.17 * a.cos(), 0.5 + 0.4 * a.sin())
                })
                .collect();
            p.add(Shape::line(ring, s));
            line(&[(0.1, 0.5), (0.9, 0.5)]);
        }
        Icon::Gear => {
            // Eight square teeth round a ring, and the hole in the middle.
            p.circle_stroke(at(0.5, 0.5), 0.3 * side, s);
            p.circle_stroke(at(0.5, 0.5), 0.11 * side, s);
            let tooth = Stroke::new(0.13 * side, c);
            for k in 0..8 {
                let a = k as f32 / 8.0 * 2.0 * PI;
                let (x, y) = (a.cos(), a.sin());
                p.line_segment(
                    [at(0.5 + 0.3 * x, 0.5 + 0.3 * y), at(0.5 + 0.44 * x, 0.5 + 0.44 * y)],
                    tooth,
                );
            }
        }
        Icon::Pencil => {
            // A pencil on the diagonal: its body, and the point.
            line(&[
                (0.66, 0.16),
                (0.84, 0.34),
                (0.34, 0.84),
                (0.14, 0.86),
                (0.16, 0.66),
                (0.66, 0.16),
            ]);
            line(&[(0.56, 0.26), (0.74, 0.44)]);
        }
        Icon::Lock => {
            p.rect_filled(
                Rect::from_min_max(at(0.14, 0.46), at(0.86, 0.94)),
                side * 0.1,
                c,
            );
            // The shackle.
            let arch: Vec<Pos2> = std::iter::once(at(0.3, 0.5))
                .chain((0..=10).map(|k| {
                    let a = PI + k as f32 / 10.0 * PI;
                    at(0.5 + 0.2 * a.cos(), 0.3 + 0.2 * a.sin())
                }))
                .chain(std::iter::once(at(0.7, 0.5)))
                .collect();
            p.add(Shape::line(arch, s));
        }
        Icon::Menu => {
            for y in [0.25, 0.5, 0.75] {
                line(&[(0.15, y), (0.85, y)]);
            }
        }
        Icon::Duplicate => {
            p.rect_stroke(
                Rect::from_min_max(at(0.08, 0.3), at(0.7, 0.92)),
                2.0,
                s,
                epaint::StrokeKind::Middle,
            );
            line(&[
                (0.3, 0.3),
                (0.3, 0.08),
                (0.92, 0.08),
                (0.92, 0.7),
                (0.7, 0.7),
            ]);
        }
        Icon::Comment => {
            // The canvas's note marker as an outline: round but for the
            // bottom-left corner, which comes to a point on the spot.
            let r = (side * 0.4) as u8;
            p.rect_stroke(
                Rect::from_min_max(at(0.08, 0.08), at(0.92, 0.92)),
                epaint::CornerRadius {
                    nw: r,
                    ne: r,
                    sw: 0,
                    se: r,
                },
                Stroke::new(COMMENT_STROKE, c),
                epaint::StrokeKind::Middle,
            );
        }
        Icon::Paperclip => {
            // Three legs and two bends, upright, then leant 45° to the
            // right: the free end of the outer wire top right.
            let mut pts: Vec<(f32, f32)> = vec![(0.66, 0.34)];
            let bend = |pts: &mut Vec<(f32, f32)>, cx: f32, cy: f32, rad: f32, a0: f32| {
                for k in 0..=10 {
                    let a = a0 + PI * k as f32 / 10.0;
                    pts.push((cx + rad * a.cos(), cy + rad * a.sin()));
                }
            };
            bend(&mut pts, 0.5, 0.74, 0.16, 0.0);
            bend(&mut pts, 0.445, 0.24, 0.105, PI);
            pts.push((0.55, 0.62));
            let (sn, cs) = (PI / 4.0).sin_cos();
            let leant: Vec<(f32, f32)> = pts
                .iter()
                .map(|&(x, y)| {
                    let (dx, dy) = ((x - 0.5) * 1.04, (y - 0.5) * 1.04);
                    (0.5 + dx * cs - dy * sn, 0.5 + dx * sn + dy * cs)
                })
                .collect();
            line(&leant);
        }
        Icon::EyeOff => {
            p.icon(r, Icon::Eye, c, ppp);
            line(&[(0.14, 0.12), (0.86, 0.88)]);
        }
        Icon::SinglePane | Icon::Compare | Icon::Differences | Icon::Editable => {
            p.rect_stroke(
                Rect::from_min_max(at(0.08, 0.16), at(0.92, 0.84)),
                side * 0.14,
                s,
                epaint::StrokeKind::Middle,
            );
            if icon == Icon::Compare {
                line(&[(0.5, 0.06), (0.5, 0.94)]);
            }
            // (On whole pixels at 16 points, twice over.)
            let spot = |x0: f32, y0: f32, x1: f32, y1: f32| {
                let r = Rect::from_min_max(at(x0 / 32.0, y0 / 32.0), at(x1 / 32.0, y1 / 32.0));
                p.rect_filled(r, 0.0, c);
            };
            if icon == Icon::Editable {
                let curve: Vec<(f32, f32)> = (0..=16)
                    .map(|k| {
                        let t = k as f32 / 16.0;
                        let u = 1.0 - t;
                        let b = |a: f32, b: f32, c: f32, d: f32| {
                            (u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d) / 32.0
                        };
                        (b(9.5, 11.5, 20.5, 22.5), b(20.5, 11.5, 20.5, 11.5))
                    })
                    .collect();
                line(&curve);
                spot(7.0, 18.0, 12.0, 23.0);
                spot(20.0, 9.0, 25.0, 14.0);
            }
            if icon == Icon::Differences {
                spot(17.0, 9.0, 25.0, 15.0);
                spot(7.0, 17.0, 18.0, 23.0);
            }
        }
        Icon::Rocket => {
            // Nose up and to the right: a rounded body, a fin either side
            // of its base, and its trail. (Along `u`, across `v`.)
            let d = std::f32::consts::FRAC_1_SQRT_2;
            let (u, v) = ((d, -d), (d, d));
            let base = (0.38, 0.62);
            let on = |along: f32, across: f32| {
                (
                    base.0 + u.0 * along + v.0 * across,
                    base.1 + u.1 * along + v.1 * across,
                )
            };
            let (long, wide, n) = (0.76, 0.15, 10);
            let side = |sign: f32, k: usize| {
                let t = k as f32 / n as f32;
                on(long * t, sign * wide * (1.0 - t * t).sqrt())
            };
            let body: Vec<(f32, f32)> = (0..=n)
                .map(|k| side(-1.0, k))
                .chain((0..n).rev().map(|k| side(1.0, k)))
                .collect();
            closed(&body, None);
            for sign in [-1.0, 1.0] {
                line(&[
                    on(0.2, sign * wide),
                    on(-0.04, sign * (wide + 0.13)),
                    on(0.0, sign * wide),
                ]);
            }
            line(&[on(-0.1, 0.0), on(-0.34, 0.0)]);
        }
        Icon::Gift => {
            // The box and its lid, the ribbon down the middle, the bow.
            closed(&[(0.16, 0.44), (0.84, 0.44), (0.84, 0.9), (0.16, 0.9)], None);
            closed(&[(0.08, 0.28), (0.92, 0.28), (0.92, 0.44), (0.08, 0.44)], None);
            line(&[(0.5, 0.28), (0.5, 0.9)]);
            line(&[(0.5, 0.28), (0.3, 0.08), (0.2, 0.2), (0.5, 0.28)]);
            line(&[(0.5, 0.28), (0.7, 0.08), (0.8, 0.2), (0.5, 0.28)]);
        }
        Icon::BeforeHalf | Icon::AfterHalf => {
            let frame = Rect::from_min_max(at(0.08, 0.16), at(0.92, 0.84));
            let x = if icon == Icon::BeforeHalf { 0.08 } else { 0.5 };
            p.rect_filled(
                Rect::from_min_max(at(x, 0.16), at(x + 0.42, 0.84)),
                side * 0.1,
                c,
            );
            p.rect_stroke(frame, side * 0.14, s, epaint::StrokeKind::Middle);
        }
        Icon::Rows(rows, over) => {
            // (Drawn on a 22 by 18 grid, centered in the square: so is
            // each drawing, up and down, whichever way up it is.)
            let middle = match rows {
                Rows::Arc => 9.75,
                Rows::Wave => 9.5,
                Rows::Straight | Rows::Peak | Rows::Follow => 9.0,
            };
            let to = |x: f32, y: f32| {
                let y = 9.0 + y - middle;
                let y = if over { 18.0 - y } else { y };
                (x / 22.0, (y + 2.0) / 22.0)
            };
            let curve = |a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)| -> Vec<(f32, f32)> {
                (0..=16)
                    .map(|k| {
                        let t = k as f32 / 16.0;
                        let u = 1.0 - t;
                        let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        to(
                            w0 * a.0 + w1 * b.0 + w2 * c.0 + w3 * d.0,
                            w0 * a.1 + w1 * b.1 + w2 * c.1 + w3 * d.1,
                        )
                    })
                    .collect()
            };
            // A quadratic, as the cubic it is.
            let quad = |a: (f32, f32), q: (f32, f32), d: (f32, f32)| {
                let k = 2.0 / 3.0;
                curve(
                    a,
                    (a.0 + k * (q.0 - a.0), a.1 + k * (q.1 - a.1)),
                    (d.0 + k * (q.0 - d.0), d.1 + k * (q.1 - d.1)),
                    d,
                )
            };
            for dy in [0.0, 5.0] {
                match rows {
                    Rows::Straight => line(&[to(3.0, 6.0 + 1.2 * dy), to(19.0, 6.0 + 1.2 * dy)]),
                    Rows::Arc => line(&quad((3.0, 9.0 + dy), (11.0, 2.0 + dy), (19.0, 9.0 + dy))),
                    Rows::Peak => line(&[to(3.0, 9.0 + dy), to(11.0, 4.0 + dy), to(19.0, 9.0 + dy)]),
                    Rows::Wave => line(&curve((3.0, 7.0 + dy), (7.0, 2.0 + dy), (15.0, 12.0 + dy), (19.0, 7.0 + dy))),
                    Rows::Follow => {}
                }
            }
            if rows == Rows::Follow {
                // (A row, with the shape's edges faint on either side of
                // it: arcs round one center, evenly spaced, their ends cut
                // on one line.)
                const R: f32 = 8.0;
                const GAP: f32 = 3.0;
                let end = 48.0_f32.to_radians();
                let center = 9.0 + (R + GAP + (R - GAP) * end.cos()) / 2.0;
                for (r, ink) in [
                    (R + GAP, c.gamma_multiply(0.45)),
                    (R, c),
                    (R - GAP, c.gamma_multiply(0.45)),
                ] {
                    let arc = (0..=24).map(|k| {
                        let a = end * (k as f32 / 12.0 - 1.0);
                        let (x, y) = to(11.0 + r * a.sin(), center - r * a.cos());
                        at(x, y)
                    });
                    p.add(Shape::line(arc.collect(), Stroke::new(w, ink)));
                }
            }
        }
        Icon::Trash => {
            line(&[(0.1, 0.24), (0.9, 0.24)]);
            line(&[(0.37, 0.24), (0.37, 0.1), (0.63, 0.1), (0.63, 0.24)]);
            line(&[(0.2, 0.24), (0.26, 0.92), (0.74, 0.92), (0.8, 0.24)]);
            line(&[(0.42, 0.42), (0.42, 0.74)]);
            line(&[(0.58, 0.42), (0.58, 0.74)]);
        }
    }
}

/// The comment icon's line, and the prompt's Send arrow beside it: one
/// weight, so the two look like a pair.
pub const COMMENT_STROKE: f32 = 1.5;
