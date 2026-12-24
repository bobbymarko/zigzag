//! Bars over the canvas, as data: the bar a drawing tool shows at the top
//! of the canvas (the Pen's kind of path, the Brush's width, a shape's
//! corners), and the task bar under the selection (see `taskbar`), said
//! as what they hold rather than drawn.
//!
//! The tool says what its bar holds ([`Studio::tool_bar`]), the window
//! draws it how it draws things, and what's changed in it comes back as a
//! [`Change`] for the tool to take ([`Studio::set_tool_option`]). The
//! window here draws it with egui ([`Studio::show_tool_bar`]); one that
//! isn't egui's can draw the same bar with its own controls.

pub use zigzag::editor::bars::*;
use crate::app::Studio;
#[cfg(test)]
use crate::app::Tool;

impl Studio {
    /// The tool's bar on the canvas, if it has one.
    pub fn tool_bar(&self) -> Option<Bar> {
        let mut bar = self.satin_guide_bar().or_else(|| self.ws.tool_bar())?;
        if self.ws.tool == crate::app::Tool::Shape && self.ws.shapes.drag.is_none()
            && let Some(shape) = self.sel_index().and_then(|i| self.ed.doc.radial_shape(i))
        {
            for item in &mut bar.items {
                if let Item::Number(n) = item {
                    match n.id {
                        "points" if shape.inner.is_some() => n.value = shape.count as f64,
                        "sides" if shape.inner.is_none() => n.value = shape.count as f64,
                        "inner" if shape.inner.is_some() => n.value = shape.inner.unwrap() * 100.,
                        _ => continue,
                    }
                    n.late = true;
                }
            }
        }
        Some(bar)
    }

    /// Take a change made in the tool's bar.
    pub fn set_tool_option(&mut self, change: &Change) {
        if self.ws.tool == crate::app::Tool::Shape && self.ws.shapes.drag.is_none()
            && matches!(change, Change::Set("points" | "sides" | "inner", _))
            && let Some(i) = self.sel_index()
        {
            self.edit_radial(i, change);
        }
        if !self.set_satin_guide_option(change) { self.ws.set_tool_option(change); }
    }
}

/// The window's side: drawing bars with egui.
impl Studio {
    /// The tool's bar at the top of the canvas, and what's changed in it
    /// taken.
    pub(crate) fn show_tool_bar(
        &mut self,
        ctx: &eframe::egui::Context,
        id: eframe::egui::Id,
        rect: eframe::egui::Rect,
    ) {
        let Some(bar) = self.tool_bar() else {
            return;
        };
        for (change, _) in self.draw_bar(ctx, id, rect, &bar) {
            self.set_tool_option(&change);
        }
    }

    /// Draw `bar` floating at the top of the canvas `rect`, and say what
    /// was changed in it this frame.
    fn draw_bar(
        &mut self,
        ctx: &eframe::egui::Context,
        id: eframe::egui::Id,
        rect: eframe::egui::Rect,
        bar: &Bar,
    ) -> Vec<(Change, eframe::egui::Rect)> {
        use crate::theme::space;
        use eframe::egui::{self, Vec2};
        // A bar that starts with icons is drawn closer, as a row of tools
        // is; one of words and fields has room round them.
        let icons_first = matches!(bar.items.first(), Some(Item::Icons { .. }));
        let (margin, gap) = if icons_first {
            (egui::Margin::same(space::XS as i8), space::XS)
        } else {
            (egui::Margin::symmetric(space::S as i8, space::XS as i8), space::S)
        };
        let mut changes = Vec::new();
        // Leave the lesson controls anchored as tools change. Options need
        // to be both visible and clickable while the teacher demonstrates them.
        let mut top = rect.center_top() + Vec2::new(0.0, space::M);
        if let Some(bottom) = self.teach.bar_bottom() {
            top.y = top.y.max(bottom + space::S);
        }
        if let Some(bottom) = self.pattern_bar_bottom(ctx, rect) {
            top.y = top.y.max(bottom + space::S);
        }
        let area = egui::Area::new(id)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(top)
            // (On the canvas, never over the docks beside it.)
            .constrain_to(rect)
            .show(ctx, |ui| {
                ui.set_max_width(crate::theme::canvas_bar_width(rect));
                egui::Frame::popup(ui.style())
                    .corner_radius(9)
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            let mut after_icons = false;
                            for item in &bar.items {
                                if after_icons && !matches!(item, Item::Icons { .. }) {
                                    ui.add_space(space::S);
                                }
                                after_icons = matches!(item, Item::Icons { .. });
                                self.draw_item(ui, bar.id, item, TOOL_BUTTON, &mut changes);
                            }
                        });
                    });
            });
        self.teach.options_rect = Some(area.response.rect);
        changes
    }

    /// Draw one of a bar's items, its buttons `button` points square,
    /// with what's changed in it (and where it is) added to `changes`.
    pub(crate) fn draw_item(
        &mut self,
        ui: &mut eframe::egui::Ui,
        bar: &str,
        item: &Item,
        button: f32,
        changes: &mut Vec<(Change, eframe::egui::Rect)>,
    ) {
        use crate::theme::pal_ui;
        use eframe::egui::{self, Color32, Rect, Sense, Stroke, Vec2};
        let label = |ui: &mut egui::Ui, t: &str| {
            let p = pal_ui(ui);
            ui.label(egui::RichText::new(t).size(12.0).color(p.secondary));
        };
        match item {
            Item::Words { id, options, chosen } => {
                let mut at = *chosen;
                let named: Vec<(usize, &str)> =
                    options.iter().enumerate().map(|(k, o)| (k, o.as_str())).collect();
                let before = ui.cursor().min;
                if crate::theme::segmented(ui, &format!("{bar}-{id}"), &mut at, &named) {
                    changes.push((Change::Choose(id, at), Rect::from_min_max(before, ui.cursor().min)));
                }
            }
            Item::Icons { id, options, chosen } => {
                for (k, o) in options.iter().enumerate() {
                    let resp = crate::theme::icon_control(ui, o.icon, &o.name, k == *chosen, button)
                        .on_hover_text(o.tip.as_deref().unwrap_or(&o.name));
                    if resp.clicked() {
                        changes.push((Change::Choose(id, k), resp.rect));
                    }
                }
            }
            Item::Number(n) => {
                let mut add = |ui: &mut egui::Ui| {
                    if !n.label.is_empty() {
                        label(ui, &n.label);
                    }
                    let (lo, hi) = n.range;
                    // The bar is rebuilt each frame. Keep a drag's pending value
                    // until release so the edit makes just one undo step.
                    let pending = ui.scope_id().with((bar, n.id, "pending"));
                    let mut v = if n.late {
                        ui.data(|d| d.get_temp::<f64>(pending)).unwrap_or(n.value)
                    } else {
                        n.value
                    };
                    let mut whole = v.round() as i64;
                    let field = match n.unit {
                        Unit::Count => crate::units::drag(&mut whole).range(lo as i64..=hi as i64),
                        Unit::Mm | Unit::Length => crate::units::drag_mm(&mut v, lo..=hi, n.speed),
                        Unit::Percent => crate::units::drag(&mut v)
                            .range(lo..=hi)
                            .speed(n.speed)
                            .fixed_decimals(0)
                            .suffix("%"),
                        Unit::Degrees => crate::units::drag(&mut v)
                            .range(lo..=hi)
                            .speed(n.speed)
                            .fixed_decimals(0)
                            .suffix("°"),
                    };
                    let field = if n.late {
                        field.update_while_editing(false).clamp_existing_to_range(false)
                    } else {
                        field
                    };
                    let mut resp = ui.add(field);
                    if n.unit == Unit::Count {
                        v = whole as f64;
                    }
                    if let Some(name) = &n.name {
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::SpinButton, true, name)
                        });
                    }
                    if let Some(tip) = &n.tip {
                        resp = resp.on_hover_text(tip);
                    }
                    let taken = if n.late {
                        ui.data_mut(|d| {
                            if resp.dragged() {
                                d.insert_temp(pending, v);
                            } else {
                                d.remove::<f64>(pending);
                            }
                        });
                        resp.drag_stopped() || resp.lost_focus()
                    } else {
                        v != n.value
                    };
                    if taken {
                        changes.push((Change::Set(n.id, v), resp.rect));
                    }
                };
                if n.label.is_empty() {
                    add(ui);
                } else {
                    crate::theme::keep_together(ui, n.id, add);
                }
            }
            Item::Slider { id, label: text, value, home, range, tip } => {
                crate::theme::keep_together(ui, id, |ui| {
                    label(ui, text);
                    let mut v = *value;
                    let (resp, _) =
                        crate::theme::slider_home(ui, &mut v, false, range.0..=range.1, 1.0, *home);
                    let resp = resp.on_hover_text(tip);
                    if v != *value {
                        changes.push((Change::Set(id, v), resp.rect));
                    }
                });
            }
            Item::Menu { id, name, label: shown, options, chosen } => {
                let mut picked = None;
                let text = egui::RichText::new(shown).size(12.0);
                let menu = egui::ComboBox::from_id_salt(format!("{bar}-{id}"))
                    .width(MENU_W)
                    .height(400.0)
                    .truncate();
                let menu = match chosen.and_then(|c| options.get(c)) {
                    Some(option) => {
                        let icon = crate::flyout::menu_icon(option.icon);
                        let icon = egui::Atom::paint([16.0, 16.0], move |ui, args| {
                            icon.paint(ui.painter(), args.rect, args.fallback_text_color);
                        });
                        menu.selected_text((icon, text))
                    }
                    None => menu.selected_text(text),
                };
                // (Kept to its width, a long name shortened: ComboBox::width
                // is the least it takes.)
                let resp = ui
                    .allocate_ui(Vec2::new(MENU_W, button), |ui| {
                        ui.set_max_width(MENU_W);
                        menu.show_ui(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (k, o) in options.iter().enumerate() {
                                let icon = crate::flyout::menu_icon(o.icon);
                                if crate::flyout::menu_row(ui, icon, &o.name, "", *chosen == Some(k), true).clicked() {
                                    picked = Some(k);
                                    ui.close();
                                }
                            }
                        })
                        .response
                    })
                    .inner;
                if let Some(k) = picked {
                    changes.push((Change::Choose(id, k), resp.rect));
                }
                crate::theme::name_menu(resp, name, shown);
            }
            Item::Kinds { id, kinds, chosen } => {
                let (area, _) = ui.allocate_exact_size(Vec2::new(MENU_W, button), Sense::hover());
                for (n, &kind) in kinds.iter().enumerate() {
                    let at = Rect::from_min_size(
                        area.min + Vec2::new(n as f32 * (button + crate::theme::space::XS), 0.0),
                        Vec2::splat(button),
                    );
                    let on = *chosen == Some(n);
                    if crate::taskbar::kind_button(ui, at, kind, on).clicked() && !on {
                        changes.push((Change::Choose(id, n), at));
                    }
                }
            }
            Item::Thread { id, name, color, ring, tip } => {
                let p = pal_ui(ui);
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(button), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if resp.hovered() {
                    ui.painter().rect_filled(r, 6.0, p.hover);
                }
                let sw = Rect::from_center_size(r.center(), Vec2::splat(16.0));
                match (color, ring) {
                    (Some(c), false) => {
                        ui.painter().rect_filled(sw, 4.0, Color32::from_rgb(c[0], c[1], c[2]));
                        if *id == "thread" && let Some((stops, own)) = self.selection_gradient(ui.ctx()) {
                            let cloth = self.ed.doc.settings.cloth;
                            crate::color_stops::paint(ui.painter(), sw.shrink(0.5), &stops, own, cloth);
                        }
                        ui.painter().rect_stroke(
                            sw,
                            4.0,
                            Stroke::new(1.0, p.separator),
                            egui::StrokeKind::Inside,
                        );
                    }
                    // Its thread round an empty swatch, as an outline is
                    // round its shape.
                    (Some(c), true) => {
                        ui.painter().rect_stroke(
                            sw,
                            4.0,
                            Stroke::new(2.5, Color32::from_rgb(c[0], c[1], c[2])),
                            egui::StrokeKind::Inside,
                        );
                        // (Hairlines either side, so a thread as dark as
                        // the bar still shows.)
                        ui.painter().rect_stroke(
                            sw,
                            4.0,
                            Stroke::new(1.0, p.separator),
                            egui::StrokeKind::Outside,
                        );
                        ui.painter().rect_stroke(
                            sw.shrink(2.5),
                            1.5,
                            Stroke::new(1.0, p.separator),
                            egui::StrokeKind::Inside,
                        );
                    }
                    // Several threads: no one color to show.
                    (None, _) => crate::threads::paint_mixed(ui.painter(), sw, 4.0, &p),
                }
                if resp.on_hover_text(tip).clicked() {
                    changes.push((Change::Press(id), r));
                }
            }
            Item::Font { id, font } => {
                let mut picked = font.clone();
                let mut changed = false;
                let fonts = self.fonts();
                let mut filter = std::mem::take(&mut self.lettering.font_filter);
                let resp = egui::ComboBox::from_id_salt(format!("{bar}-{id}"))
                    .selected_text(egui::RichText::new(font).size(12.0))
                    .width(130.0)
                    .height(320.0)
                    .show_ui(ui, |ui| {
                        changed |= crate::lettering::font_list(ui, &mut picked, &fonts, &mut filter);
                    })
                    .response
                    .on_hover_text(zigzag::i18n::tr("Font"));
                self.lettering.font_filter = filter;
                if changed {
                    changes.push((Change::Text(id, picked), resp.rect));
                }
            }
            Item::Toggle { id, text, style, on, tip } => {
                let word = egui::RichText::new(text);
                let word = match style {
                    Emphasis::Bold => word.strong(),
                    Emphasis::Italic => word.italics(),
                };
                let mut now = *on;
                let resp = ui.toggle_value(&mut now, word).on_hover_text(tip);
                if resp.changed() {
                    changes.push((Change::Toggle(id, now), resp.rect));
                }
            }
            Item::Action { id, icon, name, tip } => {
                let resp = crate::theme::icon_control(ui, *icon, name, false, button)
                    .on_hover_text(tip.as_deref().unwrap_or(name));
                if resp.clicked() {
                    changes.push((Change::Press(id), resp.rect));
                }
            }
            Item::Outline { id, on, thread, open } => {
                let resp = crate::taskbar::outline_button(ui, *on, *thread, *open);
                if resp.clicked() {
                    changes.push((Change::Press(id), resp.rect));
                }
            }
            Item::Separator => crate::taskbar::separator(ui),
        }
    }
}

/// How big a drawing tool's bar's icons are.
const TOOL_BUTTON: f32 = 26.0;
/// How wide a menu's button is (a stitch type's, and the outline's stitch
/// types under it).
pub(crate) const MENU_W: f32 = 118.0;

#[cfg(test)]
mod tests {
    use super::*;
    use zigzag::params::Kind;

    fn studio(tool: Tool) -> Studio {
        let mut s = Studio::with_file(None, None);
        s.ws.tool = tool;
        s
    }

    fn ids(bar: &Bar) -> Vec<&'static str> {
        bar.items.iter().map(Item::id).filter(|id| !id.is_empty()).collect()
    }

    #[test]
    fn a_tool_without_options_has_no_bar() {
        assert_eq!(studio(Tool::Select).tool_bar(), None);
    }

    #[test]
    fn the_brushs_width_is_there_only_for_satin() {
        let mut s = studio(Tool::Brush);
        assert_eq!(
            ids(&s.tool_bar().unwrap()),
            ["kind", "nib", "width", "smoothness"]
        );
        s.set_tool_option(&Change::Choose("kind", 1));
        assert_eq!(s.ws.brush.kind, Kind::Run);
        assert_eq!(ids(&s.tool_bar().unwrap()), ["kind", "passes", "smoothness"]);
        s.set_tool_option(&Change::Choose("passes", 1));
        assert_eq!(s.ws.brush.repeats, 2);
        s.set_tool_option(&Change::Set("smoothness", 20.0));
        assert_eq!(s.ws.brush.smoothness, 20.0);
    }

    #[test]
    fn a_stars_bar_counts_its_points_and_gives_its_inner_size_in_percent() {
        let mut s = studio(Tool::Shape);
        let star = crate::shapes::KINDS
            .iter()
            .position(|&k| k == crate::shapes::ShapeKind::Star)
            .unwrap();
        s.set_tool_option(&Change::Choose("kind", star));
        let bar = s.tool_bar().unwrap();
        assert_eq!(ids(&bar), ["kind", "points", "inner"]);
        let Item::Number(inner) = &bar.items[2] else {
            panic!("not a number: {:?}", bar.items[2]);
        };
        assert_eq!((inner.unit, inner.value), (Unit::Percent, s.ws.shapes.inner * 100.0));
        s.set_tool_option(&Change::Set("inner", 40.0));
        s.set_tool_option(&Change::Set("points", 7.0));
        assert_eq!((s.ws.shapes.inner, s.ws.shapes.points), (0.4, 7));
    }

    #[test]
    fn a_change_goes_to_the_tool_in_hand_only() {
        let mut s = studio(Tool::Pen);
        s.set_tool_option(&Change::Set("smoothness", 3.0));
        assert_ne!(s.ws.brush.smoothness, 3.0);
        s.set_tool_option(&Change::Choose("mode", 1));
        assert_eq!(s.ws.view_tools.pen_mode, crate::view_tools::PenMode::Manual);
    }

    #[test]
    fn pen_and_curvature_snapping_lives_in_settings_not_in_their_bars() {
        let mut s = studio(Tool::Pen);
        assert_eq!(s.tool_bar().unwrap().id, "pen");
        assert_eq!(ids(&s.tool_bar().unwrap()), ["mode"]);
        s.set_tool(Tool::Curvature);
        assert!(s.tool_bar().is_none());
    }
}

#[cfg(test)]
mod task_bar_tests {
    use super::*;
    use eframe::egui;
    use zigzag::params::Kind;

    fn ids(bar: &Bar) -> Vec<&'static str> {
        bar.items.iter().map(Item::id).filter(|id| !id.is_empty()).collect()
    }

    /// A studio with one filled square, selected.
    fn with_square() -> Studio {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect x="5" y="5" width="30" height="30" fill="#c03030"/></svg>"##;
        let mut s = Studio::with_file(None, None);
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        s.replan();
        s.set_selection(&[0]);
        s
    }

    #[test]
    fn the_task_bar_says_what_the_selection_is_and_takes_changes() {
        let mut s = with_square();
        let bar = s.task_bar_content().expect("a task bar for the square");
        assert_eq!(
            ids(&bar.top),
            ["kind", "thread", "edit-points", "round-corners", "simplify", "outline", "duplicate"]
        );
        assert_eq!(bar.outline, None);
        let Item::Thread { color, .. } = &bar.top.items[1] else {
            panic!("not a thread: {:?}", bar.top.items[1]);
        };
        assert_eq!(*color, Some(s.ed.doc.shapes[0].color));
        // Another stitch type, from its menu.
        let Item::Menu { options, .. } = &bar.top.items[0] else {
            panic!("not a menu");
        };
        let contour = options
            .iter()
            .position(|o| o.icon == MenuIcon::Kind(Kind::Contour))
            .unwrap();
        s.set_task_option(&egui::Context::default(), &Change::Choose("kind", contour));
        assert_eq!(s.ed.doc.shapes[0].params.kind, Some(Kind::Contour));
    }

    #[test]
    fn an_outline_added_from_the_task_bar_has_a_row_of_its_own() {
        let mut s = with_square();
        s.set_task_option(&egui::Context::default(), &Change::Press("outline"));
        let bar = s.task_bar_content().unwrap();
        let row = bar.outline.expect("the outline's row");
        assert_eq!(ids(&row), ["outline-kind", "outline-thread", "passes", "remove-outline"]);
        s.set_task_option(&egui::Context::default(), &Change::Choose("outline-kind", 1));
        let row = s.task_bar_content().unwrap().outline.unwrap();
        assert_eq!(ids(&row), ["outline-kind", "outline-thread", "outline-width", "remove-outline"]);
        s.set_task_option(&egui::Context::default(), &Change::Press("remove-outline"));
        assert_eq!(s.task_bar_content().unwrap().outline, None);
    }
}
