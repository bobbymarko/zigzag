//! Stitch › Appliqué › Break Apart Appliqué and Stitch › Appliqué › Sew Appliqué Steps
//! Together (all the fabric at once, or a piece at a time), on the
//! selection (see `zigzag::document::applique`).

use crate::app::Studio;
use zigzag::document::Sewn;
use zigzag::params::{AppliqueStep, Kind};
use zigzag::{tr, trn};

impl Studio {
    /// The selected appliqués still whole, and the steps of ones broken
    /// apart, how many of each.
    fn selected_appliques(&self) -> (usize, usize) {
        let mut out = (0, 0);
        for i in self.sel_indices() {
            let p = &self.ed.doc.shapes[i].params;
            if p.kind == Some(Kind::Applique) {
                if p.step.is_some() {
                    out.1 += 1;
                } else {
                    out.0 += 1;
                }
            }
        }
        out
    }

    /// Whether Stitch › Appliqué › Break Apart Appliqué has something to break.
    pub(crate) fn can_break_apart_applique(&self) -> bool {
        self.selected_appliques().0 > 0
    }

    /// Whether Stitch › Appliqué › Sew Appliqué Steps Together has more than one
    /// appliqué's steps to sew together.
    pub(crate) fn can_sew_applique_together(&self) -> bool {
        let (whole, steps) = self.selected_appliques();
        whole + steps.div_ceil(3) > 1 || (whole == 1 && self.selected_applique_word())
    }

    /// Whether the appliqué selected is a text of several letters, each a
    /// piece of its own. (Told by its outlines, without reading the text: this is
    /// asked whenever the menus are. An O alone has two, and sewing its
    /// steps together does no harm.)
    fn selected_applique_word(&self) -> bool {
        self.sel_indices().into_iter().any(|i| {
            let s = &self.ed.doc.shapes[i];
            s.params.kind == Some(Kind::Applique)
                && self.ed.doc.is_lettering(i)
                && matches!(&s.geometry, zigzag::svg::Geometry::Fill { rings, .. } if rings.len() > 1)
        })
    }

    /// Break the selected appliqués apart, sewn as `sewn` says. One undo
    /// step.
    pub(crate) fn break_apart_applique_selected(&mut self, sewn: Sewn) {
        self.finish_typing();
        let idx = self.sel_indices();
        let texts = idx
            .iter()
            .filter(|&&i| self.ed.doc.is_lettering(i) && self.ed.doc.shapes[i].params.kind == Some(Kind::Applique))
            .count();
        let mut new = Vec::new();
        match self.structural(|d| {
            new = d.break_apart_applique(&idx, sewn)?;
            Ok(())
        }) {
            Ok(()) => {
                self.set_selection(&new);
                self.ws.status = match sewn {
                    Sewn::EachPiece => trn!(
                        "Sewing {n} step together: every placement line, a stop, then each tack-down with a stop after it, then every cover. Lay each piece of fabric down at its stop.",
                        "Sewing {n} steps together: every placement line, a stop, then each tack-down with a stop after it, then every cover. Lay each piece of fabric down at its stop.",
                        n = new.len()
                    ),
                    Sewn::Together => trn!(
                        "Sewing {n} step together: every placement line, a stop, every tack-down, a stop, then every cover. Each step's thread and settings are its own.",
                        "Sewing {n} steps together: every placement line, a stop, every tack-down, a stop, then every cover. Each step's thread and settings are its own.",
                        n = new.len()
                    ),
                    Sewn::Apart => trn!(
                        "Broke it into its placement line, tack-down and cover, sewn as before with a stop after the first two. Each step's thread and settings are its own.",
                        "Broke {n} appliqués into their placement lines, tack-downs and covers, sewn as before. Each step's thread and settings are its own.",
                        n = new
                            .iter()
                            .filter(|&&i| self.ed.doc.shapes[i].params.step
                                == Some(AppliqueStep::Placement))
                            .count()
                    ),
                };
                if texts > 0 {
                    self.ws.status.push(' ');
                    self.ws.status.push_str(tr!("The text is outlines now: Type › Convert to Text makes it one text again."));
                }
            }
            Err(e) => {
                self.ws.status = tr!("Couldn't break the appliqué apart: {error}", error = format!("{e:#}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Studio;
    use crate::commands::Action;
    use eframe::egui::Vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;
    use zigzag::params::AppliqueStep;

    fn studio() -> Harness<'static, Studio> {
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(None, None));
        h.run_steps(2);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="leaf_applique" x="0" y="0" width="20" height="20" fill="#336699"/>
            <rect id="moon_applique" x="30" y="0" width="20" height="20" fill="#336699"/></svg>"##;
        assert!(!h.state_mut().run_tool("add_svg", &json!({ "svg": svg, "replace": true })).is_error);
        h.state_mut().request_fit();
        planned(&mut h);
        h
    }

    fn planned(h: &mut Harness<'_, Studio>) {
        for _ in 0..300 {
            h.run_steps(1);
            if h.state().plan_is_current() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(3);
        assert!(h.state().plan_is_current());
    }

    fn named(h: &Harness<'_, Studio>, name: &str) -> usize {
        h.state().ed.names.iter().position(|n| n == name).unwrap_or_else(|| panic!("no {name}: {:?}", h.state().ed.names))
    }

    #[test]
    fn break_apart_applique_from_the_menu_makes_three_steps_sewn_as_before() {
        let mut h = studio();
        let before: Vec<usize> = h.state().ed.design.blocks.iter().map(|b| b.runs.iter().map(|r| r.pts.len()).sum()).collect();
        let leaf = named(&h, "leaf");
        h.state_mut().set_selection(&[leaf]);
        assert!(h.state().action_enabled(Action::BreakApartApplique));
        assert!(!h.state().action_enabled(Action::SewAppliqueTogether), "one appliqué: nothing to sew together");
        let undo = h.state().ed.undo.len();
        h.state_mut().run_action(Action::BreakApartApplique);
        planned(&mut h);
        assert_eq!(h.state().ed.undo.len(), undo + 1, "one undo step");
        assert_eq!(h.state().sel_indices().len(), 3, "{}", h.state().ws.status);
        let after: Vec<usize> = h.state().ed.design.blocks.iter().map(|b| b.runs.iter().map(|r| r.pts.len()).sum()).collect();
        assert_eq!(after, before, "sewn as before");
        assert!(!h.state().action_enabled(Action::BreakApartApplique), "broken apart already");
        // The tack-down's panel says what it sews.
        let tack = named(&h, "leaf tack-down");
        h.state_mut().set_selection(&[tack]);
        h.run_steps(3);
        assert!(h.query_by_label_contains("Sews the tack-down alone").is_some());
        assert!(h.query_by_label("Cover").is_none(), "the cover's settings are the cover's");
    }

    #[test]
    fn sewn_together_from_the_menu_the_machine_stops_twice() {
        let mut h = studio();
        let all: Vec<usize> = (0..h.state().ed.doc.shapes.len()).collect();
        h.state_mut().set_selection(&all);
        assert!(h.state().action_enabled(Action::SewAppliqueTogether));
        h.state_mut().run_action(Action::SewAppliqueTogether);
        planned(&mut h);
        assert_eq!(h.state().ed.design.blocks.len(), 3, "{}", h.state().ws.status);
        let steps: Vec<_> = h.state().sel_indices().iter().map(|&i| h.state().ed.doc.shapes[i].params.step).collect();
        assert_eq!(
            steps,
            [AppliqueStep::Placement, AppliqueStep::Placement, AppliqueStep::TackDown, AppliqueStep::TackDown, AppliqueStep::Cover, AppliqueStep::Cover]
                .map(Some)
        );
    }

    #[test]
    fn one_piece_at_a_time_from_the_menu_stops_after_each_tack_down() {
        let mut h = studio();
        let all: Vec<usize> = (0..h.state().ed.doc.shapes.len()).collect();
        h.state_mut().set_selection(&all);
        assert!(h.state().action_enabled(Action::SewAppliqueEachPiece));
        h.state_mut().run_action(Action::SewAppliqueEachPiece);
        planned(&mut h);
        // Placements | leaf's tack-down | moon's | covers.
        assert_eq!(h.state().ed.design.blocks.len(), 4, "{}", h.state().ws.status);
        let stops: Vec<_> = h.state().sel_indices().iter().map(|&i| h.state().ed.doc.shapes[i].params.stop).collect();
        assert_eq!(stops, [None, Some(true), Some(true), Some(true), None, None]);
    }

    #[test]
    fn a_word_is_sewn_a_letter_at_a_time_and_goes_back_to_text() {
        let mut h = studio();
        let r = h.state_mut().run_tool("add_text", &json!({ "text": "HI", "size_mm": 15, "x_mm": 25, "y_mm": 35 }));
        assert!(!r.is_error, "{r:?}");
        planned(&mut h);
        let word = (0..h.state().ed.doc.shapes.len()).find(|&i| h.state().ed.doc.is_lettering(i)).unwrap();
        h.state_mut().ed.doc.shapes[word].params.kind = Some(zigzag::params::Kind::Applique);
        h.state_mut().set_selection(&[word]);
        assert!(h.state().action_enabled(Action::SewAppliqueEachPiece), "its letters are pieces");
        h.state_mut().run_action(Action::SewAppliqueEachPiece);
        planned(&mut h);
        assert_eq!(h.state().sel_indices().len(), 6, "{}", h.state().ws.status);
        assert!(h.state().ws.status.contains("Convert to Text"), "{}", h.state().ws.status);
        assert!(h.state().action_enabled(Action::ConvertToText));
        h.state_mut().run_action(Action::ConvertToText);
        planned(&mut h);
        let sel = h.state().sel_indices();
        assert_eq!(sel.len(), 1);
        assert_eq!(h.state().ed.doc.lettering(sel[0]).unwrap().text, "HI");
        assert_eq!(h.state().ed.doc.shapes[sel[0]].params.step, None);
    }

    #[test]
    fn agents_break_appliques_apart_and_sew_them_together() {
        let mut h = studio();
        let s = h.state_mut();
        let r = s.run_tool("break_apart_applique", &json!({ "objects": ["leaf", "moon"], "together": true }));
        assert!(!r.is_error, "{r:?}");
        let r = s.run_tool("get_design", &json!({}));
        assert!(format!("{r:?}").contains("tack-down"), "steps are said");
        let r = s.run_tool(
            "break_apart_applique",
            &json!({ "objects": ["leaf tack-down", "moon tack-down", "leaf placement", "moon placement", "leaf cover", "moon cover"], "together": true, "one_piece_at_a_time": true }),
        );
        assert!(!r.is_error, "{r:?}");
        let stops = s.ed.doc.shapes.iter().filter(|sh| sh.params.stop == Some(true)).count();
        assert_eq!(stops, 3, "after the last placement line and each tack-down");
        let r = s.run_tool("break_apart_applique", &json!({ "objects": "leaf placement" }));
        assert!(r.is_error, "broken apart already");
    }
}
