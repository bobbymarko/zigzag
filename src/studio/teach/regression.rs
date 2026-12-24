#[test]
fn lesson_append_before_finished() {
    let mut h = harness();
    let n = h.state().ed.doc.shapes.len();
    teach(
        &mut h,
        json!({"steps":[
            {"say":"Select sun","do":[{"click":{"object":"sun"}}]},
            {"say":"Copy","do":[{"menu":"Edit > Duplicate"}]}
        ]}),
    );
    h.state_mut().teach_play(false);
    h.state_mut().teach_next();
    wait(&mut h);
    assert_eq!(h.state().ed.doc.shapes.len(), n);
    teach(
        &mut h,
        json!({"from":3,"steps":[{"say":"Take Hand","do":[{"tool":"Hand"}]}]}),
    );
    play(&mut h, 4000);
    let s = h.state();
    assert!(s.teach.finished() && s.ws.tool == Tool::Hand);
    assert_eq!(s.ed.doc.shapes.len(), n + 1);
}
#[test]
fn lesson_replay_grid() {
    let mut h = harness();
    let grid = h.state().ws.view_tools.grid;
    teach(
        &mut h,
        json!({"steps":[{"say":"Toggle grid","do":[{"menu":"View > Grid"}]}]}),
    );
    play(&mut h, 4000);
    assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
    let first = h.state().ws.view_tools.grid;
    h.state_mut().teach_replay();
    play(&mut h, 4000);
    let s = h.state();
    assert_ne!(grid, first);
    assert_eq!(first, s.ws.view_tools.grid);
}
#[test]
fn lesson_replay_snap_to_grid() {
    let mut h = harness();
    let snap = h.state().prefs.snap_to_grid;
    teach(
        &mut h,
        json!({"steps":[{"say":"Toggle snapping","do":[{"menu":"View > Snap to Grid"}]}]}),
    );
    play(&mut h, 4000);
    assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
    assert_ne!(snap, h.state().prefs.snap_to_grid);
    h.state_mut().teach_replay();
    play(&mut h, 4000);
    assert_ne!(snap, h.state().prefs.snap_to_grid, "replayed from where it began");
}
#[test]
fn lesson_remap() {
    let mut h = harness();
    h.state_mut().prefs.shortcuts.insert("SelectAll".into(), "".into());
    let default = commands::Sc {
        key: Key::A,
        cmd: true,
        shift: false,
        alt: false,
    };
    assert_eq!(h.state().shortcut_for_action(Action::SelectAll, Some(default)), None);
    let lookup =
        |s: &Studio| crate::guide::window_guide(&json!({"find":"select all","topic":"menus"}), Some(s)).unwrap();
    assert!(lookup(h.state())["menus"][0]["key"].is_null());
    let steps = json!({"steps":[{"say":"Select all","do":[{"key":"Cmd+A"}]}]});
    assert!(h.state_mut().run_tool("teach", &steps).is_error);
    assert!(h.state().sel_indices().is_empty());
    h.state_mut()
        .prefs
        .shortcuts
        .insert("SelectAll".into(), "Command+Alt+J".into());
    let key = lookup(h.state())["menus"][0]["key"].clone();
    teach(&mut h, json!({"steps":[{"say":"Select all","do":[{"key":key}]}]}));
    play(&mut h, 4000);
    let s = h.state();
    assert!(s.teach.finished());
    assert_eq!(s.sel_indices().len(), s.ed.doc.shapes.len());
}
#[test]
fn lesson_show_draft_after_switch() {
    use std::time::{Duration, Instant};
    let mut h = harness();
    let source = h.state().session.rec;
    let original = h.state().lesson_source();
    h.state_mut().teach.draft = Some((
        original,
        json!({"steps":[{"say":"Draw a box","do":[{"tool":"Rectangle"},{"drag":{"from":{"mm":[-8,-8]},"to":{"mm":[8,8]}}}]}]}),
    ));
    h.state_mut().new_tab();
    h.run_steps(4);
    assert_ne!(source, h.state().session.rec);
    assert_eq!(h.state().ed.doc.shapes.len(), 0);
    let (tx, _rx) = std::sync::mpsc::channel();
    let call = crate::mcp::Call {
        name: "teach".into(),
        args: json!({"show_draft":true}),
        reply: tx,
        deadline: Instant::now() + Duration::from_secs(120),
        panel: false,
        remote: None,
    };
    let back = h.state_mut().rehearse_start(call, Instant::now()).err().unwrap();
    let reply = h.state_mut().answer_call("teach", &back.args, false);
    play(&mut h, 4000);
    assert!(reply.is_error);
    assert!(h.state().ed.doc.shapes.is_empty());
}

#[test]
fn lesson_hoop_back_and_screen() {
    let mut h = harness();
    let before = h.state().ed.doc.settings.hoop;
    let (size, label, _) = h
        .state()
        .hoop_menu()
        .into_iter()
        .find(|(h, _, _)| h.size() != before)
        .unwrap();
    teach(
        &mut h,
        json!({"steps":[{"say":"Choose another hoop","do":[{"panel":"Document"},{"click":{"panel":"Document","label":"Hoop","kind":"drop-down"}},{"click":label}]}]}),
    );
    play(&mut h, 4000);
    let s = h.state_mut();
    let ctx = s.teach.ctx.clone().unwrap();
    let v = s.teach_screen(&ctx, &json!({"topic":"screen"}));
    assert_eq!(s.ed.doc.settings.hoop(), size);
    let items = v["on_screen"]["Document panel"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|c| c["name"] == "Hoop" && c["kind"] == "drop-down" && c["value"].is_string()),
        "{items:?}"
    );
    s.teach_back();
    h.run_steps(3);
    assert_eq!(h.state().ed.doc.settings.hoop, before);
}

#[test]
fn lesson_skip_after_selection_change() {
    let mut h = harness();
    let sun = h.state().ed.names.iter().position(|x| x == "sun").unwrap();
    let disc = h.state().ed.names.iter().position(|x| x == "disc").unwrap();
    h.state_mut().set_selection(&[sun]);
    h.run_steps(3);
    teach(
        &mut h,
        json!({"steps":[{"say":"Duplicate the selection","do":[{"menu":"Edit > Duplicate"}]}]}),
    );
    play(&mut h, 4000);
    assert!(h.state().teach.finished());
    h.state_mut().teach_back();
    h.run_steps(3);
    h.state_mut().set_selection(&[disc]);
    h.run_steps(3);
    h.state_mut().teach_next();
    h.run_steps(3);
    assert!(h.state().teach.acting());
    h.state_mut().teach_next();
    play(&mut h, 4000);
    assert!(h.state().ed.names.iter().any(|n| n == "disc (2)"));
}

fn run_workflow(find: &str) -> Harness<'static, Studio> {
    let mut h = harness();
    h.state_mut().set_document(Document::empty());
    h.run_steps(3);
    let v = crate::guide::window_guide(&json!({"topic":"workflows","find":find}), Some(h.state())).unwrap();
    let lesson = &v["workflows"][0];
    assert!(lesson["steps"].is_array(), "{v}");
    teach(&mut h, json!({"title":lesson["workflow"],"steps":lesson["steps"]}));
    play(&mut h, 13000);
    assert!(h.state().teach.finished(), "{find} {:?}", h.state().teach.failure());
    h
}

#[test]
fn lesson_guided_satin_workflow() {
    let mut h = run_workflow("virtual divisions");
    let s = h.state_mut();
    assert_eq!(s.ed.doc.shapes.len(), 1);
    let g = s.ed.doc.shapes[0].satin_guides.as_ref().expect("guides on the band");
    assert_eq!((g.angle_lines.len(), g.slice_lines.len()), (2, 1));
    assert!(s.ed.design.stitch_count() > 0);
    assert!(
        !s.ed
            .design
            .notes
            .iter()
            .any(|(_, note)| note.starts_with(zigzag::checks::SAID_SATIN_GUIDES))
    );
    assert!(g.rails().is_ok(), "{:?}", g.rails());
    let ctx = s.teach.ctx.clone().unwrap();
    let screen = s.teach_screen(&ctx, &json!({}));
    assert_eq!(screen["satin_guides"]["directions"], 2);
    assert!(screen["tool_options"].to_string().contains("Virtual Divisions"));
    let slope = |s: &Studio| {
        let g = s.ed.doc.shapes[0].satin_guides.as_ref().unwrap();
        let [a, b] = g.line(&g.slice_lines[0]).unwrap();
        (a.y - b.y).abs()
    };
    assert!((slope(s) - 10.0).abs() < 0.5);
    s.teach_back();
    assert!(slope(s) < 0.5);
}

#[test]
fn lesson_compound_patch_workflow() {
    let h = run_workflow("compound patch");
    let shapes = &h.state().ed.doc.shapes;
    assert_eq!(shapes.len(), 2);
    assert!(shapes.iter().any(|s| s.outline));
    assert!(shapes.iter().any(|s| s.params.angle == Some(30.0)));
}

#[test]
fn lesson_two_color_workflow() {
    let h = run_workflow("curved inlay");
    let shapes = &h.state().ed.doc.shapes;
    assert_eq!(shapes.len(), 2);
    assert_ne!(shapes[0].color, shapes[1].color);
}

#[test]
fn lesson_practice_keeps_the_design_from_step_one() {
    let mut h = harness();
    let key = lesson_key(&h.state().ed.doc);
    let mut lesson = sun_lesson();
    lesson["practice"] = json!(true);
    teach(&mut h, lesson);
    assert!(h.state().teach.beside());
    play(&mut h, 5000);
    assert!(h.state().teach.finished());
    h.state_mut().teach_end();
    assert_eq!(key, lesson_key(&h.state().ed.doc));
}

#[test]
fn practice_rejects_file_actions_before_playback() {
    let mut h = harness();
    let why = h
        .state_mut()
        .tool_teach(&json!({
            "practice":true,
            "steps":[{"say":"Save the design.", "do":[{"menu":"File > Save"}]}]
        }))
        .unwrap_err();
    assert!(why.contains("Practice"), "{why}");
    assert!(!h.state().teach.is_open());
}

#[test]
fn lesson_curved_lettering_workflow() {
    let h = run_workflow("curved lettering");
    let s = h.state();
    assert_eq!(s.ed.doc.shapes.len(), 2);
    assert_eq!(s.ed.doc.shapes[0].params.kind, Some(zigzag::params::Kind::Skip));
    let text = s.ed.doc.lettering(1).expect("editable lettering");
    assert_eq!(text.text, "CAMP");
    assert!(text.path.is_some());
    assert!(s.ed.design.stitch_count() > 0);
}

/// A lesson opened from its card plays with the view it was kept with, and
/// the person's own view and tool are back when it's over.
#[test]
fn a_kept_lesson_gives_back_the_view_controls_and_tool() {
    let mut h = harness();
    let first = h.state().ed.doc.clone();
    h.state_mut().prefs.smart_guides = true;
    h.state_mut().prefs.show_jumps = true;
    h.state_mut().ws.view_tools.grid = false;
    let id = carded_lesson(&mut h);
    h.state_mut().teach_end_back();
    h.run_steps(2);
    let done = h.state().ed.doc.clone();
    // Opened where it began, and at its end and then replayed; let go of
    // at its end, and for another opening of it.
    for (doc, at_end) in [(first, false), (done, true)] {
        let s = h.state_mut();
        s.set_document(doc);
        s.set_tool(Tool::Hand);
        s.prefs.smart_guides = false;
        s.prefs.show_jumps = false;
        s.ws.view_tools.grid = true;
        h.run_steps(2);
        let own = h.state().lesson_controls();
        assert!(h.state_mut().teach_reopen(&id, true));
        assert_eq!(h.state().teach.finished(), at_end);
        if at_end {
            h.state_mut().teach_replay();
        }
        assert_ne!(h.state().lesson_controls(), own, "played as it was kept");
        // (Changed by hand meanwhile: that's theirs, and stays.)
        h.state_mut().ws.view_tools.points = true;
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        h.state_mut().teach_end_back();
        h.run_steps(2);
        let s = h.state_mut();
        assert!(!s.prefs.smart_guides && !s.prefs.show_jumps && s.ws.view_tools.grid);
        assert!(s.ws.view_tools.points);
        assert_eq!(s.ws.tool, Tool::Hand);
        s.ws.view_tools.points = false;
    }
}

#[test]
fn reference_drawing_keeps_every_layer_and_exact_curve_in_playback() {
    // The highlights are each just over 1 mm² on a much larger fill.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="800">
        <rect width="800" height="800" fill="white"/>
        <circle cx="400" cy="400" r="348" fill="#6e3820"/>
        <path d="M400 330 C500 330 530 580 505 627 Q400 740 295 627 C270 580 300 330 400 330Z" fill="#ffd888"/>
        <circle cx="255" cy="311" r="32" fill="#161619"/>
        <circle cx="545" cy="311" r="32" fill="#161619"/>
        <circle cx="255" cy="300" r="7" fill="white"/>
        <circle cx="545" cy="300" r="7" fill="white"/>
    </svg>"##;
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut pix = resvg::tiny_skia::Pixmap::new(800, 800).unwrap();
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pix.as_mut());
    let path = std::env::temp_dir().join(format!("zigzag-face-{}.png", crate::history::new_id()));
    pix.save_png(&path).unwrap();
    let mut h = harness();
    h.state_mut().egui_ctx = Some(h.ctx.clone());
    h.state_mut().set_document(Document::empty());
    h.run_steps(3);
    let r = h
        .state_mut()
        .run_tool("reference_shapes", &json!({"path":path,"colors":4}));
    let crate::mcp::Content::Text(text) = &r.content[0] else {
        panic!()
    };
    let v: Value = serde_json::from_str(text).unwrap();
    let plan = &v["reference_drawing"];
    assert_eq!(plan["captions_needed"], 7, "{v}");
    let mut args = json!({"reference_drawing":{"id":plan["id"],"captions":[]}});
    assert!(h.state_mut().run_tool("teach", &args).is_error);
    assert!(!h.state().teach.is_open());
    args["reference_drawing"]["captions"] = json!(["Import", "Head", "Muzzle", "Eye", "Eye", "Light", "Light"]);
    let lesson = h.state().expand_drawing(&args).unwrap().unwrap();
    let steps = lesson["steps"].as_array().unwrap();
    let curve = v["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["draw"] == "path")
        .unwrap();
    let step = steps.iter().find(|s| s["_drawing_part"] == curve["n"]).unwrap();
    let clicks: Vec<_> = step["do"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["click"]["mm"].is_array())
        .collect();
    let points = curve["points_mm"].as_array().unwrap();
    assert_eq!(clicks.len(), points.len() + 1);
    assert_eq!(clicks.last().unwrap()["click"]["mm"], clicks[0]["click"]["mm"]);
    for (i, p) in points.iter().enumerate() {
        let mm = clicks[i]["click"]["mm"].as_array().unwrap();
        for j in 0..2 {
            assert!((mm[j].as_f64().unwrap() - p[j].as_f64().unwrap()).abs() <= 0.051);
        }
        assert_eq!(
            flag(clicks[i], "alt"),
            curve["corner_points"]
                .as_array()
                .is_some_and(|c| c.contains(&json!(i + 1)))
        );
    }
    h.state_mut().prefs.teach_speed = 2.0;
    teach(&mut h, args.clone());
    play(&mut h, 50000);
    let s = h.state();
    assert!(s.teach.finished(), "{:?}", s.teach.failure());
    assert_eq!(s.ed.doc.shapes.len(), 6);
    let mut drawn = s.drawn();
    assert!(s.drawing_note(steps.iter(), &drawn).is_none());
    drawn.pop();
    assert!(s.drawing_note(steps.iter(), &drawn).unwrap().contains("6"));
    h.state_mut().teach_end();
    // Replaying a broken set of actions must stop instead of calling
    // the shortened path complete and drawing the next layer on top.
    let mut broken = step.clone();
    let actions = broken["do"].as_array_mut().unwrap();
    let j = actions.iter().position(|a| a["click"]["mm"].is_array()).unwrap();
    actions.remove(j + 1);
    h.state_mut().set_document(Document::empty());
    h.run_steps(3);
    teach(&mut h, json!({"steps":[broken]}));
    play(&mut h, 10000);
    assert!(
        h.state()
            .teach
            .failure()
            .is_some_and(|why| why.contains("Reference part")),
        "{:?}",
        h.state().teach.failure()
    );
    h.state_mut().teach_end();
    h.state_mut().new_tab();
    assert!(h.state().expand_drawing(&args).is_err());
    let _ = std::fs::remove_file(path);
}

/// A picture of `svg`, 800 px square, read as the plan of a drawing.
fn picture_plan(h: &mut Harness<'static, Studio>, svg: &str, most: u32) -> (std::path::PathBuf, Value) {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut pix = resvg::tiny_skia::Pixmap::new(800, 800).unwrap();
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pix.as_mut());
    let path = std::env::temp_dir().join(format!("zigzag-plan-{}.png", crate::history::new_id()));
    pix.save_png(&path).unwrap();
    h.state_mut().egui_ctx = Some(h.ctx.clone());
    h.state_mut().set_document(Document::empty());
    h.run_steps(3);
    let r = h.state_mut().run_tool("reference_shapes", &json!({"path":path,"colors":3,"most":most}));
    assert!(!r.is_error, "{}", said(&r));
    (path, serde_json::from_str::<Value>(&said(&r)).unwrap()["reference_drawing"].clone())
}

/// An edge with more tips than one step can click (a bear's fur): it was
/// given 24 points, which missed whole ends of it, and the part could never
/// be drawn as it was checked to be. And the picture is given in parts: the
/// first few are shown while the rest are still to be captioned.
#[test]
fn a_furry_picture_is_drawn_whole_and_in_parts() {
    let tips: Vec<String> = (0..44)
        .map(|k| {
            let (a, r) = (k as f64 / 44.0 * std::f64::consts::TAU, if k % 2 == 0 { 360.0 } else { 285.0 });
            format!("{:.1},{:.1}", 400.0 + r * a.cos(), 400.0 + r * a.sin())
        })
        .collect();
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="800"><rect width="800" height="800" fill="white"/>
        <polygon points="{}" fill="#6e3820"/><circle cx="300" cy="350" r="45" fill="#161619"/><circle cx="500" cy="350" r="45" fill="#161619"/>
        <path d="M300 520 Q400 600 500 520 Q400 680 300 520Z" fill="#161619"/></svg>"##,
        tips.join(" ")
    );
    let mut h = harness();
    let (path, plan) = picture_plan(&mut h, &svg, 24);
    let n = plan["captions_needed"].as_u64().unwrap() as usize;
    assert_eq!(n, 5, "{plan}");
    // (At the fastest a lesson plays: every click still lands.)
    h.state_mut().prefs.teach_speed = SPEEDS[SPEEDS.len() - 1];
    let give = |h: &mut Harness<'static, Studio>, captions: &[&str]| {
        h.state_mut().run_tool("teach", &json!({"reference_drawing":{"id":plan["id"],"captions":captions}}))
    };
    // A draft is of all of it, and there are only so many captions.
    let r = h.state_mut().run_tool("teach", &json!({"draft":true,"reference_drawing":{"id":plan["id"],"captions":["Picture","Fur"]}}));
    assert!(r.is_error && !h.state().teach.is_open());
    assert!(give(&mut h, &["a", "b", "c", "d", "e", "f"]).is_error);
    // All of it can be tried before the first parts are shown.
    let first = json!({"reference_drawing":{"id":plan["id"],"captions":["Picture","Fur"]}});
    let first = h.state().expand_drawing(&first).unwrap().unwrap();
    let whole = h.state().whole_drawing(&first).expect("more than was given");
    assert!(whole.len() > first["steps"].as_array().unwrap().len() && flag(&first, "more"));
    let r = give(&mut h, &["Picture", "Fur"]);
    assert!(!r.is_error, "{}", said(&r));
    let all: String = r.content.iter().filter_map(|c| match c { crate::mcp::Content::Text(t) => Some(t.as_str()), _ => None }).collect();
    assert!(all.contains("Left of the picture: part 2"), "{all}");
    let has = |h: &Harness<'static, Studio>| h.state().teach.open.as_ref().unwrap().lesson.steps.len();
    let begun = has(&h);
    assert!(begun > 2, "the fur takes more than one step");
    h.run_steps(20);
    // The next ones join while those are drawn; the last few once they are.
    assert!(!give(&mut h, &["An eye"]).is_error);
    assert_eq!(has(&h), begun + 1);
    play(&mut h, 60000);
    assert_eq!(h.state().teach.failure(), None);
    assert!(!give(&mut h, &["The other eye", "The mouth"]).is_error);
    play(&mut h, 60000);
    let s = h.state();
    assert_eq!(s.teach.failure(), None);
    assert!(s.teach.finished());
    assert_eq!((s.image_placements().len(), s.ed.doc.shapes.len()), (1, 4), "each once");
    let fur = s.ed.doc.edit_path(0).unwrap();
    assert!(fur[0].closed && fur[0].anchors.len() > 24, "{}", fur[0].anchors.len());
    let _ = std::fs::remove_file(path);
}

/// A picture with more details than a lesson has steps for is done without
/// the smallest, and a lesson is done at so many steps.
#[test]
fn a_busy_picture_and_a_long_lesson_have_an_end() {
    let dots: String = (0..36).map(|k| format!(r##"<path d="M{x} {y} l34 -{r} l14 {r} l-30 {r} Z" fill="#161619"/>"##, x = 110 + (k % 6) * 100, y = 140 + (k / 6) * 100, r = 18 + k / 2)).collect();
    let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="800"><rect width="800" height="800" fill="white"/><rect x="40" y="40" width="720" height="720" fill="#ffd888"/>{dots}</svg>"##);
    let mut h = harness();
    let (path, plan) = picture_plan(&mut h, &svg, 40);
    let s = h.state();
    let steps = s.teach.drawing.as_ref().unwrap().steps_len();
    assert!(steps <= 45, "{steps}");
    assert_eq!(plan["parts"][0]["n"], 1, "the largest is kept");
    let _ = std::fs::remove_file(path);
    // 50 steps, in as many calls as it takes.
    let mut h = harness();
    let steps = |n: usize| -> Vec<Value> { (0..n).map(|k| json!({"say":format!("Step {k}."),"do":[{"tool":if k % 2 == 0 {"Hand"} else {"Select"}}]})).collect() };
    for n in [30, 15] {
        let r = h.state_mut().run_tool("teach", &json!({"more":true,"steps":steps(n)}));
        assert!(!r.is_error, "{}", said(&r));
    }
    assert!(h.state_mut().run_tool("teach", &json!({"more":true,"steps":steps(6)})).is_error);
    assert!(!h.state_mut().run_tool("teach", &json!({"more":true,"steps":steps(5)})).is_error);
    let r = h.state_mut().run_tool("teach", &json!({"steps":steps(1)}));
    assert!(r.is_error && said(&r).contains("The lesson is done"), "{}", said(&r));
    assert!(h.state().teach.open.as_ref().unwrap().more.is_none(), "nothing more is waited for");
}

/// The whole of a picture is tried out of sight, by the app itself, before
/// the first parts of it are shown: none are if a later one can't be drawn.
/// `cargo build --features gui`, then run with `--ignored`.
#[test]
#[ignore = "runs the built app"]
fn a_picture_is_tried_whole_before_any_of_it_is_shown() {
    use std::time::{Duration, Instant};
    let app = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/zigzag-studio");
    assert!(app.is_file(), "build the app first: {}", app.display());
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="800"><rect width="800" height="800" fill="white"/>
        <path d="M400 60 L740 400 L600 740 L200 740 L60 400 Z" fill="#6e3820"/><circle cx="300" cy="350" r="45" fill="#161619"/>
        <path d="M300 520 Q400 600 500 520 Q400 680 300 520Z" fill="#161619"/></svg>"##;
    for spoiled in [false, true] {
        let mut h = harness();
        let (path, plan) = picture_plan(&mut h, svg, 24);
        h.state_mut().teach.rehearse_with = Some(app.clone());
        if spoiled {
            h.state_mut().teach.drawing.as_mut().unwrap().spoil();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "teach".into(),
            args: json!({"reference_drawing":{"id":plan["id"],"captions":["Picture","The base"]}}),
            reply: tx,
            deadline: Instant::now() + Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        assert!(h.state_mut().rehearse_start(call, Instant::now()).is_ok());
        assert!(!h.state().teach.is_open(), "nothing shown yet");
        let began = Instant::now();
        while h.state().teach.rehearsal.is_some() {
            assert!(began.elapsed() < Duration::from_secs(40));
            h.step();
            let ctx = h.ctx.clone();
            h.state_mut().rehearse_poll(&ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
        let r = rx.try_recv().unwrap();
        let told: String = r.content.iter().filter_map(|c| match c { crate::mcp::Content::Text(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(r.is_error, spoiled, "{told}");
        assert_eq!(h.state().teach.is_open(), !spoiled);
        if spoiled {
            assert!(told.contains("none of it has been shown") && h.state().ed.doc.shapes.is_empty(), "{told}");
        } else {
            assert!(told.contains("Left of the picture") && told.contains("the whole drawing as its parts will leave it"), "{told}");
            assert!(r.content.iter().any(|c| matches!(c, crate::mcp::Content::Image(_))));
            play(&mut h, 20000);
            assert_eq!((h.state().teach.failure(), h.state().ed.doc.shapes.len()), (None, 1));
        }
        h.state_mut().teach_end();
        let _ = std::fs::remove_file(path);
    }
}

/// End on the lesson's bar ends the turn that was giving it: its agent
/// went on reading and planning for minutes after. A lesson that's been
/// shown to its end leaves the agent to say its closing line.
#[test]
fn ending_a_lesson_ends_its_agents_turn() {
    for (more, stops) in [(true, true), (false, false)] {
        let mut h = harness();
        h.state_mut().agent.role = crate::agent::Role::Teacher;
        h.state_mut().agent.start_fake_run();
        let mut lesson = sun_lesson();
        lesson["more"] = json!(more);
        teach(&mut h, lesson);
        h.state_mut().teach.open.as_mut().unwrap().from_panel = true;
        play(&mut h, 4000);
        assert!(h.state().teach.finished() && h.state().agent.running());
        h.get_by_label("End the lesson").click();
        h.run_steps(3);
        let s = h.state();
        assert!(!s.teach.is_open());
        assert_eq!(s.agent.running(), !stops, "more to come: {more}");
        let said = s.agent.log.iter().any(|e| matches!(e, crate::agent::Entry::Info(t) if t == "Lesson ended."));
        assert_eq!(said, stops);
        h.state_mut().agent.stop();
    }
    // In the middle of a step, with nothing more said to follow: stopped.
    let mut h = harness();
    h.state_mut().agent.start_fake_run();
    teach(&mut h, sun_lesson());
    h.state_mut().teach.open.as_mut().unwrap().from_panel = true;
    h.run_steps(10);
    h.state_mut().teach_end_back();
    assert!(!h.state().agent.running() && !h.state().teach.ended);
}
