use super::*;
use egui_kittest::Harness;

fn opened(path: &str) -> Harness<'static, Studio> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    let mut h = Harness::builder()
        .with_size(Vec2::new(1400.0, 900.0))
        .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
    h.run_steps(3);
    h
}

/// Step until the reading has come back.
fn wait(h: &mut Harness<'static, Studio>) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while h.state().convert.job.is_some() {
        assert!(std::time::Instant::now() < until, "the reading never came");
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.run_steps(1);
    }
}

fn made_editable(path: &str) -> Harness<'static, Studio> {
    let mut h = opened(path);
    h.state_mut().convert.want = true;
    wait(&mut h);
    h.run_steps(3);
    h.state_mut().plan_now();
    h.run_steps(1);
    assert_eq!(h.state().convert.stage, Stage::Review);
    h
}

const LEMON: &str = "examples/conversion/lemon_patch.pes";

// Parallel tests opening the same kind of fixture must not overwrite or
// remove one another's files while the reader is starting up.
fn fixture_path(name: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("zigzag-{name}-{}-{n}.pes", std::process::id()))
}

#[test]
fn a_stitch_file_is_offered_and_its_reading_replaces_its_stitches() {
    let mut h = opened(LEMON);
    assert_eq!(h.state().convert.stage, Stage::Offer);
    let before = h.state().ed.doc.to_svg().unwrap();
    // Nothing changes until it's asked for.
    wait(&mut h);
    h.run_steps(2);
    assert_eq!(h.state().convert.stage, Stage::Offer);
    assert_eq!(h.state().ed.doc.to_svg().unwrap(), before);
    let name = h.state().ed.doc.name.clone();
    let there = |s: &Studio| zigzag::svg::shapes_bounds(&s.ed.doc.shapes);
    let was = there(h.state());
    h.state_mut().convert.want = true;
    h.run_steps(3);
    let s = h.state_mut();
    assert_eq!(s.convert.stage, Stage::Review);
    assert_eq!(s.ed.doc.name, name);
    assert!(!s.ed.doc.settings.remove_overlaps, "stitches under others would go");
    let now = there(s);
    assert!(was.center().dist(now.center()) < 5.0, "it moved on the hoop: {was:?} {now:?}");
    assert!(s.ed.doc.path.is_none());
    let editable = s.ed.doc.shapes.iter().filter(|x| x.params.kind != Some(Kind::Manual)).count();
    assert!(editable >= 4, "{:?}", s.ed.names);
    // One step back is the file's stitches, with a way to try again.
    assert!(s.apply_history(crate::app::History::Undo));
    h.run_steps(2);
    let s = h.state();
    assert!(s.stitches_only());
    assert_eq!(s.convert.stage, Stage::Idle);
    assert!(s.convert.dismissed);
}

#[test]
fn a_fine_files_design_keeps_to_its_shortest_stitch() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="20mm" viewBox="0 0 300 200" data-zigzag="minst=0.2">
        <rect id="a_fill_s=0.2_a=0" x="20" y="20" width="200" height="140" fill="#333366"/></svg>"##;
    let plan = Document::from_svg(svg, "fine", None).unwrap().plan();
    let path = std::env::temp_dir().join(format!("zigzag-fine-{}.pes", std::process::id()));
    std::fs::write(&path, zigzag::formats::write_format(&plan, "pes").unwrap()).unwrap();
    let h = made_editable(path.to_str().unwrap());
    let _ = std::fs::remove_file(&path);
    assert_eq!(h.state().ed.doc.settings.min_stitch_mm, 0.2);
    // One with rows no closer than usual takes the usual one.
    let path = leaning();
    let h = made_editable(path.to_str().unwrap());
    let _ = std::fs::remove_file(&path);
    assert_eq!(h.state().ed.doc.settings.min_stitch_mm, document::DEFAULT_MIN_STITCH_MM);
}

/// A stitch file with a tangle in it, stitches every which way: no fill
/// or satin sews like that.
fn tangled() -> std::path::PathBuf {
    let d: String = (0..400).map(|i| format!("L{} {}", i * 37 % 101, i * 61 % 97)).collect();
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="10mm" viewBox="0 0 300 100">
        <path id="a_manual" fill="none" stroke="#922323" d="M0 0{d}"/>
        <rect id="b_fill" x="150" width="120" height="100" fill="#333366"/></svg>"##
    );
    let plan = Document::from_svg(&svg, "tangled", None).unwrap().plan();
    let path = fixture_path("tangled");
    std::fs::write(&path, zigzag::formats::write_format(&plan, "pes").unwrap()).unwrap();
    path
}

#[test]
fn a_part_is_read_another_way_and_undo_goes_back_a_reading() {
    let path = tangled();
    let mut h = made_editable(path.to_str().unwrap());
    let _ = std::fs::remove_file(path);
    let s = h.state_mut();
    assert_eq!(s.convert.flags.len(), 1, "{:?}", s.ed.names);
    let n = s.ed.doc.shapes.len();
    let (first, at) = s.flag_now(0).unwrap();
    assert_eq!(first, How::Guess);
    let others: Vec<How> = s.readings_of(0).into_iter().map(|r| r.0).filter(|h| *h != How::Guess).collect();
    assert!(others.len() >= 2, "{others:?}");
    for &other in &others {
        s.convert_pick(0, other);
        let (how, now) = s.flag_now(0).unwrap();
        assert_eq!(how, other);
        assert_eq!(now[0], at[0], "it left its place in the sewing order");
        assert_eq!(s.ed.doc.shapes.len(), n - at.len() + now.len());
        assert!(!s.flag_unsure(0));
        assert!(s.apply_history(crate::app::History::Undo));
        assert_eq!(s.flag_now(0).unwrap(), (How::Guess, at.clone()));
        assert!(s.flag_unsure(0));
    }
}

#[test]
fn each_tab_has_its_own_review() {
    let mut h = made_editable(LEMON);
    let s = h.state_mut();
    s.new_tab();
    assert_eq!(s.convert.stage, Stage::Idle);
    h.run_steps(2);
    assert_eq!(h.state().convert.stage, Stage::Idle);
    h.state_mut().switch_tab(0);
    assert_eq!(h.state().convert.stage, Stage::Review);
}

#[test]
fn a_design_of_ones_own_is_never_offered() {
    let h = opened("examples/mosaic.svg");
    assert_eq!(h.state().convert.stage, Stage::Idle);
}

#[test]
fn differences_and_side_by_side_draw_and_done_ends_it() {
    let mut h = made_editable(LEMON);
    let before = h.state().ws.view;
    for c in [Compare::Side, Compare::Diff, Compare::Editable] {
        h.state_mut().convert_compare(c);
        h.run_steps(2);
    }
    let view = h.state().ws.view;
    assert!((view.scale - before.scale).abs() < 1e-3, "side by side keeps its own view");
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Done").click();
    h.run_steps(3);
    let s = h.state();
    assert_eq!(s.convert.stage, Stage::Idle);
    assert!(!s.stitches_only() && s.ed.modified);
}

/// The lemon under review, with an agent to ask.
fn with_an_agent() -> Harness<'static, Studio> {
    let mut h = made_editable(LEMON);
    let s = h.state_mut();
    s.mcp = Some(crate::mcp::start(0, crate::tools::tool_specs(), String::new(), || {}).unwrap());
    s.agent.kind = crate::agent::AgentKind::Claude;
    s.agent.found = [Some(Some("claude".into())), Some(None), Some(None)];
    if s.agent_showing() {
        s.toggle_agent();
    }
    h.run_steps(2);
    h
}

#[cfg(unix)]
#[test]
fn the_agent_works_on_the_canvas_until_its_done_or_stopped() {
    use egui_kittest::kittest::Queryable;
    let mut h = with_an_agent();
    assert!(!h.state().agent_showing());
    h.get_by_label("Ask Claude Code");
    // At work: what differs shows, and it can be stopped, not let go of.
    let start = |h: &mut Harness<'static, Studio>| {
        let s = h.state_mut();
        s.agent.start_fake_run();
        s.convert_asked();
        h.run_steps(3);
        assert_eq!(h.state().convert.compare, Compare::Agent);
        assert!(h.query_by_label("Done").is_none());
        assert!(!h.state().agent_showing(), "its panel is over the design");
        let alike = h.state_mut().convert_diff().unwrap().alike;
        assert!((80..100).contains(&alike), "{alike}");
        h.get_by_label(&format!("{alike}% match"));
    };
    start(&mut h);
    // Looking another way doesn't stop it, and its button comes back to it.
    h.get_by_label("Editable").click();
    h.run_steps(3);
    assert_eq!(h.state().convert.compare, Compare::Editable);
    assert!(h.state().agent.running() && h.state().convert.asked);
    h.get_by_label("Ask Claude Code").click();
    h.run_steps(3);
    assert_eq!(h.state().convert.compare, Compare::Agent);
    h.get_by_label("Stop").click();
    h.run_steps(3);
    let s = h.state();
    assert!(!s.agent.running() && !s.convert.asked);
    assert_eq!((s.convert.stage, s.convert.compare), (Stage::Review, Compare::Diff));
    assert!(!s.agent_showing());
    h.get_by_label("Done");
    // Its panel opens for a question, or when it couldn't go on; not for
    // what it said, or a note about the Issues list after that.
    use crate::agent::Entry;
    let question = || Entry::Choices { title: "Cuts".into(), question: "Fewer?".into(), choices: Vec::new(), applied: None };
    for (said, opens) in [
        (vec![Entry::Done("All 9 parts match.".into())], false),
        (vec![Entry::Done("All 9 parts match.".into()), Entry::Error("A new issue".into())], false),
        (vec![Entry::Error("Not signed in".into())], true),
        (vec![question(), Entry::Done("Your call.".into())], true),
    ] {
        start(&mut h);
        let s = h.state_mut();
        s.agent.stop();
        s.agent.log = vec![Entry::You("Bring it to parity".into())];
        s.agent.log.extend(said);
        h.run_steps(3);
        let s = h.state_mut();
        assert!(!s.convert.asked);
        assert_eq!(s.convert.compare, Compare::Diff);
        assert_eq!(s.agent_showing(), opens, "{:?}", s.agent.log);
        if opens {
            s.toggle_agent();
            h.run_steps(2);
        }
    }
}

#[test]
fn the_part_an_agent_looks_at_is_the_one_its_on() {
    use serde_json::json;
    let mut h = made_editable(LEMON);
    let s = h.state_mut();
    let all = told(&s.run_mcp_call("compare_original", &json!({})));
    assert!(s.agent.work.active().is_empty(), "a look at them all is at none of them");
    let part = &all["parts"][1];
    told(&s.run_mcp_call("compare_original", &json!({ "part": part["part"], "picture": false })));
    let names: Vec<&str> = part["objects"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    let on = s.indices_of(&s.agent.work.active());
    assert_eq!(on.iter().map(|&i| s.ed.names[i].as_str()).collect::<Vec<_>>(), names);
}

#[test]
fn asked_before_the_stitches_are_in_it_goes_when_they_are() {
    let mut h = with_an_agent();
    let ctx = h.ctx.clone();
    let s = h.state_mut();
    s.agent.prompt = "half a thought".into();
    s.ed.planner.pending = true;
    s.convert_ask(&ctx);
    assert!(s.agent.held.is_some() && s.convert.asked);
    assert!(s.agent.prompt.contains("parity"), "the message went missing");
    assert_eq!(s.agent.set_aside.as_deref(), Some("half a thought"));
}

fn told(r: &crate::mcp::ToolResult) -> serde_json::Value {
    use crate::mcp::Content;
    let said = r.content.iter().find_map(|c| if let Content::Text(t) = c { Some(t.as_str()) } else { None }).unwrap_or("");
    assert!(!r.is_error, "{said}");
    serde_json::from_str(said).unwrap()
}

/// Satins that lean, a fill and a line, as a machine file.
fn leaning() -> std::path::PathBuf {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 600 300">
        <path id="lean_satin_rails=1+2" fill="none" stroke="#922323" stroke-width="2"
            d="M20 40L240 40M50 80L270 80M20 40L50 80M130 40L160 80M240 40L270 80"/>
        <rect id="b_fill" x="300" y="100" width="200" height="150" fill="#333366"/></svg>"##;
    let plan = Document::from_svg(svg, "leaning", None).unwrap().plan();
    let path = fixture_path("leaning");
    std::fs::write(&path, zigzag::formats::write_format(&plan, "pes").unwrap()).unwrap();
    path
}

#[test]
fn an_agent_goes_over_what_was_read() {
    use crate::mcp::Content;
    use serde_json::json;
    let path = leaning();
    let mut s = Studio::with_file(Some(path.clone()), None);
    // Nothing to compare before it's made editable.
    assert!(s.run_tool("compare_original", &json!({})).is_error);
    let was = s.ed.doc.to_svg().unwrap();
    let undo = s.ed.undo.len();
    let all = told(&s.run_tool("make_editable", &json!({})));
    assert_eq!(s.ed.undo.len(), undo + 1, "one step to undo");
    let parts = all["parts"].as_array().unwrap().clone();
    let satin = parts.iter().find(|p| p["original"]["sewn_as"] == "satin").unwrap_or_else(|| panic!("no satin: {all}"));
    let fill = parts.iter().find(|p| p["original"]["sewn_as"] == "fill").expect("the fill");
    assert_eq!(satin["now"]["sewn_as"], "satin", "{satin}");
    assert!(satin["different_pct"].as_f64().unwrap() < 20.0 && satin["breaks_apart"] == 0, "{satin}");
    assert!(satin["turned_pct"].as_f64().unwrap() <= 5.0, "{satin}");
    assert_eq!(fill["now"]["sewn_as"], "fill", "{fill}");
    // One of them, close up: two pictures, and the lines its stitches lie along.
    let r = s.run_tool("compare_original", &json!({ "part": satin["part"] }));
    assert_eq!(r.content.iter().filter(|c| matches!(c, Content::Image(_))).count(), 2);
    let one = told(&r);
    let columns = one["original"]["columns"].as_array().unwrap();
    assert_eq!(columns.len(), 1, "{one}");
    // (0.4 mm along its edges: less, square to stitches that lean.)
    assert!((columns[0]["spacing_mm"].as_f64().unwrap() - 0.32).abs() < 0.03, "{one}");
    let stitches = |p: &str| one[p]["stitches"].as_f64().unwrap();
    assert!((stitches("now") / stitches("original") - 1.0).abs() < 0.1, "{one}");
    // Read as its outline, those lines lay it as the file does.
    let n = one["part"].clone();
    let read = |s: &mut Studio, how: &str| told(&s.run_tool("set_part", &json!({ "part": n, "read_as": how })));
    let o = read(&mut s, "satin");
    let shape = o["objects"][0].clone();
    ok_set(&mut s, &json!({ "object": shape, "satin_directions_mm": columns[0]["directions_mm"] }));
    let o = told(&s.run_tool("compare_original", &json!({ "object": shape })));
    assert!(o["turned_pct"].as_f64().unwrap() < 10.0, "{o}");
    // Every way of reading it, and undone a step at a time.
    let steps = s.ed.undo.len();
    for (how, sewn) in [("fill", "fill"), ("columns", "satin"), ("original", "satin"), ("zigzag", "satin")] {
        let o = read(&mut s, how);
        assert_eq!(o["now"]["sewn_as"], sewn, "{how}: {o}");
        if how != "fill" {
            assert!(o["different_pct"].as_f64().unwrap() < 20.0, "{how}: {o}");
        }
    }
    assert_eq!(s.ed.undo.len(), steps + 4);
    ok_undo(&mut s, 4);
    let o = told(&s.run_tool("compare_original", &json!({ "part": n })));
    assert_eq!(o["objects"][0], shape, "the part is what it was: {o}");
    // Wrong asks change nothing.
    let now = s.ed.doc.to_svg().unwrap();
    for (tool, args) in [
        ("set_part", json!({ "part": 99, "read_as": "fill" })),
        ("set_part", json!({ "part": n, "read_as": "wool" })),
        ("set_part", json!({ "part": n })),
        ("set_part", json!({ "read_as": "fill" })),
        ("compare_original", json!({ "part": 0 })),
        ("make_editable", json!({})),
    ] {
        assert!(s.run_tool(tool, &args).is_error, "{tool} {args}");
    }
    assert_eq!(s.ed.doc.to_svg().unwrap(), now);
    // And all of it, back to the file's stitches.
    while s.apply_history(crate::app::History::Undo) {}
    assert_eq!(s.ed.doc.to_svg().unwrap(), was);
    assert!(s.run_tool("compare_original", &json!({})).is_error);
    let _ = std::fs::remove_file(path);
}

fn ok_set(s: &mut Studio, args: &serde_json::Value) {
    told(&s.run_tool("set_object", args));
}

fn ok_undo(s: &mut Studio, steps: usize) {
    for _ in 0..steps {
        assert!(s.apply_history(crate::app::History::Undo));
    }
}

#[test]
fn a_queued_conversion_waits_without_blocking_the_window() {
    let mut s = Studio::with_file(Some(LEMON.into()), None);
    let ctx = egui::Context::default();
    let (tx, rx) = mpsc::channel();
    s.convert.job = Some(rx);
    assert_eq!(s.reading_for_tool(&ctx), Ok(true));
    tx.send(Err("could not read".into())).unwrap();
    assert_eq!(s.reading_for_tool(&ctx), Err("could not read".into()));
    assert!(s.convert.job.is_none());
}

#[test]
fn an_undone_reading_never_claims_the_next_object() {
    use serde_json::json;
    let mut s = Studio::with_file(Some(LEMON.into()), None);
    let overview = told(&s.run_tool_caught("make_editable", &json!({})));
    // Comparing one part must agree with the parallel overview even
    // when that part contains more than one object or source run.
    for part in overview["parts"].as_array().unwrap() {
        let single = told(&s.run_tool_caught("compare_original", &json!({"part":part["part"], "picture":false})));
        for key in ["objects", "different_pct", "left_out_pct", "to_check"] {
            assert_eq!(part[key], single[key], "{key}: {part}");
        }
    }
    let restored = told(&s.run_tool_caught("set_part", &json!({"part":8, "read_as":"original"})));
    assert_eq!(restored["objects"].as_array().unwrap().len(), 2);
    assert_eq!(restored["original"]["stitches"], 2700);
    assert_eq!(restored["now"]["stitches"], restored["original"]["stitches"]);
    assert!(restored["left_out_pct"].as_f64().unwrap() < 1.0);
    assert!(!s.run_tool_caught("undo", &json!({})).is_error);
    let svg = "<svg xmlns='http://www.w3.org/2000/svg'><rect id='newobject' width='20' height='20'/></svg>";
    told(&s.run_tool_caught("add_svg", &json!({"svg": svg})));
    let one = told(&s.run_tool_caught("compare_original", &json!({"part":8, "picture":false})));
    assert_eq!(one["objects"].as_array().unwrap().len(), 1);
    told(&s.run_tool_caught("set_part", &json!({"part":8, "read_as":"zigzag"})));
    assert!(s.ed.names.iter().any(|n| n == "newobject"));
}

/// The same where an agent's turn is put back, not undone: the objects it
/// made are gone, and what's added next isn't one of them.
#[test]
fn a_reverted_turns_reading_never_claims_the_next_object() {
    use serde_json::json;
    let mut s = Studio::with_file(Some(LEMON.into()), None);
    told(&s.run_tool_caught("make_editable", &json!({})));
    s.begin_turn("closer".into(), 0);
    told(&s.run_tool_caught("set_part", &json!({"part":8, "read_as":"original"})));
    let id = s.review.turns[0].id;
    s.turn_action(crate::review::TurnAction::Revert(id));
    let svg = "<svg xmlns='http://www.w3.org/2000/svg'><rect id='newobject' width='20' height='20'/><rect id='another' x='30' width='20' height='20'/></svg>";
    told(&s.run_tool_caught("add_svg", &json!({"svg": svg})));
    let before = s.ed.doc.shapes.len();
    let part = s.run_tool_caught("compare_original", &json!({"part":8, "picture":false}));
    assert!(!format!("{part:?}").contains("newobject"), "{part:?}");
    let _ = s.run_tool_caught("set_part", &json!({"part":8, "read_as":"zigzag"}));
    for name in ["newobject", "another"] {
        assert!(s.ed.names.iter().any(|n| n == name), "{name} was taken for part 8, of {before}");
    }
}

#[test]
fn an_agent_marks_a_part_as_right() {
    use serde_json::json;
    let path = tangled();
    let mut s = Studio::with_file(Some(path.clone()), None);
    let all = told(&s.run_tool("make_editable", &json!({})));
    assert_eq!(all["to_check"], 1, "{all}");
    let part = all["parts"].as_array().unwrap().iter().find(|p| p["to_check"] == true).unwrap()["part"].clone();
    let failed = s.run_tool_caught("batch", &json!({"steps":[
        {"tool":"set_part","arguments":{"part":part,"checked":true}},
        {"tool":"set_part","arguments":{"part":99999,"checked":true}}
    ]}));
    assert!(failed.is_error);
    assert_eq!(told(&s.run_tool("compare_original", &json!({})))["to_check"], 1);
    for tool in ["undo", "redo", "undo"] {
        assert!(!s.run_tool_caught(tool, &json!({})).is_error);
        assert_eq!(s.run_tool("compare_original", &json!({})).is_error, tool == "undo");
    }
    told(&s.run_tool_caught("make_editable", &json!({})));
    let o = told(&s.run_tool("set_part", &json!({ "part": part, "checked": true })));
    assert_eq!(o["to_check"], false);
    assert_eq!(told(&s.run_tool("compare_original", &json!({})))["to_check"], 0);
    let _ = std::fs::remove_file(path);
}

/// Everything dark in a picture, read as one word.
fn oliver(p: &Picture) -> Vec<SeenText> {
    let mut b = Bounds::empty();
    for (i, _) in p.gray.iter().enumerate().filter(|(_, g)| **g < 128) {
        b.add(P::new((i % p.width) as f64, (i / p.width) as f64));
    }
    let corners = [b.min, P::new(b.max.x, b.min.y), b.max, P::new(b.min.x, b.max.y)];
    vec![SeenText { guesses: vec!["OLIVER".into()], sure: 1.0, corners }]
}

/// A word in a font that's with ZigZag, as a machine file.
fn worded() -> std::path::PathBuf {
    let mut d = Document::empty();
    let spec = document::TextSpec { text: "OLIVER".into(), font: "Righteous".into(), size_mm: 20.0, ..Default::default() };
    d.add_lettering(&spec, (0.0, 0.0)).unwrap();
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("zigzag-worded-{}-{n}.pes", std::process::id()));
    std::fs::write(&path, zigzag::formats::write_format(&d.plan(), "pes").unwrap()).unwrap();
    path
}

#[test]
fn letters_become_text_and_can_be_shapes_again() {
    use serde_json::json;
    let path = worded();
    let mut s = Studio::with_file(Some(path.clone()), None);
    s.convert.readers.picture = Some(oliver);
    let undo = s.ed.undo.len();
    let all = told(&s.run_tool("make_editable", &json!({})));
    assert_eq!(s.ed.undo.len(), undo + 1, "one step to undo");
    // One line of text, listed once, and always to be checked.
    assert_eq!(all["parts"].as_array().unwrap().len(), 1, "{all}");
    assert_eq!(all["to_check"], 1, "{all}");
    let one = &all["parts"][0];
    assert_eq!((&one["text"]["says"], &one["text"]["font"]), (&json!("OLIVER"), &json!("Righteous")), "{one}");
    assert_eq!(one["text"]["is_text_now"], true);
    assert_eq!(s.ed.doc.shapes.len(), 1);
    assert_eq!(s.ed.doc.lettering(0).unwrap().text, "OLIVER");
    assert_eq!(s.flag_name(0), "OLIVER");
    assert_eq!(s.flag_now(0).unwrap(), (How::Guess, vec![0]));
    let parts = one["text"]["parts"].as_array().unwrap().clone();
    assert!(parts.len() >= 6, "{one}");
    // Its letters as shapes, each a part again.
    let read = |s: &mut Studio, part: &serde_json::Value, how: &str| s.run_tool("set_part", &json!({ "part": part, "read_as": how }));
    assert!(read(&mut s, &parts[1], "satin").is_error, "a letter of text isn't read on its own");
    told(&read(&mut s, &parts[1], "shapes"));
    assert_eq!(s.flag_now(0).unwrap().0, How::Shapes);
    assert!(s.ed.doc.shapes.len() >= 6 && (0..s.ed.doc.shapes.len()).all(|i| !s.ed.doc.is_lettering(i)));
    let all = told(&s.run_tool("compare_original", &json!({})));
    assert_eq!(all["parts"].as_array().unwrap().len(), parts.len(), "{all}");
    // One of them read another way goes with the rest when it's text again.
    told(&read(&mut s, &parts[1], "original"));
    let n = s.ed.doc.shapes.len();
    told(&read(&mut s, &parts[0], "text"));
    assert_eq!(s.ed.doc.shapes.len(), 1);
    assert!(s.ed.doc.is_lettering(0));
    // Undone a step at a time, and by the person's own clicks.
    ok_undo(&mut s, 1);
    assert_eq!((s.ed.doc.shapes.len(), s.flag_now(0).unwrap().0), (n, How::Shapes));
    ok_undo(&mut s, 2);
    assert_eq!(s.flag_now(0).unwrap(), (How::Guess, vec![0]));
    assert!(s.flag_unsure(0));
    let ways: Vec<How> = s.readings_of(0).into_iter().map(|r| r.0).collect();
    assert_eq!(ways, [How::Guess, How::Shapes]);
    s.convert_pick(0, How::Shapes);
    assert!(!s.flag_unsure(0) && s.ed.doc.shapes.len() >= 6);
    s.convert_pick(0, How::Guess);
    assert!(s.ed.doc.is_lettering(0));
    let _ = std::fs::remove_file(path);
}

#[test]
fn text_no_font_matches_is_offered_and_stays_shapes() {
    let path = worded();
    let mut s = Studio::with_file(Some(path.clone()), None);
    s.convert.readers.picture = Some(oliver);
    let mut read = read_file(s.ed.doc.clone(), s.convert.readers()).unwrap();
    read.text[0].sure = false;
    s.convert.read = Some(read);
    s.convert_now();
    assert!(s.ed.doc.shapes.len() >= 6);
    let ways: Vec<How> = s.readings_of(0).into_iter().map(|r| r.0).collect();
    assert_eq!(ways, [How::Text, How::Guess]);
    assert!(s.flag_unsure(0));
    s.convert_pick(0, How::Text);
    assert_eq!(s.flag_now(0).unwrap(), (How::Text, vec![0]));
    assert!(s.ed.doc.is_lettering(0) && !s.flag_unsure(0));
    let _ = std::fs::remove_file(path);
}

fn reads_oliver(readers: Readers) {
    let path = worded();
    let raw = Document::open(&path).unwrap();
    let read = read_file(raw, readers).unwrap();
    let _ = std::fs::remove_file(path);
    assert_eq!(read.text.len(), 1);
    assert_eq!((read.text[0].spec.text.as_str(), read.text[0].sure), ("OLIVER", true));
}

/// StitchLetter, with its model from letters/. (A fork may have taken that
/// folder out.)
#[test]
fn stitchletter_reads_words_in_stitches() {
    let stitches = reader::here().stitches;
    if stitches.is_some() {
        reads_oliver(Readers { stitches, ..Default::default() });
    }
}

/// The Mac's own reader. (Run by hand: a build machine may have none.)
#[test]
#[ignore]
fn this_computer_reads_words_in_pictures() {
    let picture = reader::here().picture;
    assert!(picture.is_some());
    reads_oliver(Readers { picture, ..Default::default() });
}

#[test]
fn the_views_are_icons_named_on_hover() {
    use egui_kittest::kittest::Queryable;
    let mut h = made_editable(LEMON);
    for view in ["Editable", "Side by Side", "Differences"] {
        assert_eq!(h.query_all_by_label(view).count(), 1, "{view} is only on hover");
        h.get_by_label(view).hover();
        h.run_steps(6);
        assert_eq!(h.query_all_by_label(view).count(), 2, "{view}: its button and its tooltip");
        h.get_by_label("Done").hover();
        h.run_steps(6);
    }
}
