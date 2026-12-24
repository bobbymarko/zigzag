//! Stitch › Appliqué › Break Apart Appliqué and Stitch › Appliqué › Sew Appliqué Steps
//! Together (all the fabric at once, or a piece at a time), on the
//! selection (see `zigzag::document::applique`).

use crate::app::Studio;
use zigzag::document::Sewn;
use zigzag::params::{AppliqueStep, Kind};
use zigzag::{tr, trn};

impl Studio {
    /// The selected appliqués still whole, and those broken apart: as many
    /// as there are of the step there's most of.
    fn selected_appliques(&self) -> (usize, usize) {
        let mut out = (0, 0);
        let mut steps = [0; AppliqueStep::ALL.len()];
        for i in self.sel_indices() {
            let p = &self.ed.doc.shapes[i].params;
            if p.kind == Some(Kind::Applique) {
                if let Some(step) = p.step {
                    steps[step.index()] += 1;
                } else {
                    out.0 += 1;
                }
            }
        }
        out.1 = steps.into_iter().max().unwrap_or(0);
        out
    }

    /// Whether Stitch › Appliqué › Break Apart Appliqué has something to break.
    pub(crate) fn can_break_apart_applique(&self) -> bool {
        self.selected_appliques().0 > 0
    }

    /// Whether Stitch › Appliqué › Sew Appliqué Steps Together has more than one
    /// appliqué's steps to sew together.
    pub(crate) fn can_sew_applique_together(&self) -> bool {
        let (whole, apart) = self.selected_appliques();
        whole + apart > 1 || (whole == 1 && self.selected_applique_word())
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
                let sews = |step| {
                    let shapes = &self.ed.doc.shapes;
                    new.iter().filter(|&&i| shapes[i].params.step == Some(step)).count()
                };
                let (pieces, tacked) = (sews(AppliqueStep::Placement), sews(AppliqueStep::TackDown));
                // (With an E or V stitch cover, or the tack-down off, a
                // piece is held down by its cover.)
                let held_by_cover = new.iter().any(|&i| {
                    let p = &self.ed.doc.shapes[i].params;
                    p.step == Some(AppliqueStep::Cover) && p.applique_tack().is_none()
                });
                self.ws.status = match sewn {
                    Sewn::EachPiece if held_by_cover => trn!(
                        "Sewing {n} step together: every placement line, a stop, then each piece sewn down with a stop before the next. Lay each piece of fabric down at its stop.",
                        "Sewing {n} steps together: every placement line, a stop, then each piece sewn down with a stop before the next. Lay each piece of fabric down at its stop.",
                        n = new.len()
                    ),
                    Sewn::Together if tacked == 0 => trn!(
                        "Sewing {n} step together: every placement line, a stop, then every cover. Each step's thread and settings are its own.",
                        "Sewing {n} steps together: every placement line, a stop, then every cover. Each step's thread and settings are its own.",
                        n = new.len()
                    ),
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
                        "Broke the appliqué into its steps, sewn as before.",
                        "Broke {n} appliqués into their steps, sewn as before.",
                        n = pieces
                    ),
                };
                if sewn != Sewn::Apart && sews(AppliqueStep::Material) > 0 {
                    self.ws.status.push(' ');
                    self.ws.status.push_str(tr!("Each outline is sewn first, with a stop to cut the piece out."));
                }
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
    use egui_kittest::kittest::{NodeT, Queryable};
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
        // The tack-down's panel has no settings and no explaining.
        let tack = named(&h, "leaf tack-down");
        h.state_mut().set_selection(&[tack]);
        h.run_steps(3);
        assert!(h.query_by_label_contains("Sews the tack-down").is_none());
        assert!(h.query_by_label("Width").is_none(), "the cover's settings are the cover's");
    }

    #[test]
    fn the_cover_comes_first_in_the_panel_and_the_two_extras_last() {
        let mut h = studio();
        let leaf = named(&h, "leaf");
        h.state_mut().set_selection(&[leaf]);
        h.run_steps(3);
        let y = |h: &Harness<'_, Studio>, label: &str| {
            h.query_all_by_label(label).next().unwrap_or_else(|| panic!("no {label}")).rect().center().y
        };
        // (By what's in each row: other panels have a Width and a Position.)
        let rows = ["Cover stitch", "Under the cover", "Tack-down", "Sew twice", "Sew on the appliqué fabric first"];
        let at = rows.map(|r| y(&h, r));
        assert!(at.is_sorted(), "{rows:?} at {at:?}");
        let set = |h: &Harness<'_, Studio>| {
            let p = &h.state().ed.doc.shapes[leaf].params;
            (p.applique_place_twice, p.applique_material)
        };
        assert_eq!(set(&h), (None, None), "off until they're ticked");
        h.get_by_label("Sew twice").click();
        h.run_steps(3);
        assert_eq!(set(&h), (Some(true), None));
        h.get_by_label("Sew on the appliqué fabric first").click();
        h.run_steps(3);
        assert_eq!(set(&h), (Some(true), Some(true)));
        h.get_by_label("Sew twice").click();
        h.run_steps(3);
        assert_eq!(set(&h), (None, Some(true)), "off again leaves nothing behind");
    }

    #[test]
    fn an_applique_with_an_outline_is_one_applique_to_sew_together_and_says_so() {
        use zigzag::document::Sewn;
        let mut h = studio();
        for s in &mut h.state_mut().ed.doc.shapes {
            s.params.applique_material = Some(true);
        }
        // One, in four steps: nothing to sew together.
        let leaf = named(&h, "leaf");
        h.state_mut().set_selection(&[leaf]);
        h.state_mut().run_action(Action::BreakApartApplique);
        planned(&mut h);
        let s = h.state();
        assert_eq!(s.sel_indices().len(), 4);
        assert_eq!(s.ws.status, "Broke the appliqué into its steps, sewn as before.");
        assert!(!s.action_enabled(Action::SewAppliqueTogether));
        // With the other one there is, and the outlines are said.
        let all: Vec<usize> = (0..s.ed.doc.shapes.len()).collect();
        h.state_mut().set_selection(&all);
        assert!(h.state().action_enabled(Action::SewAppliqueTogether));
        for sewn in [Sewn::Together, Sewn::EachPiece] {
            h.state_mut().break_apart_applique_selected(sewn);
            planned(&mut h);
            let said = &h.state().ws.status;
            assert!(said.ends_with("Each outline is sewn first, with a stop to cut the piece out."), "{said}");
        }
    }

    #[test]
    fn a_steps_row_says_which_step_it_is() {
        use crate::widgets::{step_label, step_row_name};
        use zigzag::params::AppliqueStep;
        for step in AppliqueStep::ALL {
            let name = format!("big leaf {}", step.word());
            assert_eq!(step_row_name(&name, Some(step)), step_label(step));
            assert_eq!(step_row_name(&name, None), name, "not a step: its name");
        }
        // A name of its own stays.
        assert_eq!(step_row_name("my line", Some(AppliqueStep::Placement)), "my line");
        assert_eq!(step_row_name("discover", Some(AppliqueStep::Cover)), "discover");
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

    /// What the status bar says is what the machine does, with no
    /// tack-down too.
    #[test]
    fn the_status_bar_says_which_steps_are_sewn() {
        use zigzag::document::Sewn;
        for (cover, sewn, both, says) in [
            ("satin", Sewn::Apart, false, "Broke the appliqué into its steps"),
            ("v", Sewn::Apart, true, "Broke 2 appliqués into their steps"),
            ("satin", Sewn::Together, true, "every tack-down"),
            ("e", Sewn::Together, true, "a stop, then every cover"),
            ("satin", Sewn::EachPiece, true, "each tack-down with a stop after it"),
            ("v", Sewn::EachPiece, true, "each piece sewn down with a stop before the next"),
        ] {
            let mut h = studio();
            for object in [0, 1] {
                let r = h.state_mut().run_tool("set_object", &json!({ "object": object, "applique_cover": cover }));
                assert!(!r.is_error, "{:?}", r.content);
            }
            planned(&mut h);
            h.state_mut().set_selection(if both { &[0, 1] } else { &[0] });
            h.state_mut().break_apart_applique_selected(sewn);
            let status = &h.state().ws.status;
            assert!(status.contains(says), "{cover} {sewn:?}: {status}");
            let tacks = cover == "satin" && sewn != Sewn::Apart;
            assert_eq!(status.contains("tack-down"), tacks, "{cover} {sewn:?}: {status}");
        }
    }

    /// As far apart, and as far in, as the tool says E and V may go.
    #[test]
    fn an_agent_sets_e_and_v_as_far_apart_as_they_go() {
        let mut h = studio();
        let mut set = |args: serde_json::Value| {
            let r = h.state_mut().run_tool("set_object", &args);
            assert!(!r.is_error, "{:?}", r.content);
            let p = &h.state().ed.doc.shapes[0].params;
            (p.width, p.spacing)
        };
        assert_eq!(set(json!({ "object": 0, "applique_cover": "e", "spacing_mm": 5.0, "width_mm": 3.0 })), (Some(3.0), Some(5.0)));
        assert_eq!(set(json!({ "object": 0, "spacing_mm": 10.0 })), (Some(3.0), Some(10.0)));
        assert_eq!(set(json!({ "object": 0, "spacing_mm": 0.4, "width_mm": 12.0 })), (Some(6.0), Some(1.5)));
        // Another cover starts at its own, or at what's asked with it.
        assert_eq!(set(json!({ "object": 0, "applique_cover": "v" })), (None, None));
        assert_eq!(set(json!({ "object": 0, "applique_cover": "satin", "spacing_mm": 5.0 })), (None, Some(2.0)));
        assert_eq!(set(json!({ "object": 0, "applique_cover": null })), (None, Some(2.0)));
    }

    /// A design that isn't an appliqué, and a piece put around it.
    fn around() -> Harness<'static, Studio> {
        let mut h = studio();
        let r = h.state_mut().run_tool("set_object", &json!({ "object": "moon", "kind": "fill" }));
        assert!(!r.is_error, "{r:?}");
        let moon = named(&h, "moon");
        h.state_mut().set_selection(&[moon]);
        assert!(h.state().action_enabled(Action::AddAppliqueAround));
        h.state_mut().run_action(Action::AddAppliqueAround);
        planned(&mut h);
        h
    }

    fn distance(h: &Harness<'_, Studio>) -> Option<f64> {
        h.state().ed.doc.arounds(&[named(h, "moon patch")]).first().map(|a| a.by / 10.0)
    }

    /// How wide the piece is as it's shown, mm.
    fn wide(h: &Harness<'_, Studio>) -> f64 {
        let s = &h.state().ed.doc.shapes[named(h, "moon patch")];
        let zigzag::svg::Geometry::Fill { rings, .. } = &s.geometry else { panic!("a filled shape") };
        let x = || rings.iter().flatten().map(|p| p.x / 10.0);
        x().fold(f64::MIN, f64::max) - x().fold(f64::MAX, f64::min)
    }

    #[test]
    fn add_applique_around_puts_a_piece_under_the_design_at_once() {
        let mut h = around();
        assert_eq!(h.state().ed.doc.shapes.len(), 3, "{}", h.state().ws.status);
        let piece = named(&h, "moon patch");
        assert_eq!(h.state().sel_indices(), [piece]);
        assert_eq!(h.state().ed.doc.shapes[piece].params.kind, Some(zigzag::params::Kind::Applique));
        assert!(piece < named(&h, "moon"), "sewn before the design");
        assert_eq!(distance(&h), Some(3.0));
        assert!(h.query_all_by_label("Distance").count() > 0, "in the Stitch panel");
        h.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::Z);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), 2);
    }

    /// Dragged, the outline follows and nothing's written; let go, it's
    /// one step to undo.
    #[test]
    fn its_distance_is_dragged_as_one_step() {
        let mut h = around();
        let undo = h.state().ed.undo.len();
        let xml = h.state().ed.doc.rev();
        for (mm, width) in [(4.0, 28.0), (10.0, 40.0)] {
            let s = h.state_mut();
            let i = s.sel_indices();
            assert_eq!(s.ws.around_distances(&s.ed, &i).len(), 1);
            s.ws.show_around(&mut s.ed, mm * 10.0);
            assert_eq!(s.ws.around_distances(&s.ed, &i), [mm * 10.0], "what the panel shows");
            assert!(s.mid_gesture());
            assert!((wide(&h) - width).abs() < 0.1, "{}", wide(&h));
            assert_eq!((h.state().ed.undo.len(), h.state().ed.doc.rev()), (undo, xml));
        }
        // (No button's down: it's let go at the end of the frame.)
        planned(&mut h);
        assert!(!h.state().mid_gesture());
        assert_eq!((h.state().ed.undo.len(), distance(&h)), (undo + 1, Some(10.0)));
        assert!((wide(&h) - 40.0).abs() < 0.1);
        assert_eq!(h.state().sel_indices(), [named(&h, "moon patch")]);
        h.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::Z);
        h.run_steps(3);
        assert_eq!(distance(&h), Some(3.0));
        assert!((wide(&h) - 26.0).abs() < 0.1);
        // Called off (Esc, another edit), it's as it was, with no step.
        let undo = h.state().ed.undo.len();
        let s = h.state_mut();
        let i = s.sel_indices();
        s.ws.around_distances(&s.ed, &i);
        s.ws.show_around(&mut s.ed, 200.0);
        assert!(s.ws.cancel_active_gesture(&mut s.ed));
        planned(&mut h);
        assert_eq!((h.state().ed.undo.len(), distance(&h)), (undo, Some(3.0)));
        assert!((wide(&h) - 26.0).abs() < 0.1);
        // And put back where it began: no step either.
        let s = h.state_mut();
        s.ws.around_distances(&s.ed, &i);
        s.ws.show_around(&mut s.ed, 50.0);
        s.ws.show_around(&mut s.ed, 30.0);
        planned(&mut h);
        assert_eq!(h.state().ed.undo.len(), undo);
    }

    /// The panel's own slider, by the pointer.
    #[test]
    fn the_distance_slider_moves_the_edge() {
        let mut h = around();
        let undo = h.state().ed.undo.len();
        let slider = |h: &Harness<'_, Studio>| {
            h.get_all_by_label("Distance")
                .find(|n| n.accesskit_node().role() == eframe::egui::accesskit::Role::Slider)
                .expect("a Distance slider")
                .rect()
        };
        let r = slider(&h);
        h.hover_at(r.right_center() - Vec2::new(12.0, 0.0));
        h.run_steps(2);
        h.drag_at(r.right_center() - Vec2::new(12.0, 0.0));
        h.run_steps(2);
        assert!(wide(&h) > 45.0, "it follows the pointer: {}", wide(&h));
        assert_eq!(h.state().ed.undo.len(), undo, "not written yet");
        h.drop_at(r.right_center() - Vec2::new(12.0, 0.0));
        planned(&mut h);
        let far = distance(&h).unwrap();
        assert!(far > 12.0, "{far}");
        assert_eq!(h.state().ed.undo.len(), undo + 1);
        // Text and other appliqués have no such row.
        let leaf = named(&h, "leaf");
        h.state_mut().set_selection(&[leaf]);
        h.run_steps(2);
        assert_eq!(h.query_all_by_label("Distance").count(), 0);
    }

    #[test]
    fn an_agent_puts_an_applique_around_a_design_and_changes_its_distance() {
        let mut h = studio();
        let mut run = |tool: &str, args: serde_json::Value| h.state_mut().run_tool(tool, &args);
        assert!(!run("set_object", json!({ "object": "moon", "kind": "fill" })).is_error);
        for bad in [json!(0), json!(31), json!("far")] {
            assert!(run("add_applique_around", json!({ "objects": "moon", "distance_mm": bad })).is_error);
        }
        let r = run("add_applique_around", json!({ "objects": "moon", "distance_mm": 5 }));
        assert!(!r.is_error, "{r:?}");
        let r = run("set_object", json!({ "object": "moon patch", "applique_distance_mm": 2.5, "applique_cover": "e" }));
        assert!(!r.is_error, "{r:?}");
        assert!(format!("{r:?}").contains("applique_distance_mm"), "{r:?}");
        assert!(run("set_object", json!({ "object": "moon patch", "applique_distance_mm": 0.1 })).is_error);
        let r = run("set_object", json!({ "object": "leaf", "applique_distance_mm": 4 }));
        assert!(r.is_error && format!("{r:?}").contains("no distance to set"), "{r:?}");
        assert_eq!(distance(&h), Some(2.5));
        let p = &h.state().ed.doc.shapes[named(&h, "moon patch")].params;
        assert_eq!(p.applique_cover(), zigzag::params::AppliqueCover::E);
        assert!(!h.state_mut().run_tool("set_object", &json!({ "object": "moon patch", "applique_distance_mm": null })).is_error);
        assert_eq!(distance(&h), Some(3.0));
    }

    /// The design's in the block its appliqué's cover began: the machine
    /// doesn't stop between them, and the Sequence doesn't say it does.
    #[test]
    fn no_stop_is_said_between_an_applique_and_the_design_on_it() {
        let mut h = around();
        // (Another appliqué in the same thread before them.)
        let of = |h: &Harness<'_, Studio>, name: &str| {
            let runs = h.state().ws.sequence_runs(&h.state().ed);
            let r = runs.iter().find(|r| r.members.contains(&named(h, name))).unwrap();
            (r.at.unwrap(), r.stop)
        };
        assert_eq!(of(&h, "leaf"), ((1, 3), false));
        assert_eq!(of(&h, "moon patch"), ((3, 5), false), "its placement line goes on from that cover");
        assert_eq!(of(&h, "moon"), ((5, 5), false), "in the block the cover ends in");
        // Where it's told to stop, it says so.
        let r = h.state_mut().run_tool("set_object", &json!({ "object": "leaf", "stop": true }));
        assert!(!r.is_error, "{r:?}");
        planned(&mut h);
        assert_eq!(of(&h, "moon patch"), ((4, 6), true));
        assert_eq!(of(&h, "moon"), ((6, 6), false));
    }
}
