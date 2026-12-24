//! File › Print › Template…: a sheet at actual size to place the hoop by,
//! with a live preview while the outline's shape, its margin, the paper and
//! colour or black and white are chosen (see [`zigzag::formats::template`]). Saved as a PDF and
//! opened in the system's viewer.

use crate::app::Studio;
use crate::theme::{self, space};
use eframe::egui::{self, Color32, Key, Pos2, Stroke, Vec2};
use std::path::Path;
use zigzag::formats::pdf::{self, Mark, Sheet};
use zigzag::formats::template::{self, MARGIN_MAX_MM, Outline, Paper, SheetError, Stitches, TemplateOptions};
use zigzag::geom::P;
use zigzag::{i18n::tr, tr};

const PREVIEW: Vec2 = Vec2::new(380.0, 300.0);

/// The smallest the preview draws a text (points): smaller isn't read.
const MIN_TEXT: f32 = 6.0;

pub struct TemplateUi {
    /// The plan and the tab `stitches` were taken from: either changing
    /// (an edit, an agent's, another tab) takes them again.
    from: (u64, u32),
    title: String,
    /// Worked out once when the window opens (it can take a while on a big
    /// design).
    stitches: Stitches,
    pub(crate) shape: Outline,
    pub(crate) margin_mm: f64,
    pub(crate) paper: Paper,
    pub(crate) colors: bool,
    /// The options `sheet` was made with, and its header.
    made: Option<(Outline, f64, Paper, bool)>,
    header: String,
    sheet: Result<Sheet, SheetError>,
    /// One preview-sized texture per sheet, independent of the window position.
    silhouette: Option<egui::TextureHandle>,
}

impl TemplateUi {
    /// The options as chosen, with the header and footer in this language
    /// (what [`template::default_labels`] says in English).
    fn options(&self) -> TemplateOptions {
        let shape = match self.shape {
            Outline::Contour => tr("contour"),
            Outline::Rectangle => tr("rectangle"),
        };
        TemplateOptions {
            shape: self.shape,
            margin_mm: self.margin_mm,
            paper: self.paper,
            colors: self.colors,
            header: tr!(
                "{title} · {width} × {height} mm · margin {margin} mm · {shape}",
                title = self.title,
                width = self.stitches.bounds.width().round() as i64,
                height = self.stitches.bounds.height().round() as i64,
                margin = self.margin_mm,
                shape = shape
            ),
            footer: tr("Print at actual size (100%). Check the scale on the rulers.").into(),
        }
    }

    /// Make the sheet again if an option changed since it was made.
    fn update(&mut self) {
        // (To the tenth the field shows, so the header says what's used.)
        self.margin_mm = (self.margin_mm * 10.0).round() / 10.0;
        let now = (self.shape, self.margin_mm, self.paper, self.colors);
        if self.made != Some(now) {
            let o = self.options();
            self.sheet = template::sheet(&self.stitches, &o);
            self.silhouette = None;
            self.header = o.header;
            self.made = Some(now);
        }
    }
}

/// What the window says when there's no sheet to save.
fn warning(e: &SheetError) -> String {
    match e {
        SheetError::Empty => tr("Nothing to print: the design has no stitches.").into(),
        SheetError::MarginOutOfRange => tr!("The margin must be between 0 and {max} mm.", max = MARGIN_MAX_MM),
        SheetError::DoesNotFit { paper, fits: Some(other) } => tr!(
            "Doesn't fit on {paper}: choose {other}.",
            paper = paper_name(*paper),
            other = paper_name(*other)
        ),
        SheetError::ReduceMargin { paper, tenths } => tr!(
            "To fit on {paper} with a ruler, reduce the margin to {margin} mm or less.",
            paper = paper_name(*paper),
            margin = f64::from(*tenths) / 10.0
        ),
        SheetError::DoesNotFit { paper, fits: None } => {
            tr!("Doesn't fit on {paper} with the required ruler.", paper = paper_name(*paper))
        }
    }
}

fn paper_name(p: Paper) -> &'static str {
    match p {
        Paper::A4 => "A4",
        Paper::Letter => tr("Letter"),
    }
}

/// The silhouette can have tens of thousands of corners. Rasterize just
/// this layer at preview resolution, retaining the vector rings for the PDF.
fn silhouette_image(rings: &[Vec<P>], rgb: [u8; 3], size_mm: (f64, f64)) -> egui::ColorImage {
    use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
    let scale = 2.0 * (PREVIEW.x as f64 / size_mm.0).min(PREVIEW.y as f64 / size_mm.1);
    let w = (size_mm.0 * scale).ceil() as u32;
    let h = (size_mm.1 * scale).ceil() as u32;
    let mut pix = Pixmap::new(w, h).unwrap();
    let mut path = PathBuilder::new();
    for ring in rings {
        let Some((first, rest)) = ring.split_first() else { continue };
        path.move_to(first.x as f32, first.y as f32);
        for point in rest {
            path.line_to(point.x as f32, point.y as f32);
        }
        path.close();
    }
    if let Some(path) = path.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
        paint.anti_alias = true;
        let transform = Transform::from_scale(w as f32 / size_mm.0 as f32, h as f32 / size_mm.1 as f32);
        pix.fill_path(&path, &paint, FillRule::EvenOdd, transform, None);
    }
    egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pix.data())
}

/// The sheet on white paper of `size_mm`, as big as fits in `r`: what
/// prints, but for dashed lines, drawn solid (too fine to tell apart here).
fn paint(
    ui: &egui::Ui, r: egui::Rect, size_mm: (f64, f64), marks: &[Mark],
    silhouette: &mut Option<egui::TextureHandle>,
) {
    let pad = space::M;
    let s = ((r.width() - 2.0 * pad) / size_mm.0 as f32).min((r.height() - 2.0 * pad) / size_mm.1 as f32);
    let paper = egui::Rect::from_center_size(r.center(), Vec2::new(size_mm.0 as f32, size_mm.1 as f32) * s);
    let painter = ui.painter_at(r);
    painter.rect_filled(paper.translate(Vec2::new(0.0, 1.5)), 1.0, Color32::from_black_alpha(40));
    painter.rect_filled(paper, 1.0, Color32::WHITE);
    let at = |p: P| paper.min + Vec2::new(p.x as f32, p.y as f32) * s;
    let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    for m in marks {
        match m {
            // The cross has four small triangular arrowheads.
            Mark::Fill { rings, rgb } if rings.len() == 1 && rings[0].len() == 3 => {
                let points = rings[0].iter().copied().map(at).collect();
                painter.add(egui::Shape::convex_polygon(points, color(*rgb), Stroke::NONE));
            }
            Mark::Fill { rings, rgb } => {
                let texture = silhouette.get_or_insert_with(|| {
                    ui.ctx().load_texture(
                        "template silhouette",
                        silhouette_image(rings, *rgb, size_mm),
                        egui::TextureOptions::LINEAR,
                    )
                });
                let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
                painter.image(texture.id(), paper, uv, Color32::WHITE);
            }
            Mark::Line { pts, closed, width_mm, rgb, .. } => {
                let pts: Vec<Pos2> = pts.iter().map(|&p| at(p)).collect();
                let stroke = Stroke::new((*width_mm as f32 * s).max(0.5), color(*rgb));
                painter.add(if *closed {
                    egui::Shape::closed_line(pts, stroke)
                } else {
                    egui::Shape::line(pts, stroke)
                });
            }
            Mark::Text { at: p, size_pt, align, text } => {
                let size = (*size_pt as f32 * 25.4 / 72.0 * s).max(MIN_TEXT);
                // Aligned by egui on the text as drawn: this font (and its
                // minimum size) is wider than the PDF's Helvetica estimate.
                // (`at` is the baseline: the text's box goes on below it
                // by about a quarter of its size.)
                let anchor = match align {
                    pdf::Align::Left => egui::Align2::LEFT_BOTTOM,
                    pdf::Align::Center => egui::Align2::CENTER_BOTTOM,
                    pdf::Align::Right => egui::Align2::RIGHT_BOTTOM,
                };
                painter.text(
                    at(*p) + Vec2::new(0.0, size * 0.25),
                    anchor,
                    text,
                    egui::FontId::proportional(size),
                    Color32::BLACK,
                );
            }
        }
    }
}

impl Studio {
    /// File › Print › Template: the window, for the stitches as they are now.
    pub(crate) fn open_template(&mut self) {
        if let Err(e) = self.require_plan() {
            self.ws.status = e.to_string();
            return;
        }
        self.template = Some(TemplateUi {
            from: (0, 0),
            title: String::new(),
            stitches: Stitches::default(),
            shape: Outline::Contour,
            margin_mm: self.prefs.template_margin_mm,
            paper: self.prefs.template_paper,
            colors: self.prefs.template_colors,
            made: None,
            header: String::new(),
            sheet: Err(SheetError::Empty),
            silhouette: None,
        });
        self.refresh_template();
    }

    /// Preview and save use the same plan, even if the file panel returns
    /// before the next preview frame. A rename need not cause a replan.
    fn refresh_template(&mut self) {
        let Some(t) = self.template.as_mut() else {
            return;
        };
        let from = (self.ed.replans, self.session.rec);
        if t.made.is_none() || t.from != from {
            t.from = from;
            t.stitches = Stitches::of(&self.ed.design);
            t.made = None;
        }
        let title = match self.ed.doc.name.as_str() {
            "" => tr("Untitled"),
            n => n,
        };
        if t.title != title {
            t.title = title.to_owned();
            t.made = None;
        }
        t.update();
    }

    /// The Print Template window.
    pub fn template_window(&mut self, ctx: &egui::Context) {
        if self.template.is_none() {
            return;
        }
        let problem = self.plan_problem();
        if problem.is_none() {
            self.refresh_template();
        }
        let Some(t) = self.template.as_mut() else {
            return;
        };
        // (A field being typed in takes Enter: see `trace_window`.)
        let typing = ctx.egui_wants_keyboard_input();
        let mut open = true;
        let (mut save, mut cancel) = (false, false);
        let window = egui::Window::new(tr("Print Template"))
            .id(egui::Id::unique("print-template-window"))
            .title_frame(theme::title_frame(ctx))
            .open(&mut open)
            .resizable(false)
            .collapsible(false);
        crate::dialog::opens(window, ctx, egui::Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
            .show(ctx, |ui| {
                let p = theme::pal_ui(ui);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = space::M;
                    // Preview.
                    ui.vertical(|ui| {
                        let (r, _) = ui.allocate_exact_size(PREVIEW, egui::Sense::hover());
                        let backdrop = if p.dark { Color32::from_rgb(28, 28, 30) } else { Color32::from_rgb(227, 227, 229) };
                        ui.painter().rect_filled(r, 6.0, backdrop);
                        match &t.sheet {
                            Ok(s) => paint(ui, r, (s.width_mm, s.height_mm), &s.marks, &mut t.silhouette),
                            Err(_) => paint(ui, r, t.paper.size_mm(), &[], &mut t.silhouette),
                        }
                        ui.add_space(space::S);
                        // (The header, which is small on the sheet here.)
                        ui.allocate_ui(Vec2::new(PREVIEW.x, 14.0), |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&t.header).size(11.0).color(p.secondary))
                                    .truncate(),
                            );
                        });
                    });
                    // Options.
                    ui.vertical(|ui| {
                        ui.set_width(280.0);
                        theme::form(ui, "template-form", |f| {
                            f.row(tr("Shape"), |ui, _| {
                                theme::segmented(
                                    ui,
                                    "template-shape",
                                    &mut t.shape,
                                    &[(Outline::Contour, tr("Contour")), (Outline::Rectangle, tr("Rectangle"))],
                                );
                            });
                            f.row(tr("Margin"), |ui, l| {
                                ui.add(
                                    crate::units::drag(&mut t.margin_mm)
                                        .range(0.0..=MARGIN_MAX_MM)
                                        .speed(0.05)
                                        .max_decimals(1)
                                        .suffix(" mm"),
                                )
                                .labelled_by(l);
                            });
                            f.row(tr("Paper"), |ui, _| {
                                theme::segmented(
                                    ui,
                                    "template-paper",
                                    &mut t.paper,
                                    &[(Paper::A4, paper_name(Paper::A4)), (Paper::Letter, paper_name(Paper::Letter))],
                                );
                            });
                            f.row(tr("Print"), |ui, _| {
                                theme::segmented(
                                    ui,
                                    "template-colors",
                                    &mut t.colors,
                                    &[(true, tr("Color")), (false, tr("Black & White"))],
                                );
                            });
                        });
                        ui.add_space(space::S);
                        t.update();
                        if let Some(message) = &problem {
                            ui.label(egui::RichText::new(message).color(p.error));
                        } else if let Err(e) = &t.sheet {
                            ui.label(egui::RichText::new(warning(e)).color(p.error));
                        } else {
                            theme::caption(
                                ui,
                                tr("Print at actual size (100%), then line the cross up with the hoop's center marks."),
                            );
                        }
                    });
                });
                ui.add_space(space::M);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 24.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let ready = problem.is_none() && t.sheet.is_ok();
                        save = ui
                            .add_enabled(
                                ready,
                                egui::Button::new(egui::RichText::new(tr("Save PDF…")).color(p.on_accent()))
                                    .fill(p.accent),
                            )
                            .clicked()
                            || (ready && !typing && ui.input(|i| i.key_pressed(Key::Enter)));
                        cancel = ui.button(tr("Cancel")).clicked();
                    },
                );
            });
        if save {
            let name = match self.ed.doc.name.as_str() {
                "" => "design",
                n => n,
            };
            let req = crate::file_dialog::Request::save()
                .filter("PDF", &["pdf"])
                .file_name(format!("{name}-template.pdf"))
                .directory(self.export_dir());
            self.file_dialog(req, crate::file_dialog::Then::Template { tab: self.session.rec });
        } else if cancel || !open {
            self.template = None;
        }
    }

    /// Save PDF's panel gave `path`: the sheet written there and opened.
    /// (On a failure the window stays, to try somewhere else.)
    pub(crate) fn save_template(&mut self, path: &Path) {
        if let Err(e) = self.require_plan() {
            self.ws.status = e.to_string();
            return;
        }
        self.refresh_template();
        let Some(t) = &self.template else {
            return;
        };
        let (margin, paper, colors) = (t.margin_mm, t.paper, t.colors);
        let written = match &t.sheet {
            Ok(sheet) => zigzag::safe_write::write(path, &pdf::write(sheet)).map_err(|e| e.to_string()),
            Err(e) => Err(warning(e)),
        };
        self.ws.status = match written {
            Ok(()) => {
                self.template = None;
                self.prefs.template_margin_mm = margin;
                self.prefs.template_paper = paper;
                self.prefs.template_colors = colors;
                self.prefs.save();
                // (Not in tests: no viewer opens.)
                if !cfg!(test) {
                    crate::sew::open_url(&path.to_string_lossy());
                }
                tr!("Saved the template to {file}", file = path.display())
            }
            Err(e) => tr!("Couldn't save the template: {error}", error = e),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Studio;
    use crate::commands::Action;
    use crate::file_dialog::Then;
    use eframe::egui::Vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use zigzag::document::Document;
    use zigzag::formats::template::{Outline, Paper, SheetError};

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
      <rect id="a" x="30" y="30" width="40" height="40" fill="#c00"/>
    </svg>"##;

    /// 250 × 280 mm: on neither paper, whatever's left out.
    const BIG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300mm" height="300mm" viewBox="0 0 300 300">
      <rect id="a" x="20" y="10" width="250" height="280" fill="none" stroke="#000" stroke-width="0.5"/>
    </svg>"##;

    fn studio_with(svg: &str) -> Harness<'static, Studio> {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        h.state_mut().set_document(Document::from_svg(svg, "t", None).unwrap());
        h.run_steps(4);
        h.state_mut().run_action(Action::PrintTemplate);
        h.run_steps(3);
        assert!(h.state().template.is_some(), "{}", h.state().ws.status);
        h
    }

    fn selected(h: &Harness<'_, Studio>, label: &str) -> bool {
        use eframe::egui::accesskit::{Role, Toggled};
        h.query_all_by_label(label)
            .any(|n| n.accesskit_node().role() == Role::Tab && n.accesskit_node().toggled() == Some(Toggled::True))
    }

    fn save_enabled(h: &Harness<'_, Studio>) -> bool {
        !h.get_by_label("Save PDF…").accesskit_node().is_disabled()
    }

    #[test]
    fn silhouette_is_cached_until_the_sheet_changes() {
        let mut h = studio_with(SQUARE);
        let texture = |s: &Studio| s.template.as_ref().unwrap().silhouette.as_ref().map(|t| t.id());
        assert!(texture(h.state()).is_none());
        h.state_mut().template.as_mut().unwrap().colors = false;
        h.run_steps(3);
        let id = texture(h.state()).unwrap();
        h.run_steps(5);
        assert_eq!(texture(h.state()), Some(id));
        h.state_mut().template.as_mut().unwrap().margin_mm = 5.;
        h.run_steps(3);
        assert_ne!(texture(h.state()).unwrap(), id);
        h.state_mut().template.as_mut().unwrap().colors = true;
        h.run_steps(3);
        assert!(texture(h.state()).is_none());
    }

    #[test]
    fn print_template_shows_the_sheet_and_saves_a_pdf() {
        let mut h = studio_with(SQUARE);
        assert!(selected(&h, "Contour") && !selected(&h, "Rectangle"));
        assert!(selected(&h, "A4"));
        assert!(selected(&h, "Color") && !selected(&h, "Black & White"));
        assert!(
            h.query_all_by_label("Margin").any(|n| n.accesskit_node().numeric_value() == Some(2.0)),
            "the margin field says 2"
        );
        assert!(save_enabled(&h));
        h.query_all_by_label("Rectangle")
            .find(|n| n.accesskit_node().role() == eframe::egui::accesskit::Role::Tab)
            .unwrap()
            .click();
        h.run_steps(2);
        assert_eq!(h.state().template.as_ref().unwrap().shape, Outline::Rectangle);
        h.state_mut().template.as_mut().unwrap().margin_mm = 3.5;
        h.query_all_by_label("Black & White")
            .find(|n| n.accesskit_node().role() == eframe::egui::accesskit::Role::Tab)
            .unwrap()
            .click();
        h.run_steps(2);
        assert!(!h.state().template.as_ref().unwrap().colors);
        assert!(save_enabled(&h));
        let dir = std::env::temp_dir().join(format!("zz-template-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t-template.pdf");
        let tab = h.state().session.rec;
        h.state_mut().file_chosen(Then::Template { tab }, Some(path.clone()), None);
        h.run_steps(2);
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        let s = h.state();
        assert!(s.template.is_none(), "saving closes the window");
        assert!(s.ws.status.starts_with("Saved the template to"), "{}", s.ws.status);
        assert_eq!(s.prefs.template_margin_mm, 3.5);
        assert_eq!(s.prefs.template_paper, Paper::A4);
        assert!(!s.prefs.template_colors);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// It opens in the middle, as the other dialogs do; and there's no
    /// toolbar button for it.
    #[test]
    fn the_window_opens_centred() {
        let h = studio_with(SQUARE);
        let r = h.ctx.memory(|m| m.area_rect(egui::Id::unique("print-template-window"))).unwrap();
        let mid = h.ctx.content_rect().center().x;
        assert!((r.center().x - mid).abs() < 2.0, "{r:?} around {mid}");
        assert!(
            !h.query_all_by_label("Print Template")
                .any(|n| n.accesskit_node().role() == eframe::egui::accesskit::Role::Button),
            "no toolbar button"
        );
    }

    /// File › Print holds Worksheet (⌘P) and Template.
    #[test]
    fn file_print_is_a_submenu() {
        use crate::commands::{Entry, menus};
        let file = menus().into_iter().find(|(t, _)| *t == "File").unwrap().1;
        let print = file
            .iter()
            .find_map(|e| match e {
                Entry::Sub("Print", v) => Some(v),
                _ => None,
            })
            .expect("File › Print");
        let items: Vec<_> = print
            .iter()
            .filter_map(|e| match e {
                Entry::Item(a, label, sc) => Some((*a, *label, sc.is_some())),
                _ => None,
            })
            .collect();
        assert_eq!(
            items,
            [(Action::PrintWorksheet, "Worksheet…", true), (Action::PrintTemplate, "Template…", false)]
        );
    }

    /// Every way to export is in File › Export: the several files at once
    /// (all formats, names, sizes) end it, and none is in File itself.
    #[test]
    fn file_export_holds_every_export() {
        use crate::commands::{Entry, menus};
        let file = menus().into_iter().find(|(t, _)| *t == "File").unwrap().1;
        let several = [Action::Export("all"), Action::ExportNames, Action::ExportSizes];
        let export = file
            .iter()
            .find_map(|e| match e {
                Entry::Sub("Export", v) => Some(v),
                _ => None,
            })
            .expect("File › Export");
        let last: Vec<_> = export[export.len() - several.len()..]
            .iter()
            .map(|e| match e {
                Entry::Item(a, ..) => *a,
                _ => panic!("a line among them"),
            })
            .collect();
        assert_eq!(last, several);
        assert!(!file.iter().any(|e| matches!(e, Entry::Item(a, ..) if several.contains(a))));
    }

    /// The design changing while the window's open (here a whole other
    /// one, as an agent or another tab could) is what the sheet shows.
    #[test]
    fn print_template_follows_the_design() {
        let mut h = studio_with(SQUARE);
        let width = |h: &Harness<'_, Studio>| h.state().template.as_ref().unwrap().stitches.bounds.width();
        assert!((width(&h) - 40.0).abs() < 1.0, "{}", width(&h));
        h.state_mut().set_document(Document::from_svg(&SQUARE.replace("width=\"40\"", "width=\"60\""), "t", None).unwrap());
        for _ in 0..50 {
            h.run_steps(1);
            if (width(&h) - 60.0).abs() < 1.0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!((width(&h) - 60.0).abs() < 1.0, "{}", width(&h));
        let t = h.state().template.as_ref().unwrap();
        assert!(t.header.contains("60 × 40 mm"), "{}", t.header);
        assert!(t.sheet.is_ok());
    }

    #[test]
    fn saving_before_the_next_frame_uses_the_new_plan_and_options() {
        let mut h = studio_with(SQUARE);
        let s = h.state_mut();
        let tab = s.session.rec;
        let path = std::env::temp_dir().join(format!("zz-template-replan-{}.pdf", std::process::id()));
        s.set_document(Document::from_svg(&SQUARE.replace("width=\"40\"", "width=\"60\""), "new", None).unwrap());
        s.replan();
        s.template.as_mut().unwrap().margin_mm = 3.5;
        s.file_chosen(Then::Template { tab }, Some(path.clone()), None);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains(r"new \267 60 \327 40 mm \267 margin 3.5 mm"), "{}", s.ws.status);
    }

    #[test]
    fn a_different_tab_or_failed_plan_cannot_overwrite_a_pdf() {
        let mut h = studio_with(SQUARE);
        let tab = h.state().session.rec;
        let path = std::env::temp_dir().join(format!("zz-template-guard-{}.pdf", std::process::id()));
        std::fs::write(&path, b"original").unwrap();
        h.state_mut().file_chosen(Then::Template { tab: tab.wrapping_add(1) }, Some(path.clone()), None);
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        h.state_mut().ed.planner.failed = true;
        h.run_steps(2);
        assert!(!save_enabled(&h));
        h.state_mut().file_chosen(Then::Template { tab }, Some(path.clone()), None);
        assert!(h.state().template.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::remove_file(&path).unwrap();
    }

    /// The window is beside the design, not in its way: keys work, the
    /// sheet follows what they do, and Escape closes the window first.
    #[test]
    fn shortcuts_work_with_print_template_open() {
        let mut h = studio_with(SQUARE);
        h.state_mut().set_selection(&[0]);
        h.key_press(egui::Key::H);
        h.run_steps(3);
        assert_eq!(h.state().ws.tool, crate::app::Tool::Hand);
        h.key_press(egui::Key::V);
        h.run_steps(2);
        let before = h.state().ed.doc.xml.clone();
        h.key_press(egui::Key::Delete);
        h.run_steps(3);
        assert!(h.state().ed.doc.shapes.is_empty());
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.xml, before);
        h.state_mut().structural(|d| d.delete(0)).unwrap();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Q);
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, crate::tabs::Quit::Asking);
        h.state_mut().tabs.quit = crate::tabs::Quit::No;
        h.run_steps(3);
        assert!(h.state().template.is_some());
        h.state_mut().set_selection(&[]);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(h.state().template.is_none());
    }

    #[test]
    fn print_template_says_when_it_does_not_fit() {
        let h = studio_with(BIG);
        assert!(!save_enabled(&h));
        let err = SheetError::DoesNotFit { paper: Paper::A4, fits: None };
        assert_eq!(h.state().template.as_ref().unwrap().sheet.as_ref().err(), Some(&err));
        assert!(h.query_by_label(&warning(&err)).is_some(), "the window says why");
    }
}
