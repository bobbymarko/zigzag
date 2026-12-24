//! Teaching mode: the agent shows how a thing is done by hand, by doing
//! it in the window with a pointer of its own (the `teach` tool).
//!
//! A lesson is a list of steps, each a sentence and the actions that carry
//! it out: take a tool, choose a menu command, click or drag something,
//! type. The teacher's pointer (blue, with a glow) glides to each control,
//! the control is outlined as it's pressed, and the press is a real one:
//! the events go in where the mouse's do, so the tool, panel or canvas
//! answers as it would to the person, and the result is theirs to undo. A
//! bar over the canvas plays the lesson through or takes it a step at a
//! time, and goes back a step. An action can carry a tip, a note shown
//! beside the control while it's used.
//!
//! How it finds things is how the studio's own tests do, and a screen
//! reader: by the names the controls give the accessibility tree, read
//! here each frame while a lesson is open ([`Plugin`]). What's on the
//! canvas is found through the view. Nothing in the window is laid out or
//! named for the teacher's sake, so it can't fall behind the window.
//!
//! The model is VectorCraft's Learn panel (a tutorial's numbered steps,
//! each naming the tool or command it uses, and `learn.locateTool`, which
//! marks a tool where the layout shows it and opens its group's flyout to
//! reach it); what's ZigZag's own is that an agent writes the lesson for
//! what was asked, and that it's performed.

use crate::app::{Studio, Tool, shape_bounds};
use crate::commands::{self, Action, Entry};
use crate::dock::PanelId;
use eframe::egui::{
    self, Color32, Key, Modifiers, PointerButton, Pos2, Rect, Stroke, Vec2, accesskit,
};
use crate::shortcuts::{self, Overrides};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use zigzag::document::Document;
use zigzag::geom::P;
use zigzag::{i18n::tr, tr};

pub(crate) mod ask;
pub(crate) mod early;
mod state;
use state::{lesson_key, Source};
pub(crate) mod kept;
pub(crate) mod picture;
pub(crate) mod reference;
mod drawing;
pub(crate) mod rehearse;
pub(crate) mod unseen;

/// The teacher's blue: its pointer, the outline round what it uses, its tips.
pub const BLUE: Color32 = Color32::from_rgb(40, 140, 255);

/// The speeds a lesson is played at (1 is a hand's pace), as the bar's
/// button steps through them.
pub const SPEEDS: [f32; 7] = [0.5, 0.75, 1.0, 1.5, 2.0, 4.0, 8.0];

/// The speed of [`SPEEDS`] nearest `x`.
pub fn speed_near(x: f32) -> f32 {
    SPEEDS.into_iter().min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).unwrap_or(1.0)
}

/// How long the teacher looks for a control before giving the step up
/// (a menu opening, a panel being shown), seconds.
const PATIENCE: f64 = 2.5;

// ---------------------------------------------------------------------
// The lesson

/// A lesson, as the agent wrote it.
#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    pub title: String,
    /// What a video of the lesson opens on, in large words: what a viewer
    /// is about to learn ("Learn how to make a Santa ornament"). Without
    /// one, the lesson's title.
    pub video_title: String,
    pub steps: Vec<Step>,
    /// More steps follow these, in another call: the lesson starts with
    /// what there is, and the rest joins it (see `Run::more`).
    pub more: bool,
    /// Open on a practice copy from the first step.
    pub practice: bool,
}

/// One step: what's said, and what's done.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub say: String,
    pub acts: Vec<Act>,
    /// The step as it was given: what a rehearsal of the steps after it
    /// is played from.
    pub given: Value,
}

/// One action of a step, with the note shown beside what it uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub what: What,
    pub tip: Option<String>,
    /// The file a command that asks for one is given (File › Import…): the
    /// system's dialog isn't the teacher's to use, so it's taken as chosen.
    pub file: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Take a tool in the tool strip (from its group's flyout, if the
    /// slot shows another).
    Tool(Tool),
    /// One of the Shapes tool's shapes, by its own name ("Ellipse"): the
    /// tool taken with that shape (from its slot's flyout, if the slot
    /// shows another shape).
    Shape(crate::shapes::ShapeKind),
    /// A menu, opened: its path as the person sees it. To a command, with
    /// what it runs and its shortcut, the command is chosen; to a menu or
    /// a submenu, that's opened and left open.
    Menu(Vec<String>, Option<Action>, Option<commands::Sc>),
    /// A panel, shown: opened, expanded or brought to the front of its
    /// tabs as a person would, and pointed at.
    Panel(PanelId),
    Click {
        at: Where,
        double: bool,
        right: bool,
        mods: Modifiers,
    },
    Drag {
        from: Where,
        to: Where,
        /// Places passed through on the way, in order, the button held:
        /// a drag along a curve (the Knife's cut, a brush's stroke).
        via: Vec<Where>,
        mods: Modifiers,
    },
    Type {
        text: String,
        enter: bool,
    },
    Key(Key, Modifiers),
    /// A command by its keyboard shortcut: what it runs, the keys, and
    /// where the menus have it.
    Shortcut(Action, commands::Sc, Vec<String>),
    /// Point at something without pressing it (for its tip).
    Point(Where),
    /// Draw the view in (or out) on a spot of the canvas, the pointer
    /// over it: what a pinch or the wheel does.
    Zoom(ZoomTo),
}

/// What a view is drawn in on.
#[derive(Clone, Debug, PartialEq)]
pub enum ZoomTo {
    /// An object, until it's a fair part of the canvas.
    Object(String),
    /// A spot (mm), until the canvas shows this many mm across.
    Spot(f64, f64, f64),
}

/// Where on screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Where {
    /// A control by its name: a button, a panel's row, a choice in an
    /// open menu. In a panel, or anywhere.
    Label {
        label: String,
        panel: Option<PanelId>,
        role: Option<Kind>,
    },
    /// An object on the canvas: a spot on it (fractions of its box), or
    /// wherever a click takes it.
    Object(String, Option<(f64, f64)>),
    /// An object to select with a plain click: on the canvas where a
    /// click takes it, or, if no spot of it does at this zoom (it's under
    /// others), by its row in the Layers panel, as a person turns to.
    Pick(String),
    /// A spot on the canvas, millimetres from the hoop's center.
    Mm(f64, f64),
    /// A part of the canvas with nothing on it, the nearest to where the
    /// teacher's pointer is: where a click lets go of what's selected.
    Clear,
    /// The connection the thread is sewn to an object by (the green line
    /// on the canvas), at the middle of its longest stretch: there to be
    /// clicked, or dragged for a new point. Only where there is one.
    Connection(String),
    /// An object's row in the Layers panel.
    Layer(String),
    /// A menu's title in the menu bar.
    MenuBar(String),
    /// A row of the menu that's open (its shortcut is part of the name
    /// the row goes by).
    MenuRow(String, Option<commands::Sc>),
    /// A panel's header (its tab, where it shares one with others).
    Panel(PanelId),
    /// A panel's header, at the arrow that folds it.
    Fold(PanelId),
    /// The button that widens a dock that's down to icons.
    Widen(crate::dock::Place),
    /// A tool's button in the strip, or its row in an open flyout.
    Strip(String, bool),
    /// A spot of the window itself (the teacher's own way to somewhere).
    Screen(Pos2),
}

/// The kind of control meant, where a name alone is two things (a row's
/// slider and its number).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Button,
    Field,
    Slider,
    Checkbox,
    MenuItem,
    Tab,
    Row,
    Text,
}

impl Kind {
    const NAMES: [(&'static str, Kind); 8] = [
        ("button", Kind::Button),
        ("field", Kind::Field),
        ("slider", Kind::Slider),
        ("checkbox", Kind::Checkbox),
        ("menu item", Kind::MenuItem),
        ("tab", Kind::Tab),
        ("row", Kind::Row),
        ("text", Kind::Text),
    ];
    /// What else they're called.
    const OTHER_NAMES: [(&'static str, Kind); 13] = [
        ("drop-down", Kind::Button),
        ("dropdown", Kind::Button),
        ("menu", Kind::Button),
        ("combo box", Kind::Button),
        ("radio", Kind::Button),
        ("link", Kind::Button),
        ("number", Kind::Field),
        ("box", Kind::Field),
        ("input", Kind::Field),
        ("switch", Kind::Checkbox),
        ("option", Kind::MenuItem),
        ("choice", Kind::MenuItem),
        ("label", Kind::Text),
    ];

    fn is(self, r: accesskit::Role) -> bool {
        use accesskit::Role as R;
        match self {
            Kind::Button => matches!(r, R::Button | R::ComboBox | R::Link | R::RadioButton),
            Kind::Field => matches!(r, R::SpinButton | R::TextInput | R::MultilineTextInput),
            Kind::Slider => r == R::Slider,
            Kind::Checkbox => matches!(r, R::CheckBox | R::Switch),
            Kind::MenuItem => {
                matches!(r, R::MenuItem | R::MenuItemCheckBox | R::MenuItemRadio | R::ListBoxOption)
            }
            Kind::Tab => r == R::Tab,
            Kind::Row => r == R::ListItem,
            Kind::Text => r == R::Label,
        }
    }
}

/// Which of the controls of one name is meant, with nothing said of its
/// kind: a row of an open menu first, then anything that's pressed, a
/// box to type in, then text.
fn rank(r: accesskit::Role) -> u8 {
    if Kind::MenuItem.is(r) {
        0
    } else if Kind::Button.is(r) || Kind::Checkbox.is(r) || Kind::Tab.is(r) || Kind::Row.is(r) {
        1
    } else if Kind::Field.is(r) {
        2
    } else if r == accesskit::Role::Label {
        3
    } else if r == accesskit::Role::Slider {
        // (A click on a slider sets it: only when a slider is asked for.)
        4
    } else {
        5
    }
}

/// A name as it's compared: no case, no "…" or colon at its end.
pub(crate) fn plain(s: &str) -> String {
    s.trim()
        .trim_end_matches('…')
        .trim_end_matches("...")
        .trim_end_matches(':')
        .trim()
        .to_lowercase()
}

fn text_of<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool) == Some(true)
}

fn pair(v: &Value) -> Option<(f64, f64)> {
    let a = v.as_array().filter(|a| a.len() == 2)?;
    Some((a[0].as_f64()?, a[1].as_f64()?))
}

/// The tool an agent names, by the tool strip's name for it ("Fill
/// Angle", "Fill Angle Tool").
fn tool_named(name: &str) -> Option<Tool> {
    let want = plain(name);
    let want = want.strip_suffix(" tool").unwrap_or(&want).to_string();
    crate::glossary::TOOLS
        .into_iter()
        .find(|&t| {
            let label = crate::glossary::tool(t).name;
            plain(label) == want || plain(zigzag::i18n::trc("tool", label)) == want
        })
}

/// One of the Shapes tool's shapes, by the name its flyout has for it
/// ("Ellipse", "Ellipse Tool"), or what a person might call it.
fn shape_named(name: &str) -> Option<crate::shapes::ShapeKind> {
    use crate::shapes::ShapeKind;
    let want = plain(name);
    let want = want.strip_suffix(" tool").unwrap_or(&want).to_string();
    crate::shapes::KINDS
        .into_iter()
        .find(|k| plain(k.name()) == want || plain(tr(k.name())) == want)
        .or(match want.as_str() {
            "rect" | "square" => Some(ShapeKind::Rect),
            "circle" | "oval" => Some(ShapeKind::Ellipse),
            _ => None,
        })
}

fn panel_named(name: &str) -> Option<PanelId> {
    let want = plain(name);
    let want = want.strip_suffix(" panel").unwrap_or(&want).to_string();
    crate::dock::ALL
        .iter()
        .copied()
        .find(|p| plain(p.title()) == want || plain(tr(p.title())) == want)
        .or((want == "objects").then_some(PanelId::Objects))
}

/// The Mac's application menu: the system's alone, not one of the window's.
const APP_MENU: &str = "ZigZag";

/// A menu command by its path, "Object › Path › Add Outline" (also with
/// `>`), in English or as the menus show it: the path as shown, what it
/// runs and its shortcut. A path that ends at a menu or a submenu
/// ("Object", "Object › Path") is that menu, and runs nothing.
fn menu_command(path: &str) -> Option<(Vec<String>, Option<Action>, Option<commands::Sc>)> {
    menu_command_at(path).or_else(|| {
        // Stitch's commands were in the Object menu before 0.1.26: a lesson
        // kept from then still names them there.
        let (title, rest) = path.split_once(['›', '>'])?;
        // (And Import… was Place….)
        if plain(title) == plain("File") && plain(rest) == plain("Place…") {
            return menu_command_at("File › Import…");
        }
        // (And Export Names… was in the File menu itself before 0.1.28.)
        if [plain("File"), plain(tr("File"))].contains(&plain(title))
            && [plain("Export Names…"), plain(tr("Export Names…"))].contains(&plain(rest))
        {
            return menu_command_at("File › Export › Export Names…");
        }
        if ![plain("Object"), plain(tr("Object"))].contains(&plain(title)) {
            return None;
        }
        // (The quarter turns and the Rotate tool were rows of it too: the
        // one Rotate… there is now has the quarter turns in its window.)
        if ["Rotate Left 90°", "Rotate Right 90°", "Rotate Tool"].iter().any(|was| plain(rest) == plain(was)) {
            return menu_command_at("Object › Rotate…");
        }
        ["Stitch", "Stitch › Appliqué"].iter().find_map(|to| menu_command_at(&format!("{to} › {rest}")))
    })
}

fn menu_command_at(path: &str) -> Option<(Vec<String>, Option<Action>, Option<commands::Sc>)> {
    type Found = (Vec<String>, Option<Action>, Option<commands::Sc>);
    let want: Vec<String> = path.split(['›', '>']).map(plain).collect();
    fn hit(at: &[(&'static str, &'static str)], want: &[String]) -> Option<Vec<String>> {
        (at.len() == want.len()
            && at.iter().zip(want).all(|((en, shown), w)| plain(en) == *w || plain(shown) == *w))
        .then(|| at.iter().map(|(_, s)| s.to_string()).collect())
    }
    fn walk(at: &mut Vec<(&'static str, &'static str)>, entries: &[Entry], want: &[String]) -> Option<Found> {
        for e in entries {
            match e {
                Entry::Item(a, label, sc) if commands::offered(*a) => {
                    at.push((label, tr(label)));
                    if let Some(shown) = hit(at, want) {
                        return Some((shown, Some(*a), *sc));
                    }
                    at.pop();
                }
                Entry::Sub(title, v) => {
                    at.push((title, tr(title)));
                    if let Some(shown) = hit(at, want) {
                        return Some((shown, None, None));
                    }
                    if let Some(found) = walk(at, v, want) {
                        return Some(found);
                    }
                    at.pop();
                }
                _ => {}
            }
        }
        None
    }
    let mut menus = commands::menus();
    if cfg!(target_os = "macos") {
        menus.push((
            APP_MENU,
            vec![commands::ABOUT_ITEM, commands::UPDATES_ITEM, commands::SETTINGS_ITEM],
        ));
    }
    menus.into_iter().find_map(|(title, entries)| {
        let mut at = vec![(title, if title == APP_MENU { title } else { tr(title) })];
        if title != APP_MENU
            && let Some(shown) = hit(&at, &want)
        {
            return Some((shown, None, None));
        }
        walk(&mut at, &entries, &want)
    })
}

/// The command a shortcut with ⌘ (Ctrl) runs, and where the menus have it.
fn shortcut_command(key: Key, mods: Modifiers, keys: &Overrides) -> Option<What> {
    let sc = commands::Sc { key, cmd: true, shift: mods.shift, alt: mods.alt };
    let binding = shortcuts::bindings().into_iter().find(|b| b.effective(keys) == Some(sc))?;
    match binding.target {
        shortcuts::Target::Shape(shape) => Some(What::Shape(shape)),
        shortcuts::Target::Action(action) if commands::offered(action) => {
            let path = crate::guide::command_path(action).unwrap_or_else(|| vec![binding.label.to_owned()]);
            Some(What::Shortcut(action, sc, path))
        }
        _ => None,
    }
}

/// A command that works on the person's files or documents, or on the
/// app: never carried out on a lesson's copy of a design (see [`Split`]).
pub(crate) fn of_files(a: Action) -> bool {
    use Action::*;
    matches!(
        a,
        New | Open
            | OpenRecent(_)
            | ClearRecent
            | ShowRecent
            | CloseTab
            | NextTab
            | PreviousTab
            | Save
            | SaveAs
            | Export(_)
            | PrintWorksheet
            | PrintTemplate
            | ExportNames
            | ExportSizes
            | ExportTestRegion
            | Share
            | OpenFromCloud
            | Browse
            | SaveToCloud
            | SendToMachine
            | Quit
    )
}

impl Where {
    /// The object it's at or of, by the name given.
    fn object(&self) -> Option<Value> {
        // (A number is an object's index, but for a layer's row, which
        // goes by its name alone.)
        let named = |n: &String| n.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::String(n.clone()));
        match self {
            Where::Object(n, _) | Where::Pick(n) | Where::Connection(n) => Some(named(n)),
            Where::Layer(n) => Some(Value::String(n.clone())),
            _ => None,
        }
    }

    fn parse(v: &Value) -> Result<Where, String> {
        if let Some(s) = v.as_str() {
            return Ok(Where::Label { label: s.into(), panel: None, role: None });
        }
        if !v.is_object() {
            return Err("a place is a name (\"Satin\") or one of {label, panel?, kind?}, {object, at?}, {mm: [x, y]}, {layer}, {connection}".into());
        }
        if let Some(label) = text_of(v, "label")? {
            let panel = match text_of(v, "panel")? {
                Some(p) => Some(panel_named(p).ok_or_else(|| {
                    format!("no panel \"{p}\": the panels are {}", crate::dock::ALL.map(|p| p.title()).join(", "))
                })?),
                None => None,
            };
            let role = match text_of(v, "kind")? {
                Some(k) => Some(
                    Kind::NAMES
                        .iter()
                        .chain(&Kind::OTHER_NAMES)
                        .find(|(n, _)| *n == plain(k))
                        .map(|(_, k)| *k)
                        .ok_or_else(|| {
                            format!("no kind \"{k}\": one of {}", Kind::NAMES.map(|(n, _)| n).join(", "))
                        })?,
                ),
                None => None,
            };
            return Ok(Where::Label { label: label.into(), panel, role });
        }
        if let Some(o) = v.get("object") {
            let name = match o {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return Err("`object` is an object's name or index".into()),
            };
            let at = match v.get("at") {
                None | Some(Value::Null) => None,
                Some(a) => Some(pair(a).ok_or("`at` is [x, y], each 0 to 1 across the object's box")?),
            };
            return Ok(Where::Object(name, at));
        }
        if let Some(mm) = v.get("mm") {
            let (x, y) = pair(mm).ok_or("`mm` is [x, y] in millimetres from the hoop's center")?;
            return Ok(Where::Mm(x, y));
        }
        if let Some(l) = text_of(v, "layer")? {
            return Ok(Where::Layer(l.into()));
        }
        if let Some(o) = v.get("connection") {
            return match o {
                Value::String(s) => Ok(Where::Connection(s.clone())),
                Value::Number(n) => Ok(Where::Connection(n.to_string())),
                _ => Err("`connection` is the name or index of the object the thread is sewn to".into()),
            };
        }
        Err("a place needs one of label, object, mm, layer or connection".into())
    }
}

/// The commands that open the system's file dialog for a file to read.
fn asks_for_a_file(a: Action) -> bool {
    matches!(a, Action::Open | Action::Place | Action::ImportReference)
}

/// A key as it's written, alone ("Escape", "Return", "G") or with its
/// modifiers ("Cmd+Shift+G", "⌘⇧G", "Shift-Tab"): the key and the
/// modifiers written with it.
fn key_combo(text: &str) -> Option<(Key, Modifiers)> {
    const OTHER_NAMES: [(&str, Key); 12] = [
        ("return", Key::Enter),
        ("esc", Key::Escape),
        ("del", Key::Delete),
        ("up", Key::ArrowUp),
        ("down", Key::ArrowDown),
        ("left", Key::ArrowLeft),
        ("right", Key::ArrowRight),
        ("spacebar", Key::Space),
        ("pgup", Key::PageUp),
        ("pgdn", Key::PageDown),
        ("plus", Key::Plus),
        ("minus", Key::Minus),
    ];
    let named = |name: &str| {
        Key::from_name(name)
            .or_else(|| Key::ALL.iter().copied().find(|k| plain(k.name()) == plain(name)))
            .or_else(|| OTHER_NAMES.iter().find(|(n, _)| *n == plain(name)).map(|(_, k)| *k))
    };
    let text = text.trim();
    if let Some(k) = named(text) {
        return Some((k, Modifiers::NONE));
    }
    let mut mods = Modifiers::NONE;
    let mut put = |word: &str| -> bool {
        match plain(word).as_str() {
            "cmd" | "command" | "ctrl" | "control" | "meta" | "super" | "win" | "mod" | "⌘" | "⌃" => {
                mods.command = true;
                mods.mac_cmd = cfg!(target_os = "macos");
                mods.ctrl = !cfg!(target_os = "macos");
            }
            "shift" | "⇧" => mods.shift = true,
            "alt" | "option" | "opt" | "⌥" => mods.alt = true,
            _ => return false,
        }
        true
    };
    // The signs a Mac writes them with stand against the key: "⌘⇧G".
    let mut rest = text;
    while let Some(c) = rest.chars().next().filter(|c| "⌘⌃⇧⌥".contains(*c)) {
        put(&c.to_string());
        rest = rest[c.len_utf8()..].trim_start();
    }
    // (The last sign of "Cmd++" or "Cmd+-" is the key itself.)
    let (words, key) = match rest.char_indices().last() {
        Some((i, c @ ('+' | '-'))) if i > 0 => (&rest[..i], c.to_string()),
        _ => match rest.rfind(['+', '-']) {
            Some(i) => (&rest[..i], rest[i + 1..].to_string()),
            None => ("", rest.to_string()),
        },
    };
    for word in words.split(['+', '-']).map(str::trim).filter(|w| !w.is_empty()) {
        if !put(word) {
            return None;
        }
    }
    named(key.trim()).map(|k| (k, mods))
}

/// A command that leaves the design's objects as they are, and called
/// what they were.
fn keeps_the_objects(a: Action) -> bool {
    use Action::*;
    matches!(
        a,
        Copy | SelectAll
            | Deselect
            | ToggleRulers
            | ToggleGuides
            | LockGuides
            | ToggleGrid
            | ToggleSnapToGrid
            | ToggleSewingArea
            | ToggleSmartGuides
            | Units(_)
            | ToggleTaskBar
            | ShowIssues
            | ToggleEditConnections
            | ToggleEditDirection
            | ZoomIn
            | ZoomOut
            | ZoomFit
    )
}

impl What {
    /// The objects it names: clicked, dragged, pointed at or zoomed to.
    fn objects(&self) -> Vec<Value> {
        match self {
            What::Click { at, .. } | What::Point(at) => at.object().into_iter().collect(),
            What::Drag { from, to, .. } => from.object().into_iter().chain(to.object()).collect(),
            What::Zoom(ZoomTo::Object(n)) => Where::Object(n.clone(), None).object().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// Whether the design may have other objects after it, or the same
    /// ones by other names: something drawn, a command, a name typed. Said
    /// of more than does (a key may be a tool's; a row double-clicked is
    /// renamed): what's sure is only what it's not said of.
    fn may_make_objects(&self) -> bool {
        match self {
            What::Tool(t) => !matches!(
                t,
                Tool::Select | Tool::Direct | Tool::Lasso | Tool::Hand | Tool::Angle | Tool::Gradient | Tool::Eyedropper | Tool::Measure
            ),
            What::Shape(_) | What::Type { .. } => true,
            What::Menu(_, a, _) => a.is_some_and(|a| !keeps_the_objects(a)),
            What::Shortcut(a, ..) => !keeps_the_objects(*a),
            What::Key(k, _) => !matches!(
                k,
                Key::Escape | Key::Tab | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
            ),
            What::Click { double, right, mods, .. } => *double || *right || mods.alt,
            What::Drag { mods, .. } => mods.alt,
            What::Panel(_) | What::Point(_) | What::Zoom(_) => false,
        }
    }
}

impl Act {
    fn parse(v: &Value, keys: &Overrides) -> Result<Act, String> {
        const KINDS: [&str; 9] = ["tool", "menu", "panel", "click", "drag", "type", "key", "point", "zoom"];
        let given: Vec<&str> = KINDS.into_iter().filter(|k| v.get(*k).is_some()).collect();
        let [kind] = given[..] else {
            return Err(format!(
                "each action is one of {} (with an optional tip); this one has {}",
                KINDS.join(", "),
                if given.is_empty() { "none".to_string() } else { given.join(" and ") }
            ));
        };
        let mods = Modifiers {
            shift: flag(v, "shift"),
            alt: flag(v, "alt"),
            command: flag(v, "cmd"),
            mac_cmd: flag(v, "cmd") && cfg!(target_os = "macos"),
            ctrl: flag(v, "cmd") && !cfg!(target_os = "macos"),
        };
        let what = match kind {
            "tool" => {
                let name = v["tool"].as_str().ok_or("`tool` is a tool's name")?;
                match (tool_named(name), shape_named(name)) {
                    (Some(t), _) => What::Tool(t),
                    (None, Some(k)) => What::Shape(k),
                    (None, None) => {
                        // (The Shapes tool's shapes are named with it:
                        // each is taken by its own name.)
                        let shapes = crate::shapes::KINDS.map(|k| k.name()).join(", ");
                        let tools = crate::glossary::TOOLS.map(|t| match t {
                            Tool::Shape => format!("Shapes (or one of its shapes: {shapes})"),
                            t => crate::glossary::tool(t).name.to_string(),
                        });
                        return Err(format!("no tool \"{name}\": the tools are {}", tools.join(", ")));
                    }
                }
            }
            "menu" => {
                let path = v["menu"].as_str().ok_or("`menu` is a command's path, \"Object › Group\"")?;
                let (shown, action, sc) = menu_command(path).ok_or_else(|| {
                    format!("no menu or menu command \"{path}\": gui_guide (topic menus) lists them by path")
                })?;
                let sc = action.and_then(|a| shortcuts::shortcut_for_action(keys, a, sc));
                What::Menu(shown, action, sc)
            }
            "panel" => {
                let name = v["panel"].as_str().ok_or("`panel` is a panel's name")?;
                What::Panel(panel_named(name).ok_or_else(|| {
                    format!("no panel \"{name}\": the panels are {}", crate::dock::ALL.map(|p| p.title()).join(", "))
                })?)
            }
            "click" => What::Click {
                at: Where::parse(&v["click"])?,
                double: flag(v, "double"),
                right: flag(v, "right"),
                mods,
            },
            "drag" => {
                let d = &v["drag"];
                let end = |k: &str| {
                    d.get(k).ok_or_else(|| "`drag` is {from, to}, each a place".to_string()).and_then(Where::parse)
                };
                let via = match d.get("via") {
                    None | Some(Value::Null) => Vec::new(),
                    Some(Value::Array(a)) if a.len() <= 60 => a.iter().map(Where::parse).collect::<Result<Vec<_>, _>>()?,
                    Some(_) => return Err("`via` is a list of places (at most 60), passed through in order between `from` and `to`".into()),
                };
                What::Drag { from: end("from")?, to: end("to")?, via, mods }
            }
            "type" => What::Type {
                text: v["type"].as_str().ok_or("`type` is the text to type")?.into(),
                enter: v.get("enter").and_then(Value::as_bool) != Some(false),
            },
            "key" => {
                let name = v["key"].as_str().ok_or("`key` is a key's name")?;
                // (Written with its modifiers, "Cmd+Shift+G", as well as
                // with them beside it.)
                let (key, with) = key_combo(name).ok_or_else(|| format!("no key \"{name}\" (Enter, Escape, Backspace, Delete, Tab, Space, the arrows as ArrowUp…, a letter or a digit; with its modifiers as \"Cmd+Shift+G\" or \"shift\": true)"))?;
                let mods = mods.plus(with);
                if mods.command {
                    // A command's shortcut: the command is run, as its
                    // keys would (on a Mac they're the system menu's,
                    // which a key put into the window doesn't reach).
                    shortcut_command(key, mods, keys).ok_or_else(|| {
                        "no menu command has that shortcut: gui_guide (topic menus) lists each command's; or choose the command from its menu, {\"menu\": …}. (Keys go to ZigZag's window, never to a system dialog: a file is given with the command that asks for one, {\"menu\": \"File › Import…\", \"file\": \"/path\"}.)".to_string()
                    })?
                } else {
                    What::Key(key, mods)
                }
            }
            "zoom" => {
                let z = &v["zoom"];
                const HOW: &str = "`zoom` is {\"object\": name} or {\"mm\": [x, y], \"across_mm\": 10}";
                What::Zoom(match Where::parse(z).map_err(|_| HOW.to_string())? {
                    Where::Object(name, _) => ZoomTo::Object(name),
                    Where::Mm(x, y) => {
                        let across = match z.get("across_mm") {
                            None | Some(Value::Null) => 10.0,
                            Some(a) => a.as_f64().filter(|a| *a > 0.0).ok_or("`across_mm` is how many mm the view should show across")?,
                        };
                        ZoomTo::Spot(x, y, across)
                    }
                    _ => return Err(HOW.into()),
                })
            }
            _ => What::Point(Where::parse(&v["point"])?),
        };
        // A file, for the command that asks for one.
        let file = match text_of(v, "file")? {
            None => None,
            Some(f) => {
                let asks = match &what {
                    What::Menu(_, Some(a), _) | What::Shortcut(a, ..) => asks_for_a_file(*a),
                    _ => false,
                };
                if !asks {
                    return Err("`file` goes with a menu command that opens a file: File › Open…, File › Import…, File › Import Reference Image…".into());
                }
                let path = std::path::PathBuf::from(f);
                if !path.is_file() {
                    return Err(format!("no file at \"{f}\" (`file` is a full path)"));
                }
                Some(path)
            }
        };
        Ok(Act { what, tip: text_of(v, "tip")?.map(str::to_string).filter(|t| !t.trim().is_empty()), file })
    }
}

impl Lesson {
    /// The most steps in a lesson, and actions in a step.
    const STEPS: usize = 40;
    const ACTS: usize = 30;
    /// The most in a lesson, however many calls it's given in: it's done
    /// then.
    pub(crate) const MOST: usize = 50;

    #[cfg(test)]
    pub fn parse(args: &Value) -> Result<Lesson, String> {
        Self::with_keys(args, &Overrides::new())
    }

    fn with_keys(args: &Value, keys: &Overrides) -> Result<Lesson, String> {
        if args.get("steps").and_then(Value::as_array).is_some_and(|s| s.len() > Self::STEPS) {
            return Err(format!("at most {} steps in a call: teach the rest in another", Self::STEPS));
        }
        Self::read(args, keys)
    }

    /// A lesson of any length: one that was given in several calls (kept,
    /// or rehearsed from its start).
    fn read(args: &Value, keys: &Overrides) -> Result<Lesson, String> {
        let title = text_of(args, "title")?.unwrap_or("").trim().to_string();
        let steps = args.get("steps").and_then(Value::as_array).ok_or("`steps` is the list of steps")?;
        if steps.is_empty() {
            return Err("a lesson needs at least one step".into());
        }
        let mut out = Vec::new();
        for (k, s) in steps.iter().enumerate() {
            let n = k + 1;
            let say = text_of(s, "say")
                .map_err(|e| format!("step {n}: {e}"))?
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| format!("step {n}: `say` is the sentence shown while it's done"))?;
            let acts = match s.get("do") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(a)) => {
                    if a.len() > Self::ACTS {
                        return Err(format!(
                            "step {n} has {} actions: at most {} in a step, so make two steps of it, parting where a person would stop to look",
                            a.len(),
                            Self::ACTS
                        ));
                    }
                    a.iter()
                        .enumerate()
                        .map(|(j, v)| Act::parse(v, keys).map_err(|e| format!("step {n}, action {}: {e}", j + 1)))
                        .collect::<Result<_, _>>()?
                }
                Some(_) => return Err(format!("step {n}: `do` is a list of actions")),
            };
            // (What it puts right, and how that step should have gone:
            // checked as a step's own actions are.)
            match s.get("fixes") {
                None | Some(Value::Null) => {}
                Some(f) => {
                    let ok = f.get("step").and_then(Value::as_u64).is_some_and(|k| k >= 1);
                    let acts = f.get("do").and_then(Value::as_array).filter(|a| !a.is_empty() && a.len() <= Self::ACTS);
                    let (true, Some(acts)) = (ok, acts) else {
                        return Err(format!(
                            "step {n}: `fixes` is {{\"step\": the number of the earlier step this one puts right, \"do\": that step's actions as they should have been}}"
                        ));
                    };
                    for (j, v) in acts.iter().enumerate() {
                        Act::parse(v, keys).map_err(|e| format!("step {n}, `fixes`, action {}: {e}", j + 1))?;
                    }
                    text_of(f, "say").map_err(|e| format!("step {n}, `fixes`: {e}"))?;
                }
            }
            out.push(Step { say: say.to_string(), acts, given: s.clone() });
        }
        let video_title = text_of(args, "video_title")?.unwrap_or("").trim().to_string();
        Ok(Lesson { title, video_title, steps: out, more: flag(args, "more"), practice: flag(args, "practice") })
    }
}

/// The teacher has a separate conversation and a restricted set of tools.
/// Its demonstrations run real UI actions unless practice is requested.
pub const TEACHER_BRIEF: &str = include_str!("teach/brief.txt");

/// Whether a message asks, in so many words, to be taught ("teach me how
/// to…", not "don't teach me").
pub fn asks_to_be_taught(text: &str) -> bool {
    // Quoted lettering is artwork. Leave apostrophes in contractions alone.
    let mut request = String::new();
    let mut rest = text;
    let mut prev_word = false;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let close = match c {
            '"' | '\'' if !prev_word => Some(c),
            '“' => Some('”'),
            '‘' => Some('’'),
            '«' => Some('»'),
            '「' => Some('」'),
            _ => None,
        };
        if let Some(end) = close
            && let Some((_, after)) = rest.split_once(end)
        {
            rest = after;
            request.push(' ');
            prev_word = false;
        } else {
            request.extend(c.to_lowercase());
            prev_word = c.is_alphanumeric();
        }
    }
    // The ways of asking to be shown: "teach", a lesson or a tutorial, and
    // "show me how", "walk me through" and the like (not "show me" alone:
    // "show me the back" asks for a look, not a lesson).
    const ASKS: &[&[&str]] = &[
        &["teach"],
        &["lesson"],
        &["tutorial"],
        &["demonstrate"],
        &["show", "me", "how"],
        &["show", "us", "how"],
        &["show", "how"],
        &["show", "me", "the", "steps"],
        &["walk", "me", "through"],
        &["guide", "me", "through"],
        &["take", "me", "through"],
        &["step", "by", "step"],
        &["enséñame"], &["muéstrame", "cómo"], &["montre", "moi", "comment"],
        &["apprends", "moi"], &["zeig", "mir", "wie"], &["bring", "mir", "bei"],
        &["insegnami"], &["mostrami", "come"], &["me", "ensine"], &["ensina", "me"],
        &["laat", "me", "zien", "hoe"], &["leer", "me", "hoe"], &["naucz", "mnie"],
        &["pokaż", "mi", "jak"], &["bana", "öğret"],
    ];
    request.split([',', '.', ';', '!', '?', '\n', '。', '，']).any(|clause| {
        if ["教えて", "教我", "教教我", "알려줘", "가르쳐"].iter().any(|s| clause.contains(s))
            && !["教えない", "教えてほしくない", "不要教", "不用教", "别教", "말아", "마세요"].iter().any(|s| clause.contains(s))
        {
            return true;
        }
        let words: Vec<_> = clause.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        (0..words.len()).any(|i| {
            ASKS.iter().any(|ask| words[i..].starts_with(ask))
                && !words[..i].iter().rev().take(7).take_while(|w| !matches!(**w, "but" | "instead"))
                    .any(|w| matches!(*w, "don" | "dont" | "not" | "no" | "never" | "without" |
                        "ne" | "pas" | "nicht" | "non" | "não" | "niet" | "nie"))
        })
    })
}

// ---------------------------------------------------------------------
// What's on screen, and the teacher's hand in the input

/// A control on screen, as the accessibility tree had it last frame.
#[derive(Clone, Debug)]
pub struct Seen {
    /// Its node in the tree, which is its widget's id.
    pub id: u64,
    pub role: accesskit::Role,
    pub label: String,
    pub rect: Rect,
    pub disabled: bool,
    /// It's one that's on or off, a choice or a switch, and it's on.
    pub on: bool,
    /// What it holds, where it holds something: a field's text, a
    /// number's or a slider's value.
    pub value: Option<String>,
}

/// What the plugin and the studio pass each other.
#[derive(Default)]
struct Shared {
    /// A lesson is open: the tree is read each frame.
    watching: bool,
    /// The tree was being built last frame (for someone, or for us); none
    /// until a frame has been seen.
    tree: Option<bool>,
    seen: Vec<Seen>,
    /// The teacher's events, for the next frame.
    inject: Vec<egui::Event>,
    /// The teacher has the pointer: the person's presses and keys are held
    /// off, but for those on the lesson's own bar.
    hold: bool,
    /// The teacher's button is down (a drag isn't broken into).
    down: bool,
    free: Vec<Rect>,
    /// The person is writing to the teacher in the bar's field: their
    /// typing is theirs (it goes to the field, which has the keyboard).
    typing: bool,
    person_at: Option<Pos2>,
    person_down: bool,
    /// What the person had down when the teacher took the window: let go
    /// for them, as their own release would then go unseen.
    was_held: bool,
    their_buttons: Vec<PointerButton>,
    their_keys: Vec<Key>,
    their_mods: bool,
    /// The person pressed Escape while the teacher worked.
    esc: bool,
    /// The person pressed a button or a key of their own (not the
    /// teacher's), since this was last looked at: a note left up from the
    /// last step has been moved on from.
    acted: bool,
}

/// Reads the window's controls for the teacher and puts its pointer in.
/// Added to the context when the first lesson opens.
pub struct Plugin(Arc<Mutex<Shared>>);

impl egui::plugin::Plugin for Plugin {
    fn debug_name(&self) -> &'static str {
        "teacher"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        use egui::Event as E;
        let Ok(mut s) = self.0.lock() else { return };
        let s = &mut *s;
        for e in &input.events {
            match e {
                E::PointerMoved(p) => s.person_at = Some(*p),
                E::PointerButton { pos, .. } => s.person_at = Some(*pos),
                E::PointerGone => s.person_at = None,
                _ => {}
            }
        }
        let rising = s.hold && !s.was_held;
        s.was_held = s.hold;
        if !s.hold {
            // What they have down, for when the teacher takes over.
            for e in &input.events {
                match e {
                    E::PointerButton { button, pressed, .. } => {
                        s.their_buttons.retain(|b| b != button);
                        if *pressed {
                            s.their_buttons.push(*button);
                            s.acted = true;
                        }
                    }
                    E::Key { key, pressed, .. } => {
                        s.their_keys.retain(|k| k != key);
                        if *pressed {
                            s.their_keys.push(*key);
                            s.acted = true;
                        }
                    }
                    E::ModifiersChanged(m) => s.their_mods = m.any(),
                    _ => {}
                }
            }
            // (A button or key the teacher still held when it stopped.)
            input.events.append(&mut s.inject);
            s.person_down = false;
            return;
        }
        // The teacher takes the window: whatever the person has down is
        // let go first (a slider in mid drag, a held Shift), or the
        // teacher's pointer would drag it along.
        let mut lift = Vec::new();
        if rising {
            let pos = s.person_at.unwrap_or_default();
            for button in s.their_buttons.drain(..) {
                lift.push(E::PointerButton { pos, button, pressed: false, modifiers: Modifiers::NONE });
            }
            for key in s.their_keys.drain(..) {
                lift.push(E::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
            }
            if std::mem::take(&mut s.their_mods) {
                lift.push(E::ModifiersChanged(Modifiers::NONE));
            }
        }
        // (Nothing is dropped on a window that's the teacher's.)
        input.hovered_files.clear();
        input.dropped_files.clear();
        // (Escape while they write puts the field away; it doesn't end
        // the lesson.)
        if !s.typing && input.events.iter().any(|e| matches!(e, E::Key { key: Key::Escape, pressed: true, .. })) {
            s.esc = true;
        }
        // The person's turn, on the lesson's bar: theirs alone this frame,
        // from the press to its release (the teacher's pointer coming in
        // between would make the click a drag).
        // (Only a press: their pointer merely over the bar doesn't hold
        // the teacher up.)
        let on_bar = s.person_at.is_some_and(|p| s.free.iter().any(|r| r.contains(p)));
        let theirs = lift.is_empty()
            && !s.down
            && (s.person_down || (on_bar && input.events.iter().any(|e| matches!(e, E::PointerButton { .. }))));
        if theirs {
            input.events.retain(|e| {
                matches!(e, E::PointerMoved(_) | E::PointerButton { .. } | E::PointerGone | E::WindowFocused(_))
            });
            for e in &input.events {
                if let E::PointerButton { pressed, button: PointerButton::Primary, .. } = e {
                    s.person_down = *pressed;
                }
            }
            return;
        }
        let typing = s.typing;
        input.events.retain(|e| {
            matches!(e, E::WindowFocused(_) | E::AccessKitActionRequest(_))
                || (typing
                    && matches!(e, E::Text(_) | E::Key { .. } | E::Paste(_) | E::Copy | E::Cut | E::Ime(_) | E::ModifiersChanged(_)))
        });
        input.events.append(&mut lift);
        input.events.append(&mut s.inject);
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Ok(mut s) = self.0.lock() else { return };
        let update = output.platform_output.accesskit_update.as_ref();
        s.tree = Some(update.is_some());
        s.seen.clear();
        let Some(update) = update.filter(|_| s.watching) else {
            return;
        };
        let by_id: HashMap<accesskit::NodeId, &accesskit::Node> =
            update.nodes.iter().map(|(id, n)| (*id, n)).collect();
        for (id, node) in &update.nodes {
            let Some(b) = node.bounds() else { continue };
            let role = node.role();
            // Its own name; or the label it's labelled by (a row's slider
            // and number); or, for text, what it says.
            let mut label = node.label().unwrap_or("").to_string();
            if label.is_empty() {
                label = node
                    .labelled_by()
                    .iter()
                    .filter_map(|id| by_id.get(id))
                    .filter_map(|n| n.label().or(n.value()))
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            if label.is_empty() && role == accesskit::Role::Label {
                label = node.value().unwrap_or("").to_string();
            }
            if label.is_empty() {
                continue;
            }
            s.seen.push(Seen {
                id: id.0,
                role,
                label,
                rect: Rect::from_min_max(
                    Pos2::new(b.x0 as f32, b.y0 as f32),
                    Pos2::new(b.x1 as f32, b.y1 as f32),
                ),
                disabled: node.is_disabled(),
                on: node.toggled() == Some(accesskit::Toggled::True) || node.is_selected() == Some(true),
                value: node
                    .value()
                    .map(str::to_string)
                    .or_else(|| node.numeric_value().map(|v| format!("{}", (v * 1000.0).round() / 1000.0))),
            });
        }
    }
}

// ---------------------------------------------------------------------
// A lesson being given

/// The design, tool and selection before a step: what Back returns to.
#[derive(Clone)]
/// How a step ended, shown through in the window: from the design it began
/// on (`from`, its key) and as it was given.
struct Ended {
    step: usize,
    from: u64,
    given: Value,
    after: Before,
    view: crate::canvas::View,
}

#[derive(Clone)]
struct Before {
    doc: Document,
    key: u64,
    tool: Tool,
    selected: Vec<usize>,
    controls: Value,
}

/// One thing the teacher's hand does.
#[derive(Clone, Debug)]
enum Op {
    /// Glide to it (and outline it, if it's a control).
    Go(Where),
    Down(PointerButton),
    Up(PointerButton),
    /// Seconds.
    Hold(f64),
    /// The modifier keys held from here.
    /// The modifier keys held from here on (none: let go of), and what
    /// they're held for, to say under their caps.
    Mods(Modifiers, Option<String>),
    Text(String),
    Key(Key, Modifiers, bool),
    /// The view drawn in on something: the pointer brought over it
    /// (`Reach`), then the view in round it (as the teacher does by
    /// itself for an object too small or too crowded to click as the view
    /// is; or as the lesson asks, in or out).
    Zoom(ZoomTo, Part),
    /// The view is the lesson's own from here: it isn't put back to what
    /// it was before the teacher drew it in by itself.
    View,
    /// What's in the field the pointer is on, if it has the keyboard, is
    /// picked out, so that what's typed next takes its place (a field
    /// that had the keyboard before the click keeps its text unpicked,
    /// the caret put down in it: a dialog's first field).
    Fresh,
    /// What was typed, entered: Enter; or Tab in a window or a dialog,
    /// where Enter would be its main button.
    Enter(bool),
    /// These places on the canvas are to be in view before the pointer
    /// sets off for them: the whole design is brought into view if one
    /// isn't (and the view drawn out further, if it's off that too), as
    /// a person would before reaching for something they can't see.
    InView(Vec<Where>),
    /// The view slid this far across the screen (a place on the canvas
    /// brought out from under something that floats over it).
    Slide(Vec2),
    /// Stop here if the command is greyed out (before its menu is opened).
    Check(Action),
    /// Run a command the pointer can't reach (the Mac's application menu).
    Run(Action),
    /// The file the command about to be chosen is to take as picked.
    File(std::path::PathBuf),
    /// Show the action's note, by what the pointer is on.
    Tip(Option<String>, String),
    /// Show keys as they're pressed, large (and what they're the keys of).
    Keys(Vec<String>, Option<String>),
    /// On the way to a row of a submenu (or of whatever else is open
    /// beside the menu the pointer is in): straight across into it first,
    /// as a hand goes, not slantwise over the menu's other rows, which
    /// would open theirs and shut this one.
    Into(Where),
    /// The press that follows is left out if what the pointer is on is
    /// the choice already made, where pressing it again would unmake it
    /// (the stitch type an object has, in the Stitch panel: pressed again
    /// it turns the object's stitching off). The note says so.
    Chosen,
    /// Time to read the note.
    Read,
    /// In a video, where a note would have been: the pointer rests on
    /// what the note was about for this long, with nothing popped up,
    /// and the camera comes in on it (it's the control the lesson meant
    /// to be looked at).
    Dwell(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Reach,
    /// In only, as far as a click needs.
    Own,
    Asked,
}

/// A step being carried out.
struct Doing {
    act: usize,
    ops: VecDeque<Op>,
    /// When the op in front began.
    since: f64,
    /// Where its glide set off from, and when.
    glide: Option<(Pos2, f64)>,
    /// A panel being opened on the way to what's in it: the panel, how
    /// many of the ops in front are for that, and how many times so far.
    hop: Option<(PanelId, usize)>,
    hops: u8,
    /// An object no click took as the view was: how far the teacher has
    /// gone to reach it (the whole design in view; closer in on it; its
    /// row in the Layers panel).
    reach: u8,
    by_row: bool,
    /// A control that wasn't in its panel as the panel was: how many
    /// times a More was pressed to bring it out.
    mores: u8,
    /// A thread's swatch was scrolled to in the picker, this many times.
    reveals: u8,
    /// The design was brought into view for a place that was out of it.
    sight: u8,
    /// The view was slid to bring a place out from under what floats
    /// over the canvas, this many times; and how far the slide in hand
    /// has gone.
    cleared: u8,
    slid: Vec2,
    /// Where the glide in hand is bound, as last found.
    toward: Option<Spot>,
    /// A menu being gone down: where the pointer set off for its first
    /// row from (the menu's title).
    trip: Option<Pos2>,
}

impl Doing {
    fn new(act: usize, ops: VecDeque<Op>, now: f64) -> Doing {
        Doing { act, ops, since: now, glide: None, hop: None, hops: 0, reach: 0, by_row: false, mores: 0, reveals: 0, sight: 0, cleared: 0, slid: Vec2::ZERO, toward: None, trip: None }
    }
}

enum State {
    /// Waiting for the person: Next, Play or Back.
    Idle,
    Acting(Doing),
    /// Between two steps of a lesson played through, until this time.
    Gap(f64),
    Done,
    Failed(String),
}

/// Keys the teacher has just pressed, shown large over the canvas for a
/// moment (as a screen recording shows them): each on a cap of its own,
/// and under them what they're the keys of, where that's a command.
struct Keys {
    caps: Vec<String>,
    caption: Option<String>,
    /// When, by the window's clock (it fades in and out by that one,
    /// whatever the lesson is waiting for).
    at: f64,
    /// They're held down still (Shift, through a drag): shown until
    /// they're let go of.
    held: bool,
}

impl Keys {
    /// Let go of: they fade out from here.
    fn let_go(&mut self, now: f64) {
        if self.held {
            self.held = false;
            self.at = self.at.min(now - (KEYS_FOR - KEYS_OUT));
        }
    }

    /// How much of them shows now.
    fn alpha(&self, now: f64) -> f32 {
        let t = now - self.at;
        keys_alpha(if self.held { t.min(KEYS_FOR / 2.0) } else { t })
    }
}

/// Whether keys the teacher presses are drawn over the window. Off: they
/// added little to what the step's words and the pointer say.
/// (What's pressed is still kept, and gone after `KEYS_FOR`.)
const KEYS_SHOWN: bool = false;

/// Seconds the keys are shown, with the fade at each end.
const KEYS_FOR: f64 = 2.0;
const KEYS_IN: f64 = 0.16;
const KEYS_OUT: f64 = 0.45;

/// The modifiers held, a cap each, as the keyboard has them (the Mac's
/// signs, where the font has them (`signs`); their names elsewhere).
fn mod_caps(mods: Modifiers, signs: bool) -> Vec<String> {
    let mac = cfg!(target_os = "macos");
    let mut caps: Vec<String> = Vec::new();
    if mac && !signs {
        for (on, name) in [(mods.ctrl, "Control"), (mods.alt, "Option"), (mods.shift, "Shift"), (mods.command || mods.mac_cmd, "Cmd")] {
            if on {
                caps.push(name.into());
            }
        }
    } else if mac {
        for (on, sign) in [(mods.ctrl, "⌃"), (mods.alt, "⌥"), (mods.shift, "⇧"), (mods.command || mods.mac_cmd, "⌘")] {
            if on {
                caps.push(sign.into());
            }
        }
    } else {
        for (on, name) in [(mods.ctrl || mods.command, "Ctrl"), (mods.alt, "Alt"), (mods.shift, "Shift")] {
            if on {
                caps.push(name.into());
            }
        }
    }
    caps
}

/// A key and the modifiers held with it, a cap each.
fn key_caps(mods: Modifiers, key: Key, signs: bool) -> Vec<String> {
    let mac = cfg!(target_os = "macos");
    let mut caps = mod_caps(mods, signs);
    caps.push(
        match key {
            Key::Escape => "Esc",
            Key::Enter if mac => "Return",
            Key::Enter => "Enter",
            Key::Backspace if mac => "Delete",
            Key::Backspace => "Backspace",
            Key::Tab => "Tab",
            Key::Space => "Space",
            Key::ArrowUp if signs => "↑",
            Key::ArrowDown if signs => "↓",
            Key::ArrowLeft if signs => "←",
            Key::ArrowRight if signs => "→",
            k => k.name(),
        }
        .to_string(),
    );
    caps
}

/// Whether the font the caps are written in has the signs keys go by.
fn key_signs(ctx: &egui::Context) -> bool {
    ctx.fonts_mut(|f| f.has_glyphs(&crate::theme::semibold(30.0), "⌘⌥⇧⌃↑↓←→"))
}

/// How much of the keys shows `t` seconds after they were pressed.
fn keys_alpha(t: f64) -> f32 {
    let up = (t / KEYS_IN).clamp(0.0, 1.0);
    let down = ((KEYS_FOR - t) / KEYS_OUT).clamp(0.0, 1.0);
    ease(up.min(down) as f32)
}

/// The keys, large, their middle at `mid`: `size` times as big.
fn paint_keys(p: &egui::Painter, keys: &Keys, mid: Pos2, size: f32, alpha: f32) {
    let a = |c: Color32| c.gamma_multiply(alpha);
    let (h, pad, gap, edge) = (52.0 * size, 17.0 * size, 9.0 * size, 14.0 * size);
    let caps: Vec<_> = keys
        .caps
        .iter()
        .map(|c| {
            // (A sign is drawn larger than a word: ⌘ beside "Return".)
            let big = c.chars().count() == 1;
            p.layout_no_wrap(c.clone(), crate::theme::semibold(if big { 30.0 } else { 21.0 } * size), a(Color32::WHITE))
        })
        .collect();
    let widths: Vec<f32> = caps.iter().map(|g| (g.size().x + 2.0 * pad).max(h)).collect();
    let row = widths.iter().sum::<f32>() + gap * (caps.len().saturating_sub(1)) as f32;
    let caption = keys
        .caption
        .as_ref()
        .map(|c| p.layout_no_wrap(c.clone(), crate::theme::semibold(15.0 * size), a(Color32::from_gray(225))));
    let under = caption.as_ref().map_or(0.0, |g| g.size().y + 9.0 * size);
    let inner = Vec2::new(row.max(caption.as_ref().map_or(0.0, |g| g.size().x)), h + under);
    // (It comes up a little as it fades in.)
    let mid = mid + Vec2::new(0.0, (1.0 - alpha) * 10.0 * size);
    let back = Rect::from_center_size(mid, inner + Vec2::splat(2.0 * edge));
    p.rect_filled(back.translate(Vec2::new(0.0, 3.0 * size)).expand(2.0 * size), 20.0 * size, a(Color32::from_black_alpha(46)));
    p.rect_filled(back, 18.0 * size, a(Color32::from_rgba_unmultiplied(22, 22, 25, 232)));
    let mut x = back.center().x - row / 2.0;
    let top = back.top() + edge;
    for (g, w) in caps.into_iter().zip(widths) {
        let cap = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, h));
        // (A key: a face, with its edge showing under it.)
        p.rect_filled(cap.translate(Vec2::new(0.0, 3.0 * size)), 11.0 * size, a(Color32::from_gray(38)));
        p.rect_filled(cap, 11.0 * size, a(Color32::from_gray(78)));
        p.rect_stroke(cap, 11.0 * size, Stroke::new(1.0, a(Color32::from_white_alpha(38))), egui::StrokeKind::Inside);
        p.galley(cap.center() - g.size() / 2.0, g, a(Color32::WHITE));
        x += w + gap;
    }
    if let Some(g) = caption {
        p.galley(Pos2::new(back.center().x - g.size().x / 2.0, top + h + 9.0 * size), g, a(Color32::WHITE));
    }
}

/// A note beside a control.
struct Tip {
    title: Option<String>,
    text: String,
    by: Rect,
}

/// How a lesson ended, for the agent that gave it.
enum Outcome {
    Shown,
    Failed(String),
    Closed,
    /// The person pressed End on the lesson's bar: the lesson is over and
    /// the window is as they had it before.
    Ended,
    Stepping,
    /// A step worked on the person's files or documents, which isn't done
    /// to a lesson's copy: it ended the lesson given beside the design.
    Files,
    /// Its document was closed.
    Away,
    /// The person went to another document: the lesson waits on its own.
    Waiting,
}

pub struct Run {
    lesson: Lesson,
    /// The step to do next, or being done.
    at: usize,
    state: State,
    /// Played through, a step after another; or a step at a time.
    playing: bool,
    /// The design before each step done, by step: what Back returns to.
    before: Vec<(usize, Before)>,
    pointer: Pos2,
    down: Option<PointerButton>,
    mods: Modifiers,
    /// What the pointer is using, outlined.
    mark: Option<Rect>,
    tip: Option<Tip>,
    /// Presses, where and when: a ring that widens and fades.
    rings: Vec<(Pos2, f64)>,
    /// The keys last pressed, while they show.
    keys: Option<Keys>,
    /// The lesson's bar, as drawn last.
    bar: Rect,
    events: Vec<egui::Event>,
    /// The document it's given in (its recovery file's number): a lesson
    /// waits there while another is in front.
    rec: u32,
    /// The Agent panel's agent gave it (and may be giving more: see the
    /// bar at a lesson's end).
    pub(crate) from_panel: bool,
    /// What was open and what folded before the teacher pressed a panel's
    /// More in this step, looking for a control: put back if the step
    /// can't be shown.
    folds: Option<std::collections::BTreeMap<String, bool>>,
    /// The view before the teacher drew it in by itself to reach
    /// something: put back when the lesson is over, unless the lesson
    /// set the view itself after.
    own_view: Option<crate::canvas::View>,
    /// The person's own view controls, where the lesson was opened from
    /// its card, with the ones it was kept with: playing it sets those,
    /// and they're put back when it's over (see [`state`]).
    own_controls: Option<(Value, Value)>,
    /// The view on its way back to that: from, to, since when.
    view_back: Option<(crate::canvas::View, crate::canvas::View, f64)>,
    /// When the step in hand began, and how long each step took when it
    /// was last shown (by the lesson's clock; 0 for one not shown yet):
    /// what a video of the lesson is paced by.
    began: f64,
    took: Vec<f64>,
    /// The steps that turned out to have nothing to do when they were
    /// last shown: each of their actions was left out as already so (a
    /// Deselect All with nothing selected, a stitch type the object
    /// had). A video of the lesson leaves those steps out. And how many
    /// actions of the step in hand have been left out so far.
    pub(crate) nothing: Vec<bool>,
    left_out: usize,
    /// Next was pressed while this step was being shown: the rest of it is
    /// done at once (it has to be done: the steps after work on what it
    /// leaves), and the step after it is shown.
    rush: bool,
    /// How each step shown through in the window ended (for Next to go
    /// straight to, when it's shown again: see [`Run::ended_from_here`]).
    ended: Vec<Ended>,
    /// Paused from the bar while this step was being shown: stopped where
    /// it is (the pointer, a menu down), until Play goes on from there (or
    /// Next, Back or End). A press under way is let finish first, so the
    /// bar can still be clicked.
    frozen: bool,
    /// The agent has more steps to give (it said so, or the ones it gave
    /// could be shown only so far): the lesson was started with what
    /// there was, so the person isn't kept waiting while the rest is
    /// written, and the steps that come join it, while it plays or at its
    /// end. Since when: an agent that never sends them isn't waited for.
    more: Option<std::time::Instant>,
    /// Its card in the Agent panel's chat, where it's kept to open again
    /// once it's over (see [`kept`]).
    pub(crate) card: Option<String>,
    /// The design before its first step: what's kept with it.
    start: Option<Before>,
}

/// The call that started a lesson, answered when the lesson is over.
pub(crate) struct Parked {
    pub call: crate::mcp::Call,
    pub at: std::time::Instant,
}

/// The lesson given beside the person's own design: the canvas in two,
/// the teacher's copy of the design at the left, theirs at the right. The
/// teacher shows a step on its copy, then the person's own is theirs to
/// do the same on (or anything else) until they ask for the next.
///
/// There's one document in front at a time, as with tabs: the teacher's
/// copy while it works, with the person's input held off; theirs the rest
/// of the time. The other is drawn beside it as it was left.
pub(crate) struct Split {
    /// The one that isn't in front.
    other: crate::tabs::Tab,
    /// The teacher's copy is the one in front.
    teacher_live: bool,
    /// Frames since the last change (the window is laid out again for the
    /// document that came, and read again, before the teacher goes on).
    frames: u32,
    /// Since when the other side has been due (it waits for the plan of
    /// the one in front, to be drawn whole beside).
    due: Option<f64>,
    /// How many objects of several stitch types the person's own design
    /// had selected when the teacher's copy last took its place (see
    /// `Studio::teach_mixed`): what their Stitch panel has for them when
    /// their turn comes.
    own_mixed: Option<usize>,
    /// What the side that isn't in front has in hand (see [`Hand`]).
    hand: Hand,
    /// The person's own design as it was when the canvas was split: while
    /// theirs is still that, the teacher's copy is theirs with the lesson
    /// done to it, and takes its place if Split is turned off.
    own_key: u64,
    /// The person asked for their design to be made the teacher's (Update,
    /// on their side) while the teacher's copy was in front: done when
    /// theirs comes to the front.
    update_own: bool,
}

/// What one side of a split has in hand: its tool, and a path its Pen is
/// part way through. Each side keeps its own. They were the window's, one
/// for both: a path the person had begun on their side went with the
/// window to the teacher's copy, was finished there by the teacher's next
/// tool, and was gone with the copy when the lesson ended; and a tool the
/// person took on their turn was the one the teacher's next step was done
/// with.
#[derive(Clone)]
struct Hand {
    tool: Tool,
    pen: Vec<zigzag::bezier::Anchor>,
    pen_base: Vec<zigzag::bezier::Anchor>,
    pen_continue: Option<(usize, usize, bool)>,
}

/// A lesson being saved as a video: played from its start again, with the
/// window's frames taken as it goes (see [`crate::film`]).
pub(crate) struct Filming {
    rec: crate::film::Recorder,
    stage: Stage,
    cam: Camera,
    /// How fast the lesson is played for it (see [`film_pace`]).
    speed: f64,
    /// The lesson is waiting for the app (a trace): the video leaves the
    /// wait out.
    wait: bool,
    /// The view as it was before, for a video of a shape of its own: the
    /// design is fitted to its frame while it's made.
    view: Option<crate::canvas::View>,
    /// Which of the lines a video ends on this one has (see [`closing`]).
    closing: usize,
    /// Its title card: the words, and when it came up (by the window's
    /// clock), once it has.
    card: Option<(String, Option<f64>)>,
    /// The words on its band, and when they came up (the window's clock):
    /// each step's come in softly, in place.
    said: Option<(String, f64)>,
}

/// What a lesson's video says over its last picture: one of a number of
/// short lines, a different one from video to video. As a good teacher
/// would end: warm, glad for the person, and sure they can do it; never
/// one that makes light of what may have been hard for them ("Easy,
/// right?"), and nothing that would grate the tenth time it's read.
fn closing(which: usize) -> String {
    let lines = [
        tr("That's it!"),
        tr("It's that easy."),
        tr("That's all there is to it."),
        tr("And you're done!"),
        tr("Now you try it."),
        tr("Simple as that."),
        tr("Just like that."),
        tr("That's how it's done."),
        tr("Nice and simple."),
        tr("Your turn!"),
        tr("Give it a try!"),
        tr("You've got this."),
        tr("Have fun with it!"),
        tr("Now make it yours."),
        tr("Go make something!"),
        tr("Happy stitching!"),
    ];
    lines[which % lines.len()].to_string()
}

/// What a lesson's video ends on, after its last words: the ZigZag
/// wordmark sewn, with its sound, a little over two seconds; in one of
/// three sets of thread colours (Ocean, Berry, Retro), any of them from
/// video to video. An MP4 only: a GIF has no sound, and ends with the
/// lesson. (The clips are made with the intro page of the site's
/// repository, `tools/intro`, from the codes in `outro/settings.json`,
/// and made smaller for keeping here: 1920×1080 at 30 frames a second.)
fn ending(which: usize) -> crate::film::Ending {
    const CLIPS: [&[u8]; 3] =
        [include_bytes!("outro/ocean.mp4"), include_bytes!("outro/berry.mp4"), include_bytes!("outro/retro.mp4")];
    crate::film::Ending { mp4: CLIPS[which % CLIPS.len()] }
}

/// How a video made of the window ended.
#[cfg_attr(not(feature = "wgpu"), allow(dead_code))]
enum Filmed {
    Saved,
    /// A step couldn't be shown, and why.
    Step(String),
    Failed(String),
}

/// The shape of a lesson's video: the window's own, or one made for where
/// it's to be shared, which its camera, its words and its size in pixels
/// are all fitted to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Shape {
    /// As the window is.
    #[default]
    Window,
    /// 1:1.
    Square,
    /// 4:5: the tallest a post is shown whole in a feed.
    Portrait,
    /// 9:16, a phone held upright: a reel, a story, a short.
    Vertical,
}

/// How a video's words are set out for its shape.
struct Lay {
    /// What's kept clear of words at the top and at the foot, as parts of
    /// the height: a phone's app has its own buttons over a vertical
    /// video there.
    top: f32,
    foot: f32,
    /// How wide the lesson's name and the step's sentence may be, as parts
    /// of the width.
    name_w: f32,
    say_w: f32,
    /// The sentence's sizes, the largest that keeps it to `rows` lines
    /// used (or `least`).
    sizes: [f32; 3],
    least: f32,
    rows: usize,
}

impl Shape {
    pub(crate) const ALL: [Shape; 4] = [Shape::Window, Shape::Square, Shape::Portrait, Shape::Vertical];

    /// Its name in the settings file.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Shape::Window => "window",
            Shape::Square => "square",
            Shape::Portrait => "portrait",
            Shape::Vertical => "vertical",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Shape> {
        Shape::ALL.into_iter().find(|s| s.key() == key)
    }

    /// Its name in the Video button's menu.
    fn name(self) -> String {
        match self {
            Shape::Window => tr("As the window").to_string(),
            Shape::Square => format!("{}  1:1", tr("Square")),
            Shape::Portrait => format!("{}  4:5", tr("Portrait")),
            Shape::Vertical => format!("{}  9:16", tr("Vertical")),
        }
    }

    /// How wide it is for its height (none: as the window is).
    pub(crate) fn aspect(self) -> Option<f32> {
        match self {
            Shape::Window => None,
            Shape::Square => Some(1.0),
            Shape::Portrait => Some(4.0 / 5.0),
            Shape::Vertical => Some(9.0 / 16.0),
        }
    }

    /// The size of its frame in the window when its camera is at rest: as
    /// much of `screen` as has its shape.
    fn frame(self, screen: Rect) -> Vec2 {
        match self.aspect() {
            None => screen.size(),
            Some(a) => {
                // (Never a hair taller than the window, as `w / a` can
                // come out where the height is what limits it.)
                let w = screen.width().min(screen.height() * a);
                Vec2::new(w, (w / a).min(screen.height()))
            }
        }
    }

    /// How narrow its frame is for the window: 0 as wide as it, 1 half as
    /// wide or less.
    fn narrow(self, screen: Rect) -> f32 {
        (2.0 - 2.0 * self.frame(screen).x / screen.width().max(1.0)).clamp(0.0, 1.0)
    }

    /// Where its frame is at rest: over the canvas, as far as the window
    /// lets it be.
    fn rest(self, screen: Rect, canvas: Rect) -> Rect {
        let size = self.frame(screen);
        let half = size / 2.0;
        let c = canvas.center();
        Rect::from_center_size(
            Pos2::new(
                c.x.clamp(screen.left() + half.x, (screen.right() - half.x).max(screen.left() + half.x)),
                c.y.clamp(screen.top() + half.y, (screen.bottom() - half.y).max(screen.top() + half.y)),
            ),
            size,
        )
    }

    /// What its words are laid out on, before they're drawn over the part
    /// of the window the frame shows: the window itself, or for a shape of
    /// its own a sheet of a set size at the window's corner, so that the
    /// words are as large in the video whatever size the window is.
    fn stage(self, screen: Rect) -> Rect {
        let size = match self {
            Shape::Window => screen.size(),
            // (A phone shows each of these as wide as its screen: on a
            // sheet about 540 across, 34-point words are 24 points
            // there, and 24-point ones 17.)
            Shape::Square => Vec2::new(600.0, 600.0),
            Shape::Portrait => Vec2::new(560.0, 700.0),
            Shape::Vertical => Vec2::new(540.0, 960.0),
        };
        Rect::from_min_size(screen.min, size)
    }

    fn lay(self) -> Lay {
        match self {
            Shape::Window => Lay { top: 0.0, foot: 0.0, name_w: 0.6, say_w: 0.74, sizes: [40.0, 34.0, 29.0], least: 26.0, rows: 3 },
            Shape::Square => Lay { top: 0.0, foot: 0.0, name_w: 0.74, say_w: 0.84, sizes: [34.0, 30.0, 27.0], least: 24.0, rows: 3 },
            Shape::Portrait => Lay { top: 0.0, foot: 0.0, name_w: 0.74, say_w: 0.86, sizes: [34.0, 30.0, 27.0], least: 24.0, rows: 3 },
            // (Clear of what Instagram, TikTok and YouTube put over a
            // vertical video: the account and its caption across the
            // foot, a header at the top, buttons down the right.)
            Shape::Vertical => Lay { top: 0.08, foot: 0.17, name_w: 0.74, say_w: 0.76, sizes: [34.0, 30.0, 27.0], least: 24.0, rows: 4 },
        }
    }

    /// The part of its frame under the band the step's words are on
    /// (`band` of its height, at its top), as parts of its height: where
    /// the design is, and what's being done.
    fn clear(self, band: f32) -> (f32, f32) {
        (band, 1.0 - self.lay().foot - 0.03)
    }

    /// The band across the top of its frame that the step's words are on,
    /// as a part of its height: room for the longest of `says`, so that it
    /// is as tall for the whole video, and nothing of the app is under it.
    fn band(self, ctx: &egui::Context, says: &[String]) -> f32 {
        let lay = self.lay();
        let sheet = self.stage(ctx.content_rect());
        let tall = says
            .iter()
            .map(|say| film_words(ctx, self, sheet.width(), say).rect.height())
            .fold(lay.sizes[0] * 1.2, f32::max);
        (lay.top + (tall + 2.0 * BAND_PAD) / sheet.height()).min(0.4)
    }
}

/// The room over and under the words on a video's band (points of its
/// sheet), and the band's colour.
const BAND_PAD: f32 = 16.0;
/// How long a step's words take to come in on it (seconds).
const WORDS_IN: f64 = 0.3;
const BAND: Color32 = Color32::from_rgb(12, 12, 14);

/// A step's words as a video has them: as large as leaves them three
/// lines or fewer (four, where the frame is tall and narrow). What follows
/// a line break in `say` (the tools the step uses: `film_line`) goes
/// under them, smaller and dimmer, on a line more.
fn film_words(ctx: &egui::Context, shape: Shape, across: f32, say: &str) -> std::sync::Arc<egui::Galley> {
    use egui::text::{LayoutJob, TextFormat};
    let lay = shape.lay();
    let (say, tools) = match say.split_once('\n') {
        Some((s, t)) => (s, Some(t)),
        None => (say, None),
    };
    let words = |size: f32| {
        let mut job = LayoutJob::simple(say.to_string(), crate::theme::heavy(size), Color32::WHITE, lay.say_w * across);
        if let Some(tools) = tools {
            job.append(
                &format!("\n{tools}"),
                0.0,
                TextFormat::simple(egui::FontId::proportional((size * 0.55).max(15.0)), Color32::from_gray(175)),
            );
        }
        job.halign = egui::Align::Center;
        ctx.fonts_mut(|f| f.layout_job(job))
    };
    let rows = lay.rows + usize::from(tools.is_some());
    lay.sizes.into_iter().map(words).find(|g| g.rows.len() <= rows).unwrap_or_else(|| words(lay.least))
}

/// The camera of a lesson's video: the part of the window a frame shows,
/// drawn in on what the teacher is doing and back out to the whole window
/// when the pointer has far to go or the lesson is over.
#[derive(Clone, Copy)]
struct Camera {
    shape: Shape,
    /// The middle of what it shows (window points), how many times life
    /// size, and how fast each is changing.
    c: Pos2,
    z: f32,
    vc: Vec2,
    vz: f32,
    /// What it's making for.
    to: (Pos2, f32),
    /// How close it settles on what's in hand: a note beside a control is
    /// sized to be read at that.
    near: f32,
    /// How much of the frame's height the band of the step's words has,
    /// at its top (see [`Shape::band`]); and how much of the lesson's
    /// name shows (none while what's being done is under its place).
    band: f32,
    head: f32,
    /// The window's clock when it last moved.
    seen: Option<f64>,
}

impl Camera {
    fn new(shape: Shape) -> Self {
        Camera {
            shape,
            c: Pos2::ZERO,
            z: 1.0,
            vc: Vec2::ZERO,
            vz: 0.0,
            to: (Pos2::ZERO, 1.0),
            near: 1.0,
            band: shape.lay().top + 0.12,
            head: 1.0,
            seen: None,
        }
    }

    /// The part of `screen` it shows.
    fn part(&self, screen: Rect) -> Rect {
        let size = self.shape.frame(screen) / self.z;
        let half = size / 2.0;
        let c = Pos2::new(
            self.c.x.clamp(screen.left() + half.x, (screen.right() - half.x).max(screen.left() + half.x)),
            self.c.y.clamp(screen.top() + half.y, (screen.bottom() - half.y).max(screen.top() + half.y)),
        );
        Rect::from_center_size(c, size)
    }

    /// How large a point of the sheet its words are laid out on is in the
    /// window, when it's at rest.
    fn unit(&self, screen: Rect) -> f32 {
        self.shape.frame(screen).x / self.shape.stage(screen).width()
    }

    /// Move on by a frame. `focus`: what's to be in view, and how close to
    /// come to it at most; none, with `keep`, stays as it is (between two
    /// steps), and without, makes for its frame at rest: the whole window,
    /// or as much of it as has its shape, over `rest` (the middle of the
    /// canvas). `lead`: the teacher's pointer, which a frame too narrow
    /// for the whole of `focus` goes with. `busy`: what the teacher has on
    /// screen besides (its pointer, a note), which the lesson's name gives
    /// way to.
    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, screen: Rect, rest: Pos2, lead: Pos2, focus: Option<(Rect, f32)>, keep: bool, busy: &[Rect], now: f64) {
        let first = self.seen.is_none();
        let dt = ((now - self.seen.replace(now).unwrap_or(now)) as f32).clamp(0.0, 0.1);
        let base = self.shape.frame(screen);
        let narrow = self.shape.narrow(screen);
        let clear = self.shape.clear(self.band);
        if first {
            self.c = rest;
            self.to = (self.c, 1.0);
        }
        // (The pointer has further to go than a frame of a shape of its
        // own is wide: the frame goes with it, and with as much of the way
        // ahead of it as fits.)
        let reach = Vec2::new(0.8 * base.x, 0.6 * base.y);
        let led = focus.is_some_and(|(b, _)| b.expand(2.0).contains(lead));
        let focus = focus.map(|(b, near)| {
            if self.shape != Shape::Window && b.contains(lead) && (b.width() > reach.x || b.height() > reach.y) {
                (b.intersect(Rect::from_center_size(lead, 2.0 * reach - Vec2::splat(28.0))), near)
            } else {
                (b, near)
            }
        });
        match focus {
            Some((b, near)) => {
                // (A shape made for a phone is as wide as its screen
                // there, whatever the window's size: on a panel's
                // controls it comes in until the app's own words can be
                // read on one, about 340 points of the window across. On
                // the design, which was fitted to the frame at rest, it
                // doesn't come in by itself.)
                let near = match self.shape {
                    Shape::Window => near,
                    _ if near > 1.75 => (near * base.x / NEAR_ACROSS).max(1.0),
                    _ => 1.0,
                };
                // How close it would come to this: as close as asked, or
                // as lets all of it be seen. A little closer than the
                // whole isn't worth coming in for.
                let want = near
                    .min((0.62 + 0.2 * narrow) * base.x / b.width().max(40.0))
                    .min(0.5 * base.y / b.height().max(40.0));
                let want = if want < CAM_LEAST { 1.0 } else { want };
                // The frame it's making for; and the part of a frame
                // where work is well seen: clear of its sides, of the
                // lesson's name at the top and the step's words at the
                // foot.
                let frame = |c: Pos2, z: f32| {
                    let half = base / z / 2.0;
                    let c = Pos2::new(
                        c.x.clamp(screen.left() + half.x, (screen.right() - half.x).max(screen.left() + half.x)),
                        c.y.clamp(screen.top() + half.y, (screen.bottom() - half.y).max(screen.top() + half.y)),
                    );
                    Rect::from_center_size(c, half * 2.0)
                };
                let seen = |f: Rect| {
                    Rect::from_min_max(
                        f.lerp_inside(Vec2::new(0.07, clear.0 + 0.01)),
                        f.lerp_inside(Vec2::new(0.93, clear.1 - 0.01)),
                    )
                };
                // (In the middle of that part.)
                let middle = |z: f32| b.center() + Vec2::new(0.0, (0.5 - (clear.0 + clear.1) / 2.0) * base.y / z);
                let (c0, z0) = self.to;
                let held = frame(c0, z0);
                let whole = self.shape == Shape::Window && z0 == 1.0;
                let closer = want >= CAM_STEP * z0;
                // It moves when there's reason to, and then all the way:
                // in, when this wants it a good deal closer; across, or
                // out, when this isn't well seen where the frame is.
                // Else it stays as it is: a frame that follows every
                // small difference is never at rest.
                let next = if whole || seen(held).contains_rect(b) {
                    closer.then(|| (middle(want), want))
                } else {
                    let room = seen(held).size();
                    let z = if closer {
                        want
                    } else if b.width() <= room.x && b.height() <= room.y && want * CAM_STEP > z0 {
                        // (About as close as it is: across only. What
                        // asks for nothing closer, work on the design,
                        // is seen from further out.)
                        z0
                    } else if want < z0 && want > z0 / CAM_STEP {
                        // (Out by a step worth making, not a little.)
                        let z = z0 / CAM_STEP;
                        if z < CAM_LEAST { 1.0 } else { z }
                    } else {
                        want.min(z0)
                    };
                    // (Out at the whole, a frame of a shape of its own
                    // is back over the design where that shows this.)
                    let c = if z == 1.0 && (self.shape == Shape::Window || seen(frame(rest, 1.0)).contains_rect(b)) {
                        rest
                    } else {
                        middle(z)
                    };
                    // (A move too slight to be worth making, for what's
                    // in the frame as it is.)
                    let by = frame(c, z).center() - held.center();
                    let slight = z == z0
                        && by.x.abs() < 0.12 * held.width()
                        && by.y.abs() < 0.12 * held.height()
                        && held.shrink2(held.size() * 0.03).contains_rect(b);
                    (!slight).then_some((c, z))
                };
                if let Some(to) = next {
                    self.to = to;
                }
                // (A note is sized to be read at where it settles.)
                self.near = self.to.1;
            }
            None if !keep => {
                self.to = (rest, 1.0);
                self.near = 1.0;
            }
            None => {}
        }
        // (Eased in and out, with no overshoot: a spring at rest in about
        // a second, and a little longer drawing in or out than moving
        // across. Faster than that, a frame that moves this often is
        // unsettling to watch.)
        let spring = |x: f32, v: f32, to: f32, w: f32| {
            let f = 1.0 + 2.0 * dt * w;
            let (hoo, hhoo) = (dt * w * w, dt * dt * w * w);
            let d = 1.0 / (f + hhoo);
            ((f * x + dt * v + hhoo * to) * d, (v + hoo * (to - x)) * d)
        };
        (self.c.x, self.vc.x) = spring(self.c.x, self.vc.x, self.to.0.x, CAM_ACROSS);
        (self.c.y, self.vc.y) = spring(self.c.y, self.vc.y, self.to.0.y, CAM_ACROSS);
        let (lz, vz) = spring(self.z.ln(), self.vz, self.to.1.ln(), CAM_IN);
        (self.z, self.vz) = (lz.exp(), vz);
        if self.to.1 == 1.0 && (self.z - 1.0).abs() < 0.004 {
            (self.z, self.vz) = (1.0, 0.0);
        }
        // (The pointer is never left behind: where it gets ahead of a
        // frame this unhurried, the frame's edge goes along with it.)
        if led {
            let half = base / self.z * 0.44;
            self.c.x = self.c.x.clamp(lead.x - half.x, lead.x + half.x);
            // (And never under the band of the step's words.)
            let high = base.y / self.z * (0.5 - self.band - 0.04);
            self.c.y = self.c.y.clamp(lead.y - half.y, lead.y + half.y.min(high));
        }
        // Where what's being done is in the frame: at the top, the
        // lesson's name gives way.
        let part = self.part(screen);
        let mut head = 1.0;
        let at = |y: f32| (y - part.top()) / part.height();
        if let Some((b, _)) = focus {
            if at(b.top()) < clear.0 {
                head = 0.0;
            }
        }
        // (Its place: the middle of the frame's top.)
        let lay = self.shape.lay();
        let name = Rect::from_min_max(
            part.lerp_inside(Vec2::new(0.5 - lay.name_w / 3.0, lay.top)),
            part.lerp_inside(Vec2::new(0.5 + lay.name_w / 3.0, clear.0 - 0.04)),
        );
        if busy.iter().any(|r| r.intersects(name)) {
            head = 0.0;
        }
        self.head += (head - self.head) * (dt * 9.0).min(1.0);
    }
}

/// How quickly a video's camera moves across to what it's making for, and
/// draws in or out on it (a spring's frequency: at rest in about 4.7 over
/// it, seconds); how many times closer the next thing must want it
/// before it comes in for that (and the least it goes out by); and the
/// least it comes in from the whole at all.
const CAM_ACROSS: f32 = 4.6;
const CAM_IN: f32 = 4.0;
const CAM_STEP: f32 = 1.4;
const CAM_LEAST: f32 = 1.3;

/// How long the teacher is to be about a place, seconds of the video, for
/// the camera to come in on it: the time it takes to come in, and a
/// little at rest there.
const CAM_STAY: f64 = 1.6;

/// The part of the window an action is done in, as far as its kind says.
#[derive(Clone, Copy, PartialEq)]
enum Region {
    Canvas,
    Menu,
    Strip,
    Panel,
    /// Where the action before it was (typing, a key).
    Same,
    /// Nowhere the pointer goes (a command by its keys).
    Away,
}

fn region_of(w: &Where) -> Region {
    match w {
        Where::Object(..) | Where::Pick(_) | Where::Mm(..) | Where::Clear | Where::Connection(_) => Region::Canvas,
        Where::MenuBar(_) | Where::MenuRow(..) => Region::Menu,
        Where::Strip(..) => Region::Strip,
        Where::Screen(_) => Region::Away,
        _ => Region::Panel,
    }
}

fn region(acts: &[Act], k: usize) -> Region {
    let of = region_of;
    match &acts[k].what {
        What::Tool(_) | What::Shape(_) => Region::Strip,
        What::Menu(..) => Region::Menu,
        What::Panel(_) => Region::Panel,
        What::Click { at, .. } | What::Point(at) => of(at),
        What::Drag { from, .. } => of(from),
        What::Zoom(_) => Region::Canvas,
        What::Shortcut(..) => Region::Away,
        What::Type { .. } | What::Key(..) => match k {
            0 => Region::Same,
            _ => region(acts, k - 1),
        },
    }
}

/// About how long the teacher's pointer is to be where it is (or where
/// the glide in hand takes it) before it leaves for another part of the
/// window, seconds of the lesson: what's left of the action, whatever is
/// done next in the same place, and, after a step's last action, the
/// pause before the next step and the time its words are read in. `note`:
/// the note that's up.
fn stay(steps: &[Step], at: usize, d: &Doing, note: Option<&Tip>) -> f64 {
    let apart = |w: &Where| !matches!(region_of(w), Region::Panel | Region::Strip);
    let mut note = note.map(|t| reading(&t.text) + if t.title.is_some() { 0.8 } else { 0.0 });
    let mut t = 0.0;
    for (k, op) in d.ops.iter().enumerate() {
        match op {
            Op::Go(w) | Op::Into(w) if k > 0 && apart(w) => return t,
            Op::Zoom(..) if k > 0 => return t,
            Op::Go(_) if k > 0 => t += 0.4,
            Op::Hold(x) => t += x,
            Op::Text(s) => t += 0.11 * s.chars().count() as f64,
            Op::Tip(title, text) => note = Some(reading(text) + if title.is_some() { 0.8 } else { 0.0 }),
            Op::Read => t += note.unwrap_or(0.0),
            Op::Dwell(_) => t += 60.0,
            _ => {}
        }
    }
    let Some(step) = steps.get(at) else {
        return t;
    };
    if d.act + 1 < step.acts.len() {
        // (Something more here: at least the time that takes.)
        let (here, next) = (region(&step.acts, d.act), region(&step.acts, d.act + 1));
        let more = matches!(step.acts[d.act + 1].what, What::Type { .. } | What::Key(..))
            || (here == next && matches!(here, Region::Panel | Region::Strip));
        return if more { t + 1.5 } else { t };
    }
    match steps.get(at + 1) {
        Some(next) => t + 0.7 + (0.35 + next.say.chars().count() as f64 * 0.02).min(2.0),
        // (The lesson's end: the frame goes back out for it.)
        None => t,
    }
}

/// How much of the window a video shaped for a phone shows across, points,
/// times how close a frame of the window's own shape would come (2 on a
/// panel's control: 340 points, where the app's 13-point labels are as
/// large on a phone as 15-point words).
const NEAR_ACROSS: f32 = 680.0;

/// A video of a lesson is no longer than this, seconds: the lesson is
/// played faster for it where it has to be.
const FILM_MOST: f64 = 60.0;
/// How fast a lesson is played for its video at the least, and at the
/// most (a lesson too long for a minute even so makes a longer video).
const FILM_PACE: f64 = 1.25;
const FILM_FASTEST: f64 = 2.5;

/// About how long a step takes to show at the ordinary pace, seconds, for
/// one that hasn't been timed.
fn step_guess(step: &Step) -> f64 {
    (0.35 + step.say.chars().count() as f64 * 0.02).min(2.0)
        + step.acts.iter().map(|a| 1.8 + a.tip.as_deref().map_or(0.0, reading)).sum::<f64>()
}

/// How fast to play the rest of a lesson (from step `at`) for its video,
/// which is `so_far` seconds long: [`FILM_PACE`], or as much faster as
/// keeps the whole within [`FILM_MOST`]. `took`: how long each step took
/// when it was last shown, at the ordinary pace (0 for one never shown).
fn film_pace(steps: &[Step], took: &[f64], at: usize, so_far: f64) -> f64 {
    let left: f64 = (at..steps.len())
        .map(|k| took.get(k).copied().filter(|t| *t > 0.0).unwrap_or_else(|| step_guess(&steps[k])) + 0.7)
        .sum();
    let room = (FILM_MOST - FILM_TAIL - 1.5 - so_far).max(1.0);
    (left / room).clamp(FILM_PACE, FILM_FASTEST)
}

/// Where a lesson's video is (times by the window's own clock).
#[derive(Clone, Copy)]
enum Stage {
    /// Not begun: a notice says it's about to, until then.
    Lead(f64),
    /// The video's first picture, until then: what it's about to show,
    /// in large words on a ground of their own (see [`paint_card`]).
    Title(f64),
    /// The lesson is playing, and each frame is taken.
    Rolling,
    /// The lesson is over: its end stays on screen until then.
    Tail(f64),
}

/// How long the notice before a video is up, and how long the lesson's
/// end stays at the end of one, seconds.
const FILM_LEAD: f64 = 1.6;
const FILM_TAIL: f64 = 1.9;

/// A video's title card, seconds: its words come in, stay to be read,
/// and go; then the card itself clears from over the lesson, which has
/// begun under it (about two seconds in all, for a line of seven words). Short: it says what's coming and gets out of the way.
const CARD_IN: f64 = 0.3;
const CARD_OUT: f64 = 0.25;
const CARD_CLEARS: f64 = 0.3;

/// How long a card's words stay, once in: time to read them, within
/// bounds.
fn card_stays(words: &str) -> f64 {
    (0.6 + 0.12 * words.split_whitespace().count() as f64).clamp(0.9, 1.5)
}

/// A step's sentence as a video has it: as far as its first full stop,
/// semicolon, colon or bracket, where that leaves four words or more.
/// (A sentence and its aside are a lot to read in the time a step takes;
/// the first clause is nearly always the thing being done.)
fn film_say(say: &str) -> String {
    let cut = [". ", "; ", ": ", " ("].iter().filter_map(|m| say.find(m)).min();
    match cut {
        Some(i) if say[..i].split_whitespace().count() >= 4 => say[..i].trim_end_matches(['.', ',']).to_string(),
        _ => say.trim_end_matches('.').to_string(),
    }
}

/// The tools, commands and panels a step uses, by the names the window
/// gives them ("Pen Tool · Object › Unite"), for the person to find them
/// again by: in a video, under the step's words; on the bar, under its
/// sentence, the commands and panels (`tools` false: the tool in hand is
/// on the bar's top row). Ones the sentence already names are left out,
/// and so is a step that only clicks, drags or types. Empty when there's
/// nothing to add.
fn step_tools(step: &Step, tools: bool) -> String {
    use zigzag::i18n::trc;
    let said = step.say.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for act in &step.acts {
        let (name, word) = match &act.what {
            What::Tool(_) | What::Shape(_) if !tools => continue,
            What::Tool(t) => {
                let name = crate::glossary::tool(*t).name;
                (tr!("{tool} Tool", tool = trc("tool", name)), trc("tool", name).to_string())
            }
            What::Shape(k) => (tr!("{tool} Tool", tool = tr(k.name())), tr(k.name()).to_string()),
            What::Panel(p) => (tr!("{panel} panel", panel = tr(p.title())), tr(p.title()).to_string()),
            // (Getting ready, not what the step is about: letting go of
            // the selection before the next shape, the view drawn in or
            // put back.)
            What::Menu(_, Some(a), _) | What::Shortcut(a, ..)
                if matches!(a, Action::Deselect | Action::ZoomFit | Action::ZoomIn | Action::ZoomOut | Action::ActualSize) =>
            {
                continue
            }
            // A command (not a menu only opened), by where it is.
            What::Menu(path, Some(_), _) | What::Shortcut(_, _, path) if !path.is_empty() => {
                (path.join(" › "), path.last().cloned().unwrap_or_default())
            }
            _ => continue,
        };
        let word = plain(&word);
        if word.is_empty() || names(&said, &word) || out.contains(&name) {
            continue;
        }
        out.push(name);
    }
    out.join(" · ")
}

/// Whether `said` (lower case) has `word` in it as a word of its own
/// ("the pen", not "open").
fn names(said: &str, word: &str) -> bool {
    said.match_indices(word).any(|(i, _)| {
        let before = said[..i].chars().next_back();
        let after = said[i + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// A step's words in a video: its sentence's first clause, and on a line
/// under it the tools it uses that its words don't name.
fn film_line(step: &Step) -> String {
    let tools = step_tools(step, true);
    let say = film_say(&step.say);
    if tools.is_empty() { say } else { format!("{say}\n{tools}") }
}

/// What a video of the lesson opens on: the words given for it, or the
/// lesson's title. None where it has neither.
fn card_words(lesson: &Lesson) -> Option<String> {
    [&lesson.video_title, &lesson.title].into_iter().find(|t| !t.trim().is_empty()).map(|t| t.trim().to_string())
}

/// A video's title card over `part` of the window (what the frame shows),
/// `t` seconds after it came up: large words on a flat dark ground, the
/// wordmark's own, that rise into place, stay, and rise away; after
/// which the ground clears. False once there's nothing left of it.
fn paint_card(ctx: &egui::Context, part: Rect, words: &str, t: f64) -> bool {
    let stays = card_stays(words);
    let gone = CARD_IN + stays + CARD_OUT;
    if t >= gone + CARD_CLEARS {
        return false;
    }
    let p = ctx
        .layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("teacher's video card")))
        .with_clip_rect(part);
    let ground = Color32::from_rgb(6, 11, 23);
    let clear = (((t - gone) / CARD_CLEARS) as f32).clamp(0.0, 1.0);
    p.rect_filled(part.expand(2.0), 0.0, ground.gamma_multiply(1.0 - ease(clear)));
    if t >= gone {
        return true;
    }
    // (As large as leaves it four lines or fewer.)
    let lay = |size: f32| {
        let mut job = egui::text::LayoutJob::simple(
            words.to_string(),
            crate::theme::heavy(size * part.width()),
            Color32::WHITE,
            0.8 * part.width(),
        );
        job.halign = egui::Align::Center;
        p.layout_job(job)
    };
    let g = [0.088, 0.074, 0.062, 0.052].into_iter().map(lay).find(|g| g.rows.len() <= 4).unwrap_or_else(|| lay(0.044));
    // In: up from a little below, out of nothing. Out: on up, to nothing.
    let rise = 0.045 * part.height();
    let (shift, alpha) = if t < CARD_IN {
        let u = ease((t / CARD_IN) as f32);
        ((1.0 - u) * rise, u)
    } else if t < CARD_IN + stays {
        (0.0, 1.0)
    } else {
        let u = ease(((t - CARD_IN - stays) / CARD_OUT) as f32);
        (-u * rise, 1.0 - u)
    };
    let at = Pos2::new(part.center().x, part.center().y - g.rect.height() / 2.0 + shift);
    let mut p = p;
    p.set_opacity(alpha);
    p.galley(at, g, Color32::WHITE);
    true
}

/// What the overlay knows of the video's frame as it draws.
#[derive(Clone, Copy)]
struct Take {
    /// The part of the window the frame shows, how close in that is, and
    /// how close it settles.
    part: Rect,
    z: f32,
    near: f32,
    /// The step's words, in the window.
    words: Rect,
    /// A point of the words' sheet, in the window at rest.
    unit: f32,
    /// How wide a note may be, and how large its words, at rest.
    tip_w: f32,
    tip_size: f32,
    /// The frame isn't the window's shape.
    shaped: bool,
}

impl Run {
    /// The steps a video of the lesson is made of: all but those that
    /// had nothing to do when they were last shown (all of them, if that
    /// would leave none).
    pub(crate) fn worth_filming(&self) -> Vec<usize> {
        let all = 0..self.lesson.steps.len();
        // (Nor the steps that only say or point something out: a video
        // is of the thing being done.)
        let shows = |k: &usize| {
            let acts = &self.lesson.steps[*k].acts;
            !self.nothing.get(*k).copied().unwrap_or(false) && acts.iter().any(|a| !matches!(a.what, What::Point(_)))
        };
        let kept: Vec<usize> = all.clone().filter(shows).collect();
        if kept.is_empty() { all.collect() } else { kept }
    }

    /// The lesson as its video shows it: each step as it was given, and
    /// how long it took. `as_shown` false: without the teacher's own
    /// mistakes. A step that says what it `fixes` is left out, and the
    /// step it puts right is done the way the fix says it should have
    /// been. The flag is whether any step was so replaced (such a lesson
    /// has never been played: if it can't be, the video is of the lesson
    /// as shown).
    pub(crate) fn film_steps(&self, as_shown: bool) -> (Vec<Value>, Vec<f64>, bool) {
        let steps = &self.lesson.steps;
        let mut given: Vec<Option<Value>> = steps.iter().map(|s| Some(s.given.clone())).collect();
        let mut fixed = false;
        if !as_shown {
            for (k, s) in steps.iter().enumerate() {
                let Some(f) = s.given.get("fixes").filter(|f| f.is_object()) else { continue };
                let Some(t) = f["step"].as_u64().map(|t| t as usize - 1).filter(|t| *t < k) else { continue };
                let Some(Value::Object(was)) = &given[t] else { continue };
                let mut right = was.clone();
                right.insert("do".into(), f["do"].clone());
                if let Some(say) = f["say"].as_str().filter(|x| !x.trim().is_empty()) {
                    right.insert("say".into(), say.into());
                }
                given[t] = Some(Value::Object(right));
                given[k] = None;
                fixed = true;
            }
        }
        let kept: Vec<usize> = self.worth_filming().into_iter().filter(|k| given[*k].is_some()).collect();
        let took = kept.iter().map(|k| self.took.get(*k).copied().unwrap_or(0.0)).collect();
        let out = kept
            .iter()
            .map(|k| {
                let mut v = given[*k].take().unwrap();
                if let Some(o) = v.as_object_mut() {
                    o.remove("fixes");
                }
                v
            })
            .collect();
        (out, took, fixed)
    }
}

/// The window as the person had it before a lesson: their tool, and their
/// panels (which were open, where, and what was folded).
struct Was {
    tool: Tool,
    dock: crate::dock::DockState,
    folds: std::collections::BTreeMap<String, bool>,
}

#[derive(Default)]
pub struct Teach {
    drawing: Option<drawing::Drawing>,
    /// The floating tool options, measured while drawing this frame.
    pub(crate) options_rect: Option<Rect>,
    shared: Arc<Mutex<Shared>>,
    plugged: bool,
    /// The accessibility tree is on for the lesson's sake alone.
    our_tree: bool,
    /// An agent asking what's on screen (gui_guide's `screen`): its call,
    /// held the few frames it takes to read the window, and how many of
    /// them have gone by. And whether the tree is on for that alone.
    pub(crate) look: Option<(Parked, u8)>,
    /// The Agent panel was put away as the lesson began (the canvas has
    /// the room, and the lesson the person's eye): it comes back when the
    /// lesson is closed.
    pub(crate) agent_away: bool,
    /// What the person had before the lesson: what End on its bar puts
    /// back.
    was: Option<Was>,
    /// The person ended the lesson with End while its agent was still at
    /// work: no more of it is shown until they ask for something again.
    pub(crate) ended: bool,
    look_tree: bool,
    /// When the window was last drawn, and how many times the app has
    /// ticked since without drawing it (it goes on ticking while the
    /// window is covered, minimised or on another desktop: then a lesson
    /// can't play, nor the window be read, and whoever asked is told).
    drawn: Option<std::time::Instant>,
    undrawn: u32,
    pub(crate) open: Option<Run>,
    pub(crate) parked: Option<Parked>,
    /// A lesson being rehearsed out of sight before it's shown, the call
    /// that asked for it waiting (see [`rehearse`]).
    pub(crate) rehearsal: Option<rehearse::Rehearsal>,
    /// What the open lesson was first rehearsed from (the design and the
    /// window as they were before its first step), kept while it's open:
    /// steps that join it are rehearsed from there, behind the ones before
    /// them.
    pub(crate) origin: Option<rehearse::Origin>,
    /// The open lesson, rehearsed out of sight after it began, where it
    /// had no rehearsal of its own (see `rehearse::Ahead`); and whether
    /// that's been tried for it.
    pub(crate) ahead: Option<rehearse::Ahead>,
    /// The person's been asked for (the app's icon), for the window a call
    /// that reads the screen waits on.
    look_called: bool,
    /// The lesson's bar collapsed into the canvas's corner: its step and
    /// that step's words alone (kept for the lessons after).
    pub(crate) collapsed: bool,
    /// How fast the lesson's clock goes against the window's, as of the
    /// last tick (its speed, a video's, a rehearsal's, Next's hurry).
    pace: f64,
    ahead_tried: bool,
    /// The step Next was last pressed in that the rehearsal behind the
    /// lesson had reached (its end was tried, once): see `rehearse_ahead`.
    pub(crate) skip_tried: Option<usize>,
    /// A step that couldn't be shown, which no call was waiting to hear
    /// of (the lesson's agent had been answered, and is writing the next
    /// steps): said to its next call.
    pub(crate) untold: Option<String>,
    /// A row of an open menu the teacher is looking for (its name, plain,
    /// and when it was asked for): a menu longer than the window has room
    /// for is scrolled to it.
    pub(crate) menu_reveal: Option<(String, f64)>,
    /// Where the teacher's pointer is, this frame.
    pointer: Pos2,
    /// The lesson's video, being made out of sight (see [`unseen`]).
    pub(crate) making: Option<unseen::Making>,
    /// How the last video made of this window went.
    filmed: Option<Filmed>,
    /// A `teach` call that came while a step of another lesson was being
    /// shown, and isn't more of that lesson: taken once the step is over.
    pub(crate) held: Option<crate::mcp::Call>,
    /// (For the tests: the lesson started next is beside the design from
    /// its first step, as one is after Split is pressed on its bar.)
    #[cfg(test)]
    pub(crate) beside_next: bool,
    /// This is the copy that rehearses: the lesson is played through at a
    /// rehearsal's speed.
    pub(crate) rehearsing: bool,
    /// The step the last rehearsal stopped at, as it was said to the agent
    /// (the same again, and the lesson is shown for the window to judge).
    pub(crate) rehearsal_failed: Option<String>,
    /// How the last rehearsal went (none: there was none, or it couldn't
    /// be made).
    pub(crate) rehearsed: Option<rehearse::Report>,
    /// What the last rehearsal's steps left on the canvas, until it's
    /// said to the agent that gave them; and what that agent was last
    /// told is there (it's told what's new since).
    pub(crate) drew: Option<rehearse::Look>,
    pub(crate) told: Option<Vec<rehearse::Drawn>>,
    /// A lesson drafted out of sight and not yet shown: `teach` with
    /// `show_draft` shows it as it was drafted.
    draft: Option<(Source, Value)>,
    /// Its rehearsal's folder, with how each step left the design: the
    /// lesson's own once it's shown (see `rehearse::Origin`).
    pub(crate) draft_dir: Option<rehearse::Origin>,
    /// The folder the lesson about to start was rehearsed in, when it's
    /// started as drafted: its own once it has (closing the one before it
    /// clears that one's).
    pub(crate) origin_next: Option<rehearse::Origin>,
    /// A lesson starts paused (it waits after each step, as one paused
    /// from its bar does): in the copy that makes a video, which plays it
    /// itself, and in tests that take one a step at a time.
    pub(crate) start_paused: bool,
    /// (Tests) The app to rehearse with, the tests not being one.
    #[cfg(test)]
    pub(crate) rehearse_with: Option<std::path::PathBuf>,
    /// Where the pointer was left, for the next lesson to set off from.
    left_at: Option<Pos2>,
    /// Lessons that are over, kept for their cards to open again (see
    /// [`kept`]); and how many steps each card's has, as looked for on
    /// disk (none: no longer kept).
    pub(crate) kept: Vec<kept::Kept>,
    pub(crate) kept_seen: HashMap<String, Option<usize>>,
    /// Serialized background writer for kept lessons (avoids concurrent races
    /// on `start.svg` and `lesson.json.part`).
    pub(crate) kept_writer: Option<std::sync::mpsc::Sender<(std::path::PathBuf, String, Document, Value)>>,
    /// A card whose picture is due (see `teach_picture_tick`); pictures
    /// made (PNG), and being made, by card; and their textures.
    pub(crate) picture_due: Option<String>,
    /// Talking to the teacher from the lesson's bar (see [`ask`]).
    pub(crate) ask: ask::Ask,
    /// The keys held for the place being found for the pointer.
    locating_mods: Modifiers,
    pub(crate) pictures: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    pub(crate) pictures_making: Arc<Mutex<std::collections::HashSet<String>>>,
    /// `make_picture` calls whose pictures are being made (teach/picture.rs).
    pub(crate) making_pictures: Vec<picture::Making>,
    /// The picture the lesson being written is drawn over (teach/early.rs).
    pub(crate) early: Option<early::Early>,
    /// (Tests) Where made pictures are kept.
    #[cfg(test)]
    pub(crate) test_pictures: Option<std::path::PathBuf>,
    pub(crate) picture_tex: HashMap<String, Option<(egui::TextureHandle, Color32)>>,
    /// (Tests) Where lessons are kept, the tests having no settings folder.
    #[cfg(test)]
    pub(crate) kept_at: Option<std::path::PathBuf>,
    /// The person has asked for something since the lesson that's open
    /// was given: what's taught next is a lesson of its own.
    pub(crate) asked_anew: bool,
    /// The lesson opens a menu: on a Mac, where the menus are the
    /// system's, they're drawn in the window too while it's open.
    menus: bool,
    /// Panels shown outright, the way to them by hand having failed.
    #[cfg(test)]
    forced: u32,
    pub(crate) split: Option<Split>,
    /// Changes of side, of every split there has been: tells the
    /// stitches drawn beside apart from any drawn there before.
    turns: u64,
    /// A step of a lesson given beside the person's design worked on
    /// their files or documents, which is never done to the copy: their
    /// own was brought back to the front, and the lesson is over.
    left: bool,
    /// A step of the lesson itself opened or made a document, or went to
    /// another: the lesson goes on there.
    moved: bool,
    /// A command a step runs by its key, run once the frame's step is put
    /// back in `open`: what it does to the person's files or documents
    /// finds the lesson there, as a menu's row pressed does.
    run_next: Option<Action>,
    /// Another document is in front: the lesson waits on its own, out of
    /// sight, until the person is back there.
    away: bool,
    /// The file the command a step is about to choose takes as picked,
    /// in place of the system's dialog (see [`Act::file`]).
    pub(crate) file: Option<std::path::PathBuf>,
    /// The lesson's clock, seconds: the window's, at the speed the lesson
    /// is played at, and stopped while the lesson waits for something
    /// (a file to be chosen, a trace). Every time in a lesson is by it.
    clock: f64,
    /// The window's clock when the lesson's was last moved on.
    ticked: Option<f64>,
    /// The canvas's room, both panes of a split.
    area: Option<Rect>,
    /// The window's context, as of the lesson's last frame.
    ctx: Option<egui::Context>,
    /// The lesson is being saved as a video.
    pub(crate) film: Option<Filming>,
    /// A video that's been taken, its file still being finished.
    film_saving: Option<crate::film::Saving>,
    /// Capture mode's own video of a lesson has been asked for (see
    /// `ZIGZAG_CAPTURE_LESSON` in [`crate::capture`]).
    film_scripted: bool,
}

impl Teach {
    /// The teacher has the pointer (a step is being carried out).
    pub fn acting(&self) -> bool {
        self.open.as_ref().is_some_and(|r| matches!(r.state, State::Acting(_)))
    }

    /// A step is paused mid-action (e.g. Pause or Ask opened mid-step).
    pub fn frozen(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|r| r.frozen && r.down.is_none() && matches!(r.state, State::Acting(_)) && self.film.is_none())
    }

    /// The window's menus are to be drawn in it (see `menus`).
    pub fn menus(&self) -> bool {
        self.menus && !self.away
    }

    /// The lesson is on another document than the one in front.
    #[cfg(test)]
    pub fn away(&self) -> bool {
        self.away
    }

    /// In a split, the teacher's copy of the design is the document in
    /// front, in the person's own design's place.
    pub fn copy_in_front(&self) -> bool {
        self.split.as_ref().is_some_and(|s| s.teacher_live)
    }

    /// The window is the teacher's for now: nothing else is done in it.
    pub fn busy(&self) -> bool {
        self.acting() || self.copy_in_front()
    }

    pub(crate) fn bar_bottom(&self) -> Option<f32> {
        let bar = self.open.as_ref()?.bar;
        (!self.away && bar.is_positive()).then_some(bar.bottom())
    }

    /// `at` is on the lesson's bar.
    pub fn bar_at(&self, at: Pos2) -> bool {
        !self.away && self.open.as_ref().is_some_and(|r| r.bar.contains(at))
    }

    /// The lesson is given beside the person's own design.
    pub fn beside(&self) -> bool {
        self.split.is_some() && !self.away && self.film.is_none()
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The lesson waits for the person (and, beside their own design,
    /// theirs is the one in front).
    #[cfg(test)]
    fn waiting(&self) -> bool {
        self.open.as_ref().is_some_and(|r| matches!(r.state, State::Idle)) && !self.copy_in_front()
    }

    /// The step in hand (from 1) and how many, for what's said of it.
    #[cfg(test)]
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.open.as_ref().map(|r| ((r.at + 1).min(r.lesson.steps.len()), r.lesson.steps.len()))
    }

    /// Why the lesson stopped, if a step couldn't be shown.
    pub(crate) fn failure(&self) -> Option<&str> {
        match &self.open.as_ref()?.state {
            State::Failed(why) => Some(why),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn finished(&self) -> bool {
        self.open.as_ref().is_some_and(|r| matches!(r.state, State::Done))
    }

    /// The controls on screen last frame.
    fn seen(&self) -> Vec<Seen> {
        self.shared.lock().map(|s| s.seen.clone()).unwrap_or_default()
    }
}

/// How a hand moves a mouse from rest to rest: off slowly, quickest in
/// the middle, slowing onto the target (the least-jerk curve).
fn ease(t: f32) -> f32 {
    t * t * t * (10.0 - 15.0 * t + 6.0 * t * t)
}

/// Seconds a hand takes to move the pointer `far` points: longer the
/// farther, but not in proportion (Fitts's law, for a target the size of
/// a button), and slower with the button held, when it's dragging.
fn travel(far: f32, dragging: bool) -> f64 {
    let t = 0.32 + 0.21 * (1.0 + far as f64 / 36.0).log2();
    (if dragging { t * 1.5 + 0.2 } else { t }).min(2.2)
}

/// Where the pointer is, `t` of the way from `from` to `to`: not along a
/// ruler's edge but bowed a little to one side, as an arm swings it.
fn along(from: Pos2, to: Pos2, t: f32, dragging: bool) -> Pos2 {
    let d = to - from;
    let far = d.length();
    if dragging || far < 24.0 {
        // (A drag is as straight as it's meant: it draws.)
        return from.lerp(to, t);
    }
    // Bowed toward the side the hand sweeps from, the more the longer.
    let side = Vec2::new(-d.y, d.x) / far * if d.x >= 0.0 { -1.0 } else { 1.0 };
    let bow = (far * 0.11).min(46.0);
    from.lerp(to, t) + side * bow * (4.0 * t * (1.0 - t))
}

/// Whether a `teach` call says more steps follow it.
pub(crate) fn more_follows(args: &Value) -> bool {
    flag(args, "more")
}

/// How fast the rest of a step goes once Next is pressed in it: as many
/// times the pace it's taught at.
const RUSH: f64 = 12.0;

/// Seconds to read `text`.
fn reading(text: &str) -> f64 {
    (1.2 + text.chars().count() as f64 * 0.045).min(9.0)
}

impl Run {
    /// The step the bar is about: the one being done, or the next. Beside
    /// the person's own design, the one just shown, while it's their turn.
    fn shown(&self, beside: bool) -> usize {
        let at = if self.their_turn(beside) { self.at - 1 } else { self.at };
        at.min(self.lesson.steps.len() - 1)
    }

    /// A step was shown beside the person's design, and it's theirs to do.
    /// The teacher's pointer is in the window: while there's a step
    /// still to show, or one that stopped. Not once the lesson is done.
    fn pointer_shows(&self) -> bool {
        !matches!(self.state, State::Done)
    }

    fn their_turn(&self, beside: bool) -> bool {
        beside && self.at > 0 && matches!(self.state, State::Idle)
    }

    /// Back has a step to go back to.
    fn can_go_back(&self) -> bool {
        let to = if matches!(self.state, State::Acting(_)) { self.at } else { self.at.wrapping_sub(1) };
        self.before.iter().any(|(k, _)| *k == to)
    }

    fn press(&mut self, b: PointerButton, pressed: bool, now: f64) {
        self.events.push(egui::Event::PointerButton {
            pos: self.pointer,
            button: b,
            pressed,
            modifiers: self.mods,
        });
        self.down = pressed.then_some(b);
        if pressed {
            self.rings.push((self.pointer, now));
        }
    }

    /// How the step being shown ended when it was shown through before,
    /// where it's the same step from the same design.
    fn ended_from_here(&self) -> Option<&Ended> {
        let k = self.at;
        let from = self.before.iter().find(|(s, _)| *s == k)?.1.playback_key();
        let given = &self.lesson.steps.get(k)?.given;
        self.ended.iter().find(|e| e.step == k && e.from == from && e.given == *given)
    }

    /// Let go of whatever is held: the button, the modifier keys.
    fn let_go(&mut self, now: f64) {
        self.frozen = false;
        if let Some(b) = self.down {
            self.press(b, false, now);
        }
        if self.mods != Modifiers::NONE {
            self.events.push(egui::Event::ModifiersChanged(Modifiers::NONE));
        }
        self.mods = Modifiers::NONE;
        if let Some(k) = self.keys.as_mut() {
            k.held = false;
        }
    }
}

/// The layer a control is drawn on (the window itself, a window or a
/// dialog over it, a popup), where the window knows it.
fn layer_of(ctx: &egui::Context, s: &Seen) -> Option<egui::LayerId> {
    if s.id == 0 {
        return None;
    }
    // (A node is named by its widget's id: this is that id again.)
    #[allow(unsafe_code)]
    let id = unsafe { egui::Id::from_high_entropy_bits(s.id) };
    ctx.read_response(id).map(|r| r.layer_id)
}

/// "all 5 steps were", "its one step was": how many were carried out.
fn steps_shown(n: usize) -> String {
    if n == 1 { "its one step was".to_string() } else { format!("all {n} steps were") }
}

/// A number's box named by nothing but its unit.
fn is_unit(label: &str) -> bool {
    matches!(label.trim(), "mm" | "in" | "cm" | "°" | "%" | "×" | "pt" | "st" | "s")
}

/// None of the control shows: it's scrolled out of the list or the column
/// it's in.
fn clipped_away(ctx: &egui::Context, s: &Seen) -> bool {
    if s.id == 0 {
        return false;
    }
    #[allow(unsafe_code)]
    let id = unsafe { egui::Id::from_high_entropy_bits(s.id) };
    ctx.read_response(id).is_some_and(|r| !r.interact_rect.is_positive())
}

/// What lies over a control, if something does (a window, a dialog, a
/// popup that's open): a press there would go to that, not to it.
fn covered(ctx: &egui::Context, s: &Seen) -> Option<egui::LayerId> {
    let over = over_at(ctx, s.rect.center())?;
    (!on_layer(ctx, s, over)).then_some(over)
}

/// Whether a control is on layer `l`: by the layer it's drawn on, or,
/// where the window doesn't know it by its id, by lying within `l`'s frame
/// with `l` the layer in front there.
fn on_layer(ctx: &egui::Context, s: &Seen, l: egui::LayerId) -> bool {
    match layer_of(ctx, s) {
        Some(own) => own == l,
        None => {
            let c = s.rect.center();
            ctx.memory(|m| m.area_rect(l.id)).is_some_and(|r| r.contains(c)) && over_at(ctx, c) == Some(l)
        }
    }
}

/// What floats over the window at `at` and would take a press there: a
/// window, a popup, a panel pulled out of its dock; or, anywhere, a
/// dialog that has to be answered first. Not the lesson's own bar.
fn over_at(ctx: &egui::Context, at: Pos2) -> Option<egui::LayerId> {
    // (The window itself is no layer of the kind asked about here: over
    // it alone, the answer is none, or the dialog that holds it off.)
    ctx.layer_id_at(at)
        .or_else(|| ctx.memory(|m| m.top_modal_layer()))
        .filter(|l| l.order != egui::Order::Background && l.id != bar_layer())
}

/// A label, cut to its first `n` letters where it's longer (a line of a
/// list is a sentence or two).
fn short(label: &str, n: usize) -> String {
    if label.chars().count() <= n {
        return label.to_string();
    }
    format!("{}…", label.chars().take(n).collect::<String>().trim_end())
}

/// The lesson bar's layer (a menu's rows are in another, over it).
fn bar_layer() -> egui::Id {
    egui::Id::unique("teach-bar")
}

/// The Video button's menu of shapes: the bar's own, not a window it
/// should move out of the way of (else, opened, it sends the bar to the
/// canvas's foot, the menu goes with it, and the bar comes back up, on
/// and on).
fn bar_menu() -> egui::Id {
    egui::Id::unique("teach-bar video menu")
}

/// Why a place wasn't found.
enum Miss {
    No(String),
    /// It's in a panel that isn't open to see.
    Panel(PanelId),
    /// It's there (the first), scrolled out of what's seen of its dock
    /// (the second).
    Hidden(Rect, Rect),
}

impl From<String> for Miss {
    fn from(s: String) -> Self {
        Miss::No(s)
    }
}

/// A place found on screen.
#[derive(Clone)]
enum Spot {
    Control(Rect),
    /// A control, pressed at a spot of its own.
    At(Rect, Pos2),
    Point(Pos2),
}

impl Spot {
    fn pos(&self) -> Pos2 {
        match self {
            Spot::Control(r) => r.center(),
            Spot::At(_, p) | Spot::Point(p) => *p,
        }
    }
}

/// How near the spot a lesson gives is to the first point of the shape
    /// being drawn for its click to be the one that closes it (design units).
const CLOSING: f64 = 3.0;

impl Studio {
    /// A click a lesson gives at `p` (design units), to close the shape
    /// being drawn: on its first point as it is, where the lesson gave it
    /// there. (Placed a hair off the spot the lesson gave, the first point
    /// could leave the closing click just out of its reach, and that click
    /// would add a point instead: a person clicks the point they see.)
    fn teach_closing_spot(&self, p: P) -> P {
        if self.teach_alt_click() {
            return p;
        }
        let v = &self.ws.view_tools;
        let first = match self.ws.tool {
            Tool::Curvature if v.curve.pts.len() >= 3 => v.curve.pts.first().map(|q| q.0),
            Tool::Pen if v.pen.len() >= 2 => v.pen.first().map(|a| a.p),
            _ => None,
        };
        match first {
            Some(f) if f.dist(p) <= CLOSING => f,
            _ => p,
        }
    }

    /// The click being placed is an Alt-click.
    fn teach_alt_click(&self) -> bool {
        self.teach.locating_mods.alt
    }

    /// The point (counted from 1) of the shape being drawn point by point
    /// that a click at `at` (the lesson's spot `given`) would take instead
    /// of adding one: within a click's reach of it on screen. The first
    /// point too, which a click closes the shape on, but for the click
    /// that's meant to (given on it, within a millimetre): one only near
    /// it would close the shape early.
    fn teach_crowded(&self, canvas: Rect, at: Pos2, given: P) -> Option<usize> {
        if self.teach_alt_click() {
            // (An Alt-click adds a corner: it never closes a shape.)
            return self.teach_crowded_from(canvas, at, 0);
        }
        self.teach_crowded_from(canvas, at, if self.teach_closing_spot(given) == given { 0 } else { 1 })
    }

    fn teach_crowded_from(&self, canvas: Rect, at: Pos2, skip: usize) -> Option<usize> {
        const REACH: f32 = 6.0;
        let v = &self.ws.view_tools;
        let pts: Vec<P> = match self.ws.tool {
            Tool::Curvature => v.curve.pts.iter().map(|q| q.0).collect(),
            Tool::Pen => v.pen.iter().map(|a| a.p).collect(),
            _ => return None,
        };
        pts.iter()
            .enumerate()
            .skip(skip)
            .find(|(_, p)| (self.ws.view.to_screen(canvas, **p) - at).length() <= REACH)
            .map(|(k, _)| k + 1)
    }

    /// Where a place on the canvas is on screen as the view is, in the
    /// window or out of it (none: it's no place on the canvas, or names
    /// nothing).
    fn teach_canvas_spot(&self, w: &Where) -> Option<Pos2> {
        let at = match w {
            Where::Mm(x, y) => P::new(x * 10.0, y * 10.0),
            Where::Object(name, _) | Where::Pick(name) => {
                let v = name.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::String(name.clone()));
                let b = shape_bounds(&self.ed.doc.shapes[self.resolve(Some(&v)).ok()?]);
                let (fx, fy) = match w {
                    Where::Object(_, Some(at)) => *at,
                    _ => (0.5, 0.5),
                };
                P::new(b.min.x + (b.max.x - b.min.x) * fx, b.min.y + (b.max.y - b.min.y) * fy)
            }
            _ => return None,
        };
        Some(self.ws.view.to_screen(self.ws.canvas_rect, at))
    }

    /// How far to slide the view so that `spots` on the canvas (all in
    /// `room`) are clear of what floats over it, if one of them is under
    /// something: the shortest way out that leaves them all in the room,
    /// none under it, and none under the lesson's bar. None where nothing
    /// is over them, or where no slide would do (a dialog, a window as
    /// large as the canvas).
    fn teach_clear_of(&self, ctx: &egui::Context, spots: &[Pos2], room: Rect, bar: Rect) -> Option<Vec2> {
        const CLEAR: f32 = 18.0;
        let modal = ctx.memory(|m| m.top_modal_layer());
        let (at, over) = spots.iter().find_map(|s| over_at(ctx, *s).map(|l| (*s, l)))?;
        if Some(over) == modal {
            return None;
        }
        let cover = ctx.memory(|m| m.area_rect(over.id))?.expand(CLEAR);
        let ways = [
            Vec2::new(0.0, cover.bottom() - at.y),
            Vec2::new(0.0, cover.top() - at.y),
            Vec2::new(cover.right() - at.x, 0.0),
            Vec2::new(cover.left() - at.x, 0.0),
        ];
        let bar = bar.expand(6.0);
        ways.into_iter()
            .filter(|by| {
                spots.iter().all(|s| {
                    let s = *s + *by;
                    room.contains(s) && !cover.shrink(1.0).contains(s) && !bar.contains(s)
                })
            })
            .min_by(|a, b| a.length().total_cmp(&b.length()))
    }

    /// The ops that carry out one action.
    fn teach_ops(&self, ctx: &egui::Context, act: &Act, first: Option<&str>) -> VecDeque<Op> {
        use PointerButton::{Primary, Secondary};
        let mut ops = VecDeque::new();
        // (Time to read the step's sentence before the pointer sets off.)
        // (A video is brisk, and has the step's words alone to read: no
        // notes beside what's used, and no command named as it's given.)
        let filming = self.teach.film.is_some();
        if let Some(say) = first {
            ops.push_back(Op::Hold((0.35 + say.chars().count() as f64 * 0.02).min(if filming { 0.6 } else { 2.0 })));
        }
        // (A command given its file says nothing about it: the file's
        // name is the lesson's own, often a temporary one, and means
        // nothing to the person. A video has no notes at all.)
        let text = act.tip.clone().filter(|_| !filming);
        let tip = |ops: &mut VecDeque<Op>, title: Option<String>| {
            let title = title.filter(|_| !filming);
            if filming && act.tip.is_some() {
                ops.push_back(Op::Dwell(1.1));
            }
            if text.is_some() || title.is_some() {
                ops.push_back(Op::Tip(title, text.clone().unwrap_or_default()));
            }
        };
        let file = |ops: &mut VecDeque<Op>| ops.extend(act.file.clone().map(Op::File));
        // (The pointer comes to rest on a thing before it's pressed.)
        let click = |ops: &mut VecDeque<Op>, b| {
            ops.extend([Op::Hold(0.22), Op::Down(b), Op::Hold(0.13), Op::Up(b)]);
        };
        // A spot on the canvas is in view before the pointer goes to it
        // (an object clicked wherever a click takes it is looked for as
        // the pointer arrives: see where a `Go` misses); and both ends of
        // a drag before it's begun, since the view can't be changed with
        // the button down.
        let spot = |w: &Where| matches!(w, Where::Mm(..) | Where::Object(_, Some(_)));
        let sights: Vec<Where> = match &act.what {
            What::Click { at, .. } | What::Point(at) if spot(at) => vec![at.clone()],
            What::Drag { from, to, via, .. } => std::iter::once(from)
                .chain(via)
                .chain(std::iter::once(to))
                .filter(|w| spot(w) || matches!(w, Where::Object(..)))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if !sights.is_empty() {
            ops.push_back(Op::InView(sights));
        }
        // Deselect All, from its menu or by its keys: shown as it's done
        // with the pointer, a click on a bare part of the canvas (the
        // command is what's run: with a drawing tool in hand a real click
        // there would draw).
        if let What::Menu(_, Some(Action::Deselect), _) | What::Shortcut(Action::Deselect, ..) = &act.what {
            ops.push_back(Op::Check(Action::Deselect));
            // (In a video it's only done: a trip to bare canvas before
            // every shape is time, and nothing to learn twice.)
            if filming {
                ops.push_back(Op::Run(Action::Deselect));
                return ops;
            }
            ops.push_back(Op::Go(Where::Clear));
            tip(&mut ops, None);
            ops.extend([Op::Hold(0.22), Op::Run(Action::Deselect), Op::Hold(0.3)]);
            return ops;
        }
        match &act.what {
            What::Tool(_) | What::Shape(_) => {
                let route = match &act.what {
                    What::Shape(k) => self.shape_route(*k),
                    What::Tool(t) => self.tool_route(*t),
                    _ => None,
                };
                let Some((button, row)) = route else {
                    return ops;
                };
                ops.push_back(Op::Go(Where::Strip(button, false)));
                match row {
                    None => {
                        tip(&mut ops, None);
                        click(&mut ops, Primary);
                    }
                    // Hidden behind another of its group: the flyout (a
                    // right-click, or the button held down), then its row.
                    Some(row) => {
                        click(&mut ops, Secondary);
                        ops.push_back(Op::Hold(0.3));
                        ops.push_back(Op::Go(Where::Strip(row, true)));
                        tip(&mut ops, None);
                        click(&mut ops, Primary);
                    }
                }
            }
            What::Menu(path, action, sc) => {
                if let Some(a) = action {
                    ops.push_back(Op::Check(*a));
                    if matches!(a, Action::ZoomIn | Action::ZoomOut | Action::ZoomFit | Action::ActualSize) {
                        ops.push_back(Op::View);
                    }
                }
                let mut title = path.join("  ›  ");
                // (Its keys as the menu's own row shows them.)
                if let Some(sc) = sc {
                    title = format!("{title}    {}", ctx.format_shortcut(&sc.egui()));
                }
                ops.push_back(Op::Go(Where::MenuBar(path[0].clone())));
                if path[0] == APP_MENU {
                    // The Mac's own menu, over the window where no pointer
                    // of ours goes: said, and run.
                    tip(&mut ops, Some(title));
                    ops.push_back(Op::Hold(1.1));
                    file(&mut ops);
                    ops.extend(action.map(Op::Run));
                } else {
                    // Opened as it's opened by hand: its title pressed, a
                    // submenu by resting on its row, the command pressed.
                    click(&mut ops, Primary);
                    ops.push_back(Op::Hold(0.35));
                    for (k, row) in path.iter().enumerate().skip(1) {
                        let last = k + 1 == path.len();
                        if k > 1 {
                            ops.push_back(Op::Into(Where::MenuRow(row.clone(), sc.filter(|_| last))));
                        }
                        ops.push_back(Op::Go(Where::MenuRow(row.clone(), sc.filter(|_| last))));
                        if !last {
                            // (A press opens a submenu whatever the
                            // pointer passed over on its way.)
                            click(&mut ops, Primary);
                            ops.push_back(Op::Hold(0.3));
                        }
                    }
                    tip(&mut ops, Some(title));
                    ops.push_back(Op::Hold(0.55));
                    if action.is_some() && path.len() > 1 {
                        file(&mut ops);
                        click(&mut ops, Primary);
                    }
                }
            }
            What::Panel(p) => {
                ops.push_back(Op::Go(Where::Panel(*p)));
                tip(&mut ops, None);
                ops.push_back(Op::Hold(0.6));
            }
            What::Click { at, double, right, mods } => {
                ops.push_back(Op::Mods(*mods, Some(tr("Held for the click").to_string())));
                let at = match at {
                    Where::Object(name, None) if !*double && !*right && *mods == Modifiers::NONE => {
                        Where::Pick(name.clone())
                    }
                    at => at.clone(),
                };
                let choice = matches!(at, Where::Label { .. }) && !*double && !*right && *mods == Modifiers::NONE;
                if matches!(at, Where::Label { .. }) {
                    ops.push_back(Op::Into(at.clone()));
                }
                ops.push_back(Op::Go(at));
                tip(&mut ops, None);
                if choice {
                    ops.push_back(Op::Chosen);
                }
                if *double {
                    // (Two quick presses, as a double-click is.)
                    ops.push_back(Op::Hold(0.22));
                    for _ in 0..2 {
                        ops.extend([Op::Down(Primary), Op::Hold(0.06), Op::Up(Primary), Op::Hold(0.06)]);
                    }
                } else {
                    click(&mut ops, if *right { Secondary } else { Primary });
                }
                ops.push_back(Op::Mods(Modifiers::NONE, None));
            }
            What::Drag { from, to, via, mods } => {
                ops.push_back(Op::Mods(*mods, Some(tr("Held for the drag").to_string())));
                ops.push_back(Op::Go(from.clone()));
                tip(&mut ops, None);
                ops.extend([Op::Hold(0.22), Op::Down(Primary), Op::Hold(0.25)]);
                // (Through each place on the way, the button held.)
                ops.extend(via.iter().cloned().map(Op::Go));
                ops.extend([
                    Op::Go(to.clone()),
                    Op::Hold(0.3),
                    Op::Up(Primary),
                    Op::Mods(Modifiers::NONE, None),
                ]);
            }
            What::Type { text, enter } => {
                tip(&mut ops, None);
                ops.extend([Op::Fresh, Op::Hold(0.05)]);
                ops.push_back(Op::Text(text.clone()));
                if *enter {
                    ops.extend([Op::Hold(0.25), Op::Enter(true), Op::Enter(false)]);
                }
            }
            What::Shortcut(action, sc, path) => {
                ops.push_back(Op::Check(*action));
                if matches!(action, Action::ZoomIn | Action::ZoomOut | Action::ZoomFit | Action::ActualSize) {
                    ops.push_back(Op::View);
                }
                // Its keys, large, with the command's name under them (the
                // note beside the pointer is the lesson's own, if any).
                tip(&mut ops, None);
                let sc = sc.egui();
                ops.push_back(Op::Keys(key_caps(sc.modifiers, sc.logical_key, key_signs(ctx)), path.last().cloned()));
                ops.push_back(Op::Hold(0.9));
                file(&mut ops);
                ops.push_back(Op::Run(*action));
            }
            What::Key(key, mods) => {
                tip(&mut ops, None);
                ops.push_back(Op::Keys(key_caps(*mods, *key, key_signs(ctx)), None));
                ops.extend([Op::Hold(0.3), Op::Key(*key, *mods, true), Op::Key(*key, *mods, false)]);
            }
            What::Point(at) => {
                ops.push_back(Op::Go(at.clone()));
                tip(&mut ops, None);
                ops.push_back(Op::Hold(0.6));
            }
            What::Zoom(to) => {
                ops.extend([Op::View, Op::Zoom(to.clone(), Part::Reach)]);
                tip(&mut ops, Some(tr("Zoom: pinch, or turn the mouse wheel").to_string()));
                ops.extend([Op::Hold(0.3), Op::Zoom(to.clone(), Part::Asked), Op::Hold(0.4)]);
            }
        }
        ops.push_back(Op::Hold(0.25));
        ops.push_back(Op::Read);
        ops
    }

    /// Where `w` is on screen now, or why it can't be shown.
    fn teach_locate(&mut self, ctx: &egui::Context, w: &Where, bar: Rect) -> Result<Spot, Miss> {
        let screen = ctx.content_rect();
        let canvas = self.ws.canvas_rect;
        match w {
            Where::Label { label, panel, role } => {
                let within = match panel {
                    Some(p) => Some((self.teach_panel(*p)?, p.title())),
                    None => None,
                };
                self.teach_find(ctx, label, *role, within, screen, bar).map(Spot::Control)
            }
            Where::Panel(p) => {
                self.teach_panel(*p)?;
                // Its tab, where it shares a header with others; else the
                // header.
                let (tab, head) = (
                    tr!("{panel} tab", panel = tr(p.title())),
                    tr!("{panel} panel", panel = tr(p.title())),
                );
                self.teach_find(ctx, &tab, Some(Kind::Tab), None, screen, bar)
                    .or_else(|_| self.teach_find(ctx, &head, Some(Kind::Button), None, screen, bar))
                    .map(Spot::Control)
            }
            Where::Fold(p) => {
                let head = tr!("{panel} panel", panel = tr(p.title()));
                let r = self.teach_find(ctx, &head, Some(Kind::Button), None, screen, bar)?;
                Ok(Spot::At(r, Pos2::new(r.left() + 14.0, r.center().y)))
            }
            Where::Widen(side) => {
                let name = tr("Expand Panels");
                let left = *side == crate::dock::Place::Left;
                self.teach
                    .seen()
                    .into_iter()
                    .filter(|s| s.role == accesskit::Role::Button && s.label == name)
                    .find(|s| (s.rect.center().x < screen.center().x) == left)
                    .map(|s| Spot::Control(s.rect))
                    .ok_or_else(|| Miss::No("the button that widens the panels isn't on screen".into()))
            }
            Where::MenuRow(name, sc) => {
                // A row of a menu that's open: over the rest of the window
                // (the lesson's own bar too, where it hangs that far).
                let want = plain(name);
                let keyed = sc.map(|sc| plain(&format!("{name} {}", ctx.format_shortcut(&sc.egui()))));
                // (On the menu itself: not a control of the window's that
                // the menu has come down over, which is under it there.)
                let in_menu = |s: &Seen| {
                    let c = s.rect.center();
                    let front = |l: egui::LayerId| l.order == egui::Order::Foreground && l.id != bar_layer();
                    screen.contains(c) && layer_of(ctx, s).or_else(|| ctx.layer_id_at(c)).is_some_and(front) && ctx.layer_id_at(c).is_some_and(front)
                };
                let row = self.teach.seen().into_iter().find(|s| {
                    let l = plain(&s.label);
                    (s.role == accesskit::Role::Button || Kind::MenuItem.is(s.role))
                        && (l == want || Some(&l) == keyed.as_ref())
                        && in_menu(s)
                });
                match row {
                    Some(s) if s.disabled => Err(Miss::No(format!(
                        "\"{name}\" is greyed out in the menu now (what it works on isn't selected, or isn't of the kind it's for)"
                    ))),
                    Some(s) => Ok(Spot::Control(s.rect)),
                    None => {
                        // (As the menu reads: down it, a submenu's rows
                        // after its own.)
                        let mut rows: Vec<Seen> =
                            self.teach.seen().into_iter().filter(|s| rank(s.role) < 2 && in_menu(s)).collect();
                        rows.sort_by(|a, b| {
                            (a.rect.left().round(), a.rect.top()).partial_cmp(&(b.rect.left().round(), b.rect.top())).unwrap()
                        });
                        let mut open: Vec<String> = rows.into_iter().map(|s| s.label).collect();
                        open.dedup();
                        open.truncate(40);
                        Err(Miss::No(if open.is_empty() {
                            format!("the menu didn't open for \"{name}\"")
                        } else {
                            format!("the open menu has no \"{name}\". It has: {}", open.join(", "))
                        }))
                    }
                }
            }
            Where::Layer(name) => {
                let i = self.resolve(Some(&Value::String(name.clone())))?;
                // (Its row in the list in front: Layers', or the Sequence's.)
                let list = if self.dock.showing(PanelId::Sequence) { PanelId::Sequence } else { PanelId::Objects };
                let panel = self.teach_panel(list)?;
                // Its own row, where the list has it in sight (a group's
                // row may go by the same name). Further down the list, or
                // under a group that's closed, it isn't: the teacher has
                // the list brought to it, and looks again.
                let row = self.dock_ui.layer_row(self.ed.doc.shapes[i].uid, list == PanelId::Sequence, ctx.cumulative_frame_nr());
                let Some((row, on_name)) = row else {
                    return Err(Miss::No(format!(
                        "the row of \"{}\" isn't in the {} panel's list, even scrolled to and with its group opened: click the object on the canvas instead, {{\"object\": …}}",
                        self.ed.names[i],
                        list.title()
                    )));
                };
                let within = Some((row.intersect(panel), list.title()));
                // (Pressed on its name: the middle of a narrow row, or
                // of one set in under its groups, is its Stitch Type
                // button.)
                self.teach_find(ctx, &self.ed.names[i].clone(), Some(Kind::Row), within, screen, bar)
                    .map(|r| if r.contains(on_name) { Spot::At(r, on_name) } else { Spot::Control(r) })
            }
            Where::Strip(label, flyout) => {
                let role = if *flyout { Kind::MenuItem } else { Kind::Button };
                let strip = Rect::from_min_max(
                    screen.min,
                    Pos2::new(screen.left() + crate::chrome::bars(ctx).tools, screen.bottom()),
                );
                let within = (!*flyout).then_some((strip, "tool strip"));
                self.teach_find(ctx, label, Some(role), within, screen, bar).map(Spot::Control)
            }
            Where::MenuBar(title) => {
                // In the window, where the menus are drawn there; else
                // the system's bar over it, at the window's top.
                // (Under the band of a video's words, while one is made.)
                let top = screen.top() + self.teach.film_band(screen).unwrap_or(0.0);
                let found = self.teach.seen().into_iter().find(|s| {
                    s.role == accesskit::Role::Button && s.label == *title && s.rect.top() < top + 40.0
                });
                match found {
                    Some(s) => Ok(Spot::Control(s.rect)),
                    None if title == APP_MENU => Ok(Spot::Point(Pos2::new(screen.left() + 150.0, top + 5.0))),
                    None => {
                        // (Drawn from the next frame on: looked for again.)
                        self.teach.menus = true;
                        Err(Miss::No(format!("there's no {title} menu in the menu bar")))
                    }
                }
            }
            Where::Screen(at) => Ok(Spot::Point(*at)),
            Where::Clear => {
                // (Looked for over the canvas a little way in from its
                // edges, clear of what floats over it. A design that
                // leaves none bare: where the pointer is, or the canvas's
                // middle. It's a place to show the click at, no more.)
                let open = |s: Pos2| !bar.expand(8.0).contains(s) && over_at(ctx, s).is_none();
                let tol = 6.0 * 10.0 / self.ws.view.scale as f64;
                let from = self.teach.pointer;
                let room = canvas.shrink(canvas.width().min(canvas.height()) * 0.08);
                const N: usize = 12;
                let mut spots: Vec<Pos2> = (0..N * N)
                    .map(|k| room.lerp_inside(Vec2::new(((k / N) as f32 + 0.5) / N as f32, ((k % N) as f32 + 0.5) / N as f32)))
                    .collect();
                spots.sort_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
                let bare = spots.iter().copied().find(|s| {
                    open(*s) && self.pick(self.ws.view.to_design(canvas, *s), tol).is_none() && self.handle_at(canvas, *s).is_none()
                });
                let at = bare
                    .or_else(|| canvas.contains(from).then_some(from))
                    .or_else(|| spots.into_iter().find(|s| open(*s)))
                    .unwrap_or(canvas.center());
                Ok(Spot::Point(at))
            }
            Where::Mm(x, y) => {
                let given = P::new(x * 10.0, y * 10.0);
                let at = self.ws.view.to_screen(canvas, self.teach_closing_spot(given));
                if let Some(k) = self.teach_crowded(canvas, at, given) {
                    return Err(Miss::No(format!(
                        "({x}, {y}) mm is so close to point {k} of the shape being drawn, as the view is, that a click there takes that point instead of adding one: zoom in on the part first ({{\"zoom\": {{\"mm\": [{x}, {y}], \"across_mm\": 10}}}}), or leave this point out"
                    )));
                }
                if !canvas.shrink(2.0).contains(at) {
                    return Err(Miss::No(format!(
                        "({x}, {y}) mm is outside the view: bring it in first, {{\"zoom\": {{\"mm\": [{x}, {y}], \"across_mm\": 10}}}} (or the whole design, {{\"menu\": \"View › Zoom to Fit\"}})"
                    )));
                }
                // Under the lesson's own bar (the canvas is slid from under
                // it before a spot is gone to: see `Op::InView`).
                if bar.expand(6.0).contains(at) {
                    return Err(Miss::No(format!("({x}, {y}) mm is under the lesson's bar")));
                }
                if let Some(over) = over_at(ctx, at) {
                    return Err(Miss::No(format!(
                        "({x}, {y}) mm is under {}: a press would go to that. Close it in a step before, or zoom so the spot is clear of it",
                        self.teach_over(ctx, over)
                    )));
                }
                Ok(Spot::Point(at))
            }
            Where::Connection(name) => {
                let v = name.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::String(name.clone()));
                let i = self.resolve(Some(&v))?;
                let (uid, name) = (self.ed.doc.shapes[i].uid, self.ed.names[i].clone());
                if !self.prefs.edit_connections {
                    return Err(Miss::No(
                        "connections can't be taken hold of with View › Editable Connections off: turn it on in a step before, {\"menu\": \"View › Editable Connections\"}".into(),
                    ));
                }
                if self.shows_shapes() {
                    return Err(Miss::No("the Shapes view shows no connections: {\"click\": \"Thread\"} at the foot of the window first".into()));
                }
                if !matches!(self.ws.tool, Tool::Select | Tool::Direct) {
                    return Err(Miss::No("a connection is clicked with the Select tool: {\"tool\": \"Select\"} first".into()));
                }
                let ways = self.connections();
                let Some(c) = ways.iter().find(|c| c.uid == uid && c.open && c.way.len() >= 2) else {
                    return Err(Miss::No(format!(
                        "there's no connection to {name} to take hold of: the thread is cut before it (a red mark on the canvas), or reaches it under cover, or {name} is the first of its thread. A drag there with Select would move whatever object is under the pointer. To have the thread sewn to {name} instead of cut, by hand: draw the way with the Pen (a line from where the thread leaves to where {name} starts, laid where it won't show: under what's sewn later, along an edge in a like color), select that line and {name} together, then {{\"menu\": \"Stitch › Thread Route › Route Thread Along Path\"}}. get_cuts has where each cut's ends are. A cut between parts of one object (get_cuts: same_object) has no route to give: those are saved by Connect or Blend in Stitch › Simplify Design…, or by Sew over fill in the Document panel, each of which leaves thread that shows"
                    )));
                };
                // (The middle of its longest stretch: clear of its ends
                // and of the points it turns at.)
                let (a, b) = c
                    .way
                    .windows(2)
                    .map(|w| (w[0], w[1]))
                    .max_by(|x, y| x.0.dist(x.1).partial_cmp(&y.0.dist(y.1)).unwrap())
                    .unwrap();
                let mid = P::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                self.teach_locate(ctx, &Where::Mm(mid.x / 10.0, mid.y / 10.0), bar)
            }
            Where::Pick(name) => self.teach_locate(ctx, &Where::Object(name.clone(), None), bar),
            Where::Object(name, at) => {
                let v = name.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::String(name.clone()));
                let i = self.resolve(Some(&v))?;
                let b = shape_bounds(&self.ed.doc.shapes[i]);
                let point = |fx: f64, fy: f64| {
                    P::new(b.min.x + (b.max.x - b.min.x) * fx, b.min.y + (b.max.y - b.min.y) * fy)
                };
                // Clear of what floats over the canvas (a panel, a bar).
                let open = |s: Pos2| {
                    canvas.shrink(4.0).contains(s)
                        && !bar.expand(6.0).contains(s)
                        && ctx.layer_id_at(s).is_none_or(|l| l.order == egui::Order::Background)
                };
                if let Some((fx, fy)) = at {
                    let s = self.ws.view.to_screen(canvas, point(*fx, *fy));
                    return if open(s) {
                        Ok(Spot::Point(s))
                    } else {
                        Err(Miss::No(format!("that spot on {} is out of view or under a panel", self.ed.names[i])))
                    };
                }
                // Where a click takes this object and no other: the spot
                // nearest the middle of its box that does.
                // (As the canvas takes a click: its reach, and a handle
                // of what's selected before what's under it.)
                let tol = 6.0 * 10.0 / self.ws.view.scale as f64;
                // Tried in the order a hand would aim: the middle of its
                // box and outward, for an area; along its own line, from
                // the line's middle, for a stroke (a thin line crosses
                // few spots of its box); then the other's.
                const N: usize = 9;
                let mut grid: Vec<(f64, P)> = (0..N * N)
                    .map(|k| (((k / N) as f64 + 0.5) / N as f64, ((k % N) as f64 + 0.5) / N as f64))
                    .map(|(fx, fy)| ((fx - 0.5).hypot(fy - 0.5), point(fx, fy)))
                    .collect();
                grid.sort_by(|a, b| a.0.total_cmp(&b.0));
                use zigzag::svg::Geometry;
                let lines: Vec<&Vec<P>> = match &self.ed.doc.shapes[i].geometry {
                    Geometry::Fill { rings, .. } => rings.iter().collect(),
                    Geometry::Stroke { lines, .. } => lines.iter().map(|(l, _)| l).collect(),
                };
                let mut on_line: Vec<(f64, P)> = Vec::new();
                // (Of its first few outlines: a traced shape of hundreds
                // would be hit-tested thousands of times a frame while
                // it's looked for, to no better end.)
                for l in lines.iter().filter(|l| l.len() > 1).take(12) {
                    const M: usize = 24;
                    for k in 0..M {
                        let t = (k as f64 + 0.5) / M as f64;
                        let at = t * (l.len() - 1) as f64;
                        let (j, f) = (at.floor() as usize, at.fract());
                        on_line.push(((t - 0.5).abs(), l[j] + (l[j + 1] - l[j]) * f));
                    }
                }
                on_line.sort_by(|a, b| a.0.total_cmp(&b.0));
                let stroke = matches!(self.ed.doc.shapes[i].geometry, Geometry::Stroke { .. });
                let (first, then) = if stroke { (on_line, grid) } else { (grid, on_line) };
                let found = first.into_iter().chain(then).map(|(_, p)| p).find_map(|p| {
                    let s = self.ws.view.to_screen(canvas, p);
                    (open(s) && self.pick(p, tol) == Some(i) && self.handle_at(canvas, s).is_none()).then_some(s)
                });
                found.map(Spot::Point).ok_or_else(|| {
                    Miss::No(format!(
                        "{} can't be clicked on the canvas now: it's out of view, under a panel, covered by other objects, locked or hidden. Click \"Zoom to Fit\" first, or use its row in the Layers panel ({{\"layer\": …}})",
                        self.ed.names[i]
                    ))
                })
            }
        }
    }

    /// Panel `p`'s place on screen, if it's open to see (`Miss::Panel` if
    /// it's closed, folded, behind another's tab, or its dock is: the
    /// teacher opens it first, as a person would).
    fn teach_panel(&mut self, p: PanelId) -> Result<Rect, Miss> {
        if self.dock.way_to(p).is_some() {
            return Err(Miss::Panel(p));
        }
        self.dock_ui
            .drawn_rect(self.dock.lead_of(p))
            .ok_or_else(|| Miss::No(format!("the {} panel isn't on screen", p.title())))
    }

    /// The control called `label`, of the kind asked for, inside `within`.
    fn teach_find(
        &self,
        ctx: &egui::Context,
        label: &str,
        role: Option<Kind>,
        within: Option<(Rect, &str)>,
        screen: Rect,
        bar: Rect,
    ) -> Result<Rect, Miss> {
        let want = plain(label);
        let seen = self.teach.seen();
        // What a dock holds scrolls with it: there, but out of sight.
        let view = |s: &Seen| {
            let c = s.rect.center();
            // (Above or below a dock, in the title bar or the status
            // bar, isn't in it: only what the dock itself clipped away is
            // scrolled out of it.)
            match self.dock_ui.column_at(c.x) {
                Some(col) if col.contains(c) => (true, col),
                Some(col) if clipped_away(ctx, s) => (false, col),
                _ => (screen.contains(c), screen),
            }
        };
        let here = |s: &&Seen| {
            let c = s.rect.center();
            // (Under the lesson's bar only where the bar is what's in
            // front there: a dialog or a menu opened over it isn't.)
            s.rect.is_positive()
                && !(bar.contains(c) && ctx.layer_id_at(c).is_some_and(|l| l.id == bar_layer()))
                && within.is_none_or(|(r, _)| r.contains(c))
                && (view(s).0 || self.dock_ui.column_at(c.x).is_some())
        };
        let named = |s: &&Seen| {
            let l = plain(&s.label);
            l == want || l.strip_prefix(&want).is_some_and(|rest| rest.starts_with(':'))
        };
        // (A menu's rows are buttons, in what's open in front.)
        let is = |s: &&Seen, k: Kind| {
            k.is(s.role)
                || (k == Kind::MenuItem
                    && s.role == accesskit::Role::Button
                    && layer_of(ctx, s).is_some_and(|l| l.order == egui::Order::Foreground))
        };
        let mut hits: Vec<&Seen> =
            seen.iter().filter(here).filter(named).filter(|s| role.is_none_or(|k| is(s, k))).collect();
        // Called by its name without what follows it in brackets: a thread
        // "Red" for the swatch "Red (800)", where nothing is "Red" alone.
        if hits.is_empty() {
            let short = |s: &&Seen| {
                plain(&s.label)
                    .strip_prefix(&want)
                    .is_some_and(|rest| rest.starts_with(" (") && rest.ends_with(')'))
            };
            hits = seen.iter().filter(here).filter(short).filter(|s| role.is_none_or(|k| k.is(s.role))).collect();
        }
        // A number's box is named for its unit ("mm", "°"), its row for
        // what it is: the box on the row called this.
        if hits.is_empty()
            && role == Some(Kind::Field)
            && let Some(row) = seen.iter().filter(here).filter(named).min_by_key(|s| rank(s.role))
        {
            let y = row.rect.center().y;
            hits = seen
                .iter()
                .filter(here)
                .filter(|s| Kind::Field.is(s.role) && (s.rect.center().y - y).abs() < 9.0 && s.rect.left() >= row.rect.left())
                .collect();
            hits.sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
            hits.truncate(1);
        }
        // (What a press reaches before what lies under a window, a dialog
        // or a popup that's open over it.)
        // (Out of sight in its dock, it can be scrolled to; but not while
        // a dialog that has to be answered holds the window off.)
        let modal = ctx.memory(|m| m.top_modal_layer());
        let under = |s: &Seen| {
            if view(s).0 {
                covered(ctx, s)
            } else {
                modal.filter(|m| !on_layer(ctx, s, *m) && layer_of(ctx, s).is_none_or(|l| l.order == egui::Order::Background))
            }
        };
        hits.sort_by_key(|s| (s.disabled, under(s).is_some(), !view(s).0, rank(s.role)));
        if let Some(s) = hits.first() {
            if s.disabled {
                return Err(Miss::No(format!(
                    "\"{label}\" is greyed out now (what it works on isn't selected, or isn't of the kind it's for)"
                )));
            }
            if let Some(over) = under(s) {
                return Err(Miss::No(format!(
                    "\"{label}\" is there, but under {}: a press would go to that. Close it in a step before (its own Close, Cancel or Done button, or {{\"key\": \"Escape\"}}, which may let go of the selection too: select again after)",
                    self.teach_over(ctx, over)
                )));
            }
            return match view(s) {
                (true, _) => Ok(s.rect),
                (false, col) => Err(Miss::Hidden(s.rect, col)),
            };
        }
        // What is there, for the lesson to be put right.
        let place = within
            .map(|(_, name)| match name {
                "tool strip" => " in the tool strip".to_string(),
                panel => format!(" in the {panel} panel"),
            })
            .unwrap_or_default();
        if seen.iter().filter(here).any(|s| named(&s)) {
            return Err(Miss::No(format!(
                "\"{label}\" is on screen{place}, but not as that kind of control: leave `kind` out"
            )));
        }
        // (What can be used: not what's under something open over it;
        // and what's open in front before the window behind it.)
        let mut there: Vec<(bool, &str)> = seen
            .iter()
            .filter(here)
            .filter(|s| rank(s.role) < 4 && role.is_none_or(|k| k.is(s.role)) && under(s).is_none())
            .map(|s| (!layer_of(ctx, s).is_some_and(|l| l.order != egui::Order::Background), s.label.as_str()))
            .collect();
        there.sort_unstable();
        there.dedup_by_key(|(_, l)| *l);
        // What's nearest in name, first: one of these is likely meant
        // ("Brown", where the threads are Dark Brown (058), Clay Brown…).
        let mut near: Vec<&str> =
            there.iter().map(|(_, l)| *l).filter(|l| !want.is_empty() && plain(l).contains(&want)).collect();
        near.dedup();
        near.truncate(12);
        let near = if near.is_empty() {
            String::new()
        } else {
            format!(" The nearest in name: {}.", near.join(", "))
        };
        let front = there.iter().filter(|(behind, _)| !behind).count();
        let more = there.len().saturating_sub(60);
        there.truncate(60);
        let names = there.iter().map(|(_, l)| *l).collect::<Vec<_>>().join(", ");
        // Looked for among a selection's stitch settings, which aren't
        // there for objects of several stitch types: that's said first,
        // since it's what to put right.
        let stitch = PanelId::Stitch.title();
        let mixed = match (within, self.teach_mixed()) {
            (Some((_, name)), Some((n, kinds))) if name == stitch => format!(
                " {n} objects of different stitch types are selected ({kinds}), so the Stitch panel has its Multiple tile and none of their settings: a setting's rows are there for one object, or for several of one stitch type. Select the one object first, in a step before (a click on it, or on its layer's row, takes it alone), and set one object at a time unless they share a type."
            ),
            (None, Some((n, kinds))) if front == 0 => format!(
                " (If it's a stitch setting: {n} objects of different stitch types are selected ({kinds}), and the Stitch panel has their settings only for one object, or for several of one stitch type. Select the one object first)"
            ),
            _ => String::new(),
        };
        Err(Miss::No(if there.is_empty() {
            format!("nothing called \"{label}\" is on screen{place}.{mixed}").trim_end_matches('.').to_string()
        } else {
            format!(
                "nothing called \"{label}\" is on screen{place}.{mixed}{near} What is there{}: {names}{}",
                if front > 0 { " (what's open in front first)" } else { "" },
                if more > 0 { format!(", and {more} more") } else { String::new() }
            )
        }))
    }

    // -----------------------------------------------------------------
    // Giving a lesson

    /// Open `lesson` and start playing it; or, where it's the rest of the
    /// lesson that's open, go on with that (see [`Self::teach_goes_on`]):
    /// then the step it goes on from.
    pub(crate) fn teach_start(&mut self, lesson: Lesson) -> Option<usize> {
        let anew = std::mem::take(&mut self.teach.asked_anew);
        let more = lesson.more;
        let origin_next = self.teach.origin_next.take();
        // The next steps of a lesson that was started with its first
        // ones, and is still showing them: they follow, and nothing of
        // what it's at changes.
        if !anew && self.teach_joins() {
            drop(origin_next);
            let run = self.teach.open.as_mut().unwrap();
            let from = run.lesson.steps.len();
            self.teach.menus |= lesson
                .steps
                .iter()
                .flat_map(|s| &s.acts)
                .any(|a| matches!(&a.what, What::Menu(path, ..) if path[0] != APP_MENU));
            run.lesson.steps.extend(lesson.steps);
            if run.lesson.video_title.is_empty() {
                run.lesson.video_title = lesson.video_title;
            }
            run.more = more.then(std::time::Instant::now);
            // (Kept with them, for its card.)
            self.teach_keep();
            return Some(from);
        }
        if !anew && self.teach_goes_on() {
            drop(origin_next);
            let run = self.teach.open.as_mut().unwrap();
            run.more = more.then(std::time::Instant::now);
            let from = run.at.min(run.lesson.steps.len());
            // (A step that couldn't be shown is given again, put right.)
            run.lesson.steps.truncate(from);
            run.took.truncate(from);
            run.nothing.truncate(from);
            run.lesson.steps.extend(lesson.steps);
            if run.lesson.title.is_empty() {
                run.lesson.title = lesson.title;
            }
            if run.lesson.video_title.is_empty() {
                run.lesson.video_title = lesson.video_title;
            }
            // (Played on, as from the start.)
            run.playing = !self.teach.start_paused;
            run.frozen = false;
            run.state = State::Gap(0.0);
            run.mark = None;
            run.tip = None;
            self.teach.menus = run
                .lesson
                .steps
                .iter()
                .flat_map(|s| &s.acts)
                .any(|a| matches!(&a.what, What::Menu(path, ..) if path[0] != APP_MENU));
            self.teach_keep();
            return Some(from);
        }
        // (What they had before any lesson: one given in another's place
        // goes back to the same.)
        let was = self.teach.was.take().unwrap_or_else(|| Was {
            tool: self.ws.tool,
            dock: self.dock.clone(),
            folds: self.prefs.folds.clone(),
        });
        self.teach_close(Outcome::Closed);
        self.teach.was = Some(was);
        // The conversation is put away while the lesson is open: what's
        // shown is on the canvas, and the bar says what the agent is at.
        if self.agent_showing() {
            self.toggle_agent();
            self.teach.agent_away = true;
        }
        let pointer = self.teach.left_at.unwrap_or(self.ws.canvas_rect.center());
        // (A new lesson is what the teacher answered with.)
        self.teach.ask.waiting = None;
        self.teach.ask.reply = None;
        self.teach.ask.page = None;
        self.teach.menus = lesson
            .steps
            .iter()
            .flat_map(|s| &s.acts)
            .any(|a| matches!(&a.what, What::Menu(path, ..) if path[0] != APP_MENU));
        // Practice is scoped to this lesson. A rehearsal is already a copy.
        let beside = lesson.practice && !self.teach.rehearsing && !rehearse::on();
        #[cfg(test)]
        let beside = beside || self.teach.beside_next;
        if let Some(o) = origin_next {
            self.teach.origin = Some(o);
        }
        self.teach.open = Some(Run {
            lesson,
            at: 0,
            state: State::Gap(0.0),
            playing: !self.teach.start_paused,
            before: Vec::new(),
            pointer,
            down: None,
            mods: Modifiers::NONE,
            mark: None,
            tip: None,
            rings: Vec::new(),
            keys: None,
            bar: Rect::NOTHING,
            events: Vec::new(),
            rec: self.session.rec,
            from_panel: false,
            folds: None,
            own_view: None,
            own_controls: None,
            view_back: None,
            began: 0.0,
            took: Vec::new(),
            nothing: Vec::new(),
            left_out: 0,
            rush: false,
            frozen: false,
            ended: Vec::new(),
            more: more.then(std::time::Instant::now),
            card: None,
            start: Some(self.teach_before()),
        });
        if beside {
            self.teach_split(true);
        }
        None
    }

    /// Whether a lesson given now is the rest of the one that's open: that
    /// one stopped at a step that couldn't be shown (its agent puts the
    /// step right and gives what's left), or was shown and the panel's
    /// agent is still at work on what the person asked (it gives the next
    /// part). To the person it's one lesson, its steps counted on: beside
    /// their own design too, where it goes on on the copy it was shown on.
    fn teach_goes_on(&self) -> bool {
        let Some(run) = &self.teach.open else { return false };
        if self.teach.away || self.teach.film.is_some() || run.rec != self.session.rec {
            return false;
        }
        match run.state {
            State::Failed(_) => true,
            State::Done => run.more.is_some() || (run.from_panel && self.agent.running()),
            _ => false,
        }
    }

    /// Whether a lesson given now joins the one that's open while it's
    /// still being shown: that one's agent had more steps to give.
    pub(crate) fn teach_joins(&self) -> bool {
        let Some(run) = &self.teach.open else { return false };
        run.more.is_some()
            && !self.teach.away
            && self.teach.film.is_none()
            && run.rec == self.session.rec
            && matches!(run.state, State::Acting(_) | State::Gap(_) | State::Idle)
    }

    /// End the lesson (the design stays as the lesson left it; beside the
    /// person's own, theirs is as they left it, and the copy is dropped).
    pub(crate) fn teach_end(&mut self) {
        self.teach_close(Outcome::Closed);
    }

    /// End on the lesson's bar: the lesson is over, whatever it was at (a
    /// step half shown, a video being made), and the window is as the
    /// person had it before: the tool they held, their panels as they
    /// were (the Agent panel among them), the canvas whole again and the
    /// view where it was. The design keeps what the lesson did to it, as
    /// theirs to undo; beside their own, theirs is as they left it. An
    /// agent still giving the lesson is told it's over, and more of it
    /// isn't shown until they ask for something again.
    pub(crate) fn teach_end_back(&mut self) {
        let Some(run) = &self.teach.open else { return };
        let beside = self.teach.split.is_some();
        // Over for its agent too: it would read and plan on, for minutes,
        // till it next had a step to show. (A lesson shown to its end, with
        // nothing more coming, is left to say its closing line.)
        let saying = matches!(run.state, State::Done) && run.more.is_none();
        let working = run.from_panel && self.agent.running();
        self.teach.ended = working && saying;
        let was = self.teach.was.take();
        self.teach_close(Outcome::Ended);
        if working && !saying {
            if self.teach.held.as_ref().is_some_and(|c| c.panel) {
                self.teach.held = None;
            }
            self.agent.end_lesson();
        }
        if let Some(ctx) = &self.teach.ctx {
            // (A menu or a list the lesson left open.)
            egui::Popup::close_all(ctx);
            ctx.request_repaint();
        }
        let Some(was) = was else { return };
        // (Beside their own design the tool in hand is the one they took
        // there themselves.)
        if !beside && self.ws.tool != was.tool {
            self.set_tool(was.tool);
        }
        self.dock = was.dock;
        if self.prefs.folds != was.folds {
            self.prefs.folds = was.folds;
            self.prefs.save();
        }
    }

    fn teach_close(&mut self, how: Outcome) {
        self.teach.ask = ask::Ask::default();
        self.teach_keep();
        self.teach_picture_tick(true);
        let Some(mut run) = self.teach.open.take() else { return };
        run.let_go(0.0);
        // (A video being made of it goes with it, in the window or out
        // of sight.)
        self.teach_film_drop();
        self.film_unseen_cancel();
        // (The view on its way back to what it was is there at once; and
        // one the teacher drew in or out by itself goes back, on the
        // lesson's own document.)
        if let Some((_, to, _)) = run.view_back.take()
            && self.teach.split.is_none()
            && self.session.rec == run.rec
        {
            self.ws.view = to;
        } else if let Some(to) = run.own_view.take()
            && self.teach.split.is_none()
            && self.session.rec == run.rec
        {
            self.ws.view = to;
        }
        // (Nothing of a step cut short is left for the next lesson, or
        // for the person's next file dialog.)
        self.teach.file = None;
        self.teach.left = false;
        self.teach.moved = false;
        // (A lesson closed from behind, another tab in front: none is away
        // now, and a card can open one again.)
        self.teach.away = false;
        self.teach.run_next = None;
        let own_controls = run.own_controls.take();
        self.teach.left_at = Some(run.pointer);
        if let Ok(mut s) = self.teach.shared.lock() {
            s.inject.append(&mut run.events);
            s.hold = false;
            s.down = false;
            s.watching = false;
            s.free.clear();
        }
        let (at, n) = (run.at, run.lesson.steps.len());
        self.teach_side(false);
        self.teach_answer(how, at, n);
        self.teach.split = None;
        if let Some((own, kept)) = own_controls {
            self.lesson_controls_back(&own, &kept);
        }
        self.teach.menus = false;
        self.teach.was = None;
        // Stop any in-flight `join` rehearsal before dropping `self.teach.origin`
        // so its child process doesn't lose its working directory mid-run, and
        // reply to any parked MCP caller instead of dropping its channel silently.
        self.cancel_joining_rehearsal();
        self.teach.origin = None;
        self.teach.ahead = None;
        self.teach.ahead_tried = false;
        self.teach.untold = None;
        // The conversation, back where it was (unless they've brought it
        // out again themselves).
        if std::mem::take(&mut self.teach.agent_away) && !self.agent_showing() {
            use crate::dock::{PanelId, Place};
            self.dock.reveal(PanelId::Agent);
            let place = self.dock.place_of(self.dock.lead_of(PanelId::Agent));
            if place != Place::Float && self.dock_iconic(place) {
                self.dock_ui.flyout = Some(PanelId::Agent);
            }
        }
    }

    // -----------------------------------------------------------------
    // Beside the person's own design

    /// Bring the teacher's copy to the front, or the person's own design
    /// back (see [`Split`]).
    fn teach_side(&mut self, teacher: bool) {
        if self.teach.split.as_ref().is_none_or(|s| s.teacher_live == teacher) {
            return;
        }
        if teacher {
            // Theirs is kept for recovery as it is now: nothing is written
            // while the copy is in its place (see `keep_session_at`).
            self.flush_session();
        }
        let own_mixed = self.teach_mixed().map(|(n, _)| n);
        let mut s = self.teach.split.take().unwrap();
        if teacher {
            s.own_mixed = own_mixed;
        }
        // (What this side has in hand stays with it, and the other's
        // comes with its document: see `Hand`.)
        let mine = self.teach_hand_take();
        self.swap_aside(&mut s.other);
        let theirs = std::mem::replace(&mut s.hand, mine);
        self.teach_hand_put(theirs);
        s.teacher_live = teacher;
        s.frames = 0;
        self.teach.turns += 1;
        s.due = None;
        // (Their design asked to be made the teacher's while that was in
        // front: now it's theirs that is.)
        let update = !teacher && std::mem::take(&mut s.update_own);
        let teachers = update.then(|| s.other.doc.clone());
        self.teach.split = Some(s);
        if let Some(doc) = teachers {
            self.teach_take_teachers(doc);
        }
    }

    /// The person's side of a split made the teacher's (Update, on it): at
    /// once where theirs is in front, else when it next is (the teacher
    /// isn't stopped for it).
    pub(crate) fn teach_split_update(&mut self) {
        let Some(s) = &mut self.teach.split else { return };
        if s.teacher_live {
            s.update_own = true;
            return;
        }
        let doc = s.other.doc.clone();
        self.teach_take_teachers(doc);
    }

    /// Their design, in front, made `doc` (the teacher's copy), as an edit
    /// of theirs they can undo; and from then, as theirs was when the
    /// canvas was split (turned off, the teacher's goes on in its place).
    fn teach_take_teachers(&mut self, doc: Document) {
        let _ = self.structural(|d| {
            let (path, name) = (d.path.take(), std::mem::take(&mut d.name));
            *d = doc;
            d.path = path;
            d.name = name;
            Ok(())
        });
        self.replan_soon();
        let key = lesson_key(&self.ed.doc);
        if let Some(s) = &mut self.teach.split {
            s.own_key = key;
        }
    }

    /// What the document in front has in hand, taken from the window.
    fn teach_hand_take(&mut self) -> Hand {
        let v = &mut self.ws.view_tools;
        v.pen_press = None;
        v.pen_moved = false;
        v.pen_pointer = None;
        Hand {
            tool: self.ws.tool,
            pen: std::mem::take(&mut v.pen),
            pen_base: std::mem::take(&mut v.pen_base),
            pen_continue: v.pen_continue.take(),
        }
    }

    /// The window's, for the document that has come in front: its tool as
    /// it was left (nothing finished or let go by the change: that's what
    /// taking a tool by hand does), and its path as far as it was drawn.
    fn teach_hand_put(&mut self, h: Hand) {
        if let Some(slot) = crate::flyout::Group::of(h.tool).and_then(|g| crate::flyout::slot(&mut self.ws.view_tools, g)) {
            *slot = h.tool;
        }
        self.ws.tool = h.tool;
        self.ws.borrowed = None;
        let v = &mut self.ws.view_tools;
        v.pen = h.pen;
        v.pen_base = h.pen_base;
        v.pen_continue = h.pen_continue;
        v.pen_press = None;
        v.pen_moved = false;
        v.pen_pointer = None;
    }

    /// Before a command on the person's files or documents (a save, an
    /// export, another tab): their own design back in front, if a
    /// lesson's copy is in its place. The lesson waits (its bar goes on
    /// from there), unless the command was a step of its own: such a step
    /// is never done to the copy, and ends a lesson given beside the
    /// design.
    pub(crate) fn teach_own_design(&mut self) {
        let Some(run) = &self.teach.open else { return };
        if self.teach.away {
            return;
        }
        // (The person's hands are off the window while a step is done:
        // what's asked for then is the lesson's own doing.)
        let acting = matches!(run.state, State::Acting(_));
        if self.teach.copy_in_front() {
            self.teach_side(false);
            if acting {
                self.teach.left = true;
            } else {
                self.teach_pause();
            }
        } else if acting {
            self.teach.moved = true;
        }
    }

    /// Before another document comes to the front (a tab pressed, a new
    /// one made, a file opened in one): the lesson stays with its own,
    /// paused, and is there when the person comes back to it. A step of
    /// the lesson's own that goes to another takes the lesson along.
    pub(crate) fn teach_leave_tab(&mut self) {
        self.teach_own_design();
        if self.teach.open.is_some() && !self.teach.moved && !self.teach.left && !self.teach.away {
            self.teach_pause();
            self.teach.away = true;
        }
    }

    /// The person breaks into a step for something of their own (a
    /// command of the system's menu bar on their files or documents): the
    /// step is taken back to its start, to be shown again from there.
    pub(crate) fn teach_interrupt(&mut self) {
        if self.teach.acting() && !self.teach.away {
            self.teach_back();
        }
        self.teach_pause();
        self.teach_own_design();
    }

    /// The document in front is about to be another (a file opened in its
    /// tab). A step of the lesson's own did it: the lesson goes on in what
    /// was opened. Else the lesson given on it is over.
    pub(crate) fn teach_replaced(&mut self) {
        let Some(run) = &mut self.teach.open else { return };
        let acting = matches!(run.state, State::Acting(_));
        if run.rec != self.session.rec && !self.teach.moved {
            // (Its own document is another, at the back.)
            return;
        }
        if acting && self.teach.split.is_none() {
            run.before.clear();
        } else {
            self.teach_end();
        }
    }

    /// Document `rec` is being closed: a lesson given in it goes with it.
    pub(crate) fn teach_closing(&mut self, rec: u32) {
        if self.teach.open.as_ref().is_some_and(|r| r.rec == rec) {
            self.teach_end();
        }
    }

    /// The lesson waits for the person from here (not played on).
    fn teach_pause(&mut self) {
        let Some(r) = &mut self.teach.open else { return };
        r.playing = false;
        if matches!(r.state, State::Gap(_)) {
            r.state = State::Idle;
            self.teach_answer_stepping();
        }
    }

    /// Each frame of a split: see the side whose turn it is to the front.
    /// False while the teacher is to wait a frame more for that.
    fn teach_turn(&mut self, teacher: bool, now: f64) -> bool {
        let planned = !self.ed.dirty && !self.ed.planner.pending;
        let Some(s) = &mut self.teach.split else { return true };
        s.frames = s.frames.saturating_add(1);
        if s.teacher_live == teacher {
            s.due = None;
            return s.frames > 2;
        }
        // The one in front is left with its stitches made, to be drawn
        // whole beside the other (not for long, if they're slow to make).
        let waited = now - *s.due.get_or_insert(now);
        if planned || waited > if teacher { 1.0 } else { 6.0 } {
            self.teach_side(teacher);
        } else {
            self.hurry_plan();
        }
        false
    }

    /// Give the lesson beside the person's own design, or on it.
    pub(crate) fn teach_split(&mut self, on: bool) {
        if !self.teach.is_open() || self.teach.away || on == self.teach.split.is_some() {
            return;
        }
        if on {
            // The copy is looked at as theirs is; both fitted to their
            // half, if theirs was all in view and wouldn't be in a half.
            let (b, c) = (self.design_bounds(), self.ws.canvas_rect);
            let half = Rect::from_center_size(c.center(), Vec2::new(c.width() / 2.0, c.height()));
            let inside = |r: Rect| [b.min, b.max].iter().all(|p| r.contains(self.ws.view.to_screen(r, *p)));
            let fit = !b.is_empty() && inside(c) && !inside(half);
            if fit {
                self.request_fit();
            }
            let other = self.copy_aside(fit);
            self.teach.turns += 1;
            // (The copy starts with the tool in hand, and the path being
            // drawn as far as it is: it's a copy of all of it.)
            let hand = Hand {
                tool: self.ws.tool,
                pen: self.ws.view_tools.pen.clone(),
                pen_base: self.ws.view_tools.pen_base.clone(),
                pen_continue: self.ws.view_tools.pen_continue,
            };
            let own_key = lesson_key(&self.ed.doc);
            self.teach.split = Some(Split { other, teacher_live: false, frames: 0, due: None, own_mixed: None, hand, own_key, update_own: false });
            // The teacher's pointer goes with its copy, into the left
            // half: as far across that as it was across the whole.
            let all = self.teach.area.unwrap_or(self.ws.canvas_rect);
            if let Some(run) = &mut self.teach.open
                && all.contains(run.pointer)
                && run.down.is_none()
            {
                run.pointer.x = all.left() + (run.pointer.x - all.left()) / 2.0;
                run.mark = None;
            }
        } else {
            // (And back out over the whole canvas with it.)
            let all = self.teach.area.unwrap_or(self.ws.canvas_rect);
            if let Some(run) = &mut self.teach.open
                && all.contains(run.pointer)
                && run.pointer.x <= all.center().x
                && run.down.is_none()
            {
                run.pointer.x = all.left() + (run.pointer.x - all.left()) * 2.0;
                run.mark = None;
            }
            // The lesson goes on in their own design, from here. What the
            // teacher did on its copy comes with it, where their own is
            // still as it was when the canvas was split: the copy is then
            // their design with the lesson done to it, as it would be had
            // the lesson been given on it, and the canvas keeps what was
            // drawn (as one change of theirs to undo). Where they've
            // worked on their own, that's what stays, and what the copy
            // was before its steps isn't theirs to go back to.
            self.teach_side(false);
            let split = self.teach.split.take();
            let kept = split.is_some_and(|s| self.teach_adopt(s));
            if !kept && let Some(r) = &mut self.teach.open {
                r.before.clear();
            }
        }
    }

    /// The teacher's copy becomes the person's design, Split turned off,
    /// if theirs hasn't changed since the canvas was split: with what the
    /// teacher has selected and has in hand, for the lesson to go on from.
    /// False where theirs is kept as it is.
    fn teach_adopt(&mut self, s: Split) -> bool {
        let theirs = lesson_key(&self.ed.doc);
        if theirs != s.own_key {
            return false;
        }
        let Split { other, hand, .. } = s;
        if lesson_key(&other.doc) != theirs {
            let doc = other.doc;
            let _ = self.structural(|d| {
                let (path, name) = (d.path.take(), std::mem::take(&mut d.name));
                *d = doc;
                d.path = path;
                d.name = name;
                Ok(())
            });
            self.replan_soon();
        }
        let uids: Vec<usize> = other.selected.into_iter().chain(other.multi).collect();
        let sel: Vec<usize> = (0..self.ed.doc.shapes.len()).filter(|&i| uids.contains(&self.ed.doc.shapes[i].uid)).collect();
        self.set_selection(&sel);
        let _ = self.teach_hand_take();
        self.teach_hand_put(hand);
        true
    }

    /// The side of a split that isn't in front is drawn as it was left,
    /// and nothing on it can be worked on, but it's there to be looked
    /// at: a two-finger scroll or a drag over it pans it, a pinch or a
    /// mouse's wheel zooms it where the pointer is, as on the canvas, and
    /// a double click fits what's on it to its half. (The teacher's copy,
    /// mostly: what it drew, closer or whole, while the person does the
    /// same on theirs.)
    fn teach_look_beside(&mut self, ui: &mut egui::Ui, pane: Rect) {
        let resp = ui
            .interact(pane, ui.scope_id().with("teach beside"), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab);
        let live = self.ws.view;
        let Some(split) = &mut self.teach.split else {
            return;
        };
        let was = split.other.view_or(live);
        let mut view = was;
        if let Some(at) = resp.hover_pos() {
            let (scroll, zoom) = ui.input(|i| {
                for e in &i.events {
                    if let egui::Event::MouseWheel { unit, .. } = e {
                        self.wheel = !matches!(unit, egui::MouseWheelUnit::Point);
                    }
                }
                (i.smooth_scroll_delta, i.zoom_delta())
            });
            let factor = if self.wheel { zoom * (scroll.y * 0.0015).exp() } else { zoom };
            if (factor - 1.0).abs() > 1e-4 {
                view.zoom_at(pane, at, factor);
            }
            if !self.wheel && scroll != Vec2::ZERO {
                view.center = view.center - P::new(scroll.x as f64, scroll.y as f64) * (10.0 / view.scale as f64);
            }
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            view.center = view.center - P::new(d.x as f64, d.y as f64) * (10.0 / view.scale as f64);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if resp.double_clicked() {
            let b = split.other.design().bounds();
            if !b.is_empty() {
                view.fit(pane, b.center(), (b.width() / 10.0).max(20.0), (b.height() / 10.0).max(20.0));
            }
        }
        if view.scale != was.scale || view.center.x != was.center.x || view.center.y != was.center.y {
            split.other.view_set(view);
            ui.ctx().request_repaint();
        }
    }

    /// The canvas, in a split: the teacher's copy at the left, the
    /// person's own design at the right, the one in front worked on as
    /// the canvas is and the other drawn as it was left.
    pub(crate) fn teach_canvas(&mut self, ui: &mut egui::Ui) {
        let all = ui.available_rect_before_wrap();
        self.teach.area = Some(all);
        let Some(split) = &self.teach.split else {
            self.canvas(ui);
            return;
        };
        let pal = crate::theme::pal(ui.ctx());
        let mid = all.center().x.round();
        let left = Rect::from_min_max(all.min, Pos2::new(mid, all.bottom()));
        let right = Rect::from_min_max(Pos2::new(mid + 1.0, all.top()), all.max);
        let teacher = split.teacher_live;
        let (live, beside) = if teacher { (left, right) } else { (right, left) };
        self.teach_look_beside(ui, beside);
        let Some(split) = &self.teach.split else {
            return;
        };
        let painter = ui.painter_at(all);
        painter.rect_filled(beside, 0.0, pal.desk);
        let view = split.other.view_or(self.ws.view);
        self.draw_pane(&painter, beside, &view, split.other.design(), 2, (1 << 50) + self.teach.turns);
        // (Set back a little: it isn't the one being worked on.)
        painter.rect_filled(beside, 0.0, pal.desk.gamma_multiply(0.3));
        let mut pane = ui.new_child(egui::UiBuilder::new().max_rect(live).layout(*ui.layout()));
        pane.set_clip_rect(live);
        self.canvas(&mut pane);
        ui.advance_cursor_after_rect(all);
        let painter = ui.painter_at(all);
        painter.vline(mid + 0.5, all.y_range(), Stroke::new(1.0, pal.separator));
        if teacher {
            painter.rect_stroke(left.shrink(1.0), 0.0, Stroke::new(2.0, BLUE.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        }
        // Whose is whose, at the foot of each (the bar is at the top).
        let mut update = false;
        for (pane, name, fill) in [
            (left, tr("Teacher"), BLUE),
            (right, tr("Your design"), if pal.dark { Color32::from_gray(70) } else { Color32::from_gray(105) }),
        ] {
            let g = painter.layout_no_wrap(name.to_string(), egui::FontId::proportional(11.5), Color32::WHITE);
            let r = Rect::from_min_size(
                Pos2::new(pane.left() + 10.0, pane.bottom() - 12.0 - g.size().y - 6.0),
                g.size() + Vec2::new(16.0, 6.0),
            );
            painter.rect_filled(r, r.height() / 2.0, fill);
            painter.galley(r.min + Vec2::new(8.0, 3.0), g, Color32::WHITE);
            // Beside theirs: their design made the teacher's.
            if pane == right {
                let name = tr("Update");
                let g = painter.layout_no_wrap(name.to_string(), egui::FontId::proportional(11.5), Color32::WHITE);
                let b = Rect::from_min_size(Pos2::new(r.right() + 6.0, r.top()), g.size() + Vec2::new(16.0, 6.0));
                let resp = ui.interact(b, ui.scope_id().with("teach-split-update"), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                // (The teacher's blue: it brings the teacher's side over.)
                let fill = if resp.hovered() { BLUE.gamma_multiply(1.15) } else { BLUE };
                painter.rect_filled(b, b.height() / 2.0, fill);
                painter.galley(b.min + Vec2::new(8.0, 3.0), g, Color32::WHITE);
                if resp.on_hover_text(tr("Make your design the teacher's, as it is now (Undo takes it back)")).clicked() {
                    update = true;
                }
            }
        }
        if update {
            self.teach_split_update();
        }
    }

    /// What's open over the window: each window by its title, a dialog
    /// that has to be answered, and whatever else is open in front (a
    /// popup, an open menu, a mode's bar), with its place and its layer.
    fn teach_windows(&self, ctx: Option<&egui::Context>) -> Vec<(String, Rect, Option<egui::LayerId>)> {
        // (Not the one everything is in.)
        let canvas = self.ws.canvas_rect;
        let seen = self.teach.seen();
        let mut out: Vec<(String, Rect, Option<egui::LayerId>)> = seen
            .iter()
            .filter(|s| s.role == accesskit::Role::Window && !s.rect.contains_rect(canvas))
            .map(|s| (s.label.clone(), s.rect, None))
            .collect();
        let Some(ctx) = ctx else { return out };
        // (A dialog isn't named in the tree, nor a popup.)
        let (modal, layers) = ctx.memory(|m| {
            let mut layers: Vec<(egui::LayerId, Rect)> = m
                .areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| l.order == egui::Order::Foreground && l.id != bar_layer() && l.id != bar_menu())
                .filter_map(|l| m.area_rect(l.id).map(|r| (l, r)))
                .collect();
            let modal = m.top_modal_layer();
            if let Some((l, r)) = modal.and_then(|l| m.area_rect(l.id).map(|r| (l, r)))
                && !layers.iter().any(|(k, _)| *k == l)
            {
                layers.push((l, r));
            }
            (modal, layers)
        });
        for (l, r) in layers {
            // (Something drawn on it, by which it's told it's really open.)
            if !r.is_positive() || !seen.iter().any(|s| on_layer(ctx, s, l)) {
                continue;
            }
            match out.iter_mut().find(|(_, w, _)| (w.min - r.min).length() < 6.0 && (w.max - r.max).length() < 6.0) {
                Some(w) => w.2 = Some(l),
                None => out.push((if Some(l) == modal { "A dialog".into() } else { String::new() }, r, Some(l))),
            }
        }
        out
    }

    /// What's on a layer that lies over a control, to say what's in the way.
    fn teach_over(&self, ctx: &egui::Context, over: egui::LayerId) -> String {
        let seen = self.teach.seen();
        let mut holds: Vec<&Seen> =
            seen.iter().filter(|s| on_layer(ctx, s, over) && rank(s.role) < 5 && !s.label.is_empty()).collect();
        holds.sort_by(|a, b| (a.rect.top(), a.rect.left()).partial_cmp(&(b.rect.top(), b.rect.left())).unwrap());
        let mut names: Vec<String> = Vec::new();
        for s in holds {
            let l = short(&s.label, 40);
            if !names.contains(&l) {
                names.push(l);
            }
        }
        names.truncate(6);
        let area = ctx.memory(|m| m.area_rect(over.id));
        let title = seen
            .iter()
            .find(|s| s.role == accesskit::Role::Window && area.is_some_and(|r| r.intersects(s.rect)) && !s.rect.contains_rect(self.ws.canvas_rect))
            .map(|s| s.label.clone());
        let what = match title {
            Some(t) => format!("the {t} window"),
            None if ctx.memory(|m| m.top_modal_layer()) == Some(over) => "the dialog that's open".to_string(),
            None => "what's open over it".to_string(),
        };
        if names.is_empty() { what } else { format!("{what} (with {})", names.join(", ")) }
    }

    /// What's open over the design at a lesson's end, and what mode it's
    /// left in, for the agent to teach on from: a window's controls by
    /// name.
    fn teach_left_open(&self) -> String {
        let ctx = self.teach.ctx.clone().or_else(|| self.egui_ctx.clone());
        let seen = self.teach.seen();
        let mut out = String::new();
        for (title, w, layer) in self.teach_windows(ctx.as_ref()) {
            let mut there: Vec<&Seen> = seen
                .iter()
                .filter(|s| match (layer, ctx.as_ref()) {
                    (Some(l), Some(ctx)) => on_layer(ctx, s, l),
                    _ => w.contains(s.rect.center()),
                })
                .filter(|s| rank(s.role) < 5 && !s.label.is_empty() && s.label != title)
                .collect();
            // (As it's read: its heading first.)
            there.sort_by(|a, b| (a.rect.top(), a.rect.left()).partial_cmp(&(b.rect.top(), b.rect.left())).unwrap());
            let mut names: Vec<String> = Vec::new();
            for s in there {
                let l = short(&s.label, 70);
                if !names.contains(&l) {
                    names.push(l);
                }
            }
            if names.is_empty() {
                continue;
            }
            let more = names.len().saturating_sub(40);
            names.truncate(40);
            let name = match title.as_str() {
                "" => "Something is open over the window now (a popup, a menu or a mode's bar)".to_string(),
                "A dialog" => "A dialog is open now, waiting for the person".to_string(),
                t => format!("The {t} window is open now, waiting for the person"),
            };
            out.push_str(&format!(
                " {name}: what it holds, by name, for a lesson that goes on from here: {}{}.",
                names.join(", "),
                if more > 0 { format!(", and {more} more") } else { String::new() }
            ));
        }
        if let Some(i) = self.ws.view_tools.stitch_edit.as_ref().and_then(|e| self.ed.doc.shapes.iter().position(|s| s.uid == e.uid)) {
            out.push_str(&format!(
                " Edit Stitches is still on for {} (Done on its bar leaves it, or Escape: once to let go of the points picked, once more to leave).",
                self.ed.names.get(i).map(String::as_str).unwrap_or("the object")
            ));
        }
        out
    }

    /// Those selected, where they're sewn in more than one stitch type:
    /// how many, and the types. The Stitch panel then has its Multiple
    /// tile and none of their settings (a setting's rows are there for one
    /// object, or for several of one type), which a lesson that goes to a
    /// setting has to know: its agent is told wherever that's what's in
    /// its way.
    pub(crate) fn teach_mixed(&self) -> Option<(usize, String)> {
        let subjects = self.subjects();
        let mut kinds: Vec<zigzag::params::Kind> = Vec::new();
        for &i in &subjects {
            let k = self.ed.doc.shapes[i].params.kind.unwrap_or(zigzag::params::Kind::Fill);
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        (kinds.len() > 1).then(|| {
            (subjects.len(), kinds.iter().map(|k| crate::widgets::kind_label(*k)).collect::<Vec<_>>().join(", "))
        })
    }

    /// Tell the agent how its lesson went, if it's still waiting to hear.
    fn teach_answer(&mut self, how: Outcome, at: usize, n: usize) {
        if self.teach.parked.is_none() {
            // (Its agent was answered while the steps played, to write
            // the ones that follow: it hears of this with its next call.)
            if let Outcome::Failed(why) = &how
                && self.teach.open.as_ref().is_some_and(|r| r.more.is_some())
            {
                self.teach.untold = Some(why.clone());
            }
            return;
        }
        let open = self.teach_left_open();
        let Some(p) = self.teach.parked.take() else { return };
        use crate::mcp::ToolResult;
        // Beside the person's own design, the lesson is on a copy of it.
        let beside = self.teach.split.is_some();
        let shown = steps_shown(n);
        let whole = matches!(how, Outcome::Shown) && !beside;
        let result = match how {
            Outcome::Shown if beside => ToolResult::text(format!(
                "Shown: {shown} carried out as the person watched, on a copy of the design beside their own. Their own design is theirs to do the steps on, and the lesson didn't change it (get_design reads theirs). Say in a line what they've just seen; don't repeat the steps."
            )),
            Outcome::Shown => ToolResult::text(format!(
                "Shown: {shown} carried out in the window as the person watched. The design is as the lesson left it (get_design: read it to see each value took).{open} Say in a line what they've just seen; don't repeat the steps."
            )),
            Outcome::Failed(why) if beside => ToolResult::error(format!(
                "{why} The lesson stopped there, what that step had done so far undone. It's given on a copy of the design beside the person's own, which it doesn't change (get_design reads theirs, not the copy).{open}{} Put that step right and call teach again with that step and the steps still to show, and no others: they're added to this lesson, which goes on from there on the copy. Or tell the person what stopped it.",
                if open.is_empty() { "" } else { " It stays open: the next lesson starts with it as it is." }
            )),
            Outcome::Failed(why) => ToolResult::error(format!(
                "{why} The lesson stopped there, with the steps before it done and what that step had done so far undone (the design is as it was before that step: get_design).{open}{} Put that step right and call teach again with that step and the steps still to show, and no others: they're added to this lesson, which goes on from there, its steps counted on. Or tell the person what stopped it.",
                if open.is_empty() { "" } else { " It stays open: the next lesson starts with it as it is." }
            )),
            Outcome::Stepping if beside => ToolResult::text(format!(
                "The lesson is open beside the person's own design (at step {} of {n}): the teacher shows each step on a copy, and the person does it on theirs and asks for the next. Don't call teach again unless they ask; say in a line that the lesson is theirs to step through.{}",
                (at + 1).min(n),
                // (Their own keeps what they had selected: with objects of
                // several stitch types, their Stitch panel has no settings
                // to follow a step on until they select as the step does.)
                match self.teach.split.as_ref().and_then(|s| match s.teacher_live {
                    true => s.own_mixed,
                    false => self.teach_mixed().map(|(k, _)| k),
                }) {
                    Some(k) => format!(
                        " On their own design {k} objects of different stitch types are still selected, so their Stitch panel shows Multiple and no settings until they select the one object themselves: tell them that too."
                    ),
                    None => String::new(),
                }
            )),
            Outcome::Files => ToolResult::text(format!(
                "The lesson ended at step {} of {n}: it was given beside the person's own design (Split), on a copy, and that step works on their files or documents (a save, an export, another document), which is never done to the copy. The command went to their own design. Tell them in words what's left, or that turning Split off lets a lesson go there.",
                (at + 1).min(n)
            )),
            Outcome::Away => ToolResult::text(format!(
                "The lesson ended at step {} of {n}: its document was closed. Don't start it again unless they ask.",
                (at + 1).min(n)
            )),
            Outcome::Waiting => ToolResult::text(format!(
                "The person went to another document at step {} of {n}. The lesson is kept, paused, on the document it was given in, and is theirs to go on with when they're back there. Don't call teach again unless they ask.",
                (at + 1).min(n)
            )),
            Outcome::Closed => ToolResult::text(format!(
                "The person closed the lesson at step {} of {n}. Don't start it again unless they ask.",
                (at + 1).min(n)
            )),
            Outcome::Ended => ToolResult::text(format!(
                "The person ended the lesson at step {} of {n} (End, on its bar) and went back to what they were doing: the window is theirs again, with the tool and the panels they had.{} Don't call teach again, and don't carry on with what was left of it, unless they ask: say so in a line at most.",
                (at + 1).min(n),
                if beside { " The lesson was on a copy beside their design, which it didn't change." } else { " The design is as the lesson left it (get_design)." }
            )),
            Outcome::Stepping => ToolResult::text(format!(
                "The person is taking the lesson a step at a time (at step {} of {n}), and will finish it themselves. Don't call teach again unless they ask; say in a line that the lesson is theirs to step through.",
                (at + 1).min(n)
            )),
        };
        // (With a picture of what the lesson left, to be looked at.)
        let result = if whole { self.with_look(result, true) } else { result };
        self.mcp_ui.note(&p.call.name, &p.call.args, p.at, &result);
        self.log_call(&p.call.name, &p.call.args, p.at, &result);
        let _ = p.call.reply.send(result);
    }

    /// A `teach` call that comes while a lesson has the window waits for
    /// the window, unless it's that lesson's own: its next steps, which
    /// join it, or its end.
    pub(crate) fn teach_waits_its_turn(&self, args: &Value) -> bool {
        !flag(args, "stop")
            && (args.get("from").is_some_and(|v| !v.is_null()) || self.teach.asked_anew || !(self.teach_joins() || self.teach_goes_on()))
    }

    /// The answer to a call that comes while a lesson has the window (a
    /// step being shown, or the teacher's copy in front): nothing is read
    /// or changed under the teacher's hand.
    pub(crate) fn teach_playing_answer(&self, tool: &str) -> crate::mcp::ToolResult {
        use crate::mcp::ToolResult;
        let at = self.teach.open.as_ref().map(|r| ((r.at + 1).min(r.lesson.steps.len()), r.lesson.steps.len()));
        let step = at.map(|(k, n)| format!(" (step {k} of {n})")).unwrap_or_default();
        if crate::tools::teacher_tool(tool) {
            ToolResult::text(format!(
                "A lesson is playing in the window{step}, and nothing is read while the teacher has it. There's no need to check on it or to wait: it plays to its end by itself, the person can step through it, and how it went is in gui_guide's screen topic, under `lesson`. If it was yours, finish with a line on what it shows."
            ))
        } else {
            ToolResult::error(format!(
                "A lesson is playing in the window{step}, and the design is the lesson's until it's shown: this wasn't done. Call it again when the lesson is over (gui_guide's screen topic says how far it is, under `lesson`)."
            ))
        }
    }

    fn teach_before(&self) -> Before {
        Before {
            doc: self.ed.doc.clone(),
            key: lesson_key(&self.ed.doc),
            controls: self.lesson_controls(),
            tool: self.ws.tool,
            selected: self
                .sel_indices()
                .iter()
                .filter_map(|&i| self.ed.doc.shapes.get(i).map(|s| s.uid))
                .collect(),
        }
    }

    /// gui_guide's `screen`, asked by an agent: answered in a few frames,
    /// once the window has been read (it's read only while someone asks).
    pub(crate) fn teach_look(&mut self, call: crate::mcp::Call, at: std::time::Instant) {
        if let Some((p, _)) = self.teach.look.take() {
            let _ = p.call.reply.send(crate::mcp::ToolResult::error("Asked again before it was answered.".to_string()));
        }
        self.teach.look_called = false;
        self.teach.look = Some((Parked { call, at }, 0));
        if let Some(ctx) = &self.teach.ctx {
            ctx.request_repaint();
        }
    }

    /// Whether an agent's call is waiting on the window (a lesson's, or
    /// one asking what's on screen).
    pub(crate) fn teach_asked(&self) -> bool {
        self.teach.parked.is_some() || self.teach.look.is_some()
    }

    /// From the app's own tick, which goes on while the window isn't
    /// drawn: an agent whose call waits on the window is told it's out of
    /// sight, not left to wait until its client gives up.
    pub(crate) fn teach_unseen(&mut self, ctx: &egui::Context) {
        const UNSEEN: std::time::Duration = std::time::Duration::from_secs(5);
        self.teach.undrawn += 1;
        if self.teach.undrawn < 8 || self.teach.drawn.is_some_and(|t| t.elapsed() < UNSEEN) {
            return;
        }
        const WHERE: &str = "ZigZag's window isn't in sight now (covered by other windows, minimised, hidden or on another desktop)";
        // What's on screen asked for: it waits for the window (the person
        // is often in another one while the teacher works, a picture being
        // made), the app's icon asking for them, and the teacher goes on as
        // soon as they're back; told it can't be read only near the end of
        // its client's patience.
        const LOOK_WAIT: std::time::Duration = std::time::Duration::from_secs(90);
        if self.teach.look.as_ref().is_some_and(|(p, _)| p.at.elapsed() > UNSEEN) && !self.teach.look_called {
            self.teach.look_called = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        if self.teach.look.as_ref().is_some_and(|(p, _)| p.at.elapsed() > LOOK_WAIT) {
            self.teach.look_called = false;
            let (p, _) = self.teach.look.take().unwrap();
            let result = crate::mcp::ToolResult::error(format!(
                "{WHERE}, so what's on screen can't be read. Ask the person to bring ZigZag's window into view, then ask again."
            ));
            self.mcp_ui.note(&p.call.name, &p.call.args, p.at, &result);
            self.log_call(&p.call.name, &p.call.args, p.at, &result);
            let _ = p.call.reply.send(result);
            if !self.teach.is_open()
                && let Ok(mut s) = self.teach.shared.lock()
            {
                s.watching = false;
            }
        }
        if self.teach.parked.as_ref().is_some_and(|p| p.at.elapsed() > UNSEEN)
            && let Some((at, n)) = self.teach.open.as_ref().map(|r| (r.at, r.lesson.steps.len()))
        {
            let p = self.teach.parked.take().unwrap();
            let result = crate::mcp::ToolResult::text(format!(
                "The lesson is open (at step {} of {n}), but {WHERE}, so it isn't playing: it goes on by itself as soon as the person has the window in view. Tell them the lesson is waiting for them in ZigZag's window. Don't call teach again unless they ask. How it went can be read later: gui_guide's screen topic has it under `lesson`.",
                (at + 1).min(n)
            ));
            self.mcp_ui.note(&p.call.name, &p.call.args, p.at, &result);
            self.log_call(&p.call.name, &p.call.args, p.at, &result);
            let _ = p.call.reply.send(result);
            // (The app's icon says something wants them.)
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
    }

    fn teach_look_tick(&mut self, ctx: &egui::Context) {
        let Some((_, frames)) = &mut self.teach.look else { return };
        *frames += 1;
        let n = *frames;
        let tree = {
            let mut s = self.teach.shared.lock().unwrap();
            s.watching = true;
            s.tree
        };
        if n == 1 && tree != Some(true) && !self.teach.is_open() {
            ctx.enable_accesskit();
            self.teach.look_tree = tree == Some(false);
        }
        ctx.request_repaint();
        // (A frame for the tree to be asked for, one for it to be built
        // with the panels' places kept, one for it to be read.)
        if n < 4 {
            return;
        }
        let (p, _) = self.teach.look.take().unwrap();
        let result = crate::mcp::ToolResult::json(&self.teach_screen(ctx, &p.call.args));
        self.mcp_ui.note(&p.call.name, &p.call.args, p.at, &result);
        self.log_call(&p.call.name, &p.call.args, p.at, &result);
        let _ = p.call.reply.send(result);
        if !self.teach.is_open() {
            if let Ok(mut s) = self.teach.shared.lock() {
                s.watching = false;
            }
            if std::mem::take(&mut self.teach.look_tree) {
                ctx.disable_accesskit();
            }
        }
    }

    /// What's on screen now, for an agent working a lesson out: every
    /// control in sight by the name a lesson's click takes it by, with
    /// its kind and where it is; what's chosen, and what's greyed.
    pub(crate) fn teach_screen(&mut self, ctx: &egui::Context, args: &Value) -> Value {
        use serde_json::json;
        let find = args.get("find").and_then(Value::as_str).map(plain).filter(|f| !f.is_empty());
        let screen = ctx.content_rect();
        let strip = screen.left() + crate::chrome::bars(ctx).tools;
        let bar = self.teach.open.as_ref().map_or(Rect::NOTHING, |r| r.bar);
        // (Each panel that's showing, by the one of its tabs in front; its
        // area is all of it, the part scrolled out of its column too.)
        let panels: Vec<(PanelId, Rect)> = crate::dock::ALL
            .into_iter()
            .filter(|p| self.dock.showing(*p))
            .filter_map(|p| Some((p, self.dock_ui.drawn_rect(self.dock.lead_of(p))?)))
            .collect();
        let kind = |r: accesskit::Role| match r {
            accesskit::Role::ComboBox => Some("drop-down"),
            _ => Kind::NAMES.iter().find(|(_, k)| k.is(r)).map(|(n, _)| *n),
        };
        let mut seen = self.teach.seen();
        seen.sort_by(|a, b| (a.rect.top(), a.rect.left()).partial_cmp(&(b.rect.top(), b.rect.left())).unwrap());
        // (Where each is: what's open in front, the tool strip, a panel,
        // or the rest of the window: its toolbar, task bar and tabs.)
        let mut groups: Vec<(String, Vec<Value>, Vec<(String, &'static str)>)> = Vec::new();
        for s in &seen {
            let c = s.rect.center();
            let Some(kind) = kind(s.role) else { continue };
            if !s.rect.is_positive() || !screen.contains(c) || bar.contains(c) {
                continue;
            }
            let front = layer_of(ctx, s).is_some_and(|l| l.order != egui::Order::Background);
            // (In a panel: within its column, where what's scrolled out of
            // the column lies under the toolbar or the status bar.)
            // (Or a row of the panel's own that's scrolled out: nothing
            // of it shows, where the toolbar's button there does.)
            let docked = match self.dock_ui.column_at(c.x) {
                Some(col) => col.contains(c) || clipped_away(ctx, s),
                None => false,
            };
            let panel = panels.iter().find(|(_, r)| docked && r.contains(c)).map(|(p, _)| *p);
            // (Words that aren't a control's: only where they name a row.)
            if kind == "text" && !front && panel.is_none() {
                continue;
            }
            // A number's box is named for its unit ("mm", "°"): here it
            // goes by its row's name, as a lesson's click takes it.
            let mut label = s.label.clone();
            if kind == "field" && is_unit(&label) {
                let row = seen
                    .iter()
                    .filter(|r| {
                        !Kind::Field.is(r.role)
                            && !is_unit(&r.label)
                            && (r.rect.center().y - c.y).abs() < 9.0
                            && r.rect.left() <= s.rect.left()
                            && s.rect.left() - r.rect.left() < 420.0
                    })
                    .min_by_key(|r| rank(r.role));
                match row {
                    Some(row) => label = row.label.clone(),
                    None => continue,
                }
            }
            if find.as_ref().is_some_and(|f| !plain(&label).contains(f.as_str())) {
                continue;
            }
            let group = if front {
                "open in front (a menu, a list, a window or a dialog)".to_string()
            } else if let Some(p) = panel {
                format!("{} panel", p.title())
            } else if c.x < strip {
                "tool strip".to_string()
            } else {
                "the rest of the window (toolbar, task bar, tabs, status bar)".to_string()
            };
            let at = match groups.iter().position(|g| g.0 == group) {
                Some(at) => at,
                None => {
                    groups.push((group, Vec::new(), Vec::new()));
                    groups.len() - 1
                }
            };
            let key = (label.clone(), kind);
            if groups[at].2.contains(&key) {
                continue;
            }
            groups[at].2.push(key);
            let mut one = serde_json::Map::new();
            one.insert("name".into(), json!(short(&label, 70)));
            one.insert("kind".into(), json!(kind));
            if let Some(v) = s.value.as_ref().filter(|v| matches!(kind, "field" | "slider" | "drop-down") && **v != s.label && !v.is_empty()) {
                one.insert("value".into(), json!(short(v, 70)));
            }
            if s.on {
                one.insert("on".into(), json!(true));
            }
            if s.disabled {
                one.insert("greyed".into(), json!(true));
            }
            groups[at].1.push(Value::Object(one));
        }
        let mut out = serde_json::Map::new();
        out.insert(
            "about".into(),
            json!("The window as it is now: each control by the name a lesson's click takes it by ({\"click\": name}, or {\"label\": name, \"panel\": …, \"kind\": …}). `on` is a choice that's the one chosen, or a switch that's on; `greyed` can't be pressed as things are. A number's box goes by its row's name with kind \"field\", and `value` is what it holds now (in the unit its row shows). What a step changes isn't here until it's done: a setting's rows are only there while an object they apply to is selected (select it with the select tool, then ask again), a menu's, drop-down's or dialog's contents only while it's open (gui_guide's menus and windows topics have those), and a thread's swatch only while the picker is open (its threads' names are under thread_picker here all the same)."),
        );
        out.insert("tool".into(), json!(crate::glossary::tool(self.ws.tool).name));
        out.insert("view".into(), self.lesson_controls());
        if self.teach.beside() {
            let side = if self.teach.copy_in_front() { "teacher copy" } else { "original" };
            out.insert("split_showing".into(), json!(side));
        }
        out.insert("advanced_settings".into(), json!(self.prefs.advanced));
        let options = crate::guide::workflows::options(self);
        if !options.is_empty() {
            out.insert("tool_options".into(), json!(options));
        }
        if let Some(i) = self.sel_index() {
            let shape = &self.ed.doc.shapes[i];
            let kinds: Vec<_> = crate::widgets::allowed_kinds(shape).into_iter().map(crate::widgets::kind_label).collect();
            out.insert("available_stitches".into(), json!(kinds));
            if self.ws.selected_satin_guides(&self.ed) == Some(i) {
                let g = shape.satin_guides.as_ref();
                out.insert("satin_guides".into(), json!({
                    "tool": "Fill Angle", "directions": g.map_or(0, |g| g.angle_lines.len()),
                    "divisions": g.map_or(0, |g| g.slice_lines.len()),
                }));
            }
        }
        out.insert(
            "units".into(),
            json!(format!(
                "{}: a size or a position (the Transform panel, Lettering's Height, a shape's own window) is shown and typed in this unit; write the unit with a number typed there, {{\"type\": \"9 mm\"}}, and it's taken as that. Stitch settings (the Stitch panel) are in mm whatever the unit, and take a bare number.",
                self.dock.units.suffix().trim()
            )),
        );
        // The threads of the picker's palette, by the names they're
        // clicked by there (open or not).
        {
            let source = self.palettes.source;
            let mut names: Vec<String> = self
                .palettes
                .colors(source, self.brand)
                .iter()
                .map(|(_, n)| n.clone())
                .collect();
            if let Some(f) = &find {
                names.retain(|n| plain(n).contains(f.as_str()));
            }
            let extra = names.len().saturating_sub(150);
            names.truncate(150);
            if !names.is_empty() {
                let mut t = serde_json::Map::new();
                t.insert("palette".into(), json!(self.palettes.name(source)));
                t.insert(
                    "about".into(),
                    json!("The threads in the picker that {\"click\": \"Thread Color\"} opens (the swatch under the tools; one click opens it, another on the swatch closes it, and so does Escape or its Close; it stays open after a thread is clicked), each by the name it's clicked by there. The swatch in the bar under a selection, \"Thread color\", opens the same picker. The picker colors what's selected, so the object stays selected until its thread is clicked. Not the Threads panel: a click on a row there selects every object in that thread instead, and its swatch changes that thread everywhere."),
                );
                t.insert("threads".into(), json!(names));
                if extra > 0 {
                    t.insert("and_more".into(), json!(format!("{extra} more: narrow with `find` (\"green\")")));
                }
                out.insert("thread_picker".into(), Value::Object(t));
            }
        }
        let selected: Vec<&str> = self.sel_indices().iter().filter_map(|&i| self.ed.names.get(i).map(String::as_str)).collect();
        out.insert("selected".into(), json!(selected));
        if let Some((n, kinds)) = self.teach_mixed() {
            out.insert(
                "selected_note".into(),
                json!(format!(
                    "{n} objects of different stitch types are selected ({kinds}): the Stitch panel has its Multiple tile and none of their settings, which is why no stitch setting is listed here. A setting's rows are there for one object, or for several that share a stitch type. A lesson that sets one starts by selecting the one object (a click on it, or on its layer's row, takes it alone), and sets objects one at a time unless they share a type."
                )),
            );
        }
        // A lesson that's open, and how far it has got (one answered
        // while it was still playing, or waiting to be seen).
        if let Some(run) = &self.teach.open {
            let n = run.lesson.steps.len();
            let k = (run.at + 1).min(n);
            out.insert(
                "lesson".into(),
                json!(match &run.state {
                    State::Done => format!("Shown: {} carried out. It's still open, for the person to play again or close.", steps_shown(n)),
                    State::Failed(why) => format!("Stopped at step {k} of {n}: {why}"),
                    _ if run.playing => format!("Playing: at step {k} of {n}."),
                    _ => format!("Open at step {k} of {n}, not playing: the person is taking it a step at a time, or has paused it."),
                }),
            );
        }
        let away: Vec<&str> = crate::dock::ALL.into_iter().filter(|p| self.dock.way_to(*p).is_some()).map(|p| p.title()).collect();
        if !away.is_empty() {
            out.insert("panels_not_in_sight".into(), json!(away));
            out.insert(
                "panels_note".into(),
                json!("Closed, folded or behind another's tab: the teacher opens one on its way to what's in it, but its rows aren't listed here until it's open."),
            );
        }
        let folded: Vec<&str> = crate::dock::ALL
            .into_iter()
            .filter(|p| panels.iter().any(|(q, r)| q == p && seen.iter().any(|s| {
                s.role == accesskit::Role::Button && r.contains(s.rect.center()) && s.label == zigzag::i18n::trc("panel", "More")
            })))
            .map(|p| p.title())
            .collect();
        if !folded.is_empty() {
            out.insert("more".into(), json!(format!(
                "With rows put away under its More: {}. The teacher presses More itself on its way to one of them.",
                folded.join(", ")
            )));
        }
        let mut list = serde_json::Map::new();
        for (name, mut items, _) in groups {
            let extra = items.len().saturating_sub(160);
            items.truncate(160);
            if extra > 0 {
                items.push(json!({ "and_more": extra, "narrow_with": "find" }));
            }
            list.insert(name, Value::Array(items));
        }
        if list.is_empty() {
            out.insert("on_screen".into(), json!(match find {
                Some(_) => "Nothing on screen has that in its name.",
                None => "Nothing could be read.",
            }));
        } else {
            out.insert("on_screen".into(), Value::Object(list));
        }
        Value::Object(out)
    }

    /// Whether everything selected has `kind` for its stitch type already.
    fn teach_has_kind(&self, kind: zigzag::params::Kind) -> bool {
        let sel = self.sel_indices();
        !sel.is_empty()
            && sel.iter().all(|&i| {
                self.ed.doc.shapes.get(i).is_some_and(|s| {
                    use zigzag::editor::objects::offered_as;
                    offered_as(s.params.kind.unwrap_or(zigzag::params::Kind::Fill)) == offered_as(kind)
                })
            })
    }

    /// The stitch type whose tile in the Stitch panel is at `r`, if it's
    /// the one the selection has (see [`Op::Chosen`]).
    fn teach_chosen(&mut self, r: Rect) -> Option<String> {
        let panel = self.teach_panel(PanelId::Stitch).ok()?;
        let c = r.center();
        if !panel.contains(c) {
            return None;
        }
        self.teach
            .seen()
            .into_iter()
            .find(|s| {
                s.on && s.role == accesskit::Role::Button
                    && s.rect.contains(c)
                    && crate::widgets::ALL_KINDS.iter().any(|k| crate::widgets::kind_label(*k) == s.label)
            })
            .map(|s| s.label)
    }

    /// The way to panel `p`, a thing at a time: what a person would press
    /// first for it to be open to see (nothing, if no press does it).
    fn teach_hop(&mut self, ctx: &egui::Context, p: PanelId) -> Vec<Op> {
        use crate::dock::{Place, Way};
        use PointerButton::Primary;
        let Some(way) = self.dock.way_to(p) else { return Vec::new() };
        let press = |at: Where| {
            vec![Op::Go(at), Op::Hold(0.22), Op::Down(Primary), Op::Hold(0.13), Op::Up(Primary), Op::Hold(0.5)]
        };
        let named = |label: &str, role| Where::Label { label: label.to_string(), panel: None, role: Some(role) };
        match way {
            // Closed: the Window menu has it.
            Way::Closed => {
                let Some((path, action, sc)) = menu_command(&format!("Window > {}", p.title())) else {
                    return Vec::new();
                };
                self.teach.menus = true;
                let mut ops: Vec<Op> =
                    self.teach_ops(ctx, &Act { what: What::Menu(path, action, sc), tip: None, file: None }, None).into();
                ops.retain(|op| !matches!(op, Op::Read));
                ops.push(Op::Hold(0.5));
                ops
            }
            Way::Dock(Place::Left) => press(named(tr("Show or Hide Layers"), Kind::Button)),
            Way::Dock(_) => press(named(tr("Show or Hide Panels"), Kind::Button)),
            Way::Icons(side) => press(Where::Widen(side)),
            Way::Tab => press(named(&tr!("{panel} tab", panel = tr(p.title())), Kind::Tab)),
            Way::Collapsed => press(Where::Fold(p)),
        }
    }

    /// The design, tool and selection back as they were before a step.
    fn teach_restore(&mut self, b: &Before) {
        // (What the step had half done goes first: a path part way drawn
        // would otherwise be added by the change of tool below.)
        self.teach_close_popups();
        if lesson_key(&self.ed.doc) != b.key {
            let mut doc = b.doc.clone();
            doc.settings.chats = self.ed.doc.settings.chats.clone();
            let _ = self.structural(|d| {
                let (path, name) = (d.path.take(), std::mem::take(&mut d.name));
                *d = doc;
                d.path = path;
                d.name = name;
                Ok(())
            });
            self.replan_soon();
        }
        self.set_tool(b.tool);
        self.restore_lesson_controls(&b.controls);
        // An equal design loaded from a saved lesson can have fresh UIDs.
        // Both copies have the same shapes in the same order at this point.
        let sel = b.indices();
        self.set_selection(&sel);
    }

    /// What a step had half done that isn't in the design (a menu or a
    /// list open, a path part way drawn), gone: as the step is taken back,
    /// or put as it ends. (A path part way drawn would be added as a shape
    /// by the change of tool, or go on into the next shape's clicks.)
    pub(crate) fn teach_close_popups(&mut self) {
        if let Some(ctx) = self.teach.ctx.clone().or_else(|| self.egui_ctx.clone()) {
            egui::Popup::close_all(&ctx);
        }
        self.ws.drag = None;
        self.ws.marquee = None;
        self.ws.angle_drag = None;
        self.ws.gesture = Default::default();
        self.ws.shapes.cancel();
        self.ws.brush.call_off();
        self.ws.view_tools.curve = Default::default();
        self.ws.view_tools.pen.clear();
        self.ws.view_tools.pen_press = None;
        self.ws.view_tools.pen_continue = None;
        self.ws.column = Default::default();
        self.ws.view_tools.build.cancel();
        self.ws.view_tools.lasso.clear();
        self.ws.view_tools.marker_drag = None;
        self.ws.view_tools.measuring = false;
        self.lettering.typing = None;
        self.cancel_point_drag();
        self.call_off_bracket();
    }

    /// What's said of an object a step names that the design hasn't got:
    /// the names it has (the newest last), to give it by.
    fn no_such_object(&self, name: &str) -> String {
        let n = self.ed.names.len();
        let shown: Vec<&str> = self.ed.names.iter().skip(n.saturating_sub(40)).map(String::as_str).collect();
        format!(
            "there's no object called {name}: the design's objects are {}{} (new ones are numbered on from the highest number the design has, and a picture imported takes one: get_design, or a draft's answer, has their names)",
            if n > shown.len() { "…, " } else { "" },
            shown.join(", ")
        )
    }

    /// The bar's buttons.
    pub(crate) fn teach_next(&mut self) {
        if self.teach.away {
            return;
        }
        if let Some(r) = &mut self.teach.open {
            // While a step is being shown: the rest of it at once, and on
            // to the one after (played on from there, or not, as it was).
            if matches!(r.state, State::Acting(_)) {
                r.frozen = false;
                if self.teach.film.is_none() && !self.teach_skip_step() {
                    // (Not known how it ends here: the rest of it at once.)
                    if let Some(r) = &mut self.teach.open {
                        r.rush = true;
                        r.tip = None;
                    }
                }
                return;
            }
            r.frozen = false;
            r.playing = false;
            if matches!(r.state, State::Idle | State::Gap(_) | State::Failed(_)) && r.at < r.lesson.steps.len() {
                r.state = State::Gap(0.0);
            }
        }
        self.teach_answer_stepping();
    }

    pub(crate) fn teach_play(&mut self, on: bool) {
        if self.teach.away {
            return;
        }
        if let Some(r) = &mut self.teach.open {
            r.playing = on;
            // (Paused in the middle of a step: stopped there, not at its
            // end; played, on from there.)
            r.frozen = !on && matches!(r.state, State::Acting(_)) && self.teach.film.is_none();
            if on && matches!(r.state, State::Idle | State::Failed(_)) {
                r.state = State::Gap(0.0);
            } else if !on && matches!(r.state, State::Gap(_)) {
                r.state = State::Idle;
            }
        }
        if !on {
            self.teach_answer_stepping();
        }
    }

    /// Back a step: what the last step did is undone, and it's the next.
    pub(crate) fn teach_back(&mut self) {
        if self.teach.away {
            return;
        }
        let Some(mut r) = self.teach.open.take() else { return };
        r.let_go(0.0);
        // (A step being done goes back to its own start; one that's done,
        // or the lesson's end, to the start of the step before.)
        let to = if matches!(r.state, State::Acting(_)) { r.at } else { r.at.saturating_sub(1) };
        let Some(k) = r.before.iter().position(|(step, _)| *step == to) else {
            self.teach.open = Some(r);
            return;
        };
        self.teach.file = None;
        // (On the teacher's copy, beside the person's own design.)
        self.teach_side(true);
        self.teach_restore(&r.before[k].1);
        r.before.truncate(k);
        r.at = to;
        r.playing = false;
        r.frozen = false;
        r.rush = false;
        r.state = State::Idle;
        r.mark = None;
        r.tip = None;
        self.teach.open = Some(r);
        self.teach_answer_stepping();
    }

    /// From the start again.
    pub(crate) fn teach_replay(&mut self) {
        if self.teach.away {
            return;
        }
        let Some(mut r) = self.teach.open.take() else { return };
        r.let_go(0.0);
        // (From the first step there's a way back to: all of it, but for
        // a lesson taken out of a split part way.)
        let Some((first, _)) = r.before.first() else {
            self.teach.open = Some(r);
            return;
        };
        self.teach.file = None;
        r.at = *first;
        self.teach_side(true);
        self.teach_restore(&r.before[0].1);
        r.before.clear();
        r.playing = !self.teach.start_paused;
        r.frozen = false;
        r.rush = false;
        r.state = State::Gap(0.0);
        r.mark = None;
        r.tip = None;
        self.teach.open = Some(r);
    }


    /// The bar's Video button: where to save it, then [`Self::teach_film`].
    pub(crate) fn teach_film_ask(&mut self) {
        let Some(run) = &self.teach.open else { return };
        // (Named for the lesson, without what a file's name can't have.)
        let name: String = run
            .lesson
            .title
            .chars()
            .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
            .collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = if name.is_empty() { tr("Lesson").to_string() } else { name };
        let kinds = crate::film::formats();
        let mut req = crate::file_dialog::Request::save()
            .file_name(format!("{name}.{}", kinds[0]))
            .directory(self.doc_dir());
        for ext in kinds {
            req = req.filter(ext.to_uppercase(), &[ext]);
        }
        self.file_dialog(req, crate::file_dialog::Then::LessonVideo);
    }

    /// Save the lesson as a video at `path`: it's played from the start
    /// again, shown larger and without its buttons, and each frame of the
    /// window is taken as it goes.
    pub(crate) fn teach_film(&mut self, path: std::path::PathBuf) {
        // Out of sight, where it can be (see [`unseen`]): the window
        // stays the person's, and shows only how far along it is.
        if self.teach.film.is_none() && self.film_unseen(&path) {
            return;
        }
        self.teach_film_here(path);
    }

    /// [`Self::teach_film`], made of this window: the lesson is played in
    /// it from the start again, and each frame of it taken.
    pub(crate) fn teach_film_here(&mut self, path: std::path::PathBuf) {
        if self.teach.away || self.teach.film.is_some() || self.teach.making.is_some() {
            return;
        }
        let Some(run) = &self.teach.open else { return };
        if matches!(run.state, State::Acting(_)) {
            return;
        }
        // From the start: the design as it was before the first step.
        // (Beside the person's own design it's the teacher's copy that's
        // filmed, over the whole canvas and played through; theirs is
        // back beside it when the video is done.)
        if !run.before.is_empty() {
            self.teach_replay();
        } else if run.at != 0 {
            return;
        }
        let Some(run) = &mut self.teach.open else { return };
        run.playing = false;
        run.state = State::Idle;
        let (path, encoder) = crate::film::encoder_for(&path);
        // (What the status line last said, a file's whereabouts perhaps,
        // isn't for the video.)
        self.ws.status.clear();
        let now = self.teach.ctx.as_ref().map_or(0.0, |c| c.input(|i| i.time));
        let shape = self.prefs.teach_shape;
        // (By the clock: see `closing`, and `ending`.)
        let chance = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_micros() as usize);
        let rec = crate::film::Recorder::start_with(path, encoder, shape.aspect(), Some(ending(chance / 11)));
        self.teach.filmed = None;
        self.teach.film = Some(Filming {
            // (A copy of ZigZag with no window hands each frame over.)
            rec: if rehearse::on() { rec.unseen() } else { rec },
            stage: Stage::Lead(now + FILM_LEAD),
            cam: {
                let mut cam = Camera::new(shape);
                if let Some(ctx) = &self.teach.ctx {
                    let mut says: Vec<String> = run.lesson.steps.iter().map(film_line).collect();
                    says.push(closing(chance / 7));
                    cam.band = shape.band(ctx, &says);
                }
                cam
            },
            speed: FILM_PACE.max(self.prefs.teach_speed as f64).min(FILM_FASTEST),
            wait: false,
            view: (shape != Shape::Window).then_some(self.ws.view),
            // (Any of them, no two videos in a row alike but by chance.)
            closing: chance / 7,
            card: card_words(&run.lesson).map(|w| (w, None)),
            said: None,
        });
        // (A frame narrower than the window: the design is fitted to it,
        // between the lesson's name and the step's words (see
        // [`Teach::film_zone`]), and the teacher's pointer sets off from
        // inside it.)
        if shape != Shape::Window {
            self.fit_pending = true;
            if let (Some(ctx), Some(run)) = (&self.teach.ctx, &mut self.teach.open) {
                let frame = shape.rest(ctx.content_rect(), self.ws.canvas_rect);
                run.pointer = frame.shrink2(frame.size() * Vec2::new(0.16, 0.3)).clamp(run.pointer);
            }
        }
        if let Some(ctx) = &self.teach.ctx {
            ctx.request_repaint();
        }
    }

    /// The video being made, which is over: the view is as it was before.
    fn teach_film_take(&mut self) -> Option<Filming> {
        let f = self.teach.film.take()?;
        if let Some(view) = f.view {
            self.ws.view = view;
            self.fit_pending = false;
        }
        Some(f)
    }

    /// A video being made is given up: nothing of it is kept.
    fn teach_film_drop(&mut self) {
        if let Some(f) = self.teach_film_take() {
            f.rec.cancel();
            self.teach.filmed = Some(Filmed::Failed("it was given up".into()));
            self.ws.status = tr("The lesson's video wasn't saved.").to_string();
        }
    }

    fn teach_answer_stepping(&mut self) {
        if let Some((at, n)) = self.teach.open.as_ref().map(|r| (r.at, r.lesson.steps.len())) {
            self.teach_answer(Outcome::Stepping, at, n);
        }
    }

    /// Each frame: carry the lesson on, and hand the plugin the teacher's
    /// events for the next.
    pub(crate) fn teach_tick(&mut self, ctx: &egui::Context) {
        // An agent's call that has waited nearly as long as its client
        // will: told the lesson is still going, which is no failure.
        if self.teach.parked.as_ref().is_some_and(|p| {
            p.call.deadline.saturating_duration_since(std::time::Instant::now()) < std::time::Duration::from_secs(15)
        }) && let Some((at, n)) = self.teach.open.as_ref().map(|r| (r.at, r.lesson.steps.len()))
        {
            let p = self.teach.parked.take().unwrap();
            let result = crate::mcp::ToolResult::text(format!(
                "The lesson is still playing (step {} of {n}); the person is watching it and can step through it themselves. It hasn't failed so far. Don't call teach again unless they ask. How it went can be read later: gui_guide's screen topic has it under `lesson`.",
                (at + 1).min(n)
            ));
            self.mcp_ui.note(&p.call.name, &p.call.args, p.at, &result);
            self.log_call(&p.call.name, &p.call.args, p.at, &result);
            let _ = p.call.reply.send(result);
        }
        // (From the first frame, so it's known whether the tree is being
        // built for someone else: a screen reader's stays on.)
        if !self.teach.plugged {
            ctx.add_plugin(Plugin(self.teach.shared.clone()));
            self.teach.plugged = true;
        }
        self.teach.ctx.get_or_insert_with(|| ctx.clone());
        self.teach.drawn = Some(std::time::Instant::now());
        self.teach.undrawn = 0;
        self.teach_look_tick(ctx);
        self.film_unseen_poll(ctx);
        // A lesson's video, its file being finished: said when it's done.
        if let Some(s) = &self.teach.film_saving {
            match s.poll() {
                Some(r) => {
                    self.teach.filmed = Some(match &r {
                        Ok(_) => Filmed::Saved,
                        Err(e) => Filmed::Failed(e.clone()),
                    });
                    self.ws.status = match r {
                        Ok(_) => tr!("Saved the lesson's video: {file}", file = s.path.display()),
                        Err(e) => tr!("Couldn't save the lesson's video: {error}", error = e),
                    };
                    if self.capture.is_some() {
                        eprintln!("capture: {}", self.ws.status);
                    }
                    self.teach.film_saving = None;
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(run) = &self.teach.open {
            self.teach.pointer = run.pointer;
        }
        self.teach_card();
        self.teach_picture_tick(false);
        self.teach_ask_tick();
        self.picture_tick();
        self.early_tick(ctx);
        let Some(mut run) = self.teach.open.take() else {
            self.teach.ticked = None;
            // The tree goes back to being built only for who asks.
            if std::mem::take(&mut self.teach.our_tree) {
                ctx.disable_accesskit();
            }
            if self.teach.parked.is_some() {
                self.teach_answer(Outcome::Closed, 0, 0);
            }
            return;
        };
        let (mut esc, first, tree, acted) = {
            let mut s = self.teach.shared.lock().unwrap();
            let first = !std::mem::replace(&mut s.watching, true);
            (std::mem::take(&mut s.esc), first, s.tree, std::mem::take(&mut s.acted))
        };
        // (Escape with the bar's field open, the keyboard not in it, puts
        // the field away first, as it does from in it: the lesson stays.)
        if esc && self.teach.film.is_none() && self.teach.ask.open {
            self.teach.ask.open = false;
            esc = false;
        }
        // A note left up from the step before goes once the person does
        // something of their own: they've moved on from it. (While the
        // teacher works, what they press is held off, and its notes stay.)
        if acted && !matches!(run.state, State::Acting(_)) {
            run.tip = None;
        }
        if first && tree != Some(true) {
            ctx.enable_accesskit();
            // (Ours to turn off again only if it's known to have been off.)
            self.teach.our_tree = tree == Some(false);
        }
        if esc && self.teach.film.is_some() {
            // While a video of it is made, Esc is for the video: none is
            // kept, and the lesson stays, stopped where it was.
            self.teach_film_drop();
            run.let_go(self.teach.clock);
            run.playing = false;
            if !matches!(run.state, State::Done | State::Failed(_)) {
                run.state = State::Idle;
            }
            run.mark = None;
            run.tip = None;
        } else if esc {
            self.teach.open = Some(run);
            self.teach_close(Outcome::Closed);
            return;
        }
        // Over, if a step of its own on the person's files took the copy
        // from the front.
        if std::mem::take(&mut self.teach.left) {
            self.teach.open = Some(run);
            self.teach_close(Outcome::Files);
            return;
        }
        // What the pointer did last hasn't reached the window yet (the
        // person was pressing the bar): it waits, and so does its clock.
        // (Or a step opened the system's file dialog, with no file given
        // it: the person chooses one there, and the lesson goes on.)
        let choosing = self.file_dialog_open() && matches!(run.state, State::Acting(_));
        // (Or the app is at work on what the step began, an image being
        // traced or read: what comes next isn't there to use until it's
        // done, however long that is.)
        let working = matches!(run.state, State::Acting(_)) && (self.trace_busy() || self.images.import_busy());
        // (Or it's paused in the middle of a step: nothing moves once the
        // current pointer press is released so the bar never locks out clicks.)
        let frozen = run.frozen
            && run.down.is_none()
            && matches!(run.state, State::Acting(_))
            && self.teach.film.is_none();
        let waits = frozen || choosing || working || self.teach.shared.lock().is_ok_and(|s| !s.inject.is_empty());
        let real = ctx.input(|i| i.time);
        let dt = (real - self.teach.ticked.replace(real).unwrap_or(real)).clamp(0.0, 0.1);
        if !waits {
            // (A video has a pace of its own: see `film_pace`.)
            let speed = match &self.teach.film {
                Some(f) => f.speed,
                None if self.teach.rehearsing => rehearse::SPEED,
                // (The rest of a step that Next was pressed in.)
                None if run.rush && matches!(run.state, State::Acting(_)) => RUSH,
                None => self.prefs.teach_speed.clamp(0.25, 8.0) as f64,
            };
            self.teach.clock += dt * speed;
            self.teach.pace = speed;
        }
        let now = self.teach.clock;
        // Another document in front.
        let moved = std::mem::take(&mut self.teach.moved);
        if self.session.rec != run.rec {
            if moved && self.teach.split.is_none() && matches!(run.state, State::Acting(_)) {
                // The lesson's own step opened it, or went to it: the
                // lesson goes on there (with no way back before it).
                run.rec = self.session.rec;
                run.before.clear();
            } else if self.tab_of(run.rec).is_none() {
                self.teach.open = Some(run);
                self.teach_close(Outcome::Away);
                return;
            } else {
                // The person's gone to another: the lesson waits on its
                // own, out of sight, and the window is theirs.
                run.let_go(now);
                run.playing = false;
                run.frozen = false;
                if !matches!(run.state, State::Done | State::Failed(_)) {
                    run.state = State::Idle;
                }
                run.mark = None;
                run.tip = None;
                run.rings.clear();
                self.teach.away = true;
                {
                    let mut s = self.teach.shared.lock().unwrap();
                    s.inject.append(&mut run.events);
                    s.hold = false;
                    s.down = false;
                    s.free.clear();
                }
                let (at, n) = (run.at, run.lesson.steps.len());
                self.teach.open = Some(run);
                self.teach_answer(Outcome::Waiting, at, n);
                return;
            }
        }
        self.teach.away = false;
        // More steps were to come, and haven't: the agent's turn is over,
        // or it's been too long. The lesson is what was given.
        if run.more.is_some_and(|since| {
            (run.from_panel && !self.agent.running() && self.teach.rehearsal.is_none())
                || since.elapsed() > std::time::Duration::from_secs(240)
        }) {
            run.more = None;
        }
        let mut outcome = None;
        // Beside the person's own design: the teacher's copy in front for
        // the teacher's turn, theirs when it's over.
        let teachers = matches!(run.state, State::Acting(_) | State::Gap(_));
        let mut ready = self.teach_turn(teachers || self.teach.film.is_some(), now);
        if waits {
            ready = false;
        }
        if ready
            && let State::Gap(until) = run.state
            && now >= until
        {
            if run.at >= run.lesson.steps.len() {
                run.state = State::Done;
            } else {
                let at = run.at;
                run.before.retain(|(k, _)| *k < at);
                run.before.push((at, self.teach_before()));
                run.mark = None;
                run.tip = None;
                    let step = &run.lesson.steps[run.at];
                let ops = match step.acts.first() {
                    Some(a) => self.teach_ops(ctx, a, Some(&step.say)),
                    None => VecDeque::from([Op::Hold(reading(&step.say))]),
                };
                run.state = State::Acting(Doing::new(0, ops, now));
                run.frozen = false;
                run.folds = None;
                run.began = now;
                run.left_out = 0;
                if let Some(f) = &mut self.teach.film {
                    // (No slower than the person has lessons played: the
                    // bar's 2× is the video's too.)
                    f.speed = film_pace(&run.lesson.steps, &run.took, run.at, f.rec.length())
                        .max(self.prefs.teach_speed as f64)
                        .min(FILM_FASTEST);
                }
            }
        }
        if ready && matches!(run.state, State::Acting(_)) {
            if let Err(why) = self.teach_act(ctx, &mut run, now) {
                run.let_go(now);
                // What the step had done before it stopped is undone, as
                // Back would: the design is as it was before the step, for
                // it to be shown again whole (by Play, or put right by the
                // agent).
                if let Some((_, b)) = run.before.iter().find(|(k, _)| *k == run.at) {
                    self.teach_restore(b);
                }
                // (And a panel's More the teacher opened on the way.)
                if let Some(were) = run.folds.take() {
                    let now_open: Vec<String> =
                        self.prefs.folds.iter().filter(|(k, on)| k.starts_with("more-") && **on).map(|(k, _)| k.clone()).collect();
                    for name in now_open {
                        if !were.get(&name).copied().unwrap_or(false) {
                            self.prefs.set_fold(&name, false);
                        }
                    }
                }
                let why = format!("Step {} couldn't be shown: {why}.", run.at + 1);
                run.playing = false;
                run.rush = false;
                run.state = State::Failed(why.clone());
                outcome = Some(Outcome::Failed(why));
            } else if matches!(run.state, State::Done) {
                outcome = Some(Outcome::Shown);
                // Played through, its notes have had their time; and the
                // view goes back to what it was before the teacher drew it
                // in by itself to reach something.
                if run.playing {
                    run.tip = None;
                }
                    if let Some(to) = run.own_view.take()
                    && self.teach.split.is_none()
                {
                    run.view_back = Some((self.ws.view, to, now));
                }
            } else if matches!(run.state, State::Idle) {
                // (A step at a time: the rest is the person's to ask for.)
                outcome = Some(Outcome::Stepping);
            }
        }
        if let Some((from, to, since)) = run.view_back {
            let t = ease((((now - since) / 0.6) as f32).clamp(0.0, 1.0)) as f64;
            self.ws.view.center = from.center + (to.center - from.center) * t;
            self.ws.view.scale = from.scale * (to.scale / from.scale).powf(t as f32);
            if t >= 1.0 {
                run.view_back = None;
            }
        }
        run.rings.retain(|(_, t)| now - t < 0.6);
        // At rest (the lesson done, stopped, or waiting for the person)
        // the pointer keeps off the lesson's own bar, where it would lie
        // over the bar's words: it slides out from it, under it where
        // there's room and over it where there isn't.
        let mut sliding = false;
        if matches!(run.state, State::Done | State::Idle | State::Failed(_))
            && run.down.is_none()
            && run.bar.is_positive()
            && run.bar.expand(12.0).contains(run.pointer)
        {
            let under = run.bar.bottom() + 34.0;
            let to = if under < self.ws.canvas_rect.bottom() - 24.0 { under } else { run.bar.top() - 64.0 };
            let dy = to - run.pointer.y;
            run.pointer.y += dy.signum() * (dy.abs() * 0.2).max(2.0).min(dy.abs());
            sliding = true;
        }
        if run.keys.as_ref().is_some_and(|k| !k.held && ctx.input(|i| i.time) - k.at > KEYS_FOR) {
            run.keys = None;
        }
        // The outline goes with what it was round (a menu that closed on
        // the choice, a panel's row that the choice took away).
        if let Some(m) = run.mark {
            let same = |r: Rect| (r.min - m.min).length() < 3.0 && (r.max - m.max).length() < 3.0;
            let still_there = self
                .teach
                .shared
                .lock()
                .is_ok_and(|s| s.seen.iter().any(|s| same(s.rect)));
            if !still_there {
                run.mark = None;
            }
        }
        let teachers = matches!(run.state, State::Acting(_) | State::Gap(_));
        let active_step = teachers && !frozen && !choosing && !working;
        let busy = active_step
            || self.teach.copy_in_front()
            || !run.rings.is_empty()
            || (KEYS_SHOWN && run.keys.is_some())
            || sliding
            || run.view_back.is_some();
        // (Between the steps of a lesson played through as well: a drag
        // of the person's begun there would be the teacher's to finish.)
        // A video of the lesson: it starts once the notice of it has had
        // its time, runs to the lesson's end, and a little past it.
        let mut film_over = None;
        // (Its encoder stopped already: the lesson isn't played out for a
        // video there won't be.)
        if let Some(why) = self.teach.film.as_mut().and_then(|f| f.rec.failed())
            && let Some(f) = self.teach_film_take()
        {
            f.rec.cancel();
            self.ws.status = tr!("Couldn't save the lesson's video: {error}", error = why.clone());
            self.teach.filmed = Some(Filmed::Failed(why));
        }
        if let Some(f) = &mut self.teach.film {
            f.wait = waits;
            match f.stage {
                // (The card's words first, where it has one: the lesson
                // begins under it as its ground clears.)
                Stage::Lead(until) if real >= until && f.card.is_some() => {
                    let words = f.card.as_mut().unwrap();
                    words.1 = Some(real);
                    f.stage = Stage::Title(real + CARD_IN + card_stays(&words.0) + CARD_OUT);
                }
                Stage::Lead(until) | Stage::Title(until) if real >= until => {
                    f.stage = Stage::Rolling;
                    run.playing = true;
                    run.state = State::Gap(0.0);
                }
                Stage::Rolling if matches!(run.state, State::Done) && run.view_back.is_none() => {
                    f.stage = Stage::Tail(real + FILM_TAIL);
                }
                Stage::Rolling if matches!(run.state, State::Failed(_)) => film_over = Some(false),
                Stage::Tail(until) if real >= until => film_over = Some(true),
                _ => {}
            }
            ctx.request_repaint();
        }
        match film_over {
            Some(true) => {
                if let Some(f) = self.teach_film_take() {
                    self.teach.film_saving = Some(f.rec.stop());
                    self.ws.status = tr("Saving the lesson's video…").to_string();
                }
            }
            Some(false) => {
                if let Some(f) = self.teach_film_take() {
                    f.rec.cancel();
                    let why = match &run.state {
                        State::Failed(why) => why.clone(),
                        _ => String::new(),
                    };
                    self.teach.filmed = Some(Filmed::Step(why));
                    self.ws.status = tr("A step couldn't be shown, so no video was saved.").to_string();
                }
            }
            None => {}
        }
        // (While a video is made the window is the lesson's throughout,
        // and its bar has nothing to press.)
        let filming = self.teach.film.is_some();
        let hold = (teachers || self.teach.copy_in_front() || filming) && !choosing;
        {
            let mut s = self.teach.shared.lock().unwrap();
            s.inject.append(&mut run.events);
            s.hold = hold;
            s.down = run.down.is_some();
            s.free = if filming { Vec::new() } else { vec![run.bar] };
            // (Theirs while the field has the keyboard, or is about to:
            // open with the keyboard elsewhere, after a question is sent or
            // a button pressed, their keys are held off as ever, and none
            // reaches the tools the teacher is working with.)
            let ask = &self.teach.ask;
            s.typing = !filming
                && ask.open
                && (ask.focus || ask.field.is_some_and(|id| ctx.memory(|m| m.has_focus(id))));
        }
        let (at, n) = (run.at, run.lesson.steps.len());
        self.teach.open = Some(run);
        if let Some(a) = self.teach.run_next.take() {
            self.run_action(a);
        }
        match outcome {
            Some(Outcome::Shown) => self.teach_on_shown(at, n),
            Some(o) => self.teach_answer(o, at, n),
            None => {}
        }
        if busy {
            ctx.request_repaint();
        } else if choosing || working {
            // Waiting on a file dialog or background trace/import: poll gently
            // instead of spinning at monitor refresh rate.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Run finalization when a lesson finishes via `Outcome::Shown` (shared by
    /// normal step completion and `Next` skipping the last step).
    pub(super) fn teach_on_shown(&mut self, at: usize, steps: usize) {
        if self.teach.film.is_none() {
            self.teach_keep();
            self.teach_picture_due();
        }
        if self.capture.is_some()
            && !self.teach.film_scripted
            && let Some(to) = std::env::var_os("ZIGZAG_CAPTURE_LESSON")
        {
            self.teach.film_scripted = true;
            self.teach_film(std::path::PathBuf::from(to));
        }
        self.teach_answer(Outcome::Shown, at, steps);
    }

    /// Carry the step in hand on by a frame.
    fn teach_act(&mut self, ctx: &egui::Context, run: &mut Run, now: f64) -> Result<(), String> {
        loop {
            let State::Acting(d) = &mut run.state else { return Ok(()) };
            let Some(op) = d.ops.front().cloned() else {
                // The action is over: the next, or the step is.
                let step = &run.lesson.steps[run.at];
                let next = d.act + 1;
                if let Some(a) = step.acts.get(next) {
                    let ops = self.teach_ops(ctx, a, None);
                    run.state = State::Acting(Doing::new(next, ops, now));
                    continue;
                }
                self.check_drawing_step(run)?;
                // (How long it took, for a video's pace: as shown at the
                // ordinary pace, not as hurried for a video.)
                if self.teach.film.is_none() {
                    let n = run.lesson.steps.len();
                    run.took.resize(n, 0.0);
                    run.took[run.at] = now - run.began;
                    run.nothing.resize(n, false);
                    run.nothing[run.at] = !step.acts.is_empty() && run.left_out >= step.acts.len();
                }
                // (Rehearsing: how the step left the design, for Next in
                // the window to go straight to. In the window: the same,
                // for when it's shown again.)
                if self.teach.rehearsing && rehearse::on() {
                    self.rehearsal_keep_step(run.at);
                } else if self.teach.film.is_none()
                    && let Some(from) = run.before.iter().find(|(s, _)| *s == run.at).map(|(_, b)| b.playback_key())
                {
                    let k = run.at;
                    run.ended.retain(|e| e.step != k);
                    run.ended.push(Ended { step: k, from, given: step.given.clone(), after: self.teach_before(), view: self.ws.view });
                }
                run.at += 1;
                // (Hurried to its end by Next: the step after it is what
                // was asked for, and comes at once.)
                let rushed = std::mem::take(&mut run.rush);
                run.state = if run.at >= run.lesson.steps.len() {
                    State::Done
                } else if rushed {
                    State::Gap(now)
                } else if run.playing {
                    State::Gap(now + if self.teach.film.is_some() { 0.35 } else { 0.7 })
                } else {
                    State::Idle
                };
                return Ok(());
            };
            // Whether the op is over, and whether what follows it waits
            // for the next frame (a press, a letter or a key is a frame's
            // worth: the window sees it before what comes after).
            let (mut done, mut frame) = (true, false);
            match op {
                Op::Go(w) => match {
                    // Gone from sight on the pointer's way to it (a button
                    // that shows only while the pointer is over its part
                    // of a window): on to where it was, where it shows
                    // again; and looked for anew from there.
                    // (The keys held for it: an Alt-click adds a corner,
                    // and never closes a shape.)
                    self.teach.locating_mods = run.mods;
                    let found = self.teach_locate(ctx, &w, run.bar);
                    let State::Acting(d) = &mut run.state else { unreachable!() };
                    match found {
                        Err(Miss::No(_)) if d.glide.is_some() && d.toward.is_some() => (d.toward.clone().ok_or(Miss::No(String::new())), true),
                        found => (found, false),
                    }
                } {
                    (Ok(spot), ghost) => {
                        let to = spot.pos();
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        if !ghost {
                            d.toward = Some(spot.clone());
                        }
                        let (from, t0) = *d.glide.get_or_insert((run.pointer, now));
                        match &w {
                            Where::MenuRow(..) => d.trip = d.trip.or(Some(from)),
                            // (Straight across into a submenu: the same trip.)
                            Where::Screen(_) => {}
                            _ => d.trip = None,
                        }
                        let dragging = run.down.is_some();
                        // (A video with Quick Cuts on goes straight to
                        // the thing: a dash in place of the trip. A drag
                        // is the thing itself, and is shown whole.)
                        let cut = !dragging && self.teach.film.is_some() && self.prefs.teach_cuts;
                        let dur = if cut { travel(from.distance(to), false).min(0.14) } else { travel(from.distance(to), dragging) };
                        let t = ((now - t0) / dur).clamp(0.0, 1.0) as f32;
                        let at = along(from, to, ease(t), dragging);
                        if at != run.pointer || t >= 1.0 {
                            run.pointer = at;
                            run.events.push(egui::Event::PointerMoved(at));
                        }
                        done = t >= 1.0 && !ghost;
                        if t >= 1.0 && ghost {
                            d.toward = None;
                            d.glide = None;
                            d.since = now;
                            return Ok(());
                        }
                        if done {
                            run.mark = match spot {
                                Spot::Control(r) | Spot::At(r, _) => Some(r),
                                Spot::Point(_) => None,
                            };
                        }
                    }
                    (Err(Miss::Panel(p)), _) => {
                        // In a panel that isn't open to see: opened first,
                        // the way it's opened by hand, a thing at a time.
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        d.hops += 1;
                        let hop = if d.hops <= 6 { self.teach_hop(ctx, p) } else { Vec::new() };
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        if hop.is_empty() {
                            // (Nothing a pointer can do about it: shown.)
                            self.dock.reveal(p);
                            self.dock.iconic = [false, false];
                            #[cfg(test)]
                            {
                                self.teach.forced += 1;
                            }
                        } else {
                            d.hop = Some((p, hop.len()));
                            for op in hop.into_iter().rev() {
                                d.ops.push_front(op);
                            }
                        }
                        d.since = now;
                        d.glide = None;
                        return Ok(());
                    }
                    (Err(Miss::Hidden(it, view)), _) => {
                        // Scrolled out of its dock: the pointer goes over
                        // the dock and wheels it into sight.
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        if now - d.since > 3.0 * PATIENCE {
                            return Err("it's scrolled out of sight in its panel, and scrolling didn't bring it in".into());
                        }
                        d.glide = None;
                        // (At the lesson's pace: a view drawn in, or the
                        // pointer wheeling, keeps up with its clock.)
                        let dt = ctx.input(|i| i.stable_dt).min(0.05) * self.teach.pace as f32;
                        // (A dock down to its icons is narrower than
                        // the margin kept inside one.)
                        let inner = view.shrink(30.0);
                        let inner = if inner.is_positive() { inner } else { Rect::from_center_size(view.center(), Vec2::ZERO) };
                        let rest = inner.clamp(run.pointer) - run.pointer;
                        if rest.length() > 1.0 {
                            let go = rest.length().min(1500.0 * dt);
                            run.pointer += rest.normalized() * go;
                            run.events.push(egui::Event::PointerMoved(run.pointer));
                        } else {
                            let dy = (view.center().y - it.center().y).clamp(-2400.0 * dt, 2400.0 * dt);
                            run.events.push(egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: Vec2::new(0.0, dy),
                                phase: egui::TouchPhase::Move,
                                source: egui::MouseWheelSource::Unknown,
                                modifiers: Modifiers::NONE,
                            });
                        }
                        done = false;
                    }
                    (Err(Miss::No(why)), _) => {
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        // No click on the canvas takes it: its row in the
                        // Layers panel does.
                        // No click on the canvas takes it as the view is:
                        // closer in, as a person would look; and if none
                        // does then either (it's under others), its row
                        // in the Layers panel.
                        if let Where::Pick(name) | Where::Object(name, None) = &w
                            && now - d.since > 0.6
                            && run.down.is_none()
                            && d.reach < if matches!(w, Where::Pick(_)) { 3 } else { 2 }
                        {
                            d.reach += 1;
                            match d.reach {
                                // All of the design in view (it may be
                                // off the canvas as the view is).
                                1 => {
                                    run.own_view.get_or_insert(self.ws.view);
                                    let fit = menu_command("View > Zoom to Fit").map(|(path, _, sc)| {
                                        let keys = sc.map(|sc| ctx.format_shortcut(&sc.egui())).unwrap_or_default();
                                        format!("{}    {keys}", path.join("  ›  "))
                                    });
                                    for op in [Op::Hold(0.6), Op::Run(Action::ZoomFit), Op::Tip(fit, String::new())] {
                                        d.ops.push_front(op);
                                    }
                                }
                                2 => {
                                    for part in [Part::Own, Part::Reach] {
                                        d.ops.push_front(Op::Zoom(ZoomTo::Object(name.clone()), part));
                                    }
                                }
                                _ => {
                                    d.ops[0] = Op::Go(Where::Layer(name.clone()));
                                    d.by_row = true;
                                }
                            }
                            d.since = now;
                            d.glide = None;
                            return Ok(());
                        }
                        // A thread further down the picker's list than is
                        // in sight (a long chart's): the list is scrolled
                        // to it, and it's looked for again.
                        if let Where::Label { label, .. } = &w
                            && now - d.since > 0.3
                            && run.down.is_none()
                            && d.reveals < 2
                        {
                            let want = plain(label);
                            let threads = self.palettes.colors(self.palettes.source, self.brand);
                            let named = threads
                                .iter()
                                .find(|(_, n)| plain(n) == want)
                                .or_else(|| threads.iter().find(|(_, n)| n.rsplit_once(" (").is_some_and(|(n, _)| plain(n) == want)));
                            if let Some((_, name)) = named {
                                self.palettes.reveal = Some((name.clone(), ctx.input(|i| i.time)));
                                d.reveals += 1;
                                d.since = now;
                                d.glide = None;
                                return Ok(());
                            }
                        }
                        // A menu's row further down than the window has
                        // room for under the menu's title (Object's last
                        // rows, in a window that isn't tall): the menu is
                        // scrolled to it, and it's looked for again.
                        if let Where::MenuRow(name, _) = &w
                            && now - d.since > 0.2
                            && run.down.is_none()
                            && d.reveals < 3
                        {
                            self.teach.menu_reveal = Some((plain(name), ctx.input(|i| i.time)));
                            d.reveals += 1;
                            d.since = now;
                            d.glide = None;
                            return Ok(());
                        }
                        // A layer's row further down its list than is in
                        // sight (a traced design has dozens), or under a
                        // group or a color block that's closed: the list
                        // is scrolled to it, what it's under is opened,
                        // and it's looked for again.
                        if let Where::Layer(name) = &w
                            && now - d.since > 0.35
                            && run.down.is_none()
                            && d.reveals < 5
                            && let Ok(i) = self.resolve(Some(&Value::String(name.clone())))
                        {
                            let sequence = self.dock.showing(PanelId::Sequence);
                            self.dock_ui.layers_reveal = Some((self.ed.doc.shapes[i].uid, sequence, ctx.input(|i| i.time)));
                            d.reveals += 1;
                            d.since = now;
                            d.glide = None;
                            return Ok(());
                        }
                        // Not in its panel as the panel is: among the rows
                        // its More keeps put away, it may be (a fill's
                        // Angle, in the Compact layout). More is pressed,
                        // as a person would, and it's looked for again.
                        if let Where::Label { label, panel, .. } = &w
                            && now - d.since > 0.5
                            && run.down.is_none()
                            && d.hop.is_none()
                            && d.mores < 3
                        {
                            let name = zigzag::i18n::trc("panel", "More").to_string();
                            let more = Where::Label { label: name.clone(), panel: *panel, role: Some(Kind::Button) };
                            if plain(label) != plain(&name)
                                && matches!(self.teach_locate(ctx, &more, run.bar), Ok(_) | Err(Miss::Hidden(..)))
                            {
                                run.folds.get_or_insert_with(|| self.prefs.folds.clone());
                                let State::Acting(d) = &mut run.state else { unreachable!() };
                                d.mores += 1;
                                use PointerButton::Primary;
                                let press =
                                    [Op::Go(more), Op::Hold(0.22), Op::Down(Primary), Op::Hold(0.13), Op::Up(Primary), Op::Hold(0.5)];
                                for op in press.into_iter().rev() {
                                    d.ops.push_front(op);
                                }
                                d.since = now;
                                d.glide = None;
                                return Ok(());
                            }
                        }
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        if now - d.since > PATIENCE && d.by_row && d.hop.is_none() {
                            let Where::Layer(name) = &w else { return Err(why) };
                            // (Not there at all, rather than out of reach.)
                            if self.resolve(Some(&Value::String(name.clone()))).is_err() {
                                return Err(self.no_such_object(name));
                            }
                            return Err(format!(
                                "{name} can't be clicked on the canvas, even close in (it's under other objects, or locked or hidden), and its row isn't in the Layers panel's list either: hide or move what covers it in a step before"
                            ));
                        }
                        if now - d.since > PATIENCE {
                            // The way to a panel didn't work out by hand
                            // (its button isn't where it's looked for):
                            // the panel is shown, and what's in it found.
                            let Some((p, left)) = d.hop.take() else { return Err(why) };
                            d.ops.drain(..left.min(d.ops.len()));
                            d.since = now;
                            d.glide = None;
                            self.dock.reveal(p);
                            self.dock.iconic = [false, false];
                            #[cfg(test)]
                            {
                                self.teach.forced += 1;
                            }
                            run.let_go(now);
                            return Ok(());
                        }
                        done = false;
                    }
                },
                Op::Down(b) => {
                    run.press(b, true, now);
                    frame = true;
                }
                Op::Up(b) => {
                    run.press(b, false, now);
                    frame = true;
                }
                Op::Hold(t) | Op::Dwell(t) => {
                    let State::Acting(d) = &run.state else { unreachable!() };
                    done = now - d.since >= t;
                }
                Op::Mods(m, why) => {
                    if m != run.mods {
                        run.events.push(egui::Event::ModifiersChanged(m));
                    }
                    run.mods = m;
                    // Keys held for a click or a drag show as keys pressed
                    // do, for as long as they're held.
                    let at = ctx.input(|i| i.time);
                    let caps = mod_caps(m, key_signs(ctx));
                    if !caps.is_empty() {
                        run.keys = Some(Keys { caps, caption: why, at, held: true });
                    } else if let Some(k) = run.keys.as_mut().filter(|k| k.held) {
                        k.let_go(at);
                    }
                }
                Op::Fresh => {
                    let at = run.pointer;
                    let field = ctx.memory(|m| m.focused()).is_some_and(|id| {
                        self.teach.seen().iter().any(|s| s.id == id.value() && Kind::Field.is(s.role) && s.rect.expand(2.0).contains(at))
                    });
                    if field {
                        for pressed in [true, false] {
                            run.events.push(egui::Event::Key {
                                key: Key::A,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: Modifiers::COMMAND,
                            });
                        }
                        frame = true;
                    }
                }
                Op::Text(text) => {
                    // A letter at a time, as it's typed (not all at one beat).
                    let State::Acting(d) = &mut run.state else { unreachable!() };
                    let beat = 0.085 + 0.05 * ((text.len() * 7 % 5) as f64 / 4.0);
                    if now - d.since < beat {
                        return Ok(());
                    }
                    let mut chars = text.chars();
                    if let Some(c) = chars.next() {
                        run.events.push(egui::Event::Text(c.to_string()));
                        frame = true;
                        let rest: String = chars.collect();
                        if !rest.is_empty() {
                            d.ops[0] = Op::Text(rest);
                            d.since = now;
                            done = false;
                        }
                    }
                }
                Op::Key(key, modifiers, pressed) => {
                    run.events.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                    frame = true;
                }
                Op::Zoom(to, part) => {
                    let canvas = self.ws.canvas_rect;
                    // Its middle, and how big it is (design units).
                    let target = match &to {
                        ZoomTo::Object(name) => {
                            let v = name.parse::<u64>().map(Value::from).unwrap_or_else(|_| Value::String(name.clone()));
                            match (self.resolve(Some(&v)), part) {
                                (Ok(i), _) => {
                                    let b = shape_bounds(&self.ed.doc.shapes[i]);
                                    Some((b.center(), b.width().max(b.height()).max(1.0), 0.3))
                                }
                                (Err(e), Part::Reach | Part::Asked) if part != Part::Reach || run.own_view.is_none() => {
                                    return Err(e);
                                }
                                (Err(_), _) => None,
                            }
                        }
                        ZoomTo::Spot(x, y, across) => Some((P::new(x * 10.0, y * 10.0), across * 10.0, 1.0)),
                    };
                    if let Some((middle, size, part_of)) = target {
                        let at = self.ws.view.to_screen(canvas, middle);
                        let small = canvas.width().min(canvas.height());
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        // (At the lesson's pace: a view drawn in, or the
                        // pointer wheeling, keeps up with its clock.)
                        let dt = ctx.input(|i| i.stable_dt).min(0.05) * self.teach.pace as f32;
                        match part {
                            // The pointer over it; all of the design in
                            // view first, if it's out of sight as the
                            // view is (asked for; by itself the teacher
                            // has done that already).
                            Part::Reach => {
                                let rest = at - run.pointer;
                                if !canvas.shrink(20.0).contains(at) {
                                    let own = matches!(d.ops.get(1), Some(Op::Zoom(_, Part::Own)));
                                    if !own && d.reach == 0 {
                                        d.reach = 1;
                                        for op in [Op::Hold(0.6), Op::Run(Action::ZoomFit)] {
                                            d.ops.push_front(op);
                                        }
                                        d.since = now;
                                        return Ok(());
                                    }
                                    if !own && now - d.since > 1.0 {
                                        return Err("that's outside the view even with the whole design showing".into());
                                    }
                                    done = own || now - d.since > 3.0;
                                } else if rest.length() > 1.5 && now - d.since < 4.0 {
                                    run.pointer += rest.normalized() * rest.length().min(700.0 * dt);
                                    run.events.push(egui::Event::PointerMoved(run.pointer));
                                    done = false;
                                }
                            }
                            // The view in round it (or out, when asked),
                            // a little a frame, the spot staying under
                            // the pointer.
                            Part::Own | Part::Asked => {
                                let asked = part == Part::Asked;
                                let now_px = (size / 10.0) as f32 * self.ws.view.scale;
                                let goal = if asked && part_of < 1.0 { 0.5 } else { part_of } * small;
                                let ratio = goal / now_px.max(0.01);
                                let (speed, long) = if asked { (2.4, 6.0) } else { (1.6, 1.5) };
                                let step = 1.0 + speed * dt;
                                let wanted = if asked { (ratio.ln()).abs() > 0.04 } else { ratio > 1.0 };
                                let stuck = (ratio > 1.0 && self.ws.view.scale >= 119.5) || (ratio < 1.0 && self.ws.view.scale <= 1.01);
                                if canvas.shrink(4.0).contains(run.pointer)
                                    && wanted
                                    && !stuck
                                    && d.glide.is_none_or(|(_, since)| now - since < long)
                                {
                                    d.glide.get_or_insert((run.pointer, now));
                                    run.events.push(egui::Event::Zoom(ratio.clamp(1.0 / step, step)));
                                    done = false;
                                }
                            }
                        }
                    }
                }
                Op::View => {
                    run.own_view = None;
                    run.view_back = None;
                }
                Op::Enter(pressed) => {
                    // (In a window or a dialog over the main one, Enter is
                    // its main button: the value goes in as the field is
                    // left, with Tab, and the window stays for the lesson.)
                    let over = over_at(ctx, run.pointer).is_some();
                    if pressed {
                        let key = if over { Key::Tab } else { Key::Enter };
                        run.keys = Some(Keys { caps: key_caps(Modifiers::NONE, key, key_signs(ctx)), caption: None, at: ctx.input(|i| i.time), held: false });
                    }
                    run.events.push(egui::Event::Key {
                        key: if over { Key::Tab } else { Key::Enter },
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    });
                    frame = true;
                }
                Op::InView(places) => {
                    let canvas = self.ws.canvas_rect;
                    let room = canvas.shrink(12.0);
                    // Clear both bars in a single move. Sliding just below
                    // the lesson can put the next Pen point under its options.
                    let bars = self.teach.options_rect.map_or(run.bar, |r| run.bar.union(r));
                    let spots: Vec<Pos2> = places.iter().filter_map(|w| self.teach_canvas_spot(w)).collect();
                    // (Out of view by less than the view is wide: the
                    // canvas is slid until they're in, at the closeness
                    // it has, which may be one the lesson asked for.
                    // What's over them there is seen to next.)
                    let safe = room.shrink(28.0);
                    let all = spots.iter().fold(Rect::NOTHING, |r, s| r.union(Rect::from_center_size(*s, Vec2::ZERO)));
                    let slides = matches!(&run.state, State::Acting(d) if d.cleared < 3);
                    if spots.iter().any(|s| !room.contains(*s))
                        && slides
                        && all.width() <= safe.width()
                        && all.height() <= safe.height()
                    {
                        let by = Vec2::new(
                            (safe.left() - all.left()).max(0.0) + (safe.right() - all.right()).min(0.0),
                            (safe.top() - all.top()).max(0.0) + (safe.bottom() - all.bottom()).min(0.0),
                        );
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        d.cleared += 1;
                        run.own_view.get_or_insert(self.ws.view);
                        d.ops.push_front(Op::Hold(0.15));
                        d.ops.push_front(Op::Slide(by));
                        d.slid = Vec2::ZERO;
                        d.since = now;
                        return Ok(());
                    }
                    if spots.iter().any(|s| !room.contains(*s)) {
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        run.own_view.get_or_insert(self.ws.view);
                        if d.sight == 0 {
                            // All of the design in view, said as it's
                            // done; then looked at again.
                            d.sight = 1;
                            let fit = menu_command("View > Zoom to Fit").map(|(path, _, sc)| {
                                let keys = sc.map(|sc| ctx.format_shortcut(&sc.egui())).unwrap_or_default();
                                format!("{}    {keys}", path.join("  ›  "))
                            });
                            for op in [Op::Hold(0.6), Op::Run(Action::ZoomFit), Op::Tip(fit, String::new())] {
                                d.ops.push_front(op);
                            }
                            d.since = now;
                            return Ok(());
                        }
                        // Off the whole design too: the view is drawn
                        // out round its middle until it's in.
                        let mid = canvas.center();
                        let most = spots
                            .iter()
                            .map(|s| ((s.x - mid.x).abs() / (room.width() / 2.0)).max((s.y - mid.y).abs() / (room.height() / 2.0)))
                            .fold(1.0f32, f32::max);
                        // (No further out than the canvas itself goes.)
                        self.ws.view.scale = (self.ws.view.scale / (most * 1.06)).clamp(1.0, 120.0);
                        self.fit_pending = false;
                        // (Looked at again from there, for what may be
                        // over them where they've come to.)
                        if d.sight < 3 {
                            d.sight += 1;
                            return Ok(());
                        }
                        frame = true;
                    } else if bars.is_positive() && spots.iter().any(|s| bars.expand(6.0).contains(*s)) {
                        // Under the lesson's own bar, which stays where it
                        // is: the canvas is slid down from under it until
                        // every spot is below it. Where that would take
                        // one off the canvas's foot (a drag from corner to
                        // corner), the view is drawn out instead until
                        // they're all below the bar.
                        let bar = bars.expand(6.0);
                        let top = spots.iter().map(|s| s.y).fold(f32::MAX, f32::min);
                        let foot = spots.iter().map(|s| s.y).fold(f32::MIN, f32::max);
                        let down = bar.bottom() + 8.0 - top;
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        if down > 0.0 && foot + down <= room.bottom() && d.cleared < 3 {
                            d.cleared += 1;
                            run.own_view.get_or_insert(self.ws.view);
                            d.ops.push_front(Op::Hold(0.15));
                            d.ops.push_front(Op::Slide(Vec2::new(0.0, down)));
                            d.slid = Vec2::ZERO;
                            d.since = now;
                            return Ok(());
                        } else if d.cleared < 4 {
                            d.cleared += 1;
                            run.own_view.get_or_insert(self.ws.view);
                            let mid = canvas.center();
                            let up = (mid.y - bar.bottom() - 8.0).max(40.0);
                            let most = spots
                                .iter()
                                .map(|s| {
                                    let dy = s.y - mid.y;
                                    ((s.x - mid.x).abs() / (room.width() / 2.0)).max(if dy < 0.0 { -dy / up } else { dy / (room.height() / 2.0) })
                                })
                                .fold(1.0f32, f32::max);
                            self.ws.view.scale = (self.ws.view.scale / (most * 1.06)).clamp(1.0, 120.0);
                            self.fit_pending = false;
                            return Ok(());
                        }
                    } else if let Some(by) = self.teach_clear_of(ctx, &spots, room, bars) {
                        // In view, but under something that floats over
                        // the canvas (the Pen's options, at its top): a
                        // press there would go to that. The canvas is
                        // slid from under it, as a person would, then
                        // looked at again.
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        if d.cleared < 2 {
                            d.cleared += 1;
                            run.own_view.get_or_insert(self.ws.view);
                            d.ops.push_front(Op::Hold(0.15));
                            d.ops.push_front(Op::Slide(by));
                            d.slid = Vec2::ZERO;
                            d.since = now;
                            return Ok(());
                        }
                    }
                }
                Op::Slide(by) => {
                    const TAKES: f64 = 0.35;
                    let State::Acting(d) = &mut run.state else { unreachable!() };
                    let t = (((now - d.since) / TAKES) as f32).clamp(0.0, 1.0);
                    let gone = by * (t * t * (3.0 - 2.0 * t));
                    let step = gone - d.slid;
                    d.slid = gone;
                    self.ws.view.center = self.ws.view.center - P::new(step.x as f64, step.y as f64) * (10.0 / self.ws.view.scale as f64);
                    self.fit_pending = false;
                    done = t >= 1.0;
                    if done {
                        d.slid = Vec2::ZERO;
                    }
                }
                Op::Check(a) => {
                    // (Deselect All with nothing selected: what it's for is
                    // so already, and the step goes on without it.)
                    if matches!(a, Action::Deselect) && !self.action_enabled(a) {
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        d.ops.clear();
                        run.left_out += 1;
                        continue;
                    }
                    // (The stitch type what's selected has already: the
                    // same again shows nothing, and the step goes on
                    // without it.)
                    if let Action::Kind(k) = a
                        && self.teach_has_kind(k)
                    {
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        d.ops.clear();
                        run.left_out += 1;
                        continue;
                    }
                    if !self.action_enabled(a) {
                        return Err("that menu command is greyed out now (what it works on isn't selected, or isn't of the kind it's for)".into());
                    }
                }
                Op::Run(a) => {
                    run.rings.push((run.pointer, now));
                    // (Not here, with the lesson out of `open`: see
                    // `run_next`.)
                    self.teach.run_next = Some(a);
                    frame = true;
                }
                Op::File(path) => self.teach.file = Some(path),
                Op::Tip(title, text) => {
                    let by = run.mark.unwrap_or(Rect::from_center_size(run.pointer, Vec2::splat(8.0)));
                    run.tip = Some(Tip { title, text, by });
                }
                Op::Keys(caps, caption) => {
                    run.keys = Some(Keys { caps, caption, at: ctx.input(|i| i.time), held: false });
                }
                Op::Into(w) => {
                    let found = self.teach_locate(ctx, &w, if matches!(w, Where::MenuRow(..)) { Rect::NOTHING } else { run.bar });
                    let State::Acting(d) = &mut run.state else { unreachable!() };
                    match found {
                        Ok(spot) => {
                            let to = spot.pos();
                            let r = match spot {
                                Spot::Control(r) | Spot::At(r, _) => r,
                                Spot::Point(p) => Rect::from_center_size(p, Vec2::splat(2.0)),
                            };
                            // (From one thing open in front to another:
                            // a menu to its submenu.)
                            let front = |at: Pos2| {
                                ctx.layer_id_at(at).filter(|l| l.order == egui::Order::Foreground && l.id != bar_layer())
                            };
                            if let (Some(from), Some(into)) = (front(run.pointer), front(to))
                                && from != into
                                && !r.x_range().contains(run.pointer.x)
                            {
                                let x = if to.x > run.pointer.x { r.left() + 14.0 } else { r.right() - 14.0 };
                                d.ops[0] = Op::Go(Where::Screen(Pos2::new(x, run.pointer.y)));
                                d.since = now;
                                d.glide = None;
                                done = false;
                            }
                        }
                        // (A submenu not open yet: a moment for it. What
                        // isn't there at all is the next op's to say.)
                        Err(_) => done = !matches!(w, Where::MenuRow(..)) || now - d.since > 0.6,
                    }
                }
                Op::Chosen => {
                    let on = run.mark.and_then(|r| self.teach_chosen(r));
                    if let Some(name) = on {
                        let State::Acting(d) = &mut run.state else { unreachable!() };
                        // (Its own turn is ops[0]; the press after it goes.)
                        if let Some(up) = d.ops.iter().position(|op| matches!(op, Op::Up(_))) {
                            d.ops.drain(1..=up);
                            d.ops.insert(1, Op::Hold(0.8));
                        }
                        let said = tr!(
                            "{kind} is its stitch type already. Clicking it again would turn its stitching off.",
                            kind = name
                        );
                        let by = run.mark.unwrap_or(Rect::from_center_size(run.pointer, Vec2::splat(8.0)));
                        let text = match run.tip.take() {
                            Some(t) if !t.text.trim().is_empty() => format!("{said} {}", t.text),
                            _ => said,
                        };
                        run.tip = Some(Tip { title: None, text, by });
                    }
                }
                Op::Read => {
                    // (A step taken by hand leaves its last note up until
                    // the next; played through, there's time to read it.)
                    let State::Acting(d) = &run.state else { unreachable!() };
                    let last = d.act + 1 >= run.lesson.steps[run.at].acts.len();
                    let wait = match &run.tip {
                        Some(t) if !(last && !run.playing) => {
                            reading(&t.text) + if t.title.is_some() { 0.8 } else { 0.0 }
                        }
                        _ => 0.0,
                    };
                    done = now - d.since >= wait;
                    if done {
                        // (A file its command didn't ask for isn't kept
                        // for the next that does.)
                        self.teach.file = None;
                        // (A note that only named the command goes with
                        // the command.)
                        if run.tip.as_ref().is_some_and(|t| t.text.trim().is_empty()) {
                            run.tip = None;
                        }
                    }
                }
            }
            if done && let State::Acting(d) = &mut run.state {
                d.ops.pop_front();
                d.since = now;
                d.glide = None;
                if let Some((_, left)) = &mut d.hop {
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        d.hop = None;
                    }
                }
            }
            if !done || frame {
                return Ok(());
            }
        }
    }
}

// ---------------------------------------------------------------------
// What's drawn

/// A name tag hung from a pointer, as shared canvases tag each person's.
fn paint_tag(p: &egui::Painter, at: Pos2, name: &str, fill: Color32, strength: f32) {
    let ink = Color32::WHITE.gamma_multiply(strength);
    let g = p.layout_no_wrap(name.to_string(), egui::FontId::proportional(11.0), ink);
    let r = Rect::from_min_size(at + Vec2::new(13.0, 21.0), g.size() + Vec2::new(12.0, 5.0));
    p.rect_filled(r.translate(Vec2::new(0.0, 1.0)), r.height() / 2.0, Color32::from_black_alpha((60.0 * strength) as u8));
    p.rect_filled(r, r.height() / 2.0, fill.gamma_multiply(strength));
    p.galley(r.min + Vec2::new(6.0, 2.5), g, ink);
}

/// The teacher's pointer, not to be taken for the person's own: larger
/// than the system's, in the teacher's blue with a white edge, in a glow,
/// and with its name hung from it.
/// (`size`: 1.3 in the window. `tag`: with its name; not in a video, where
/// there's no other pointer to tell it from.)
fn paint_pointer(p: &egui::Painter, at: Pos2, own_glyph: bool, strength: f32, size: f32, tag: bool) {
    let c = |a: f32| BLUE.gamma_multiply(a * strength);
    let k = size / 1.3;
    let heart = at + if own_glyph { Vec2::ZERO } else { Vec2::new(5.0, 8.0) * k };
    for (r, a) in [(32.0, 0.06), (23.0, 0.10), (15.0, 0.17)] {
        p.circle_filled(heart, r * k, c(a));
    }
    if tag {
        paint_tag(p, at, tr("Teacher"), BLUE, strength);
    }
    if own_glyph {
        // (The tool's own cursor is drawn at the pointer: a ring round it.)
        p.circle_stroke(at, 12.0 * k, Stroke::new(2.0 * k, c(0.95)));
        return;
    }
    let pt = |x: f32, y: f32| at + Vec2::new(x, y) * size;
    let outline = vec![
        pt(0.0, 0.0),
        pt(0.0, 16.0),
        pt(4.4, 12.0),
        pt(7.3, 18.5),
        pt(9.6, 17.5),
        pt(6.8, 11.2),
        pt(11.6, 11.2),
    ];
    // (A shadow under it, so it reads on the blue of a selected row too.)
    let shadow: Vec<Pos2> = outline.iter().map(|q| *q + Vec2::new(0.8, 1.6) * k).collect();
    p.add(egui::Shape::closed_line(shadow, Stroke::new(2.4 * k, Color32::from_black_alpha((70.0 * strength) as u8))));
    let fill = c(1.0);
    for part in [
        vec![outline[0], outline[1], outline[2]],
        vec![outline[0], outline[2], outline[5]],
        vec![outline[0], outline[5], outline[6]],
        vec![outline[2], outline[3], outline[4], outline[5]],
    ] {
        p.add(egui::Shape::convex_polygon(part, fill, Stroke::NONE));
    }
    p.add(egui::Shape::closed_line(outline, Stroke::new(1.8 * k, Color32::WHITE.gamma_multiply(strength))));
}

/// The lesson bar's room at its sides, and the size of a step's sentence.
const BAR_PAD: f32 = 14.0;
const BAR_SAY: f32 = 14.5;

/// How far into the lesson its bar is ("2/8", read out as `label`, "Step
/// 2 of 8") and the tool in hand, as one piece in two parts, a rule
/// between them: in front of the step's sentence. (The tool alone where
/// there's none in hand: the lesson is over, or a step failed.)
fn step_badge(
    ui: &mut egui::Ui,
    at: usize,
    of: usize,
    more: bool,
    label: &str,
    failed: bool,
    tool: Option<(crate::icons::Icon, &str)>,
) -> egui::Response {
    let p = crate::theme::pal_ui(ui);
    // (On the bar's light ground, as End is; amber for a step that
    // couldn't be shown.)
    let (fill, ink) = match (failed, p.dark) {
        (true, true) => (p.warning.gamma_multiply(0.38), p.text),
        (true, false) => (p.warning.gamma_multiply(0.2), p.text),
        (false, _) => (p.hover, p.text),
    };
    let g = ui.painter().layout_no_wrap(format!("{}/{}{}", at, of, if more { "+" } else { "" }), crate::theme::semibold(11.5), ink);
    let step_w = g.size().x + 16.0;
    let t = tool.map(|(icon, name)| (icon, name, ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(12.0), ink)));
    let tool_w = t.as_ref().map_or(0.0, |(_, _, g)| 1.0 + 8.0 + 14.0 + 5.0 + g.size().x + 9.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(step_w + tool_w, CHIP_H), egui::Sense::hover());
    ui.painter().rect_filled(r, CHIP_R, fill);
    let step = Rect::from_min_size(r.min, Vec2::new(step_w, CHIP_H));
    ui.painter().galley(step.center() - g.size() / 2.0, g, ink);
    let resp = ui.interact(step, ui.scope_id().with("lesson-step"), egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    if let Some((icon, name, g)) = t {
        // The rule between the two parts: the bar's own ground.
        ui.painter().vline(step.right() + 0.5, (r.top() + 5.0)..=(r.bottom() - 5.0), Stroke::new(1.0, p.toolbar));
        let part = Rect::from_min_max(Pos2::new(step.right() + 1.0, r.top()), r.max);
        let icon_r = Rect::from_center_size(Pos2::new(part.left() + 8.0 + 7.0, part.center().y), Vec2::splat(14.0));
        crate::icons::paint(ui.painter(), icon_r, icon, ink);
        ui.painter().galley(Pos2::new(icon_r.right() + 5.0, part.center().y - g.size().y / 2.0), g, ink);
        let tool = ui.interact(part, ui.scope_id().with("lesson-tool"), egui::Sense::hover());
        tool.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
    }
    resp.on_hover_text(label)
}

/// How tall the bar's small pieces are (the tool in hand, End, the step's
/// badge), and how round.
const CHIP_H: f32 = 22.0;
const CHIP_R: f32 = 5.0;

/// The bar's End: as tall as the step's piece, on the same ground.
/// Blue once the lesson's done (`done`): what there is left to press.
fn end_button(ui: &mut egui::Ui, done: bool) -> egui::Response {
    let p = crate::theme::pal_ui(ui);
    let name = zigzag::i18n::trc("lesson", "End");
    let ink = if done { Color32::WHITE } else { p.text };
    let g = ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(12.0), ink);
    let (r, resp) = ui.allocate_exact_size(Vec2::new((g.size().x + 20.0).max(44.0), CHIP_H), egui::Sense::click());
    // (By a name of its own: a satin's End, in the Stitch panel, is
    // another thing.)
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("End the lesson")));
    let fill = match (done, resp.is_pointer_button_down_on(), resp.hovered()) {
        (true, true, _) => p.accent.gamma_multiply(0.8),
        (true, _, true) => p.accent.gamma_multiply(1.15),
        (true, _, _) => p.accent,
        (false, true, _) => p.pressed,
        (false, _, true) => p.control,
        _ => p.hover,
    };
    ui.painter().rect_filled(r, CHIP_R, fill);
    ui.painter().galley(r.center() - g.size() / 2.0, g, ink);
    resp.on_hover_text(tr("End the lesson and go back to what you were doing"))
}

/// A button of the lesson's bar with its name beside its icon (`words`;
/// the icon alone where the bar is narrow), as tall as its icon buttons.
fn bar_button(ui: &mut egui::Ui, icon: crate::icons::Icon, name: &str, tip: &str, on: bool, words: bool) -> egui::Response {
    const H: f32 = 26.0;
    let p = crate::theme::pal_ui(ui);
    let enabled = ui.is_enabled();
    let c = if !enabled {
        p.tertiary
    } else if on {
        p.accent
    } else {
        p.secondary
    };
    let g = words.then(|| ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(12.0), c));
    let w = match &g {
        Some(g) => 8.0 + 15.0 + 5.0 + g.size().x + 9.0,
        None => H,
    };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, H), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    let bg = if on {
        Some(if p.dark { Color32::from_rgb(70, 70, 74) } else { Color32::from_rgb(222, 222, 224) })
    } else if resp.is_pointer_button_down_on() {
        Some(p.pressed)
    } else if resp.hovered() && enabled {
        Some(p.hover)
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(r, 6.0, bg);
    }
    let left = if g.is_some() { r.left() + 8.0 } else { r.center().x - 7.5 };
    let box_ = Rect::from_min_size(Pos2::new(left, r.center().y - 7.5), Vec2::splat(15.0));
    crate::icons::paint(ui.painter(), box_, icon, c);
    if let Some(g) = g {
        ui.painter().galley(Pos2::new(box_.right() + 5.0, r.center().y - g.size().y / 2.0), g, c);
    }
    resp.on_hover_text(tip)
}

/// Why a step couldn't be shown, as the lesson's bar says it: what went
/// wrong, without what follows that for the agent (everything else on
/// screen, by name; how to put the step right).
pub(crate) fn for_person(why: &str) -> String {
    let first = why.find(". ").map_or(why, |k| &why[..=k]);
    let first = first.find(": a press would").map_or(first, |k| &first[..k]);
    let mut out: String = first.trim_end_matches('.').chars().take(200).collect();
    if out.len() < first.trim_end_matches('.').len() {
        out.push('…');
    } else {
        out.push('.');
    }
    out
}

/// The outline round what the teacher is using.
fn paint_mark(p: &egui::Painter, r: Rect, now: f64) {
    let beat = 0.75 + 0.25 * (now * 5.0).sin() as f32;
    let r = r.expand(3.0);
    for (w, a) in [(9.0, 0.10), (5.5, 0.22), (2.0, 1.0)] {
        p.rect_stroke(r, 7.0, Stroke::new(w, BLUE.gamma_multiply(a * beat)), egui::StrokeKind::Middle);
    }
}

/// Where a note of `size` goes beside `by` (what it's about, widened to
/// its panel's column): to its right, else the left, else under, else
/// over; on `screen`, never over the lesson's `bar`, and off `avoid` (the
/// work on the canvas) where one of those four places is.
fn tip_spot(by: Rect, size: Vec2, screen: Rect, bar: Rect, avoid: &[Rect]) -> Rect {
    // (About a spot on the work itself, a click on the object: beside the
    // whole of it, its line still to the spot.)
    let by = avoid
        .iter()
        .filter(|a| a.intersects(by))
        .fold(by, |b, a| b.union(a.expand(6.0)));
    // To the right of it, else the left, else under, else over.
    let places = [
        Pos2::new(by.right() + 6.0, by.center().y - size.y / 2.0),
        Pos2::new(by.left() - 6.0 - size.x, by.center().y - size.y / 2.0),
        Pos2::new(by.center().x - size.x / 2.0, by.bottom() + 6.0),
        Pos2::new(by.center().x - size.x / 2.0, by.top() - 6.0 - size.y),
    ];
    // (Never over the lesson's bar, which says what the step is.)
    let room = screen.shrink(6.0);
    let clear = |r: &Rect| !r.intersects(bar.expand(4.0));
    // (And off the work, if any of the four is: else as before.)
    let off_work = |r: &Rect| !avoid.iter().any(|a| r.intersects(a.expand(6.0)));
    places
        .into_iter()
        .map(|min| Rect::from_min_size(min, size))
        .find(|r| room.contains_rect(*r) && clear(r) && off_work(r))
        .or_else(|| {
            places
                .into_iter()
                .map(|min| Rect::from_min_size(min, size))
                .find(|r| room.contains_rect(*r) && clear(r))
        })
        .unwrap_or_else(|| {
            let r = Rect::from_min_size(places[2], size);
            let r = r.translate(Vec2::new(
                (room.left() - r.left()).max(0.0) - (r.right() - room.right()).max(0.0),
                (room.top() - r.top()).max(0.0) - (r.bottom() - room.bottom()).max(0.0),
            ));
            if clear(&r) {
                return r;
            }
            // Under the bar, or over it, whichever keeps it on screen.
            let under = r.translate(Vec2::new(0.0, bar.bottom() + 8.0 - r.top()));
            if room.contains_rect(under) { under } else { r.translate(Vec2::new(0.0, bar.top() - 8.0 - r.bottom())) }
        })
}

/// A note beside `tip.by`: on the side with room for it. For a control
/// in a dock (`column`), beside the dock, clear of the controls round it,
/// with a line to the one it's about.
/// (`video`: for a lesson's video, how many times life size the note is
/// seen there: larger words, at the size that makes them the same in the
/// video however far in its camera is.)
/// It keeps clear of `avoid` too (the work just done, on the canvas:
/// what's selected), where there's room; and with the person's own
/// pointer over it (`person`), it all but fades, so what's under it can
/// be seen and reached.
#[allow(clippy::too_many_arguments)]
fn paint_tip(
    ctx: &egui::Context,
    p: &egui::Painter,
    tip: &Tip,
    screen: Rect,
    column: Option<Rect>,
    bar: Rect,
    avoid: &[Rect],
    person: Option<Pos2>,
    video: Option<(f32, f32, f32)>,
) {
    let big = video.is_some();
    // (In a video: how close its camera settles, how wide a note may be
    // and how large its words are, both as at rest.)
    let (near, wide, size) = video.unwrap_or((1.0, 400.0, 21.0));
    let k = 1.0 / near;
    let (font, w, pad): (f32, f32, f32) = if big { (size * k, wide * k, 0.7 * size * k) } else { (12.5, 250.0, 10.0) };
    let white = Color32::WHITE;
    let title = tip.title.as_ref().map(|t| {
        p.layout(t.clone(), if big { crate::theme::heavy(font) } else { egui::FontId::proportional(13.0) }, white, if big { w } else { w.max(360.0) })
    });
    let body = (!tip.text.is_empty())
        .then(|| p.layout(tip.text.clone(), if big { crate::theme::semibold(font) } else { egui::FontId::proportional(font) }, white, w));
    let mut size = Vec2::ZERO;
    for g in [&title, &body].into_iter().flatten() {
        size.x = size.x.max(g.size().x);
        size.y += g.size().y;
    }
    if title.is_some() && body.is_some() {
        size.y += 6.0;
    }
    let size = size + Vec2::splat(2.0 * pad);
    let by = match column {
        Some(c) if c.contains(tip.by.center()) => {
            Rect::from_x_y_ranges(c.x_range(), tip.by.y_range()).expand2(Vec2::new(4.0, 8.0))
        }
        _ => tip.by.expand(8.0),
    };
    let at = tip_spot(by, size, screen, bar, avoid);
    let dark = crate::theme::pal(ctx).dark;
    // (Faded while the person's pointer is on it.)
    let under = person.is_some_and(|q| at.expand(6.0).contains(q));
    let fade = ctx.animate_bool_with_time(egui::Id::unique("teach tip under the pointer"), under, 0.15);
    let alpha = 1.0 - 0.85 * fade;
    let fill = if dark { Color32::from_rgb(22, 92, 200) } else { Color32::from_rgb(20, 104, 224) };
    let fill = fill.gamma_multiply(alpha);
    let white = white.gamma_multiply(alpha);
    p.rect_filled(at.translate(Vec2::new(0.0, 2.0)), 9.0, Color32::from_black_alpha((50.0 * alpha) as u8));
    p.rect_filled(at, 9.0, fill);
    // A stem toward what it's about; a line to it, if it's a way off.
    let from = at.clamp(tip.by.center());
    let to = tip.by.clamp(from);
    let toward = (to - from).normalized();
    if toward.is_finite() && toward != Vec2::ZERO {
        let side = Vec2::new(-toward.y, toward.x) * 5.0;
        p.add(egui::Shape::convex_polygon(
            vec![from + side, from - side, from + toward * 8.0],
            fill,
            Stroke::NONE,
        ));
        if from.distance(to) > 14.0 {
            p.line_segment([from, to], Stroke::new(1.5, fill));
            p.circle_filled(to, 3.0, fill);
        }
    }
    let mut y = at.top() + pad;
    if let Some(g) = title {
        let h = g.size().y;
        p.galley(Pos2::new(at.left() + pad, y), g, white);
        y += h + 6.0;
    }
    if let Some(g) = body {
        p.galley(Pos2::new(at.left() + pad, y), g, white);
    }
}

/// The notice before a lesson's video begins (it isn't in the video).
fn paint_lead(ctx: &egui::Context, canvas: Rect) {
    use crate::theme::space;
    let p = crate::theme::pal(ctx);
    egui::Area::new(egui::Id::unique("teacher's video notice"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(canvas.center())
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.toolbar)
                .stroke(Stroke::new(1.0, p.separator))
                .corner_radius(9.0)
                .inner_margin(egui::Margin::symmetric((space::M + space::S) as i8, space::M as i8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(space::S, space::XS);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(tr("Recording the lesson as a video")).size(15.0).strong().color(p.text),
                        );
                        ui.label(
                            egui::RichText::new(tr("It plays from the start. Press Esc to stop without saving."))
                                .size(13.0)
                                .color(p.secondary),
                        );
                    });
                });
        });
}

/// What a lesson's video has over the window, as the words over a phone
/// video are: the lesson's name at the top (and nothing over it: the apps a
/// video is shared in put bars of their own there); and the step's sentence, large and heavy, on
/// a dark band across the top, which is as tall for the whole video. Laid out on
/// the sheet the video's shape has for them, on `layer`, which is then
/// drawn at the size and place that puts it so over `part`, the part of
/// the window the video's frame shows. The words' tab, where it is in the
/// window.
#[allow(clippy::too_many_arguments)]
fn paint_film(
    ctx: &egui::Context,
    layer: egui::LayerId,
    screen: Rect,
    part: Rect,
    cam: &Camera,
    title: &str,
    say: &str,
    fresh: f32,
) -> Rect {
    use egui::text::LayoutJob;
    // (Laid out on the video's own sheet: the window, or for a shape of
    // its own one of a set size, so the words are as large in the video
    // whatever the window's size.)
    let lay = cam.shape.lay();
    let screen = cam.shape.stage(screen);
    let (head, foot) = (screen.top() + lay.top * screen.height(), screen.bottom() - lay.foot * screen.height());
    let p = ctx.layer_painter(layer).with_clip_rect(screen);
    let white = Color32::WHITE;
    let ink = Color32::from_gray(16);
    // The lesson's name.
    let mut top = head + 18.0;
    if !title.is_empty() {
        let mut job = LayoutJob::simple(title.to_string(), crate::theme::heavy(23.0), ink, lay.name_w * screen.width());
        job.halign = egui::Align::Center;
        let g = p.layout_job(job);
        let at = Pos2::new(screen.center().x, top + 8.0);
        let r = g.rect.translate(at.to_vec2()).expand2(Vec2::new(16.0, 8.0));
        if cam.head > 0.02 {
            let mut p = p.clone();
            p.set_opacity(cam.head);
            p.rect_filled(r.translate(Vec2::new(0.0, 2.0)), 12.0, Color32::from_black_alpha(60));
            p.rect_filled(r, 12.0, white);
            p.galley(at, g, ink);
        }
        top = r.bottom() + 14.0;
    }
    // The step's sentence: on a band across the top of the frame, as
    // tall for the whole video, the words in the middle of it. They never
    // move, and nothing of the app is under them: the app is laid out
    // under the band while the video is made, and the camera keeps what's
    // being done below it.
    let _ = (top, foot);
    let band = Rect::from_min_max(screen.min, Pos2::new(screen.right(), screen.top() + cam.band * screen.height()));
    p.rect_filled(band, 0.0, BAND);
    let g = film_words(ctx, cam.shape, screen.width(), say);
    let room = Rect::from_min_max(Pos2::new(band.left(), head), band.max);
    // (Coming in: faded up, and risen a few points into its place.)
    let e = 1.0 - (1.0 - fresh).powi(3);
    let at = Pos2::new(screen.center().x, room.center().y - g.rect.height() / 2.0 + (1.0 - e) * 7.0);
    let mut over = p.clone();
    over.set_opacity(e);
    over.galley(at, g, white);
    let words = band;
    // Over the part of the window the frame shows.
    let k = part.width() / screen.width();
    let to = egui::emath::TSTransform::new(part.min.to_vec2() - screen.min.to_vec2() * k, k);
    ctx.transform_layer_shapes_after_rounding(layer, to);
    to * words
}

/// What the person asked of the lesson's bar.
enum Asked {
    Back,
    Next,
    Play(bool),
    Replay,
    End,
}

impl Teach {
    /// While a video of a shape of its own is made: the part of the canvas
    /// its frame shows at rest, between the lesson's name and the step's
    /// words. A fit of the view puts the design there, not in the middle
    /// of a canvas the frame shows only some of.
    /// While a video is made: how tall the band of the step's words is
    /// at the top of the window (points), which the app is laid out
    /// under.
    pub(crate) fn film_band(&self, screen: Rect) -> Option<f32> {
        let cam = &self.film.as_ref()?.cam;
        Some((cam.band * cam.shape.frame(screen).y).round())
    }

    pub(crate) fn film_zone(&self, screen: Rect, canvas: Rect) -> Option<Rect> {
        let shape = self.film.as_ref()?.cam.shape;
        if shape == Shape::Window {
            return None;
        }
        let frame = shape.rest(screen, canvas);
        let (a, b) = shape.clear(self.film.as_ref()?.cam.band);
        let zone = Rect::from_min_max(
            Pos2::new(frame.left(), frame.top() + a * frame.height()),
            Pos2::new(frame.right(), frame.top() + b * frame.height()),
        )
        .intersect(canvas);
        (zone.width() > 40.0 && zone.height() > 40.0).then_some(zone)
    }
}

impl Studio {
    /// The lesson's bar, the outline, the note and the pointer, over
    /// everything else. After the frame's own drawing.
    pub(crate) fn teach_overlay(&mut self, ctx: &egui::Context) {
        let Some(run) = self.teach.open.as_ref().filter(|_| !self.teach.away) else { return };
        let now = self.teach.clock;
        let screen = ctx.content_rect();
        let beside = self.teach.split.is_some() && self.teach.film.is_none();
        // (Over both panes of a split, where it stays as they take turns.)
        let canvas = self.teach.area.filter(|_| beside).unwrap_or(self.ws.canvas_rect);
        let acting = matches!(run.state, State::Acting(_));
        let teachers = acting || matches!(run.state, State::Gap(_)) || self.teach.copy_in_front();
        let p = crate::theme::pal(ctx);

        // The bar: over the canvas, at the middle of its top (under an
        // isolation bar, if there's one).
        let lower = !self.ed.isolated.is_empty() || self.ws.view_tools.stitch_edit.is_some() || self.is_pattern_tab();
        // A video of the lesson is being made: the bar is a caption, with
        // larger words and nothing to press (and before it begins, there's
        // only a notice that it's about to).
        let stage = self.teach.film.as_ref().map(|f| f.stage);
        let look = matches!(stage, Some(Stage::Title(_) | Stage::Rolling | Stage::Tail(_)));
        let lead = matches!(stage, Some(Stage::Lead(_)));
        let width = (canvas.width() - 24.0).clamp(240.0, 600.0);
        // (Always there: a menu, a list or a window opened over it is
        // drawn over it, and the canvas is slid from under it for a spot
        // the teacher works on.)
        let y = canvas.top() + if lower { 52.0 } else { 10.0 };
        let at = Pos2::new(canvas.center().x - width / 2.0, y);
        let n = run.lesson.steps.len();
        let k = run.shown(beside);
        let theirs = run.their_turn(beside);
        let (can_back, can_replay) = (run.can_go_back(), !run.before.is_empty());
        // (A video is of the whole lesson, from its start: on the design
        // itself, or on the teacher's copy of it where the lesson is
        // beside the person's own.)
        let can_film = !teachers
            && (can_replay || (run.at == 0 && matches!(run.state, State::Idle | State::Gap(_))))
            && !matches!(run.state, State::Failed(_))
            && self.teach.film_saving.is_none()
            && self.teach.making.is_none();
        // (Why a step couldn't be shown is written for the agent, which
        // is told it too: under a line for the person.)
        let why = match &run.state {
            State::Failed(why) => Some(for_person(why)),
            _ => None,
        };
        // (An agent that goes on working after its lesson may be making
        // the next: the lesson isn't called whole while it is.)
        let more = run.more.is_some() || (run.from_panel && self.agent.running());
        let why = why.filter(|_| !more);
        let say = match &run.state {
            State::Failed(_) if more => {
                tr!("That step didn't work. {agent} is finding another way to show it…", agent = self.agent.kind.name())
            }
            State::Failed(_) => tr("The teacher couldn't show this step.").to_string(),
            State::Done if more => {
                tr!("That part is shown. {agent} is still working…", agent = self.agent.kind.name())
            }
            // (A video ends on a line of its own.)
            State::Done => match &self.teach.film {
                Some(f) => closing(f.closing),
                None => tr("That's the whole lesson.").to_string(),
            },
            // (A step opened the system's file dialog: the person's.)
            _ if acting && self.file_dialog_open() => {
                tr("Choose the file in the dialog: the lesson goes on from there.").to_string()
            }
            // (A video's words are few: the step's first clause.)
            _ if self.teach.film.is_some() => film_line(&run.lesson.steps[k]),
            _ => run.lesson.steps[k].say.clone(),
        };
        let failed = matches!(run.state, State::Failed(_));
        let finished = matches!(run.state, State::Done);
        let last_shape = self.prefs.teach_shape;
        // Talking to the teacher (see [`ask`]): waiting for it, or its
        // answer, in the step's place on the bar; the field to write in.
        let thinking = self
            .teach
            .ask
            .waiting
            .as_ref()
            .filter(|(_, at)| self.agent.running() || *at == ask::QUEUED)
            .map(|(q, _)| q.clone());
        // (Sent while the teacher was at something else: it reads it next.)
        let queued = self.teach.ask.waiting.as_ref().is_some_and(|(_, at)| *at == ask::QUEUED);
        let reply = self.teach.ask.reply.clone();
        // (An earlier answer, paged back to: shown in the last one's place.
        // Clone only the single displayed entry rather than the whole Vec every frame.)
        let history_len = self.teach.ask.history.len();
        let page = self.teach.ask.page.filter(|&i| i < history_len);
        let displayed_answer: Option<(String, String)> = page
            .and_then(|i| self.teach.ask.history.get(i).cloned())
            .or_else(|| reply.clone())
            .or_else(|| self.teach.ask.history.last().cloned());
        let mut turn_page: Option<Option<usize>> = None;
        let can_ask = self.teach.film.is_none() && self.teach.making.is_none();
        let mut ask_toggle = false;
        let mut ask_send = false;
        let mut ask_close = false;
        let mut go_on = false;
        let playing = run.playing && !failed && !finished;
        // The tool in hand, by its name and icon, in front of the step's
        // sentence, while the lesson is under way.
        let in_hand = (!finished && !failed).then(|| {
            use zigzag::i18n::trc;
            if self.ws.tool == Tool::Shape {
                let k = self.ws.shapes.kind;
                (k.icon(), tr!("{tool} Tool", tool = tr(k.name())))
            } else {
                (crate::glossary::icon(self.ws.tool), tr!("{tool} Tool", tool = trc("tool", crate::glossary::tool(self.ws.tool).name)))
            }
        });
        let mut split = None;
        let mut asked = None;
        let mut collapse: Option<bool> = None;
        // The bar, drawn as the canvas's other bars are (a group's, an
        // object's stitches): what the step is on its first line with the
        // lesson's controls, the step's sentence under it.
        use crate::theme::space;
        let speed = self.prefs.teach_speed;
        let mut faster = false;
        let mut film: Option<Shape> = None;
        let making = self.teach.making.as_ref().map(|m| (m.done, m.left()));
        let mut unmake = false;
        let shown = if lead {
            paint_lead(ctx, canvas);
            Rect::NOTHING
        } else if look {
            // (The step's words are drawn with the rest of what the video
            // has over the window, below.)
            Rect::NOTHING
        } else if self.teach.collapsed {
            // Collapsed: in the canvas's corner, the step and its words on
            // one line, as wide as they need (the width going there as the
            // words change), and the way back out.
            let label = if finished { tr("Lesson").to_string() } else { tr!("Step {n} of {count}", n = k + 1, count = n) };
            let words = ctx.fonts_mut(|f| f.layout_no_wrap(say.clone(), egui::FontId::proportional(BAR_SAY), p.text)).size().x;
            let badge = ctx.fonts_mut(|f| f.layout_no_wrap(format!("{}/{}+", k + 1, n), crate::theme::semibold(11.5), p.text)).size().x + 16.0;
            // (End, as on the open bar, beside the way back out.)
            let end_w = ctx
                .fonts_mut(|f| f.layout_no_wrap(zigzag::i18n::trc("lesson", "End").to_string(), egui::FontId::proportional(12.0), p.text))
                .size()
                .x;
            let end_w = (end_w + 20.0).max(44.0);
            let min_w = BAR_PAD * 2.0 + badge + 8.0 + 8.0 + end_w + 8.0 + CHIP_H + 2.0;
            let most = (canvas.width() - 24.0).clamp(min_w.min(260.0), 600.0 + end_w + 8.0);
            let want = (min_w + words).clamp(min_w.min(most), most);
            let wide = ctx.animate_value_with_time(egui::Id::unique("teach-bar-collapsed-width"), want, 0.2);
            let corner = Pos2::new(canvas.left() + 10.0, at.y);
            egui::Area::new(bar_layer())
                .order(egui::Order::Foreground)
                .fixed_pos(corner)
                .show(ctx, |ui| {
                    ui.set_width(wide);
                    egui::Frame::new()
                        .fill(p.toolbar)
                        .stroke(Stroke::new(1.0, p.separator))
                        .corner_radius(7.0)
                        .inner_margin(egui::Margin::symmetric(BAR_PAD as i8, (space::S + 2.0) as i8))
                        .show(ui, |ui| {
                            use crate::icons::Icon;
                            use crate::theme::icon_button;
                            let inner = (wide - BAR_PAD * 2.0).max(40.0);
                            ui.set_width(inner);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.set_min_height(CHIP_H);
                                step_badge(ui, k + 1, n, run.more.is_some(), &label, failed && !more, None);
                                let room = (ui.available_width() - CHIP_H - 8.0 - end_w - 8.0).max(0.0);
                                let color = if failed { p.warning } else { p.text };
                                ui.allocate_ui_with_layout(Vec2::new(room, CHIP_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.set_max_width(room);
                                    ui.add(egui::Label::new(egui::RichText::new(say.as_str()).size(BAR_SAY).color(color)).truncate());
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if icon_button(ui, Icon::ChevronsRight, tr("Expand the Lesson Bar"), false, CHIP_H).clicked() {
                                        collapse = Some(false);
                                    }
                                    if end_button(ui, finished && !more).clicked() {
                                        asked = Some(Asked::End);
                                    }
                                });
                            });
                        });
                })
                .response
                .rect
        } else {
            egui::Area::new(bar_layer())
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::Frame::new()
                    .fill(p.toolbar)
                    .stroke(Stroke::new(1.0, p.separator))
                    .corner_radius(7.0)
                    .inner_margin(egui::Margin::symmetric(BAR_PAD as i8, (space::S + 2.0) as i8))
                    .show(ui, |ui| {
                        use crate::icons::Icon;
                        use crate::theme::icon_button;
                        ui.spacing_mut().item_spacing = Vec2::new(space::XS, space::XS);
                        // The step's sentence, the tool in hand in front of
                        // it and the way out of the lesson (End) at its
                        // right; then, under a rule, the lesson's controls,
                        // how far in it is first.
                        let color = if failed { p.warning } else { p.text };
                        ui.horizontal_top(|ui| {
                            // The sentence is what the bar is for: the
                            // largest words on it, wrapped short of End.
                            const END_W: f32 = 44.0;
                            let w = (ui.available_width() - END_W - space::M).max(80.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(w, 0.0),
                                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                                |ui| {
                                    ui.set_max_width(w);
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    // (A line as tall as the pieces at its ends,
                                    // its words centred on them.)
                                    ui.set_min_height(CHIP_H);
                                    // How far in the lesson is, and the tool in
                                    // hand: in front of what's done with it.
                                    step_badge(
                                        ui,
                                        k + 1,
                                        n,
                                        run.more.is_some(),
                                        &if finished { tr("Lesson").to_string() } else { tr!("Step {n} of {count}", n = k + 1, count = n) },
                                        failed && !more,
                                        in_hand.as_ref().map(|(icon, name)| (*icon, name.as_str())),
                                    );
                                    ui.add_space(2.0);
                                    // (The steps alone up here: talk with the
                                    // teacher is in the band at the foot.)
                                    ui.add(egui::Label::new(egui::RichText::new(say.as_str()).size(BAR_SAY).color(color)).wrap());
                                    // (Done: the way back to its start is in the
                                    // sentence too, where they're reading.)
                                    if finished && !more && can_replay && !acting && thinking.is_none() {
                                        if ui.link(egui::RichText::new(tr("Play it again")).size(BAR_SAY)).clicked() {
                                            asked = Some(Asked::Replay);
                                        }
                                        // Or kept as a video, in the shape
                                        // used last (the Video button has
                                        // the others).
                                        if can_film {
                                            ui.label(egui::RichText::new("·").size(BAR_SAY).color(p.tertiary));
                                        }
                                        if can_film
                                            && ui
                                                .link(egui::RichText::new(tr("Save as video")).size(BAR_SAY))
                                                .on_hover_text(tr("Save the lesson as a video: it's made in the background, and you can carry on meanwhile"))
                                                .clicked()
                                        {
                                            film = Some(last_shape);
                                        }
                                    }
                                },
                            );
                            // At the right: back to what they were doing.
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                // (And at the far right, the bar put away
                                // into the corner.)
                                if icon_button(ui, Icon::ChevronsLeft, tr("Collapse the Lesson Bar"), false, CHIP_H).clicked() {
                                    collapse = Some(true);
                                }
                                if end_button(ui, finished && !more).clicked() {
                                    asked = Some(Asked::End);
                                }
                            });
                        });
                        // (The step's commands aren't listed under its
                        // sentence: the tool in hand is on the badge, and
                        // the pointer shows the rest.)
                        if let Some(why) = &why {
                            ui.add(egui::Label::new(egui::RichText::new(why).size(13.0).color(p.secondary)).wrap());
                        }
                        if theirs {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(tr("Your turn: try it on your design, then go on to the next step."))
                                        .size(13.0)
                                        .color(p.secondary),
                                )
                                .wrap(),
                            );
                        }
                        ui.add_space(space::S);
                        let rule = ui.max_rect();
                        ui.painter().hline(
                            (rule.left() - BAR_PAD)..=(rule.right() + BAR_PAD),
                            ui.cursor().top(),
                            Stroke::new(1.0, p.separator),
                        );
                        ui.add_space(space::XS + 1.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            const B: f32 = 26.0;
                            // (As tall as its buttons from the start, so the
                            // badge is centred on them.)
                            ui.set_min_height(B);
                            // At the left: playing it. How fast, and on a
                            // step, from the start again, back a step, play
                            // or pause (paused, it waits after the step it's
                            // showing), next:
                            // always there, greyed when there's nothing for
                            // one to do. (The speed: a press goes on to the
                            // next, and round to the slowest.)
                            let pace = egui::RichText::new(format!("{}×", speed)).size(11.5);
                            if ui
                                .add(egui::Button::new(pace).small().min_size(Vec2::new(40.0, CHIP_H)))
                                .on_hover_text(tr("How fast the lesson plays (press to change)"))
                                .clicked()
                            {
                                faster = true;
                            }
                            ui.add_space(space::M);
                            if ui
                                .add_enabled_ui(can_replay, |ui| icon_button(ui, Icon::RotateTool, tr("Replay"), false, B))
                                .inner
                                .clicked()
                            {
                                asked = Some(Asked::Replay);
                            }
                            if ui
                                .add_enabled_ui(can_back, |ui| icon_button(ui, Icon::StepBack, tr("Previous Step"), false, B))
                                .inner
                                .clicked()
                            {
                                asked = Some(Asked::Back);
                            }
                            let (icon, label) = if playing {
                                (Icon::Pause, tr("Pause Lesson"))
                            } else {
                                (Icon::Play, tr("Play Lesson"))
                            };
                            if ui.add_enabled_ui(!finished, |ui| icon_button(ui, icon, label, playing, B)).inner.clicked() {
                                asked = Some(Asked::Play(!playing));
                            }
                            if ui
                                .add_enabled_ui(!finished, |ui| icon_button(ui, Icon::StepForward, tr("Next Step"), false, B))
                                .inner
                                .clicked()
                            {
                                asked = Some(Asked::Next);
                            }
                            // At the right, from the right: what's done
                            // with the lesson (beside the design, a video,
                            // asking the teacher), as icons.
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                // (The last icon's own edge under End's.)
                                ui.add_space(-4.0);
                                // Talking to the teacher about the lesson.
                                if ui
                                    .add_enabled_ui(can_ask, |ui| {
                                        bar_button(
                                            ui,
                                            Icon::Comment,
                                            tr("Ask the Teacher"),
                                            tr("Ask the teacher about this step, or to show it another way"),
                                            self.teach.ask.open,
                                            false,
                                        )
                                    })
                                    .inner
                                    .clicked()
                                {
                                    ask_toggle = true;
                                }
                                // (Its shape first, from a menu: the one used
                                // last is marked.)
                                let video = ui
                                    .add_enabled_ui(can_film, |ui| {
                                        bar_button(
                                            ui,
                                            Icon::Video,
                                            tr("Video…"),
                                            tr("Save the lesson as a video: it's made in the background, and you can carry on meanwhile"),
                                            false,
                                            false,
                                        )
                                    })
                                    .inner;
                                let last = self.prefs.teach_shape;
                                egui::Popup::menu(&video).id(bar_menu()).show(|ui| {
                                    ui.set_min_width(150.0);
                                    ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
                                    for shape in Shape::ALL {
                                        if ui.add(egui::Button::new(shape.name()).selected(shape == last)).clicked() {
                                            film = Some(shape);
                                            ui.close();
                                        }
                                    }
                                    ui.separator();
                                    let mut cuts = self.prefs.teach_cuts;
                                    if ui
                                        .checkbox(&mut cuts, tr("Quick Cuts"))
                                        .on_hover_text(tr("Go straight to each thing done: the pointer's trips across the window are left out of the video"))
                                        .changed()
                                    {
                                        self.prefs.teach_cuts = cuts;
                                        self.prefs.save();
                                    }
                                });
                                // Beside your own design, or on it: at any
                                // point (a step being shown starts again on
                                // the side it goes to).
                                if ui
                                    .add_enabled_ui(true, |ui| {
                                        bar_button(
                                            ui,
                                            Icon::Split,
                                            tr("Split"),
                                            tr("Split the canvas: the teacher shows each step on a copy of your design, and your own stays yours to try it on"),
                                            beside,
                                            false,
                                        )
                                    })
                                    .inner
                                    .clicked()
                                {
                                    split = Some(!beside);
                                }
                            });
                        });
                        // At the foot, in a darker band (as the object
                        // bar's outline row is): talking with the teacher.
                        // What was asked and its answer (or that it's
                        // thinking), then, under a rule, the field to write
                        // in: Enter sends it, Escape puts it away.
                        let field = self.teach.ask.open && can_ask;
                        // (While the field's open, its own row says the
                        // teacher's thinking, beside the spinner: nothing
                        // about it up here.)
                        let busy_below = thinking.is_some() && field && !queued && page.is_none();
                        let talk = can_ask && ((thinking.is_some() && !busy_below) || reply.is_some() || page.is_some() || (field && history_len > 0));
                        if field || talk {
                            // (Painted under what's in it, once its size is
                            // known.)
                            let band = ui.painter().add(egui::Shape::Noop);
                            // (As much band over the words as under them.)
                            let pad = space::S + 2.0;
                            ui.add_space(pad + space::XS);
                            let top = ui.cursor().top();
                            let across = ui.max_rect();
                            let mut bottom = top;
                            if talk {
                                let said = ui
                                    .horizontal_top(|ui| {
                                        // (Their start under the badge's.)
                                        ui.add_space(4.0);
                                        // Paging back through the answers
                                        // at the right, where there's more
                                        // than one.
                                        let pages = history_len;
                                        let pager = if pages > 1 { 2.0 * CHIP_H + 44.0 } else { 0.0 };
                                        let w = (ui.available_width() - 4.0 - pager).max(60.0);
                                        ui.allocate_ui_with_layout(Vec2::new(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                            ui.set_max_width(w);
                                            let shown = displayed_answer.as_ref();
                                            if thinking.is_some() && page.is_none() && !busy_below {
                                                ui.horizontal(|ui| {
                                                    // (Its spinner where the send button is, while
                                                    // the field's open; here, where it isn't.)
                                                    if !field {
                                                        ui.add(egui::Spinner::new().size(14.0).color(p.secondary));
                                                    }
                                                    let words = if queued {
                                                        tr("Sent: the teacher reads it when it's done with what it's doing.")
                                                    } else {
                                                        tr("Thinking…")
                                                    };
                                                    ui.add(egui::Label::new(egui::RichText::new(words).size(BAR_SAY).color(p.secondary)).wrap());
                                                });
                                            } else if let Some((q, answer)) = shown {
                                                ui.horizontal_wrapped(|ui| {
                                                    // (What it answers, under the pointer.)
                                                    ui.add(egui::Label::new(egui::RichText::new(answer.as_str()).size(BAR_SAY).color(p.text)).wrap())
                                                        .on_hover_text(tr!("“{prompt}”", prompt = q));
                                                    if page.is_none() && reply.is_some() && !finished && ui.link(egui::RichText::new(tr("Go on")).size(BAR_SAY)).clicked() {
                                                        go_on = true;
                                                    }
                                                });
                                            }
                                        });
                                        if pages > 1 {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                let at = page.unwrap_or(pages - 1);
                                                if ui
                                                    .add_enabled_ui(at + 1 < pages, |ui| icon_button(ui, Icon::ChevronRight, tr("Next Answer"), false, CHIP_H))
                                                    .inner
                                                    .clicked()
                                                {
                                                    turn_page = Some((at + 2 < pages).then_some(at + 1));
                                                }
                                                ui.label(egui::RichText::new(format!("{}/{}", at + 1, pages)).size(12.0).color(p.secondary));
                                                if ui
                                                    .add_enabled_ui(at > 0, |ui| icon_button(ui, Icon::ChevronLeft, tr("Previous Answer"), false, CHIP_H))
                                                    .inner
                                                    .clicked()
                                                {
                                                    turn_page = Some(Some(at.saturating_sub(1)));
                                                }
                                            });
                                        }
                                    })
                                    .response
                                    .rect;
                                bottom = said.bottom();
                                if field {
                                    // A rule between their talk and what
                                    // they're writing.
                                    ui.add_space(pad);
                                    ui.painter().hline(
                                        (across.left() - BAR_PAD)..=(across.right() + BAR_PAD),
                                        ui.cursor().top(),
                                        Stroke::new(1.0, p.separator),
                                    );
                                    ui.add_space(pad);
                                }
                            }
                            if field {
                                let row = ui
                                    .horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = space::XS;
                                        // (As tall as the send button from the
                                        // start, the words centred on it; and
                                        // their start under the badge's.)
                                        ui.set_min_height(26.0);
                                        ui.add_space(4.0);
                                        // (While the teacher's at what was
                                        // sent: "Thinking…", dim, beside the
                                        // spinner in the send button's place.)
                                        let busy = thinking.is_some().then(|| {
                                            egui::RichText::new(tr("Thinking…")).size(12.0).color(p.secondary)
                                        });
                                        let busy_w = busy.as_ref().map_or(0.0, |t| {
                                            egui::WidgetText::from(t.clone())
                                                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body)
                                                .size()
                                                .x
                                                + space::XS
                                        });
                                        let w = ui.available_width() - 26.0 - space::XS - busy_w;
                                        let field = ui.add(
                                            egui::TextEdit::singleline(&mut self.teach.ask.text)
                                                .hint_text(tr("Ask the teacher about this step…"))
                                                .frame(egui::Frame::NONE)
                                                // (A point down: centred by eye.)
                                                .margin(egui::Margin { left: 0, right: 0, top: 2, bottom: 0 })
                                                .font(egui::FontId::proportional(13.5))
                                                .desired_width(w),
                                        );
                                        self.teach.ask.field = Some(field.id);
                                        if std::mem::take(&mut self.teach.ask.focus) {
                                            field.request_focus();
                                        }
                                        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let esc = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
                                        let ready = !self.teach.ask.text.trim().is_empty() && thinking.is_none();
                                        if let Some(busy) = busy {
                                            ui.label(busy);
                                        }
                                        // (Round, as the Agent panel's.)
                                        let (r, sr) = ui.allocate_exact_size(Vec2::splat(26.0), if ready { egui::Sense::click() } else { egui::Sense::hover() });
                                        if thinking.is_some() {
                                            // (The teacher's at what was sent: a
                                            // spinner where the button is.)
                                            sr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, tr("Waiting for the teacher")));
                                            ui.put(Rect::from_center_size(r.center(), Vec2::splat(18.0)), egui::Spinner::new().size(18.0).color(p.secondary));
                                        } else {
                                            sr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ready, tr("Send")));
                                            let ink = if !ready { p.tertiary } else if sr.hovered() { p.text } else { p.secondary };
                                            ui.painter().circle_filled(r.center(), 11.0, ink);
                                            crate::icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(15.0)), Icon::ArrowUp, p.toolbar);
                                        }
                                        if (enter && ready) || sr.clicked() {
                                            ask_send = true;
                                        } else if esc {
                                            ask_close = true;
                                        }
                                    })
                                    .response
                                    .rect;
                                bottom = row.bottom();
                            }
                            // From the bar's edges, and down to its foot.
                            ui.painter().set(
                                band,
                                egui::epaint::RectShape::filled(
                                    Rect::from_min_max(
                                        egui::pos2(across.left() - BAR_PAD, top - pad),
                                        egui::pos2(across.right() + BAR_PAD, bottom + pad),
                                    ),
                                    egui::CornerRadius { nw: 0, ne: 0, sw: 7, se: 7 },
                                    Color32::from_black_alpha(if p.dark { 80 } else { 20 }),
                                ),
                            );
                        }
                        // A video of the lesson being made out of sight:
                        // how far along it is, about how long it has to
                        // go, and the way to give it up.
                        if let Some((done, left)) = &making {
                            ui.add_space(space::XS);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = space::S;
                                let small = |t: &str| egui::RichText::new(t).size(12.0).color(p.secondary);
                                ui.label(small(tr("Making the video")));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let stop = ui
                                        .add(egui::Button::new(tr("Cancel")).small())
                                        .on_hover_text(tr("Stop making the video: nothing of it is kept"));
                                    stop.widget_info(|| {
                                        egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Cancel the video"))
                                    });
                                    if stop.clicked() {
                                        unmake = true;
                                    }
                                    if let Some(left) = left {
                                        ui.label(small(left));
                                    }
                                    let bar = egui::ProgressBar::new(*done)
                                        .desired_width(ui.available_width())
                                        .desired_height(6.0)
                                        .fill(BLUE);
                                    ui.add(bar).on_hover_text(tr!("{percent}% made", percent = (*done * 100.0).round() as u32));
                                });
                            });
                        }
                    });
            })
            .response
            .rect
        };
        if faster {
            let k = SPEEDS.iter().position(|v| *v == speed_near(speed)).unwrap_or(2);
            self.prefs.teach_speed = SPEEDS[(k + 1) % SPEEDS.len()];
            self.prefs.save();
        }

        let top = ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("teacher")));
        // The window is the teacher's while it works: a thin frame says so
        // (in a split, round its own pane: see `teach_canvas`).
        if acting && !beside && !look {
            top.rect_stroke(screen.shrink(1.0), 0.0, Stroke::new(2.0, BLUE.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        }
        // (Where the step's note keeps clear of: what's selected on the
        // canvas, the work the step was about, to be looked at; and where
        // the person's own pointer is, which fades it.)
        let tip_avoid: Vec<Rect> = self
            .selection_screen_rect(self.ws.canvas_rect)
            .map(|r| r.intersect(self.ws.canvas_rect))
            .filter(|r| r.is_positive())
            .into_iter()
            .collect();
        // A window of the app's (a dialog, Trace Image, a list) open where
        // the bar is: over it, the bar staying where it is.
        if shown.is_positive() {
            for (_, r, layer) in self.teach_windows(Some(ctx)) {
                if let Some(l) = layer
                    && r.intersects(shown)
                {
                    ctx.move_to_top(l);
                }
            }
        }
        let person = self.teach.shared.lock().ok().and_then(|s| s.person_at);
        let run = self.teach.open.as_mut().unwrap();
        run.bar = shown;
        // A video's camera: on what the teacher is doing, and where it's
        // going; then what the video has over the window, for the part of
        // it the camera shows.
        let mut video = None;
        if look && let Some(f) = &mut self.teach.film {
            let (focus, keep) = match &run.state {
                State::Acting(d) => {
                    let what = run.lesson.steps.get(run.at).and_then(|s| s.acts.get(d.act)).map(|a| &a.what);
                    if matches!(what, Some(What::Shortcut(..))) {
                        // (A command by its keys: the pointer has no part
                        // in it, and what it does may be anywhere.)
                        (None, false)
                    } else if d.toward.is_none() && run.tip.is_none() {
                        // (Until the pointer sets off, the step's words
                        // are being read: the frame stays on what was
                        // done last.)
                        (None, true)
                    } else {
                        // (On its way somewhere: where it set off from
                        // and where it's going, which stay put while it
                        // travels, so the frame moves once for the trip
                        // and not all the way along it.)
                        let bound = d.glide.and(d.toward.as_ref()).map(Spot::pos);
                        let about = |at: Pos2| Rect::from_center_size(at, Vec2::splat(28.0));
                        let b = match (d.glide, bound) {
                            (Some((from, _)), Some(to)) => about(from).union(about(to)),
                            _ => about(run.pointer),
                        };
                        let mut b = b;
                        for r in [run.mark, run.tip.as_ref().map(|t| t.by)].into_iter().flatten() {
                            b = b.union(r);
                        }
                        // (A menu gone down is seen from its title to
                        // the row chosen, in one frame for the trip.)
                        if let Some(from) = d.trip {
                            b = b.union(about(from));
                        }
                        // In on a panel's small controls, where the
                        // teacher stays long enough for the frame to come
                        // in and rest: not for a tool taken on the way to
                        // the design, or a menu's title, pressed and left
                        // at once. Not on the design by itself: work there
                        // is seen at whatever closeness the frame has.
                        let menu = matches!(what, Some(What::Menu(..)));
                        let stays = if menu {
                            d.trip.is_some()
                        } else {
                            stay(&run.lesson.steps, run.at, d, run.tip.as_ref()) / f.speed.max(0.1) >= CAM_STAY
                        };
                        let near = if !canvas.contains(bound.unwrap_or(run.pointer)) && stays { 2.0 } else { 1.0 };
                        (Some((b.intersect(screen), near)), true)
                    }
                }
                State::Gap(_) | State::Idle => (None, true),
                _ => (None, false),
            };
            let mut busy = vec![Rect::from_center_size(run.pointer, Vec2::splat(28.0))];
            if let Some(t) = &run.tip {
                // (A note is beside what it's about: to its right, or under
                // it, a few hundred points at most.)
                busy.push(t.by.expand2(Vec2::new(420.0, 60.0) / f.cam.z));
            }
            f.cam.step(screen, canvas.center(), run.pointer, focus, keep, &busy, ctx.input(|i| i.time));
            let part = f.cam.part(screen);
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("teacher's video"));
            // (Its name was the title card's to say: not over every frame.)
            // (Each step's words come in softly where the last were: a
            // sign that they've changed, and nothing that moves about.)
            let clock = ctx.input(|i| i.time);
            if f.said.as_ref().is_none_or(|(was, _)| *was != say) {
                f.said = Some((say.clone(), clock));
            }
            let fresh = f.said.as_ref().map_or(1.0, |(_, since)| ((clock - since) / WORDS_IN).clamp(0.0, 1.0) as f32);
            let words = paint_film(ctx, layer, screen, part, &f.cam, "", &say, fresh);
            // (Its title card, over all of it, while that's up.)
            if let Some((card, Some(since))) = &f.card
                && !paint_card(ctx, part, card, ctx.input(|i| i.time) - since)
            {
                f.card = None;
            }
            // (For whoever is watching the window meanwhile: what the
            // video shows of it, marked just outside its edge.)
            let shaped = f.cam.shape != Shape::Window;
            if f.cam.z > 1.01 || shaped {
                top.rect_stroke(part.expand(2.0), 3.0, Stroke::new(1.5, BLUE.gamma_multiply(0.5)), egui::StrokeKind::Outside);
            }
            video = Some(Take {
                part,
                z: f.cam.z,
                near: f.cam.near,
                words,
                unit: f.cam.unit(screen),
                tip_w: if shaped { 0.7 * f.cam.shape.frame(screen).x } else { 400.0 },
                tip_size: if shaped { 24.0 * f.cam.unit(screen) } else { 21.0 },
                shaped,
            });
        }
        if let Some(r) = run.mark {
            // (Steady at rest, at its brightest: see the repaint below.)
            let pulsing = matches!(run.state, State::Acting(_) | State::Gap(_));
            paint_mark(&top, r, if pulsing { now } else { std::f64::consts::PI / 10.0 });
        }
        for (at, t) in &run.rings {
            let u = ((now - t) / 0.5).clamp(0.0, 1.0) as f32;
            top.circle_stroke(*at, 5.0 + 20.0 * u, Stroke::new(2.0, BLUE.gamma_multiply(1.0 - u)));
        }
        if let Some(t) = &run.tip {
            match video {
                Some(v) => paint_tip(ctx, &top, t, v.part, None, v.words, &[], None, Some((v.near, v.tip_w, v.tip_size))),
                None => paint_tip(ctx, &top, t, screen, self.dock_ui.column_at(t.by.center().x), shown, &tip_avoid, person, None),
            }
        }
        // Keys just pressed: large, low over the canvas the teacher works
        // on. Not shown for now (see `KEYS_SHOWN`), and never in a video
        // of the lesson: there the step's words and the pointer say
        // what's done, and keys over the picture are one more thing to
        // read.
        if let Some(keys) = &run.keys
            && KEYS_SHOWN
            && video.is_none()
        {
            let alpha = keys.alpha(ctx.input(|i| i.time));
            let pane = if beside { Rect::from_min_max(canvas.min, Pos2::new(canvas.center().x, canvas.bottom())) } else { canvas };
            // (Over the lesson's bar, where that's at the foot of the
            // canvas to keep clear of the work.)
            let mut y = pane.bottom() - (pane.height() * 0.2).max(70.0);
            if run.bar.is_positive() && run.bar.center().y > pane.center().y {
                y = y.min(run.bar.top() - 76.0);
            }
            if alpha > 0.0 {
                paint_keys(&top, keys, Pos2::new(pane.center().x, y), 0.86, alpha);
            }
        }
        // Over the canvas a tool draws its own cursor at the pointer and
        // hides the system's: the person's own pointer stays in sight.
        let own_glyph = acting && ctx.output(|o| o.cursor_icon) == egui::CursorIcon::None;
        if acting {
            ctx.set_cursor_icon(egui::CursorIcon::Default);
        }
        match video {
            // (The same size in the video however far in its camera is.)
            Some(v) => paint_pointer(&top, run.pointer, own_glyph, 1.0, 1.8 * v.unit.max(0.8) / v.z, false),
            None => {
                // (Gone once the lesson is done: it's back when the lesson
                // is played again, or goes on.)
                let there = ctx.animate_bool_with_time(egui::Id::unique("teach-pointer-there"), run.pointer_shows(), 0.35);
                if there > 0.0 {
                    paint_pointer(&top, run.pointer, own_glyph, if acting { 1.0 } else { 0.5 * there }, 1.3, true);
                }
            }
        }
        // The person's own pointer says whose it is too, while the teacher
        // has the window (its presses are held off, but on the bar).
        let theirs = self.teach.shared.lock().ok().and_then(|s| s.person_at);
        if acting
            && !look
            && let Some(at) = theirs.filter(|at| screen.contains(*at) && !shown.contains(*at))
        {
            let grey = if p.dark { Color32::from_gray(96) } else { Color32::from_gray(72) };
            paint_tag(&top, at, tr("You"), grey, 1.0);
        }
        // (The outline's pulse, while the teacher is actively working: at rest
        // or paused nothing moves, and the window isn't drawn again for it.)
        if run.mark.is_some() && !run.frozen && matches!(run.state, State::Acting(_) | State::Gap(_)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        // (The lesson moved on from the teacher's answer.)
        if asked.is_some() || go_on {
            self.teach.ask.reply = None;
            self.teach.ask.page = None;
        }
        if go_on {
            self.teach_play(true);
        }
        if ask_toggle {
            self.teach_ask_toggle();
        }
        if ask_close {
            self.teach.ask.open = false;
        }
        if ask_send {
            self.teach_ask_send(ctx);
        }
        match asked {
            Some(Asked::Back) => self.teach_back(),
            Some(Asked::Next) => self.teach_next(),
            Some(Asked::Play(on)) => self.teach_play(on),
            Some(Asked::Replay) => self.teach_replay(),
            Some(Asked::End) => self.teach_end_back(),
            None => {}
        }
        if let Some(p) = turn_page {
            self.teach.ask.page = p;
        }
        if let Some(on) = collapse {
            self.teach.collapsed = on;
            if on {
                self.teach.ask.open = false;
            }
        }
        if let Some(on) = split {
            // In the middle of a step: that step back to its start (as
            // Back would), the canvas split or put back together, and the
            // step shown again from its start on the side the lesson's on
            // now, playing as it was. (Not half a step carried across.)
            let mid = self.teach.acting();
            let playing = self.teach.open.as_ref().is_some_and(|r| r.playing);
            if mid {
                self.teach_back();
            }
            self.teach_split(on);
            if mid && playing {
                self.teach_play(true);
            }
        }
        if unmake {
            self.film_unseen_cancel();
        }
        if let Some(shape) = film {
            if self.prefs.teach_shape != shape {
                self.prefs.teach_shape = shape;
                self.prefs.save();
            }
            self.teach_film_ask();
        }
        // This frame of the window, for the video.
        if let Some(v) = video
            && let Some(f) = &mut self.teach.film
        {
            f.rec.shot(ctx, (v.z > 1.0 || v.shaped).then_some(v.part), f.wait);
        }
    }

    /// The `teach` tool: check the lesson and start it.
    /// What a lesson names that can be looked up before any of it is
    /// shown: the objects its steps click, drag, point at or zoom to, in
    /// the design as it is. One that isn't there is said to the agent
    /// while nothing is on screen yet, so the person isn't shown a lesson
    /// that stops at its second step.
    ///
    /// Only as far as the lesson leaves the design's objects as they are:
    /// from its first action that may make or name one, a name may be of
    /// something the lesson made, and is found when its step comes. And
    /// only the objects: a control is there or not as the window is when
    /// its step comes (a dialog a step before opened, a menu's rows), which
    /// nothing short of carrying the lesson out can say.
    fn teach_check(&self, lesson: &Lesson) -> Result<(), String> {
        for (k, step) in lesson.steps.iter().enumerate() {
            for (j, act) in step.acts.iter().enumerate() {
                for name in act.what.objects() {
                    self.resolve(Some(&name)).map_err(|e| {
                        format!(
                            "step {}, action {}: {e}. None of the lesson has been shown: give it again with the object as get_design names it. (If a step before this one is what makes the object, give the lesson as far as that step, and the rest when it has been shown.)",
                            k + 1,
                            j + 1
                        )
                    })?;
                }
                if act.what.may_make_objects() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn tool_teach(&mut self, args: &Value) -> Result<crate::mcp::ToolResult, String> {
        let expanded = self.expand_drawing(args)?;
        let args = expanded.as_ref().unwrap_or(args);
        let mut res = self.tool_teach_inner(args);
        if res.is_err() {
            self.teach.origin_next = None;
        }
        // (A picture drawn in parts: which come next, for their captions.)
        if let Some(next) = self.drawing_next(args) {
            match &mut res {
                Ok(r) => r.content.push(crate::mcp::Content::Text(next)),
                Err(why) => *why = format!("{why} {next}"),
            }
        }
        res
    }

    fn tool_teach_inner(&mut self, args: &Value) -> Result<crate::mcp::ToolResult, String> {
        if flag(args, "stop") {
            let was = self.teach.is_open();
            self.teach_end();
            return Ok(crate::mcp::ToolResult::text(if was { "The lesson is closed." } else { "No lesson was open." }));
        }
        if self.egui_ctx.is_none() && !cfg!(test) {
            return Err("teach needs the window (this is ZigZag running without one): tell the person the steps instead, from gui_guide".into());
        }
        // (Its answer waits for the lesson: not a step of something else.)
        if self.ed.batching || self.ed.person_choosing {
            return Err("teach is called by itself, not as a step of batch or of a choice".into());
        }
        if self.teach.ended && self.agent.running() {
            // (Not a failure: the person chose to end it.)
            return Ok(crate::mcp::ToolResult::text(
                "The person ended the lesson (End, on its bar) and went back to what they were doing: no more of it is shown. Don't call teach again until they ask for something; say in a line that the lesson is over.",
            ));
        }
        self.teach.ended = false;
        // (A draft is made where a lesson is rehearsed: see
        // `rehearse_start`. Here there's none to make, or to show.)
        if flag(args, "show_draft") {
            return Err("There's no draft to show (none was made, the document, tool or selection changed, or another lesson was asked for since). Read the current design and prepare a fresh draft before showing it.".into());
        }
        if flag(args, "draft") {
            return Err("A draft can't be made now (a lesson is under way, or this lesson can't be rehearsed here). Call teach with the steps themselves, without `draft`: the first two or three with `more`.".into());
        }
        let lesson = Lesson::with_keys(args, &self.prefs.shortcuts)?;
        // Split normally sends file commands to the original. A practice
        // lesson must not silently switch documents, even in a later part.
        let continuing = args.get("from").is_some_and(|v| !v.is_null())
            || (!self.teach.asked_anew && (self.teach_joins() || self.teach_goes_on()));
        if continuing && lesson.practice && !self.teach.beside() {
            return Err("Practice needs a new lesson. End this one before starting on a copy.".into());
        }
        let practice = lesson.practice || (continuing && self.teach.open.as_ref().is_some_and(|r| r.lesson.practice));
        if practice && lesson.steps.iter().flat_map(|s| &s.acts).any(|act| {
            matches!(&act.what, What::Menu(_, Some(a), _) | What::Shortcut(a, ..) if of_files(*a))
        }) {
            return Err("Practice cannot run commands on the original document or files. Point out the command and explain it instead.".into());
        }
        // The open lesson changed from one of its steps (see [`ask`]).
        if let Some(from) = args.get("from").filter(|v| !v.is_null()) {
            let from = from.as_u64().ok_or("`from` is a step's number")? as usize;
            let (n, more) = (lesson.steps.len(), lesson.more);
            let pending = self.teach.open.as_ref().is_some_and(|r| from > r.at + 1);
            let k = self.teach_from(from, lesson)?;
            self.teach.untold = None;
            if pending {
                let next = if more { " Continue with only the remaining steps, without from." } else { "" };
                return Ok(crate::mcp::ToolResult::text(format!(
                    "Updated {n} steps starting at step {from}. The current step and unfinished steps before it still play in order.{next}"
                )));
            }
            return Ok(crate::mcp::ToolResult::text(if more {
                format!(
                    "The lesson goes on from step {} with these {n}, shown now (the design as it was before that step): write the steps that follow and call teach with them, without `from`; `more` again if there are still more after those.",
                    k + 1
                )
            } else {
                format!("The lesson goes on from step {}: {n} new steps in place of the rest, shown in the window from the design as it was before that step.", k + 1)
            }));
        }
        // A step that stopped the lesson since this agent last heard of
        // it (it was answered while the steps played, to write the next):
        // it hears now, and gives the steps from there.
        if let Some(why) = self.teach.untold.take()
            && !self.teach.asked_anew
            && self.teach.failure().is_some()
        {
            return Err(format!(
                "{why} The lesson stopped there, after your last call was answered, with the steps before it done and what that step had done so far undone. The steps you've just given weren't taken. Call teach again with the steps from that one on: it put right, then the ones that follow it (these among them)."
            ));
        }
        // (A lesson that goes on beside the person's design goes on in the
        // teacher's copy of it, and a new one starts from theirs: when the
        // one in front isn't the one its steps are for, its names are
        // found as the steps come.)
        let joins = !self.teach.asked_anew && self.teach_joins();
        let goes_on = !self.teach.asked_anew && self.teach_goes_on();
        if !joins && self.teach.split.as_ref().is_none_or(|s| s.teacher_live == goes_on) {
            self.teach_check(&lesson)?;
        }
        // A lesson is only so long: what's shown by then is the lesson.
        if joins || goes_on {
            let has = self.teach.open.as_ref().map_or(0, |r| if joins { r.lesson.steps.len() } else { r.at.min(r.lesson.steps.len()) });
            let room = Lesson::MOST.saturating_sub(has);
            if lesson.steps.len() > room {
                return Err(if room == 0 {
                    if let Some(run) = &mut self.teach.open {
                        run.more = None;
                    }
                    format!("The lesson is done: it has {has} steps, as many as one takes. Nothing was added. Call teach no more; say in a line or two what was shown.")
                } else {
                    format!("A lesson takes {} steps and this one has {has}: {room} more at most. Give only what finishes it, without `more`.", Lesson::MOST)
                });
            }
        }
        let (n, more) = (lesson.steps.len(), lesson.more);
        let from = self.teach_start(lesson);
        let a = from.unwrap_or(0);
        // More to come: answered now, while these are shown, so that the
        // rest is written meanwhile.
        if more {
            return Ok(crate::mcp::ToolResult::text(format!(
                "{} being shown in the window now, with the teacher's pointer. Don't wait for {}: write the steps that follow and call teach with them (only the new steps; `more` again if there are still more after those). They join the lesson where these end. If one of these can't be shown, your next call is told.",
                match n {
                    1 => format!("Step {} is", a + 1),
                    _ => format!("Steps {} to {} are", a + 1, a + n),
                },
                if n == 1 { "it" } else { "them" },
            )));
        }
        Ok(crate::mcp::ToolResult::text(match from {
            Some(from) => format!(
                "The lesson goes on from step {}: {n} more steps, {} in all, shown in the window with the teacher's pointer.",
                from + 1,
                from + n
            ),
            None => format!("The lesson has started: {n} steps, shown in the window with the teacher's pointer."),
        }))
    }
}

#[cfg(test)]
mod tests {
    /// (`h * 0.8 / 0.8` comes out a hair over `h` at one height in
    /// five: the camera's clamp to the window had nothing to clamp to.)
    #[test]
    fn a_shaped_videos_frame_is_never_taller_than_the_window() {
        for shape in [Shape::Square, Shape::Portrait, Shape::Vertical] {
            for h in 300..2400 {
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(4000.0, h as f32));
                let f = shape.frame(screen);
                assert!(f.y <= screen.height() && f.x <= screen.width(), "{shape:?} at {h}: {f:?}");
                // (And where it rests is on the window.)
                let r = shape.rest(screen, screen);
                assert!(r.top() >= -0.01 && r.bottom() <= screen.bottom() + 0.01, "{shape:?} at {h}: {r:?}");
            }
        }
    }

    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;
    use std::path::PathBuf;

    include!("teach/regression.rs");

    pub(super) fn harness<'a>() -> Harness<'a, Studio> {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
        h.run_steps(6);
        h
    }

    /// Run the lesson to its end (or `most` frames).
    pub(super) fn play(h: &mut Harness<'_, Studio>, most: usize) {
        for _ in 0..most {
            h.step();
            let t = &h.state().teach;
            if t.finished() || t.failure().is_some() || !t.is_open() {
                break;
            }
        }
        h.run_steps(3);
    }

    pub(super) fn teach(h: &mut Harness<'_, Studio>, lesson: Value) {
        let r = h.state_mut().run_tool("teach", &lesson);
        assert!(!r.is_error, "{:?}", r.content);
    }

    fn kind_of(h: &Harness<'_, Studio>, name: &str) -> Option<zigzag::params::Kind> {
        let s = h.state();
        let i = s.ed.names.iter().position(|n| n == name).unwrap();
        s.ed.doc.shapes[i].params.kind
    }

    #[test]
    fn a_lesson_takes_a_tool_selects_an_object_and_changes_its_stitch_type() {
        let mut h = harness();
        assert_ne!(h.state().ws.tool, Tool::Direct);
        let before = kind_of(&h, "sun");
        assert_ne!(before, Some(zigzag::params::Kind::Satin));
        teach(
            &mut h,
            json!({
                "title": "The sun as a satin",
                "steps": [
                    { "say": "Take the Direct Selection tool.", "do": [{ "tool": "Direct Selection" }] },
                    { "say": "Back to Select, and click the sun.", "do": [{ "tool": "Select" }, { "click": { "object": "sun" } }] },
                    { "say": "Choose Satin in the Stitch panel.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" }, "tip": "Satin sews from side to side across the shape." }] }
                ]
            }),
        );
        assert!(h.state().teach.is_open());
        // The first step alone: the tool is taken by a press of its button.
        for _ in 0..600 {
            h.step();
            if h.state().teach.progress().unwrap().0 > 1 {
                break;
            }
        }
        assert_eq!(h.state().ws.tool, Tool::Direct);
        play(&mut h, 3000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(s.teach.finished());
        assert_eq!(s.ws.tool, Tool::Select);
        let sun = s.ed.names.iter().position(|n| n == "sun").unwrap();
        assert_eq!(s.sel_indices(), [sun]);
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        // The lesson's changes are the person's to undo.
        assert!(!h.state().ed.undo.is_empty());
    }

    #[test]
    fn a_number_is_typed_into_the_box_on_its_row() {
        let mut h = harness();
        teach(
            &mut h,
            json!({
                "steps": [
                    { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
                    { "say": "Set its rows to 30°.", "do": [
                        { "click": { "label": "Angle", "panel": "Stitch", "kind": "field" } },
                        { "type": "30" }
                    ] }
                ]
            }),
        );
        play(&mut h, 3000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let disc = s.ed.names.iter().position(|n| n == "disc").unwrap();
        assert_eq!(s.ed.doc.shapes[disc].params.angle, Some(30.0));
    }

    #[test]
    fn a_row_its_panel_keeps_under_more_is_opened_by_the_teacher() {
        // The Compact layout keeps a fill's Length under the Stitch
        // panel's More until one is set: it isn't there to click.
        let mut h = harness();
        {
            let s = h.state_mut();
            s.prefs.compact = true;
            s.prefs.set_fold("more-stitch", false);
            let disc = s.ed.names.iter().position(|n| n == "disc").unwrap();
            s.ed.doc.shapes[disc].params.len = None;
        }
        h.run_steps(3);
        teach(
            &mut h,
            json!({
                "steps": [
                    { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
                    { "say": "Make its stitches 5 mm long at most.", "do": [
                        { "click": { "label": "Length", "panel": "Stitch", "kind": "field" } },
                        { "type": "5" }
                    ] }
                ]
            }),
        );
        play(&mut h, 3000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let disc = s.ed.names.iter().position(|n| n == "disc").unwrap();
        assert_eq!(s.ed.doc.shapes[disc].params.len, Some(5.0));
        assert!(s.prefs.fold_open("more-stitch", false), "More was pressed, and is left open");
        assert_eq!(s.teach.forced, 0);
    }

    #[test]
    fn the_stitch_type_an_object_has_isnt_pressed_again() {
        // Pressed again, the tile of the type in use turns the object's
        // stitching off (and its settings go from the panel).
        let mut h = harness();
        teach(
            &mut h,
            json!({
                "steps": [
                    { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
                    { "say": "Fill it, with its rows at 30°.", "do": [
                        { "click": { "label": "Fill", "panel": "Stitch" } },
                        { "click": { "label": "Angle", "panel": "Stitch", "kind": "field" } },
                        { "type": "30" }
                    ] },
                    { "say": "Satin, now.", "do": [{ "click": "Satin" }] }
                ]
            }),
        );
        let mut said = false;
        for _ in 0..4000 {
            h.step();
            let t = &h.state().teach;
            said |= t.open.as_ref().and_then(|r| r.tip.as_ref()).is_some_and(|t| t.text.contains("already"));
            if t.finished() || t.failure().is_some() {
                break;
            }
        }
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(said, "the note says why it wasn't pressed");
        let disc = s.ed.names.iter().position(|n| n == "disc").unwrap();
        assert_eq!(s.ed.doc.shapes[disc].params.angle, Some(30.0));
        // (One that isn't the type in use is pressed as ever.)
        assert_eq!(kind_of(&h, "disc"), Some(zigzag::params::Kind::Satin));
    }

    #[test]
    fn more_opened_for_nothing_is_shut_again_when_the_step_fails() {
        let mut h = harness();
        {
            let s = h.state_mut();
            s.prefs.compact = true;
            s.prefs.set_fold("more-stitch", false);
        }
        h.run_steps(3);
        teach(
            &mut h,
            json!({
                "steps": [
                    { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
                    { "say": "Press it.", "do": [{ "click": { "label": "Flux Capacitor", "panel": "Stitch" } }] }
                ]
            }),
        );
        play(&mut h, 3000);
        let s = h.state();
        let why = s.teach.failure().expect("it failed").to_string();
        assert!(why.starts_with("Step 2 couldn't be shown") && why.contains("Flux Capacitor"), "{why}");
        assert!(!s.prefs.fold_open("more-stitch", false), "as the person had it");
    }

    #[test]
    fn keys_pressed_show_large_for_a_moment() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Everything, with its keys.", "do": [{ "key": "Cmd+A" }] },
                { "say": "And let go of it.", "do": [{ "key": "Escape" }] }
            ] }),
        );
        let mut seen: Vec<(Vec<String>, Option<String>)> = Vec::new();
        for _ in 0..3000 {
            h.step();
            let t = &h.state().teach;
            if let Some(k) = t.open.as_ref().and_then(|r| r.keys.as_ref())
                && seen.last().map(|s| &s.0) != Some(&k.caps)
            {
                seen.push((k.caps.clone(), k.caption.clone()));
            }
            if t.finished() || t.failure().is_some() {
                break;
            }
        }
        assert_eq!(h.state().teach.failure(), None);
        // (The test's font has no ⌘: the key goes by its name.)
        let cmd = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
        assert_eq!(
            seen,
            [(vec![cmd.to_string(), "A".into()], Some("Select All".into())), (vec!["Esc".into()], None)]
        );
        // They fade in, stay, fade out, and are gone.
        assert!(keys_alpha(0.0) == 0.0 && keys_alpha(0.5) == 1.0 && keys_alpha(KEYS_FOR) == 0.0);
        h.run_steps((KEYS_FOR * 60.0) as usize + 10);
        assert!(h.state().teach.open.as_ref().unwrap().keys.is_none());
    }

    #[test]
    fn a_number_typed_into_a_field_that_has_the_keyboard_already_replaces_whats_there() {
        // (The Rotate dialog opens with its Angle field in hand, "0" picked
        // out: a click in it puts the caret down beside that 0.)
        let mut h = harness();
        let angle = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let disc = s.ed.names.iter().position(|n| n == "disc").unwrap();
            s.ed.doc.shapes[disc].params.angle.unwrap_or(45.0)
        };
        let before = angle(&h);
        teach(&mut h, json!({ "steps": [{ "say": "Turn it back 10 degrees.", "do": [
            { "click": { "object": "disc" } },
            { "menu": "Object › Rotate…" },
            { "click": { "label": "Angle", "kind": "field" } },
            { "type": "-10" },
            { "click": "OK" }
        ] }] }));
        play(&mut h, 6000);
        assert_eq!(h.state().teach.failure(), None);
        h.run_steps(5);
        // Ten degrees back: not a hundred, nor "0-10", which is no number.
        // And the disc is still the one selected (the field's text was
        // picked out, not the design's objects).
        let turned = (angle(&h) - before).rem_euclid(180.0);
        assert!((turned - 170.0).abs() < 0.01, "{before} -> {}", angle(&h));
        assert!(h.state().ed.selected.is_some() && h.state_mut().run_tool("get_design", &json!({})).content.iter().any(|c| matches!(c, crate::mcp::Content::Text(t) if t.contains("\"selected\":[\"disc\"]"))));
    }

    #[test]
    fn the_pointer_at_rest_keeps_off_the_lessons_bar() {
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        // (Left over the bar's words, as a step's last click near the
        // top of the canvas leaves it.)
        let bar = h.state().teach.open.as_ref().unwrap().bar;
        assert!(bar.is_positive());
        h.state_mut().teach.open.as_mut().unwrap().pointer = bar.center();
        h.run_steps(90);
        let run = h.state().teach.open.as_ref().unwrap();
        assert!(!run.bar.expand(10.0).contains(run.pointer), "{:?} in {:?}", run.pointer, run.bar);
        assert!(h.state().ws.canvas_rect.contains(run.pointer));
    }

    #[test]
    fn a_connection_is_taken_hold_of_by_name_and_only_where_there_is_one() {
        let mut h = harness();
        // No route is kept in the badge, and nothing sewn across in the
        // open: a drag from where a connection was hoped for would move
        // the object under it. The step says so, and nothing moves.
        let before = h.state().ed.doc.shapes.iter().map(shape_bounds).map(|b| b.center()).collect::<Vec<_>>();
        teach(&mut h, json!({ "steps": [{ "say": "Bend the way the thread comes.", "do": [
            { "tool": "Select" },
            { "click": { "object": "sun" } },
            { "click": { "connection": "sun" } },
            { "drag": { "from": { "connection": "sun" }, "to": { "mm": [0, 0] } } }
        ] }] }));
        play(&mut h, 4000);
        let why = h.state().teach.failure().expect("no connection");
        assert!(why.contains("no connection to sun") && why.contains("Route Thread Along Path"), "{why}");
        let after = h.state().ed.doc.shapes.iter().map(shape_bounds).map(|b| b.center()).collect::<Vec<_>>();
        assert_eq!(before, after);
        // A place it isn't.
        let r = h.state_mut().run_tool("teach", &json!({ "steps": [{ "say": "x", "do": [{ "click": { "connection": true } }] }] }));
        assert!(r.is_error);
        h.state_mut().teach_end();
        // With the sun in the disc's thread and a route kept for it, its
        // connection is there: the click takes hold of it, the drag pulls
        // a point out of it, and no object moves.
        let r = h.state_mut().run_tool("set_object", &json!({ "object": "sun", "color": "#2f4858", "route_mm": [[-12.0, -4.0]] }));
        assert!(!r.is_error, "{:?}", r.content);
        for _ in 0..400 {
            h.step();
            if h.state().plan_is_current() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let before = h.state().ed.doc.shapes.iter().map(shape_bounds).map(|b| b.center()).collect::<Vec<_>>();
        let via = |h: &Harness<'_, Studio>| {
            let s = h.state();
            let i = s.ed.names.iter().position(|n| n == "sun").unwrap();
            s.ed.doc.shapes[i].params.via.clone()
        };
        let was = via(&h);
        teach(&mut h, json!({ "steps": [{ "say": "Bend the way the thread comes.", "do": [
            { "tool": "Select" },
            { "click": { "object": "sun" } },
            { "click": { "connection": "sun" } },
            { "drag": { "from": { "connection": "sun" }, "to": { "mm": [-14, 6] } } }
        ] }] }));
        play(&mut h, 6000);
        assert_eq!(h.state().teach.failure(), None);
        let after = h.state().ed.doc.shapes.iter().map(shape_bounds).map(|b| b.center()).collect::<Vec<_>>();
        assert_eq!(before, after);
        assert_ne!(via(&h), was);
    }

    #[test]
    fn the_agent_panel_is_put_away_for_a_lesson_and_comes_back_after() {
        let mut h = harness();
        h.state_mut().dock.reveal(PanelId::Agent);
        h.run_steps(3);
        assert!(h.state().agent_showing());
        let wide = h.state().ws.canvas_rect.width();
        teach(&mut h, json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        h.run_steps(3);
        // Away while the lesson is open (played, and finished too), the
        // canvas with the room it had.
        assert!(!h.state().agent_showing());
        assert!(h.state().ws.canvas_rect.width() > wide);
        play(&mut h, 3000);
        assert!(h.state().teach.finished() && !h.state().agent_showing());
        // More of the same lesson doesn't bring it out, nor put away one
        // they've opened themselves since.
        h.state_mut().teach_end();
        h.run_steps(3);
        assert!(h.state().agent_showing());
        // One that wasn't out stays away after.
        h.state_mut().toggle_agent();
        h.run_steps(2);
        assert!(!h.state().agent_showing());
        teach(&mut h, json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        play(&mut h, 3000);
        h.state_mut().teach_end();
        h.run_steps(3);
        assert!(!h.state().agent_showing());
        // Brought out by hand during a lesson, it's left as they have it.
        teach(&mut h, json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        h.run_steps(3);
        h.state_mut().dock.reveal(PanelId::Agent);
        h.run_steps(3);
        assert!(h.state().agent_showing());
        h.state_mut().teach_end();
        h.run_steps(3);
        assert!(h.state().agent_showing());
    }

    #[test]
    fn keys_held_for_a_click_or_a_drag_show_while_theyre_held() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A square, with Shift.", "do": [
                    { "tool": "Rectangle" },
                    { "drag": { "from": { "mm": [-18, -18] }, "to": { "mm": [-8, -11] } }, "shift": true }
                ] },
                { "say": "And a click with nothing held.", "do": [{ "tool": "Select" }, { "click": { "mm": [18, 18] } }] }
            ] }),
        );
        // (What's shown, and whether the button was down with it.)
        let mut seen: Vec<(Vec<String>, Option<String>, bool)> = Vec::new();
        let mut during = false;
        for _ in 0..4000 {
            h.step();
            let t = &h.state().teach;
            let Some(run) = t.open.as_ref() else { break };
            if let Some(k) = run.keys.as_ref() {
                if seen.last().map(|s| &s.0) != Some(&k.caps) {
                    seen.push((k.caps.clone(), k.caption.clone(), k.held));
                }
                // Through the whole of the drag, however long it takes.
                if run.down.is_some() {
                    during = true;
                    assert!(k.held && k.alpha(h.ctx.input(|i| i.time)) > 0.0);
                }
            } else {
                assert!(run.down.is_none() || run.mods == Modifiers::NONE);
            }
            if t.finished() || t.failure().is_some() {
                break;
            }
        }
        assert_eq!(h.state().teach.failure(), None);
        assert!(during);
        // Shift alone, for the drag; nothing for the plain click.
        assert_eq!(seen, [(vec!["Shift".to_string()], Some("Held for the drag".into()), true)]);
        // Let go of, they fade and are gone.
        h.run_steps((KEYS_FOR * 60.0) as usize + 10);
        assert!(h.state().teach.open.as_ref().unwrap().keys.is_none());
    }

    #[test]
    fn a_submenus_command_is_reached_across_and_its_row_is_a_menu_item() {
        // By its whole path.
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Outline the disc.", "do": [
                { "click": { "object": "disc" } },
                { "menu": "Object > Path > Add Outline" }
            ] }] }),
        );
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().ed.names.iter().any(|n| n.contains("outline")), "{:?}", h.state().ed.names);
        // And with the submenu opened first, its row clicked as a menu
        // item (which it is to an agent, a button to the tree).
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Outline the disc.", "do": [
                { "click": { "object": "disc" } },
                { "menu": "Object > Path" },
                { "click": { "label": "Add Outline", "kind": "menu item" } }
            ] }] }),
        );
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().ed.names.iter().any(|n| n.contains("outline")), "{:?}", h.state().ed.names);
    }

    #[test]
    fn a_lesson_whose_window_is_out_of_sight_says_so() {
        use std::time::{Duration, Instant};
        let mut h = harness();
        let lesson = json!({ "steps": [{ "say": "Take Select.", "do": [{ "tool": "Select" }] }] });
        teach(&mut h, lesson.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "teach".into(),
            args: lesson,
            reply: tx,
            deadline: Instant::now() + Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        let long_ago = Instant::now() - Duration::from_secs(10);
        h.state_mut().teach.parked = Some(Parked { call, at: long_ago });
        // Drawn a moment ago: the app's tick leaves the call be.
        let ctx = h.ctx.clone();
        for _ in 0..20 {
            h.state_mut().teach.drawn = Some(Instant::now());
            h.state_mut().teach_unseen(&ctx);
        }
        assert!(rx.try_recv().is_err());
        // Not drawn for a while, the app ticking on: the agent is told.
        h.state_mut().teach.drawn = Some(long_ago);
        for _ in 0..10 {
            h.state_mut().teach_unseen(&ctx);
        }
        let r = rx.try_recv().expect("answered");
        let crate::mcp::Content::Text(t) = &r.content[0] else { panic!() };
        assert!(!r.is_error && t.contains("isn't in sight") && t.contains("step 1 of 1"), "{t}");
        // (The lesson is still there, for when the window is.)
        assert!(h.state().teach.is_open());
    }

    /// What's on screen, asked while the window's out of sight (the person
    /// in another window while the teacher works): it waits for them, and
    /// is told the window can't be seen only near the end of its client's
    /// patience.
    #[test]
    fn what_is_on_screen_waits_for_the_window() {
        use std::time::{Duration, Instant};
        let mut h = harness();
        let ctx = h.ctx.clone();
        let ask = |h: &mut Harness<'_, Studio>, ago: u64| {
            let (tx, rx) = std::sync::mpsc::channel();
            let call = crate::mcp::Call {
                name: "gui_guide".into(),
                args: json!({ "topic": "screen" }),
                reply: tx,
                deadline: Instant::now() + Duration::from_secs(120),
                panel: false,
                remote: None,
            };
            h.state_mut().teach.look = Some((Parked { call, at: Instant::now() - Duration::from_secs(ago) }, 0));
            h.state_mut().teach.drawn = Some(Instant::now() - Duration::from_secs(ago));
            rx
        };
        // Ten seconds out of sight: still waiting for them.
        let rx = ask(&mut h, 10);
        for _ in 0..12 {
            h.state_mut().teach_unseen(&ctx);
        }
        assert!(rx.try_recv().is_err(), "waits for the window");
        // A minute and a half: told it can't be read.
        let rx = ask(&mut h, 95);
        for _ in 0..12 {
            h.state_mut().teach_unseen(&ctx);
        }
        let r = rx.try_recv().expect("answered");
        assert!(r.is_error);
    }

    #[test]
    fn a_thread_far_down_a_long_chart_is_scrolled_to_and_picked() {
        use crate::palettes::Source;
        use crate::threads::Brand;
        let mut h = harness();
        h.state_mut().palettes.source = Source::Chart(Brand::Madeira);
        h.state_mut().brand = Brand::Madeira;
        h.run_steps(2);
        // One near the chart's end: hundreds of swatches down, and so not
        // among the rows the picker draws when it opens.
        let threads = h.state().palettes.colors(Source::Chart(Brand::Madeira), Brand::Madeira);
        assert!(threads.len() > 300);
        let (color, name) = threads[threads.len() - 9].clone();
        teach(&mut h, json!({ "steps": [
            { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
            { "say": "Its thread.", "do": [{ "click": "Thread Color" }, { "click": name }] }
        ] }));
        play(&mut h, 6000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().teach.finished());
        let s = h.state();
        let disc = s.ed.names.iter().position(|n| n == "disc").unwrap();
        assert_eq!(s.ed.doc.shapes[disc].color, color, "{name}");
    }

    #[test]
    fn a_menu_without_the_row_asked_for_lists_its_own_rows_only() {
        // (A window narrow enough that the menu comes down over the
        // lesson's bar and the tabs.)
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(820.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
        h.run_steps(6);
        teach(&mut h, json!({ "steps": [{ "say": "The menu.", "do": [{ "menu": "Object" }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        h.run_steps(3);
        let ctx = h.ctx.clone();
        let Err(Miss::No(why)) = h.state_mut().teach_locate(&ctx, &Where::MenuRow("No Such Command".into(), None), Rect::NOTHING) else {
            panic!("found")
        };
        // What the menu has; and nothing of the window's that it has come
        // down over (the tools, the lesson's own bar).
        let has: Vec<&str> = why.split("It has: ").nth(1).expect(&why).split(", ").collect();
        assert!(has.contains(&"Path") && has.iter().any(|n| n.starts_with("Center in Hoop")), "{why}");
        // (In the menu's own order, top to bottom.)
        let at = |n: &str| has.iter().position(|h| h.starts_with(n)).expect(n);
        assert!(at("Transform Again") < at("Flip Horizontal") && at("Flip Horizontal") < at("Group") && at("Group") < at("Path"), "{why}");
        for other in ["New Tab", "Pause Lesson", "Play Lesson", "Next Step", "Replay", "End the lesson", "Pen", "Hand", "Select"] {
            assert!(!has.contains(&other), "{other}: {why}");
        }
    }

    #[test]
    fn a_step_that_fails_with_something_open_says_its_still_open() {
        use std::time::{Duration, Instant};
        let mut h = harness();
        let lesson = json!({ "steps": [
            { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
            { "say": "A thread.", "do": [{ "click": "Thread Color" }, { "click": "No Such Thread" }] }
        ] });
        teach(&mut h, lesson.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "teach".into(),
            args: lesson,
            reply: tx,
            deadline: Instant::now() + Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        h.state_mut().teach.parked = Some(Parked { call, at: Instant::now() });
        play(&mut h, 4000);
        let r = rx.try_recv().expect("answered");
        let crate::mcp::Content::Text(t) = &r.content[0] else { panic!() };
        assert!(r.is_error && t.contains("No Such Thread"), "{t}");
        assert!(t.contains("It stays open"), "{t}");
    }

    #[test]
    fn an_agent_can_read_whats_on_screen_by_name() {
        let mut h = harness();
        let disc = h.state().ed.names.iter().position(|n| n == "disc").unwrap();
        h.state_mut().set_selection(&[disc]);
        h.run_steps(4);
        let ask = |h: &mut Harness<'_, Studio>, args: Value| {
            let (tx, rx) = std::sync::mpsc::channel();
            let call = crate::mcp::Call {
                name: "gui_guide".into(),
                args,
                reply: tx,
                deadline: std::time::Instant::now() + std::time::Duration::from_secs(120),
                panel: false,
                remote: None,
            };
            h.state_mut().teach_look(call, std::time::Instant::now());
            assert!(rx.try_recv().is_err(), "the window is read first");
            h.run_steps(8);
            let r = rx.try_recv().expect("answered");
            assert!(!r.is_error);
            match &r.content[0] {
                crate::mcp::Content::Text(t) => serde_json::from_str::<Value>(t).unwrap(),
                _ => panic!(),
            }
        };
        let v = ask(&mut h, json!({ "topic": "screen" }));
        assert_eq!(v["selected"], json!(["disc"]));
        assert_eq!(v["tool"], "Select");
        let has = |v: &Value, group: &str, name: &str| -> Option<Value> {
            v["on_screen"][group].as_array()?.iter().find(|c| c["name"] == name).cloned()
        };
        // The stitch type it has is the one that's on; the others aren't.
        let fill = has(&v, "Stitch panel", "Fill").expect("Fill");
        assert_eq!((fill["kind"].as_str(), fill["on"].as_bool()), (Some("button"), Some(true)));
        assert_eq!(has(&v, "Stitch panel", "Satin").expect("Satin").get("on"), None);
        // A row's name, for its number's box; and what the box holds.
        assert!(has(&v, "Stitch panel", "Angle").is_some());
        let boxes: Vec<&Value> = v["on_screen"]["Stitch panel"].as_array().unwrap().iter().filter(|c| c["kind"] == "field").collect();
        assert!(boxes.iter().any(|c| c["name"] == "Angle" && c["value"].is_string()), "{boxes:?}");
        assert!(boxes.iter().all(|c| !is_unit(c["name"].as_str().unwrap())), "{boxes:?}");
        // Controls go by the names they have: the swatch under the tools.
        assert!(has(&v, "tool strip", "Pen").is_some());
        let all = v["on_screen"].as_object().unwrap();
        assert!(all.values().flat_map(|g| g.as_array().unwrap()).any(|c| c["name"] == "Thread color"), "{:?}", all.keys());
        // The window's unit, and the picker's threads without opening it.
        assert!(v["units"].as_str().unwrap().starts_with("mm"), "{}", v["units"]);
        let threads = v["thread_picker"]["threads"].as_array().unwrap();
        assert!(threads.len() > 20 && threads.iter().any(|t| t.as_str().unwrap().starts_with("Red")), "{threads:?}");
        // The toolbar's and the status bar's are the window's, not a
        // panel's that reaches under them.
        let rest = "the rest of the window (toolbar, task bar, tabs, status bar)";
        assert!(has(&v, "Sequence panel", "Show or Hide Panels").is_some());
        for name in ["Share and Export", "Issues", "Stitch Lines"] {
            assert!(has(&v, rest, name).is_some(), "{name}: {:?}", all.iter().filter(|(_, g)| g.as_array().unwrap().iter().any(|c| c["name"] == name)).map(|(k, _)| k).collect::<Vec<_>>());
        }
        // Narrowed to a word.
        let v = ask(&mut h, json!({ "topic": "screen", "find": "satin" }));
        let all = v["on_screen"].as_object().unwrap();
        assert!(all.values().flat_map(|g| g.as_array().unwrap()).all(|c| c["name"].as_str().unwrap().to_lowercase().contains("satin")));
        // (The tree isn't kept being read for it.)
        assert!(!h.state().teach.shared.lock().unwrap().watching);
        // A lesson that's open is there too, with how far it has got.
        assert!(v.get("lesson").is_none());
        teach(&mut h, json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        play(&mut h, 3000);
        let v = ask(&mut h, json!({ "topic": "screen", "find": "hand" }));
        assert!(v["lesson"].as_str().unwrap().starts_with("Shown: its one step was carried out."), "{}", v["lesson"]);
    }

    #[test]
    fn a_lesson_goes_on_beside_their_own_design_with_its_pointer_on_its_side() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "title": "A lesson", "steps": [
                { "say": "Take Select.", "do": [{ "tool": "Select" }] },
                { "say": "Press it.", "do": [{ "click": { "label": "Flux Capacitor", "panel": "Stitch" } }] }
            ] }),
        );
        play(&mut h, 3000);
        assert!(h.state().teach.failure().is_some());
        // The person turns Split on while the agent puts the step right.
        let all = h.state().teach.area.unwrap_or(h.state().ws.canvas_rect);
        h.state_mut().teach.open.as_mut().unwrap().pointer = Pos2::new(all.right() - 40.0, all.center().y);
        h.state_mut().teach_split(true);
        h.run_steps(5);
        let at = h.state().teach.open.as_ref().unwrap().pointer;
        assert!(at.x < all.center().x && at.x > all.left(), "the pointer is over the teacher's half: {at:?}");
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
                { "say": "And the sun.", "do": [{ "click": { "object": "sun" } }] }
            ] }),
        );
        let run = h.state().teach.open.as_ref().unwrap();
        assert_eq!((run.at, run.lesson.steps.len()), (1, 3), "counted on: 2/3");
        assert_eq!(run.lesson.title, "A lesson");
        assert!(h.state().teach.split.is_some());
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
    }

    #[test]
    fn a_name_thats_nearly_one_on_screen_is_answered_with_the_nearest() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the disc.", "do": [{ "click": { "object": "disc" } }] },
                { "say": "Press it.", "do": [{ "click": { "label": "Sat", "panel": "Stitch" } }] }
            ] }),
        );
        play(&mut h, 3000);
        let why = h.state().teach.failure().expect("it failed").to_string();
        assert!(why.contains("The nearest in name: Satin"), "{why}");
        // (The bar's line is still short.)
        assert!(!for_person(&why).contains("nearest"), "{}", for_person(&why));
    }

    #[test]
    fn a_step_that_cant_be_shown_stops_the_lesson_and_says_what_is_there() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Press it.", "do": [{ "click": { "label": "Flux Capacitor", "panel": "Stitch" } }] }] }),
        );
        play(&mut h, 3000);
        let why = h.state().teach.failure().expect("it failed").to_string();
        assert!(why.starts_with("Step 1 couldn't be shown"), "{why}");
        assert!(why.contains("Flux Capacitor") && why.contains("What is there"), "{why}");
        // (The bar says what went wrong; the rest is the agent's.)
        let said = for_person(&why);
        assert_eq!(said, "Step 1 couldn't be shown: nothing called \"Flux Capacitor\" is on screen in the Stitch panel.");
        assert!(h.query_by_label(&said).is_some());
        assert_eq!(
            for_person("Step 2 couldn't be shown: \"Fill\" is there, but under the Issues window: a press would go to that. Close it in a step before."),
            "Step 2 couldn't be shown: \"Fill\" is there, but under the Issues window."
        );
        // Still open, for the person to close or go back in.
        assert!(h.state().teach.is_open());
        h.state_mut().teach_end();
        h.run_steps(2);
        assert!(!h.state().teach.is_open());
    }

    #[test]
    fn a_control_is_found_by_its_name_without_whats_in_brackets_after_it() {
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "The threads.", "do": [{ "panel": "Threads" }] }] }));
        play(&mut h, 3000);
        // A thread's row is "Name (number)": the name alone finds it,
        // where nothing has that name outright.
        let full = h
            .state()
            .teach
            .seen()
            .iter()
            .map(|s| s.label.clone())
            .find(|l| l.ends_with(')') && l.contains(" (") && !l.starts_with('('))
            .unwrap_or_else(|| panic!("{:?}", h.state().teach.seen().iter().map(|s| s.label.clone()).collect::<Vec<_>>()));
        let short = full[..full.rfind(" (").unwrap()].to_string();
        assert!(!h.state().teach.seen().iter().any(|s| s.label == short), "{short}");
        teach(&mut h, json!({ "steps": [{ "say": "This one.", "do": [{ "point": short }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None, "{full}");
        let mark = h.state().teach.open.as_ref().unwrap().mark.expect("pointed at");
        assert!(h.state().teach.seen().iter().any(|s| s.label == full && s.rect == mark), "{full}");
    }

    #[test]
    fn the_rest_of_a_lesson_that_stopped_goes_on_as_the_same_lesson() {
        let mut h = harness();
        let satin = Some(zigzag::params::Kind::Satin);
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "title": "The sun as a satin", "steps": [
                { "say": "Take the Select tool and click the sun.", "do": [{ "tool": "Select" }, { "click": { "object": "sun" } }] },
                { "say": "Choose Satin, then press this.", "do": [
                    { "click": { "label": "Satin", "panel": "Stitch" } },
                    { "click": { "label": "Flux Capacitor", "panel": "Stitch" } }
                ] },
                { "say": "Never reached.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        assert!(!r.is_error);
        play(&mut h, 4000);
        // It stopped at step 2 of 3, and what that step had done is undone:
        // the sun is selected (step 1), and not yet satin.
        assert!(h.state().teach.failure().is_some_and(|w| w.starts_with("Step 2 couldn't be shown")));
        assert_ne!(kind_of(&h, "sun"), satin);
        h.run_steps(2);
        assert!(h.query_by_label("Step 2 of 3").is_some());
        // The step put right and what's left: the same lesson, counted on.
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "title": "Finish the sun", "steps": [
                { "say": "Choose Satin in the Stitch panel.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" } }] },
                { "say": "And back to the Hand.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        assert!(!r.is_error);
        assert!(format!("{:?}", r.content).contains("goes on from step 2: 2 more steps, 3 in all"), "{:?}", r.content);
        h.run_steps(30);
        {
            let run = h.state().teach.open.as_ref().unwrap();
            assert_eq!((run.at, run.lesson.steps.len()), (1, 3));
            assert_eq!(run.lesson.title, "The sun as a satin");
        }
        assert!(h.query_by_label("Step 2 of 3").is_some());
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), satin);
        assert_eq!(h.state().ws.tool, Tool::Hand);
        // All of it plays again from the start, and back a step works.
        h.get_by_label("Replay").click();
        h.run_steps(3);
        assert_ne!(kind_of(&h, "sun"), satin);
        play(&mut h, 6000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), satin);
        // So does the link in the sentence that says it's done.
        h.run_steps(3);
        h.get_by_label("Play it again").click();
        h.run_steps(3);
        assert!(!h.state().teach.finished());
        assert_ne!(kind_of(&h, "sun"), satin);
        assert!(h.query_by_label("Play it again").is_none());
        play(&mut h, 6000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), satin);
        // A lesson given once it's whole is a lesson of its own (as is one
        // for something the person has asked since).
        teach(&mut h, json!({ "title": "Another", "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        h.run_steps(3);
        let run = h.state().teach.open.as_ref().unwrap();
        assert_eq!((run.lesson.steps.len(), run.lesson.title.as_str()), (1, "Another"));
        h.state_mut().teach_end();
        teach(&mut h, json!({ "steps": [{ "say": "Press it.", "do": [{ "click": "Flux Capacitor" }] }] }));
        play(&mut h, 3000);
        assert!(h.state().teach.failure().is_some());
        h.state_mut().teach.asked_anew = true;
        teach(&mut h, json!({ "steps": [{ "say": "One.", "do": [] }, { "say": "Two.", "do": [] }] }));
        h.run_steps(3);
        let run = h.state().teach.open.as_ref().unwrap();
        assert_eq!((run.at, run.lesson.steps.len()), (0, 2));
    }

    #[test]
    fn the_bar_has_its_step_on_a_badge_and_its_controls_on_a_row_of_their_own() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        h.run_steps(20);
        // The badge ("1/2", read out in words) and the step's words first,
        // End at their right; under them the controls.
        let badge = h.get_by_label("Step 1 of 2").rect();
        let words = h.get_by_label("Take the Select tool and click the sun.").rect();
        // (Playing it at the left; Split, Video and asking the teacher at
        // the right.)
        let rows: Vec<egui::Rect> = ["Replay", "Previous Step", "Pause Lesson", "Next Step", "Split", "Video…", "Ask the Teacher"]
            .iter()
            .map(|l| h.get_by_label(l).rect())
            .collect();
        assert!(badge.right() < words.left() && (badge.center().y - words.center().y).abs() < 3.0, "{badge:?} {words:?}");
        // The speed, first, under the badge; no Autoplay box (Pause is that).
        let speed = h.get_by_label("1×").rect();
        assert!(speed.right() < rows[0].left() && (speed.left() - badge.left()).abs() < 1.5, "{speed:?} {badge:?}");
        assert!(h.query_by_label("Autoplay").is_none());
        // End by itself, at the right of the words.
        let end = h.get_by_label("End the lesson").rect();
        assert!(end.left() > words.right() && end.top() < words.bottom() && end.bottom() <= rows[0].top(), "{end:?} {words:?}");
        // At the far right, the bar's collapse button, End beside it; its
        // edge over the Ask icon's (whose button reaches 4 points past it).
        let collapse = h.get_by_label("Collapse the Lesson Bar").rect();
        assert!(end.right() < collapse.left(), "{end:?} {collapse:?}");
        assert!((collapse.right() - (rows[6].right() - 4.0)).abs() < 1.5, "{collapse:?} {rows:?}");
        // The lesson's name isn't on the bar.
        assert!(h.query_by_label("The sun as a satin").is_none());
        let y = rows[0].center().y;
        for r in &rows {
            assert!(r.top() >= words.bottom() && (r.center().y - y).abs() < 1.5, "{r:?} {words:?}");
        }
        assert!(rows.windows(2).all(|w| w[0].right() <= w[1].left() + 0.5), "{rows:?}");
        // Paused and played from the bar; a step on, a step back, and
        // from the start again.
        h.get_by_label("Pause Lesson").click();
        h.run_steps(3);
        assert!(h.query_by_label("Play Lesson").is_some());
        h.get_by_label("Play Lesson").click();
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        h.get_by_label("Previous Step").click();
        h.run_steps(3);
        assert_eq!(h.state().teach.open.as_ref().unwrap().at, 1);
        h.get_by_label("Next Step").click();
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        h.get_by_label("Replay").click();
        h.run_steps(3);
        assert_eq!(h.state().teach.open.as_ref().unwrap().at, 0);
    }

    #[test]
    fn a_lesson_is_checked_before_it_starts() {
        let mut h = harness();
        let mut bad = |v: Value, what: &str| {
            let r = h.state_mut().run_tool("teach", &v);
            assert!(r.is_error, "{v}");
            let crate::mcp::Content::Text(t) = &r.content[0] else { panic!() };
            assert!(t.contains(what), "{t}");
            assert!(!h.state().teach.is_open());
        };
        bad(json!({}), "steps");
        bad(json!({ "steps": [] }), "at least one step");
        bad(json!({ "steps": [{ "do": [] }] }), "step 1: `say`");
        bad(json!({ "steps": [{ "say": "x", "do": [{ "tool": "Wand" }] }] }), "no tool \"Wand\"");
        bad(json!({ "steps": [{ "say": "x", "do": [{ "tool": "Wand" }] }] }), "Shapes (or one of its shapes: Rectangle, Ellipse, Polygon, Star, Line)");
        let many: Vec<Value> = (0..31).map(|_| json!({ "key": "Escape" })).collect();
        bad(json!({ "steps": [{ "say": "x", "do": many }] }), "step 1 has 31 actions: at most 30 in a step, so make two steps of it");
        let fair: Vec<Value> = (0..30).map(|_| json!({ "key": "Escape" })).collect();
        assert!(Lesson::parse(&json!({ "steps": [{ "say": "x", "do": fair }] })).is_ok());
        bad(json!({ "steps": [{ "say": "x", "do": [{ "menu": "Object › Levitate" }] }] }), "no menu or menu command");
        bad(json!({ "steps": [{ "say": "x", "do": [{ "click": { "label": "A", "panel": "Nope" } }] }] }), "no panel");
        bad(json!({ "steps": [{ "say": "x", "do": [{ "click": "A", "tool": "Pen" }] }] }), "tool and click");
        bad(json!({ "steps": [{ "say": "x", "do": [{ "key": "Hyper" }] }] }), "no key");
    }

    #[test]
    fn menu_commands_are_found_by_their_paths() {
        let (shown, action, _) = menu_command("Object › Path › Add Outline").unwrap();
        assert_eq!(shown, ["Object", "Path", "Add Outline"]);
        assert_eq!(action, Some(Action::AddOutline));
        assert_eq!(menu_command("Object > Path"), Some((vec!["Object".into(), "Path".into()], None, None)));
        assert!(menu_command("Edit > Undo").unwrap().2.is_some(), "with its shortcut");
        assert_eq!(menu_command("window").map(|m| m.1), Some(None), "a menu by itself, to open");
        assert!(menu_command("object > path > simplify").is_some(), "any case, > for ›, no …");
        assert!(menu_command("Path › Add Outline").is_none());
        assert_eq!(tool_named("fill angle tool"), Some(Tool::Angle));
        assert_eq!(panel_named("Layers"), Some(PanelId::Objects));
    }

    #[test]
    fn a_tool_behind_another_of_its_group_is_taken_from_the_flyout() {
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "Take the Satin Column tool.", "do": [{ "tool": "Satin Column" }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!(h.state().ws.tool, Tool::Column);
        // Now it's the one its slot shows: a press of the button takes it.
        h.state_mut().set_tool(Tool::Select);
        teach(&mut h, json!({ "steps": [{ "say": "Again.", "do": [{ "tool": "Satin Column Tool" }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!(h.state().ws.tool, Tool::Column);
    }

    #[test]
    fn a_shape_is_taken_by_its_own_name() {
        use crate::shapes::ShapeKind;
        let mut h = harness();
        assert_eq!(h.state().ws.shapes.kind, ShapeKind::Rect);
        let n = h.state().ed.doc.shapes.len();
        // Behind the rectangle in the Shapes slot: from the slot's flyout.
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Draw a circle.", "do": [
                { "tool": "Ellipse" },
                { "drag": { "from": { "mm": [-22, -26] }, "to": { "mm": [-12, -16] } } }
            ] }] }),
        );
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!((h.state().ws.tool, h.state().ws.shapes.kind), (Tool::Shape, ShapeKind::Ellipse));
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        // Now the slot shows it: a press of its button; and by the names
        // a person might use for one.
        h.state_mut().set_tool(Tool::Select);
        teach(&mut h, json!({ "steps": [{ "say": "Again.", "do": [{ "tool": "Ellipse Tool" }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!((h.state().ws.tool, h.state().ws.shapes.kind), (Tool::Shape, ShapeKind::Ellipse));
        teach(&mut h, json!({ "steps": [{ "say": "A star.", "do": [{ "tool": "star" }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!((h.state().ws.tool, h.state().ws.shapes.kind), (Tool::Shape, ShapeKind::Star));
        assert_eq!(shape_named("Circle"), Some(ShapeKind::Ellipse));
        assert_eq!(shape_named("square"), Some(ShapeKind::Rect));
        // ("Shapes" is still the tool with whichever shape its slot shows.)
        assert_eq!(tool_named("Shapes"), Some(Tool::Shape));
        assert_eq!(shape_named("Shapes"), None);
    }

    #[test]
    fn a_drag_on_the_canvas_draws_and_a_menu_command_runs() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({
                "steps": [
                    { "say": "Draw a rectangle.", "do": [
                        { "tool": "Shapes" },
                        { "drag": { "from": { "mm": [-22, -26] }, "to": { "mm": [-12, -20] } } }
                    ] },
                    { "say": "And a copy of it.", "do": [{ "menu": "Edit › Duplicate" }] }
                ]
            }),
        );
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 2);
    }

    #[test]
    fn a_menu_command_thats_greyed_out_stops_the_lesson() {
        let mut h = harness();
        h.state_mut().set_selection(&[]);
        teach(&mut h, json!({ "steps": [{ "say": "A copy.", "do": [{ "menu": "Edit › Duplicate" }] }] }));
        play(&mut h, 3000);
        assert!(h.state().teach.failure().is_some_and(|w| w.contains("greyed out")));
    }

    #[test]
    fn a_command_in_a_submenu_is_reached_through_its_menus() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Make the sun a satin, from the menus.", "do": [
                { "click": { "object": "sun" } },
                { "menu": "Stitch > Stitch Type > Satin", "tip": "Every stitch type is here." }
            ] }] }),
        );
        // The menu is opened in the window, and its row pressed there.
        let rows = |h: &Harness<'_, Studio>| h.query_all_by_label("Cross-Stitch").count();
        let before = rows(&h);
        let mut opened = false;
        for _ in 0..4000 {
            h.step();
            opened |= rows(&h) > before;
            if h.state().teach.finished() || h.state().teach.failure().is_some() {
                break;
            }
        }
        assert_eq!(h.state().teach.failure(), None);
        assert!(opened, "the Stitch Type submenu was open on screen");
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        h.run_steps(5);
        assert_eq!(rows(&h), before, "and closed with the choice");
    }

    #[test]
    fn a_row_at_the_foot_of_a_menu_longer_than_the_window_is_scrolled_to() {
        // (A window too short for the View menu: its last rows are
        // scrolled out of sight inside it.)
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 440.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
        h.run_steps(6);
        // As it was: the open menu doesn't show the row.
        teach(&mut h, json!({ "steps": [{ "say": "The menu.", "do": [{ "menu": "View" }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        let ctx = h.ctx.clone();
        let hidden = h.state_mut().teach_locate(&ctx, &Where::MenuRow("Contextual Task Bar".into(), None), Rect::NOTHING);
        assert!(hidden.is_err(), "the window is short enough that the row is out of sight");
        h.state_mut().teach_end();
        h.key_press(egui::Key::Escape);
        h.run_steps(5);
        // The lesson reaches it all the same.
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Put the task bar away.", "do": [{ "menu": "View > Contextual Task Bar" }] }] }),
        );
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().teach.finished());
        assert!(!h.state().dock.task_bar, "Contextual Task Bar was chosen");
    }

    #[test]
    fn a_command_is_found_by_the_menu_and_name_it_had_before() {
        for (was, now) in [
            ("File › Place…", "File › Import…"),
            ("File › Export Names…", "File › Export › Export Names…"),
            ("Object › Stitch Type › Satin", "Stitch › Stitch Type › Satin"),
            ("Object > Simplify Design…", "Stitch › Simplify Design…"),
            ("Object › Break Apart Appliqué", "Stitch › Appliqué › Break Apart Appliqué"),
            ("Object › Rotate Left 90°", "Object › Rotate…"),
            ("Object > Rotate Right 90°", "Object › Rotate…"),
            ("Object › Rotate Tool", "Object › Rotate…"),
        ] {
            let (path, action, _) = menu_command(was).unwrap_or_else(|| panic!("{was}"));
            assert!(action.is_some());
            assert_eq!(path.join(" › "), now);
        }
        assert!(menu_command("Object › Flux Capacitor").is_none());
        assert!(menu_command("Edit › Simplify Design…").is_none());
    }

    #[test]
    fn a_spot_thats_out_of_view_is_brought_into_it_and_the_lesson_goes_on() {
        let mut h = harness();
        // Drawn far in on the design's middle: its edge is out of view.
        h.state_mut().ws.view.scale *= 12.0;
        h.state_mut().fit_pending = false;
        h.run_steps(3);
        let canvas = h.state().ws.canvas_rect;
        let edge = h.state().ws.view.to_screen(canvas, P::new(-300.0, 200.0));
        assert!(!canvas.contains(edge), "(-30, 20) mm is out of view to begin with");
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A spot at the design's edge.", "do": [{ "tool": "Select" }, { "click": { "mm": [-30, 20] } }] },
                { "say": "And one off the design altogether.", "do": [{ "point": { "mm": [140, 90] } }] },
                { "say": "A drag that ends out of view.", "do": [{ "zoom": { "mm": [0, 0], "across_mm": 4 } },
                    { "tool": "Rectangle" }, { "drag": { "from": { "mm": [0, 0] }, "to": { "mm": [25, 15] } } }] }
            ] }),
        );
        let n = h.state().ed.doc.shapes.len();
        play(&mut h, 9000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().teach.finished());
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1, "the rectangle was drawn, both its corners in view");
    }

    #[test]
    fn deselect_all_is_shown_as_a_click_on_a_bare_part_of_the_canvas() {
        let mut h = harness();
        h.state_mut().set_selection(&[1]);
        h.run_steps(2);
        let rows = |h: &Harness<'_, Studio>| h.query_all_by_label("Select All").count();
        let before = rows(&h);
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Let go of the sun.", "do": [{ "menu": "Edit > Deselect All" }] }] }),
        );
        let mut opened = false;
        for _ in 0..3000 {
            h.step();
            opened |= rows(&h) > before;
            if h.state().teach.finished() || h.state().teach.failure().is_some() {
                break;
            }
        }
        assert_eq!(h.state().teach.failure(), None);
        assert!(!opened, "the Edit menu was never opened");
        assert!(h.state().sel_indices().is_empty(), "and nothing is selected");
        // The pointer is where it showed the click: on the canvas, with
        // no object under it.
        let s = h.state();
        let at = s.teach.open.as_ref().unwrap().pointer;
        assert!(s.ws.canvas_rect.contains(at), "{at:?}");
        assert_eq!(s.pick(s.ws.view.to_design(s.ws.canvas_rect, at), 6.0 * 10.0 / s.ws.view.scale as f64), None);
    }

    #[test]
    fn the_stitch_type_an_object_has_isnt_chosen_again_from_the_menu() {
        let mut h = harness();
        let sun = h.state().ed.names.iter().position(|n| n == "sun").unwrap();
        h.state_mut().set_selection(&[sun]);
        h.run_steps(2);
        let had = kind_of(&h, "sun").unwrap_or(zigzag::params::Kind::Fill);
        assert_eq!(had, zigzag::params::Kind::Fill);
        let rows = |h: &Harness<'_, Studio>| h.query_all_by_label("Cross-Stitch").count();
        let before = rows(&h);
        teach(
            &mut h,
            json!({ "steps": [{ "say": "The sun is a fill.", "do": [
                { "menu": "Stitch > Stitch Type > Fill" }, { "key": "F" }, { "tool": "Hand" }
            ] }] }),
        );
        let mut opened = false;
        for _ in 0..3000 {
            h.step();
            opened |= rows(&h) > before;
            if h.state().teach.finished() || h.state().teach.failure().is_some() {
                break;
            }
        }
        assert_eq!(h.state().teach.failure(), None);
        assert!(!opened, "the Stitch Type menu was never opened");
        assert_eq!(kind_of(&h, "sun").unwrap_or(zigzag::params::Kind::Fill), had);
        assert_eq!(h.state().ws.tool, Tool::Hand, "and the step went on to what's after");
    }

    #[test]
    fn a_note_left_up_goes_when_the_person_does_something() {
        let mut h = harness();
        h.state_mut().teach.start_paused = true;
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "The Stitch panel.", "do": [{ "panel": "Stitch", "tip": "Stitch types are here." }] },
                { "say": "And the Hand.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        wait(&mut h);
        let up = |h: &Harness<'_, Studio>| h.state().teach.open.as_ref().is_some_and(|r| r.tip.is_some());
        assert!(h.state().teach.waiting());
        assert!(up(&h), "the step's last note stays up to be read");
        // They click on the canvas: they've moved on, and the note goes.
        let at = h.state().ws.canvas_rect.left_top() + Vec2::new(30.0, 30.0);
        h.hover_at(at);
        h.run_steps(2);
        assert!(up(&h), "only looking doesn't take it down");
        h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(2);
        assert!(!up(&h));
        assert!(h.state().teach.is_open(), "the lesson itself goes on");
    }

    /// A note goes beside what it's about, off the work selected on the
    /// canvas where one of its places is, and as it was where none is.
    #[test]
    fn a_note_keeps_off_the_work_where_it_can() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let bar = Rect::from_min_size(Pos2::new(400.0, 840.0), Vec2::new(600.0, 50.0));
        let by = Rect::from_center_size(Pos2::new(600.0, 400.0), Vec2::splat(10.0));
        let size = Vec2::new(200.0, 60.0);
        let plain = tip_spot(by, size, screen, bar, &[]);
        assert!(plain.left() > by.right(), "to its right: {plain:?}");
        // What's selected lies to its right: the note goes to the left.
        let work = Rect::from_min_size(Pos2::new(610.0, 300.0), Vec2::new(300.0, 200.0));
        let off = tip_spot(by, size, screen, bar, &[work]);
        assert!(!off.intersects(work), "{off:?}");
        assert!(off.right() < by.left(), "{off:?}");
        // About a spot on the work itself: beside the whole of it.
        let on = Rect::from_center_size(by.center(), Vec2::new(200.0, 160.0));
        let beside = tip_spot(by, size, screen, bar, &[on]);
        assert!(!beside.intersects(on), "{beside:?}");
        assert!(beside.left() > on.right(), "{beside:?}");
        // Work all round it, the screen over: on screen, clear of the bar.
        let round = screen.expand(10.0);
        let r = tip_spot(by, size, screen, bar, &[round]);
        assert!(screen.contains_rect(r) && !r.intersects(bar), "{r:?}");
    }

    #[test]
    fn a_menu_can_be_opened_and_left_open() {
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "The Edit menu.", "do": [{ "menu": "Edit", "tip": "Undo and the clipboard." }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.query_by_label("Duplicate").is_some(), "its rows are on screen");
        // When the lesson is closed the Mac's menus go back to being the
        // system's alone.
        h.state_mut().teach_end();
        assert!(!h.state().teach.menus());
    }

    #[test]
    fn a_panel_is_opened_the_way_a_person_opens_it() {
        use crate::dock::{Place, Way};
        let show = |h: &mut Harness<'_, Studio>, panel: PanelId, name: &str| {
            teach(h, json!({ "steps": [{ "say": "Here it is.", "do": [{ "panel": name, "tip": "This one." }] }] }));
            play(h, 4000);
            let s = h.state();
            assert_eq!(s.teach.failure(), None, "{name}");
            assert_eq!(s.dock.way_to(panel), None, "{name} is open to see");
            assert_eq!(s.teach.forced, 0, "{name}: by the pointer, not behind its back");
        };
        let mut h = harness();
        // Behind another's tab: its tab is pressed.
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Objects);
        assert_eq!(h.state().dock.way_to(PanelId::Sequence), Some(Way::Tab));
        show(&mut h, PanelId::Sequence, "Sequence");
        show(&mut h, PanelId::Objects, "Layers");
        // Folded to its header: the header's arrow.
        h.state_mut().dock.fold(PanelId::Stitch);
        assert_eq!(h.state().dock.way_to(PanelId::Stitch), Some(Way::Collapsed));
        show(&mut h, PanelId::Stitch, "Stitch");
        // Closed: Window › Stitch.
        h.state_mut().dock.toggle(PanelId::Stitch);
        assert_eq!(h.state().dock.way_to(PanelId::Stitch), Some(Way::Closed));
        show(&mut h, PanelId::Stitch, "Stitch panel");
        // Its dock hidden: the title bar's button.
        h.state_mut().dock.right = false;
        assert_eq!(h.state().dock.way_to(PanelId::Stitch), Some(Way::Dock(Place::Right)));
        show(&mut h, PanelId::Stitch, "Stitch");
        // Its dock down to icons: widened.
        h.state_mut().dock.iconic[1] = true;
        assert_eq!(h.state().dock.way_to(PanelId::Stitch), Some(Way::Icons(Place::Right)));
        show(&mut h, PanelId::Stitch, "Stitch");
        // And on the way to a control inside one: folded and behind a tab.
        h.state_mut().dock.fold(PanelId::Document);
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Sew the overlaps too.", "do": [{ "click": { "label": "Remove overlaps", "panel": "Document" } }] }] }),
        );
        play(&mut h, 5000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(!h.state().ed.doc.settings.remove_overlaps);
        assert_eq!(h.state().teach.forced, 0);
    }

    /// Step until the lesson waits for the person.
    fn wait(h: &mut Harness<'_, Studio>) {
        for _ in 0..5000 {
            h.step();
            let t = &h.state().teach;
            if t.waiting() || t.finished() && !t.copy_in_front() || t.failure().is_some() {
                break;
            }
        }
        h.run_steps(3);
    }

    #[test]
    fn beside_your_own_design_the_teacher_works_on_a_copy() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        let full = h.state().ws.canvas_rect;
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "A copy of it.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] }),
        );
        assert!(h.state().teach.beside());
        // The teacher's turn: its copy in front, in the left half.
        h.run_steps(20);
        let s = h.state();
        assert!(s.teach.copy_in_front());
        assert!(s.ws.canvas_rect.width() < full.width() * 0.51 && s.ws.canvas_rect.left() == full.left());
        assert!(s.mid_gesture(), "no agent's call lands on the copy");
        // A step, then the person's turn: their own in front, at the right,
        // as it was (nothing selected by the lesson, nothing added).
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(s.teach.waiting() && s.teach.progress() == Some((2, 2)));
        assert!(s.ws.canvas_rect.right() == full.right() && s.ws.canvas_rect.width() < full.width() * 0.51);
        assert_eq!(s.sel_indices().len(), 0, "the sun was clicked in the copy, not in theirs");
        // They do something of their own to theirs.
        let sun = h.state().ed.names.iter().position(|x| x == "sun").unwrap();
        h.state_mut().set_selection(&[sun]);
        h.state_mut().run_action(Action::Delete);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n - 1);
        // The next step: on the copy, where the sun is still there to copy.
        h.state_mut().teach_next();
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(s.teach.finished() && !s.teach.copy_in_front());
        assert_eq!(s.ed.doc.shapes.len(), n - 1, "theirs is as they left it");
        assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1, "the copy has the lesson's");
        // Back a step: the copy's, undone on the copy.
        h.state_mut().teach_back();
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n);
        assert_eq!(s.ed.doc.shapes.len(), n - 1);
        // Closed: their design, whole canvas, their undo.
        h.state_mut().teach_end();
        h.run_steps(3);
        let s = h.state();
        assert!(!s.teach.beside() && !s.teach.is_open());
        assert_eq!(s.ed.doc.shapes.len(), n - 1);
        assert_eq!(s.ws.canvas_rect, full);
        h.state_mut().run_action(Action::Undo);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), n, "their own undo, of their own change");
    }

    /// The teacher's side, on the person's turn: a picture of its copy,
    /// but one to look around in (a scroll pans it, a pinch zooms it, a
    /// drag moves it, a double click fits it), and the lesson goes on from
    /// wherever it was left.
    #[test]
    fn the_side_of_a_split_that_isnt_in_front_can_be_looked_around_in() {
        use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, TouchPhase};
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "Its stitches.", "do": [{ "panel": "Stitch" }, { "click": "Satin" }] }
            ] }),
        );
        wait(&mut h);
        assert!(h.state().teach.waiting() && !h.state().teach.copy_in_front());
        let theirs = h.state().ws.canvas_rect;
        let own = h.state().ws.view;
        let at = Pos2::new(theirs.left() - theirs.width() / 2.0, theirs.center().y + 80.0);
        let seen = |h: &Harness<'_, Studio>| {
            let s = h.state();
            s.teach.split.as_ref().unwrap().other.view_or(s.ws.view)
        };
        let was = seen(&h);
        h.event(Event::PointerMoved(at));
        h.run_steps(2);
        // A two-finger scroll: panned.
        h.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -60.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(30);
        let panned = seen(&h);
        assert!(panned.center.y > was.center.y + 1.0 && panned.scale == was.scale, "{was:?} {panned:?}");
        // A pinch: closer, where the pointer is.
        h.event(Event::Zoom(1.5));
        h.run_steps(3);
        let near = seen(&h);
        assert!((near.scale / panned.scale - 1.5).abs() < 0.01, "{panned:?} {near:?}");
        // A drag: what's under the pointer goes with it.
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.run_steps(2);
        h.event(Event::PointerMoved(at + Vec2::new(-70.0, 0.0)));
        h.run_steps(2);
        h.event(Event::PointerButton {
            pos: at + Vec2::new(-70.0, 0.0),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(2);
        let dragged = seen(&h);
        assert!(dragged.center.x > near.center.x + 1.0 && dragged.scale == near.scale, "{near:?} {dragged:?}");
        // None of it is theirs: their own view, selection and design are
        // as they were.
        let s = h.state();
        assert!(s.ws.view.scale == own.scale && s.ws.view.center.x == own.center.x && s.ws.view.center.y == own.center.y);
        assert_eq!((s.sel_indices().len(), s.ed.doc.shapes.len()), (0, n));
        // The lesson goes on from there, on the copy as it's now seen.
        h.state_mut().teach_next();
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(s.teach.finished());
        let copy = &s.teach.split.as_ref().unwrap().other;
        let sun = copy.names.iter().position(|x| x == "sun").unwrap();
        assert_eq!(copy.doc.shapes[sun].params.kind, Some(zigzag::params::Kind::Satin));
        assert_ne!(s.ed.doc.shapes[sun].params.kind, Some(zigzag::params::Kind::Satin), "theirs is as it was");
        h.state_mut().teach_end();
        h.run_steps(3);
    }

    #[test]
    fn a_split_is_turned_on_and_off_part_way_through_a_lesson() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "A copy of it.", "do": [{ "menu": "Edit > Duplicate" }] },
                { "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] }),
        );
        // (A step at a time.)
        h.state_mut().teach_next();
        wait(&mut h);
        assert_eq!(h.state().sel_indices().len(), 1);
        // On: from here the lesson is on a copy of the design as it is.
        h.state_mut().teach_split(true);
        h.state_mut().teach_next();
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), n);
        assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1);
        // Off: they haven't touched their own, so what the teacher did on
        // its copy is on the canvas still, in their design now, and the
        // lesson goes on (or back) from there.
        h.state_mut().teach_split(false);
        h.run_steps(3);
        let s = h.state();
        assert!(!s.teach.beside());
        assert_eq!(s.ed.doc.shapes.len(), n + 1, "the canvas keeps what the lesson drew");
        assert_eq!(s.sel_indices().len(), 1, "with what the teacher had selected");
        assert!(s.teach.open.as_ref().unwrap().can_go_back());
        h.state_mut().teach_next();
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(s.teach.finished());
        assert_eq!(s.ed.doc.shapes.len(), n + 2, "the last step, done on theirs");
        // Back a step from there, and one more: undone in their design.
        h.state_mut().teach_back();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        h.state_mut().teach_back();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n);
    }

    #[test]
    fn a_split_turned_off_keeps_the_persons_own_work_where_theyve_done_some() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] },
                { "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] }),
        );
        wait(&mut h);
        assert_eq!(h.state().teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1);
        // Their turn, and they do something else with it.
        h.state_mut().set_selection(&[0]);
        h.state_mut().run_action(Action::Delete);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n - 1);
        h.state_mut().teach_split(false);
        h.run_steps(3);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes.len(), n - 1, "theirs, as they made it");
        assert!(!s.teach.open.as_ref().unwrap().can_go_back(), "no going back to what the copy was");
    }

    fn said(r: &crate::mcp::ToolResult) -> String {
        match &r.content[0] {
            crate::mcp::Content::Text(t) => t.clone(),
            _ => String::new(),
        }
    }

    #[test]
    fn a_lesson_given_in_parts_starts_with_its_first_steps_and_the_rest_joins() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        // The first steps, with more to come: answered at once, and shown.
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "title": "Copies", "more": true, "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "A copy of it.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] }),
        );
        assert!(!r.is_error, "{}", said(&r));
        assert!(said(&r).starts_with("Steps 1 to 2 are being shown in the window now"), "{}", said(&r));
        assert!(more_follows(&json!({ "more": true })) && !more_follows(&json!({})));
        h.run_steps(20);
        assert!(h.state().teach.acting(), "the first step is on its way");
        // (The bar counts what it has, and says there's more.)
        assert!(h.query_by_label("Step 1 of 2").is_some());
        // The next steps come while those play: they follow, and nothing
        // of what's being shown changes.
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "steps": [{ "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }] }),
        );
        assert!(!r.is_error, "{}", said(&r));
        assert!(said(&r).contains("goes on from step 3"), "{}", said(&r));
        let run = h.state().teach.open.as_ref().unwrap();
        assert_eq!((run.at, run.lesson.steps.len(), run.lesson.title.as_str()), (0, 3, "Copies"));
        assert!(run.more.is_none() && h.state().teach.acting());
        play(&mut h, 6000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(s.teach.finished());
        assert_eq!(s.ed.doc.shapes.len(), n + 2, "one lesson, all of it shown");
    }

    #[test]
    fn steps_that_come_after_the_first_are_shown_go_on_from_there() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "more": true, "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] }
            ] }),
        );
        assert!(said(&r).starts_with("Step 1 is being shown"), "{}", said(&r));
        play(&mut h, 6000);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        // Shown, and the rest still to come: the bar says so, and there's
        // no "that's the whole lesson" yet.
        assert!(h.state().teach.open.as_ref().unwrap().more.is_some());
        assert!(h.query_by_label_contains("That part is shown").is_some());
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "steps": [{ "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }] }),
        );
        assert!(said(&r).contains("goes on from step 2"), "{}", said(&r));
        h.run_steps(2);
        play(&mut h, 6000);
        let s = h.state();
        assert!(s.teach.finished() && s.teach.open.as_ref().unwrap().more.is_none());
        assert_eq!(s.ed.doc.shapes.len(), n + 2);
        h.run_steps(3);
        assert!(h.query_by_label_contains("That's the whole lesson").is_some());
        // Steps that never come aren't waited for for ever.
        h.state_mut().teach_end();
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "more": true, "steps": [{ "say": "Select.", "do": [{ "tool": "Select" }] }] }),
        );
        assert!(!r.is_error);
        play(&mut h, 3000);
        let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(300)).unwrap();
        h.state_mut().teach.open.as_mut().unwrap().more = Some(long_ago);
        h.run_steps(3);
        assert!(h.state().teach.open.as_ref().unwrap().more.is_none());
        assert!(h.query_by_label_contains("That's the whole lesson").is_some());
    }

    #[test]
    fn a_step_that_stops_a_lesson_given_in_parts_is_told_to_the_next_call() {
        let mut h = harness();
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "more": true, "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "A control there isn't.", "do": [{ "click": { "label": "Embossing", "panel": "Stitch" } }] }
            ] }),
        );
        assert!(!r.is_error, "{}", said(&r));
        play(&mut h, 6000);
        assert!(h.state().teach.failure().is_some());
        // The agent was answered before that, and is writing what follows.
        let next = json!({ "steps": [{ "say": "Its stitches.", "do": [{ "panel": "Stitch" }, { "click": "Satin" }] }] });
        let r = h.state_mut().run_tool("teach", &next);
        assert!(r.is_error);
        let text = said(&r);
        assert!(text.starts_with("Step 2 couldn't be shown:") && text.contains("after your last call was answered"), "{text}");
        assert_eq!(h.state().teach.open.as_ref().unwrap().lesson.steps.len(), 2, "what it gave wasn't taken");
        // Given again from that step: the lesson goes on, as one.
        let r = h.state_mut().run_tool("teach", &next);
        assert!(!r.is_error && said(&r).contains("goes on from step 2"), "{}", said(&r));
        play(&mut h, 6000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
    }

    #[test]
    fn a_call_that_comes_while_a_lesson_has_the_window_is_answered_not_left_waiting() {
        use std::io::{Read, Write};
        let mut h = harness();
        h.state_mut().mcp = Some(crate::mcp::start(0, crate::tools::tool_specs(), String::new(), || {}).unwrap());
        let port = h.state().mcp.as_ref().unwrap().addr.port();
        let ask = move |name: &'static str, args: Value| {
            std::thread::spawn(move || -> Value {
                let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string();
                let mut sock = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(sock, "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                let mut out = String::new();
                sock.read_to_string(&mut out).unwrap();
                let (head, mut rest) = out.split_at(out.find("\r\n\r\n").unwrap() + 4);
                let mut body = String::new();
                if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
                    while let Some((len, after)) = rest.split_once("\r\n") {
                        let n = usize::from_str_radix(len.trim(), 16).unwrap();
                        if n == 0 {
                            break;
                        }
                        body.push_str(&after[..n]);
                        rest = &after[n + 2..];
                    }
                } else {
                    body.push_str(rest);
                }
                serde_json::from_str(&body).unwrap()
            })
        };
        let answer = |h: &mut Harness<'_, Studio>, t: std::thread::JoinHandle<Value>| -> Value {
            for _ in 0..600 {
                if t.is_finished() {
                    break;
                }
                h.step();
                h.state_mut().handle_mcp(None);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(t.is_finished(), "it was left waiting");
            t.join().unwrap()["result"].clone()
        };
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "more": true, "steps": [
                { "say": "A copy of the sun, which takes a good while to read about before anything at all is done to it.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] }
            ] }),
        );
        h.run_steps(20);
        assert!(h.state().teach.acting());
        // Something read: told the lesson is playing, with no failure made of it.
        let r = answer(&mut h, ask("get_design", json!({})));
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("A lesson is playing in the window (step 1 of 1)"), "{text}");
        assert_ne!(r["isError"], json!(true));
        // A change: not made under the teacher's hand.
        let r = answer(&mut h, ask("delete_object", json!({ "object": "sun" })));
        assert_eq!(r["isError"], json!(true));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("this wasn't done"));
        assert!(h.state().teach.acting() && h.state().ed.doc.shapes.len() == n, "the step is still being shown");
        // The lesson's own next steps: taken, while this one is shown.
        let r = answer(&mut h, ask("teach", json!({ "more": true, "steps": [{ "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }] })));
        assert!(r["content"][0]["text"].as_str().unwrap().starts_with("Step 2 is being shown"), "{r}");
        assert!(h.state().teach.acting());
        assert_eq!(h.state().teach.open.as_ref().unwrap().lesson.steps.len(), 2);
        // A lesson of its own waits for the step in hand.
        h.state_mut().teach.asked_anew = true;
        let t = ask("teach", json!({ "steps": [{ "say": "Select.", "do": [{ "tool": "Select" }] }] }));
        for _ in 0..30 {
            h.step();
            h.state_mut().handle_mcp(None);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(h.state().teach.held.is_some() && !t.is_finished());
        assert_eq!(h.state().teach.open.as_ref().unwrap().lesson.steps.len(), 2, "the one being shown is as it was");
    }

    #[test]
    fn a_lessons_failed_call_is_a_quiet_line_in_the_chat() {
        let long = "Step 7 couldn't be shown: nothing called \"Pink (085)\" is on screen. What is there (what's open in front first): #282828, Amber Red (333), Applique, and 155 more.";
        assert_eq!(for_person(long), "Step 7 couldn't be shown: nothing called \"Pink (085)\" is on screen.");
    }

    #[test]
    fn deselect_all_with_nothing_selected_doesnt_stop_a_lesson() {
        let mut h = harness();
        assert!(h.state().sel_indices().is_empty());
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Start with nothing selected.", "do": [{ "menu": "Edit > Deselect All" }, { "tool": "Hand" }] }
            ] }),
        );
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().teach.finished());
        assert_eq!(h.state().ws.tool, Tool::Hand);
    }

    #[test]
    fn every_lesson_starts_on_the_design_itself() {
        let mut h = harness();
        let lesson = json!({ "steps": [
            { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
            { "say": "A copy of it.", "do": [{ "menu": "Edit > Duplicate" }] }
        ] });
        teach(&mut h, lesson.clone());
        h.run_steps(3);
        assert!(!h.state().teach.beside());
        // Split, asked for in this one, is this one's.
        h.state_mut().teach_split(true);
        h.run_steps(3);
        assert!(h.state().teach.beside());
        h.state_mut().teach_end();
        h.run_steps(3);
        teach(&mut h, lesson);
        h.run_steps(3);
        assert!(!h.state().teach.beside(), "the next starts on the design again");
    }

    #[test]
    fn next_in_the_middle_of_a_step_finishes_it_and_shows_the_one_after() {
        use egui_kittest::kittest::NodeT;
        let mut h = harness();
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun, which takes a while to read about before anything is done to it.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] },
                { "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] },
                { "say": "And a third.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] }),
        );
        h.run_steps(20);
        assert!(h.state().teach.acting(), "the first step is being shown");
        assert_eq!(h.state().ed.doc.shapes.len(), n);
        // The bar's Next is there to press while it is.
        assert!(!h.get_by_label("Next Step").accesskit_node().is_disabled());
        h.get_by_label("Next Step").click();
        // (It waits again once the step after is shown.)
        h.run_steps(4);
        wait(&mut h);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), n + 2, "the step it was in, done, and the one after it shown");
        assert!(s.teach.waiting() && !s.teach.finished());
        // Back is there from the middle of a step too.
        h.state_mut().teach_next();
        h.run_steps(20);
        assert!(h.state().teach.acting());
        assert!(!h.get_by_label("Previous Step").accesskit_node().is_disabled());
        h.get_by_label("Previous Step").click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 2, "the third step, taken back to its start");
        assert!(h.state().teach.waiting());
    }

    #[test]
    fn a_step_on_the_persons_documents_never_lands_on_the_copy() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] },
                { "say": "A new document.", "do": [{ "menu": "File > New" }] },
                { "say": "Never reached.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        wait(&mut h);
        assert_eq!(h.state().teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1);
        h.state_mut().teach_next();
        for _ in 0..3000 {
            h.step();
            if !h.state().teach.is_open() {
                break;
            }
        }
        h.run_steps(3);
        let s = h.state();
        assert!(!s.teach.is_open() && !s.teach.beside(), "the lesson ended there");
        assert_eq!(s.tab_count(), 2, "the new document is a tab of its own");
        let theirs = if s.tabs.active == 0 { s.ed.doc.shapes.len() } else { s.tabs.list[0].doc.shapes.len() };
        assert_eq!(theirs, n, "and the first tab is still their design, not the copy");
        assert_ne!(s.ws.tool, Tool::Hand);
    }

    /// (By its keys as by its menu: the command is run with the lesson in
    /// its place, for what guards the person's documents to find it.)
    #[test]
    fn a_step_on_the_persons_documents_by_its_keys_never_lands_on_the_copy() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] },
                { "say": "A new document.", "do": [{ "key": "Cmd+N" }] },
                { "say": "Never reached.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        wait(&mut h);
        assert_eq!(h.state().teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1);
        h.state_mut().teach_next();
        for _ in 0..3000 {
            h.step();
            if !h.state().teach.is_open() {
                break;
            }
        }
        h.run_steps(3);
        let s = h.state();
        assert!(!s.teach.is_open() && !s.teach.beside(), "the lesson ended there");
        assert_eq!(s.tab_count(), 2, "the new document is a tab of its own");
        let theirs = if s.tabs.active == 0 { s.ed.doc.shapes.len() } else { s.tabs.list[0].doc.shapes.len() };
        assert_eq!(theirs, n, "and the first tab is still their design, not the copy");
        assert_ne!(s.ws.tool, Tool::Hand);
    }

    #[test]
    fn a_lesson_waits_on_its_document_while_another_is_in_front() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] },
                { "say": "The Hand.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        h.state_mut().teach_play(false);
        h.state_mut().teach_next();
        wait(&mut h);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        assert!(h.query_by_label("Next Step").is_some());
        h.state_mut().new_tab();
        h.run_steps(3);
        assert!(h.state().teach.is_open() && h.state().teach.away(), "kept, with its own document");
        assert!(h.query_by_label("Next Step").is_none(), "its bar isn't over another document");
        // (Nor is anything of it done to this one: Back would have put
        // the first document's shapes here.)
        h.state_mut().teach_back();
        h.state_mut().teach_next();
        h.run_steps(30);
        assert_eq!(h.state().ed.doc.shapes.len(), 0);
        assert_ne!(h.state().ws.tool, Tool::Hand);
        // Back on its document, it's there to go on with.
        h.state_mut().switch_tab(0);
        h.run_steps(3);
        assert!(!h.state().teach.away());
        assert!(h.query_by_label("Next Step").is_some());
        h.state_mut().teach_next();
        play(&mut h, 3000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        assert_eq!(h.state().ws.tool, Tool::Hand);
        // It goes with its document when that's closed.
        h.state_mut().switch_tab(1);
        h.run_steps(3);
        assert!(h.state().teach.is_open());
        h.state_mut().discard_tab(0);
        h.run_steps(3);
        assert!(!h.state().teach.is_open());
    }

    #[test]
    fn a_step_broken_into_for_another_document_is_taken_back_and_waits() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }, { "tool": "Hand" }] },
                { "say": "The Pen.", "do": [{ "tool": "Pen" }] }
            ] }),
        );
        // Part way through the step (the copy made, the Hand not yet
        // taken), the person asks the system's menu for a new document.
        for _ in 0..4000 {
            h.step();
            if h.state().ed.doc.shapes.len() == n + 1 {
                break;
            }
        }
        assert!(h.state().teach.acting());
        h.state_mut().teach_interrupt();
        assert!(!h.state().teach.busy(), "the window is theirs");
        h.state_mut().run_action(Action::New);
        h.run_steps(3);
        let s = h.state();
        assert!(s.teach.is_open() && s.teach.away());
        assert_eq!((s.tab_count(), s.ed.doc.shapes.len()), (2, 0));
        assert_eq!(s.tabs.list[0].doc.shapes.len(), n, "what the step had done so far is undone");
        // Back there, the step is shown from its start.
        h.state_mut().switch_tab(0);
        h.run_steps(3);
        assert_eq!(h.state().teach.progress(), Some((1, 2)));
        h.state_mut().teach_play(true);
        play(&mut h, 6000);
        let s = h.state();
        assert!(s.teach.finished(), "{:?}", s.teach.failure());
        assert_eq!(s.ed.doc.shapes.len(), n + 1);
        assert_eq!(s.ws.tool, Tool::Pen);
    }

    #[test]
    fn beside_the_design_too_the_lesson_waits_while_another_document_is_in_front() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] },
                { "say": "The Hand.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        wait(&mut h);
        assert!(h.state().teach.beside());
        h.state_mut().new_tab();
        h.run_steps(3);
        let s = h.state();
        assert!(s.teach.is_open() && !s.teach.beside(), "one canvas, for the document in front");
        assert_eq!(s.ed.doc.shapes.len(), 0);
        assert_eq!(s.tabs.list[0].doc.shapes.len(), n, "their design is theirs, not the copy");
        h.state_mut().switch_tab(0);
        h.run_steps(3);
        let s = h.state();
        assert!(s.teach.beside(), "and the lesson is beside it again");
        assert_eq!(s.ed.doc.shapes.len(), n);
        assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1, "with what was shown");
        h.state_mut().teach_next();
        wait(&mut h);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
    }

    #[test]
    fn a_lesson_plays_at_the_speed_its_bar_is_set_to() {
        let frames = |speed: f32| {
            let mut h = harness();
            h.state_mut().prefs.teach_speed = speed;
            teach(
                &mut h,
                json!({ "steps": [
                    { "say": "The sun.", "do": [{ "click": { "object": "sun" } }] },
                    { "say": "The Hand.", "do": [{ "tool": "Hand" }] }
                ] }),
            );
            let mut n = 0;
            while !h.state().teach.finished() && n < 6000 {
                h.step();
                n += 1;
            }
            assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
            assert_eq!(h.state().ws.tool, Tool::Hand);
            n as f32
        };
        let (slow, usual, fast) = (frames(0.5), frames(1.0), frames(2.0));
        assert!(frames(4.0) < fast * 0.65 && frames(8.0) < fast * 0.45);
        assert!((slow / usual - 2.0).abs() < 0.2, "{slow} {usual}");
        assert!((usual / fast - 2.0).abs() < 0.2, "{usual} {fast}");
        // The bar's button goes on to the next speed, and round.
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }] }));
        h.state_mut().teach_play(false);
        h.run_steps(3);
        for want in [1.5, 2.0, 4.0, 8.0, 0.5, 0.75, 1.0] {
            h.get_by_label(&format!("{}×", h.state().prefs.teach_speed)).click();
            h.run_steps(2);
            assert_eq!(h.state().prefs.teach_speed, want);
        }
        assert_eq!(speed_near(1.2), 1.0);
        assert_eq!(speed_near(9.0), 8.0);
    }

    #[test]
    fn a_key_is_written_with_its_modifiers_or_beside_them() {
        let cmd = |shift: bool| {
            let mut m = Modifiers::NONE;
            m.command = true;
            m.mac_cmd = cfg!(target_os = "macos");
            m.ctrl = !cfg!(target_os = "macos");
            m.shift = shift;
            m
        };
        assert_eq!(key_combo("Cmd+Shift+G"), Some((Key::G, cmd(true))));
        assert_eq!(key_combo("⌘⇧G"), Some((Key::G, cmd(true))));
        assert_eq!(key_combo("ctrl-a"), Some((Key::A, cmd(false))));
        assert_eq!(key_combo("Shift+Tab").map(|k| (k.0, k.1.shift)), Some((Key::Tab, true)));
        assert_eq!(key_combo("Return"), Some((Key::Enter, Modifiers::NONE)));
        assert_eq!(key_combo("Esc"), Some((Key::Escape, Modifiers::NONE)));
        assert_eq!(key_combo("Cmd++").map(|k| k.0), Some(Key::Plus));
        assert_eq!(key_combo("-").map(|k| k.0), Some(Key::Minus));
        assert_eq!(key_combo("Hyper+G"), None);
        // A command's keys run the command, written either way.
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "Everything.", "do": [{ "key": "Cmd+A" }] }] }));
        play(&mut h, 2000);
        let s = h.state();
        assert_eq!(s.sel_indices().len(), s.ed.doc.shapes.len());
        // Keys that are no command's (a system dialog's, say) are refused
        // with where a file goes instead.
        let r = h.state_mut().run_tool("teach", &json!({ "steps": [{ "say": "x", "do": [{ "key": "Cmd+Alt+J" }] }] }));
        assert!(r.is_error);
        assert!(format!("{:?}", r.content).contains("\\\"file\\\""), "{:?}", r.content);
    }

    #[test]
    fn a_command_that_asks_for_a_file_is_given_it() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/groups.svg");
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Artwork is added with Import.", "do": [{ "menu": "File › Import…", "file": file }] },
                { "say": "The Hand.", "do": [{ "tool": "Hand" }] }
            ] }),
        );
        play(&mut h, 4000);
        let s = h.state();
        assert!(s.teach.finished(), "{:?}", s.teach.failure());
        assert!(!s.file_dialog_open(), "the system's dialog was never opened");
        assert!(s.ed.doc.shapes.len() > n, "the file was placed");
        assert_eq!(s.ws.tool, Tool::Hand);
        // Only a command that opens a file takes one, and the file has to
        // be there.
        let bad = |h: &mut Harness<'_, Studio>, act: Value, why: &str| {
            let r = h.state_mut().run_tool("teach", &json!({ "steps": [{ "say": "x", "do": [act] }] }));
            assert!(r.is_error && format!("{:?}", r.content).contains(why), "{:?}", r.content);
        };
        bad(&mut h, json!({ "menu": "Edit > Duplicate", "file": file }), "goes with a menu command that opens a file");
        bad(&mut h, json!({ "menu": "File > Import…", "file": "/no/such/file.svg" }), "no file at");
    }

    #[test]
    fn a_lesson_that_opens_a_file_goes_on_in_it() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/groups.svg");
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "A file opens in a tab of its own.", "do": [{ "menu": "File › Open…", "file": file }] },
                { "say": "Everything in it.", "do": [{ "menu": "Edit › Select All" }] }
            ] }),
        );
        play(&mut h, 4000);
        let s = h.state();
        assert!(s.teach.finished(), "{:?}", s.teach.failure());
        assert_eq!((s.tab_count(), s.tabs.active), (2, 1));
        assert!(!s.teach.away(), "the lesson came along");
        assert!(!s.ed.doc.shapes.is_empty());
        assert_eq!(s.sel_indices().len(), s.ed.doc.shapes.len(), "and went on in what it opened");
        assert_eq!(s.tabs.list[0].doc.shapes.len(), n);
    }

    #[test]
    fn what_the_person_holds_is_let_go_when_the_teacher_takes_the_window() {
        let mut h = harness();
        let s = h.state();
        let sun = s.ed.names.iter().position(|x| x == "sun").unwrap();
        let before = shape_bounds(&s.ed.doc.shapes[sun]);
        let at = s.ws.view.to_screen(s.ws.canvas_rect, P::new((before.min.x + before.max.x) / 2.0, (before.min.y + before.max.y) / 2.0));
        // They press on the sun, and hold.
        h.hover_at(at);
        h.run_steps(2);
        h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.run_steps(2);
        // A lesson begins, its pointer crossing the canvas.
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Across the canvas.", "do": [
                { "point": { "mm": [-20, -20] } }, { "point": { "mm": [20, 20] } }, { "tool": "Select" }
            ] }] }),
        );
        play(&mut h, 4000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let after = shape_bounds(&s.ed.doc.shapes[sun]);
        assert!((after.min.x - before.min.x).abs() < 1e-6 && (after.min.y - before.min.y).abs() < 1e-6, "not dragged along");
        assert!(s.ws.drag.is_none());
    }

    #[test]
    fn a_commands_shortcut_runs_the_command() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(&mut h, json!({ "steps": [{ "say": "Everything, with its keys.", "do": [{ "key": "A", "cmd": true, "tip": "Select All." }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!(h.state().sel_indices().len(), n);
        let r = h.state_mut().run_tool("teach", &json!({ "steps": [{ "say": "x", "do": [{ "key": "J", "cmd": true }] }] }));
        assert!(r.is_error, "keys that are no command's are said to be");
    }

    #[test]
    fn the_persons_pointer_over_the_bar_doesnt_hold_the_teacher_up() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Click the sun and make a copy.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] }] }),
        );
        let n = h.state().ed.doc.shapes.len();
        for k in 0..4000 {
            let bar = h.state().teach.open.as_ref().map(|r| r.bar);
            if let Some(bar) = bar.filter(|b| b.is_positive()) {
                // (Wandering over it, as a hand waiting to press Pause.)
                h.hover_at(bar.left_center() + Vec2::new(30.0 + (k % 7) as f32, 0.0));
            }
            h.step();
            if h.state().teach.finished() || h.state().teach.failure().is_some() {
                break;
            }
        }
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
    }

    #[test]
    fn the_pointer_moves_at_a_hands_pace() {
        // Farther takes longer, but not in proportion; never a flick.
        assert!(travel(40.0, false) > 0.45);
        assert!(travel(900.0, false) > 1.1 && travel(900.0, false) < 2.2);
        assert!(travel(900.0, false) < 3.0 * travel(100.0, false));
        assert!(travel(300.0, true) > travel(300.0, false) * 1.4, "slower dragging");
        // Off slowly, slowing onto the target.
        assert!(ease(0.1) < 0.02 && ease(0.9) > 0.98 && (ease(0.5) - 0.5).abs() < 1e-6);
        // A bowed path that ends where it's going; a drag is straight.
        let (a, b) = (Pos2::new(100.0, 100.0), Pos2::new(700.0, 100.0));
        assert_eq!(along(a, b, 1.0, false), b);
        assert!((along(a, b, 0.5, false).y - 100.0).abs() > 20.0);
        assert_eq!(along(a, b, 0.5, true).y, 100.0);
    }

    #[test]
    fn a_control_scrolled_out_of_its_dock_is_wheeled_into_sight() {
        let mut h = harness();
        assert!(h.state().ed.doc.settings.remove_overlaps);
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Sew the overlaps too.", "do": [{ "click": { "label": "Remove overlaps", "panel": "Document" } }] }] }),
        );
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(!h.state().ed.doc.settings.remove_overlaps);
    }

    #[test]
    fn back_undoes_a_step_and_next_does_it_again() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({
                "steps": [
                    { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                    { "say": "A copy of it.", "do": [{ "menu": "Edit › Duplicate" }] }
                ]
            }),
        );
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        h.state_mut().teach_back();
        h.run_steps(4);
        let s = h.state();
        assert_eq!(s.ed.doc.shapes.len(), n, "the copy is gone");
        assert_eq!(s.teach.progress(), Some((2, 2)));
        assert!(!s.teach.acting() && !s.teach.finished(), "and it waits there");
        assert_eq!(s.sel_indices().len(), 1, "the sun is still selected, as before the step");
        h.state_mut().teach_next();
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        // From the start again.
        h.state_mut().teach_replay();
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), n);
        play(&mut h, 4000);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
    }

    #[test]
    fn while_the_teacher_works_the_window_is_its_own_but_for_the_bar() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Look at the Stitch panel for a good while.", "do": [{ "point": { "label": "Stitch panel" }, "tip": "A long note to read, so that the step lasts: the settings of what's selected are here." }] },
                { "say": "And again.", "do": [{ "point": { "label": "Stitch panel" } }] }
            ] }),
        );
        h.run_steps(30);
        assert!(h.state().teach.acting());
        // The person clicks an object: nothing is selected.
        let s = h.state();
        let sun = s.ed.names.iter().position(|n| n == "sun").unwrap();
        let b = shape_bounds(&s.ed.doc.shapes[sun]);
        let at = s.ws.view.to_screen(s.ws.canvas_rect, P::new((b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0));
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        assert!(h.state().sel_indices().is_empty());
        assert!(h.state().teach.is_open());
        // Pause, on the bar, is theirs to press: the step stops where it
        // is, and the window is still the teacher's (it's in the middle of
        // the step).
        h.get_by_label("Pause Lesson").click();
        h.run_steps(120);
        assert!(h.state().teach.acting());
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        assert!(h.state().sel_indices().is_empty());
        // Played on to its end: now the window is theirs again.
        h.get_by_label("Play Lesson").click();
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.drop_at(at);
        h.run_steps(3);
        assert_eq!(h.state().sel_indices(), [sun]);
        h.get_by_label("End the lesson").click();
        h.run_steps(3);
        assert!(!h.state().teach.is_open());
    }

    /// A control under a dialog that's open isn't pressed through it: the
    /// step fails saying what's in the way (it used to be reported shown,
    /// the press having gone to the dialog).
    #[test]
    fn a_control_under_a_dialog_thats_open_isnt_pressed_through_it() {
        let mut h = harness();
        let before = kind_of(&h, "sun");
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "Open Simplify Design.", "do": [{ "menu": "Stitch › Simplify Design…" }] },
                { "say": "Now Satin.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" } }] }
            ] }),
        );
        play(&mut h, 4000);
        let why = h.state().teach.failure().expect("it failed").to_string();
        assert!(why.starts_with("Step 3 couldn't be shown"), "{why}");
        assert!(why.contains("under the dialog that's open") && why.contains("Simplify Design"), "{why}");
        assert_eq!(kind_of(&h, "sun"), before, "nothing was pressed");
        // What's behind the dialog isn't offered as what's there, either.
        h.state_mut().teach_end();
        h.run_steps(2);
        teach(&mut h, json!({ "steps": [{ "say": "x", "do": [{ "click": "Flux Capacitor" }] }] }));
        play(&mut h, 3000);
        let why = h.state().teach.failure().expect("it failed").to_string();
        assert!(why.contains("Connect") && why.contains("Cancel"), "{why}");
        assert!(!why.contains("Blanket"), "a tile of the panel behind the dialog: {why}");
    }

    /// In a dialog, what's typed goes in as the field is left (Tab): Enter
    /// there is the dialog's main button, and would close it under the
    /// lesson. The answer says the dialog is open, and what's in it.
    #[test]
    fn what_is_typed_in_a_dialog_is_entered_without_pressing_its_main_button() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Sew across small gaps.", "do": [
                { "menu": "Stitch › Simplify Design…" },
                { "click": { "label": "Connect", "kind": "field" } },
                { "type": "3" }
            ] }] }),
        );
        play(&mut h, 4000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let d = s.layout.design_dialog.as_ref().expect("the dialog is still open");
        assert_eq!(d.opt.connect_mm, 3.0);
        let open = s.teach_left_open();
        assert!(open.contains("A dialog is open now") && open.contains("Simplify Design") && open.contains("Cancel"), "{open}");
    }

    /// `zoom` draws the view in on a spot or an object, the spot staying
    /// under the pointer, and out again when what's asked for is wider.
    #[test]
    fn a_lesson_draws_the_view_in_on_a_spot_or_an_object() {
        let mut h = harness();
        let small = |h: &Harness<'_, Studio>| h.state().ws.canvas_rect.width().min(h.state().ws.canvas_rect.height());
        teach(&mut h, json!({ "steps": [{ "say": "Look closer.", "do": [{ "zoom": { "mm": [3, 2], "across_mm": 12 } }] }] }));
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        let s = h.state();
        let across = small(&h) / s.ws.view.scale;
        assert!((across - 12.0).abs() < 0.8, "the canvas shows about 12 mm across: {across}");
        let at = s.ws.view.to_screen(s.ws.canvas_rect, P::new(30.0, 20.0));
        assert!(s.ws.canvas_rect.shrink(40.0).contains(at), "the spot is in view: {at:?}");
        // A spot out of the view is clicked once the teacher has brought
        // it in, by itself: the whole design in view.
        h.state_mut().teach_end();
        h.run_steps(2);
        teach(&mut h, json!({ "steps": [{ "say": "x", "do": [{ "click": { "mm": [-15, -15] } }] }] }));
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        let s = h.state();
        assert!(s.ws.canvas_rect.contains(s.ws.view.to_screen(s.ws.canvas_rect, P::new(-150.0, -150.0))));
        h.state_mut().teach_end();
        h.run_steps(2);
        // An object, in or out, until it's a fair part of the canvas.
        teach(&mut h, json!({ "steps": [{ "say": "The sun.", "do": [{ "zoom": { "object": "sun" } }] }] }));
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        let s = h.state();
        let sun = s.ed.names.iter().position(|n| n == "sun").unwrap();
        let b = shape_bounds(&s.ed.doc.shapes[sun]);
        let size = (b.width().max(b.height()) / 10.0) as f32 * s.ws.view.scale;
        assert!((size / small(&h) - 0.5).abs() < 0.06, "{size} of {}", small(&h));
        assert!(s.ws.canvas_rect.contains(s.ws.view.to_screen(s.ws.canvas_rect, b.center())));
        // Checked before it starts.
        let r = h.state_mut().run_tool("teach", &json!({ "steps": [{ "say": "x", "do": [{ "zoom": "closer" }] }] }));
        assert!(r.is_error);
    }

    #[test]
    fn end_on_the_bar_ends_the_lesson_and_puts_the_window_back_as_it_was() {
        use std::time::{Duration, Instant};
        let mut h = harness();
        // What they had: the Pen in hand, the Agent panel out, and a
        // panel folded.
        h.state_mut().dock.reveal(PanelId::Agent);
        h.state_mut().set_tool(Tool::Pen);
        h.run_steps(3);
        let dock = h.state().dock.clone();
        let folds = h.state().prefs.folds.clone();
        let wide = h.state().ws.canvas_rect.width();
        let satin = Some(zigzag::params::Kind::Satin);
        teach(&mut h, sun_lesson());
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "teach".into(),
            args: sun_lesson(),
            reply: tx,
            deadline: Instant::now() + Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        h.state_mut().teach.parked = Some(Parked { call, at: Instant::now() });
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        // The lesson took Select and opened what it needed; the Agent
        // panel is away.
        assert_eq!(h.state().ws.tool, Tool::Select);
        assert!(!h.state().agent_showing());
        // (The lesson's first answer was that it was shown; another call
        // waits on it now, as an agent giving more of it would.)
        let _ = rx.try_recv();
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "teach".into(),
            args: sun_lesson(),
            reply: tx,
            deadline: Instant::now() + Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        h.state_mut().teach.parked = Some(Parked { call, at: Instant::now() });
        h.get_by_label("End the lesson").click();
        h.run_steps(4);
        assert!(!h.state().teach.is_open());
        assert!(h.query_by_label("End the lesson").is_none() && h.query_by_label("Video…").is_none());
        // Their tool, their panels and the canvas's room are back; the
        // design keeps what the lesson did, theirs to undo.
        assert_eq!(h.state().ws.tool, Tool::Pen);
        assert!(h.state().dock == dock && h.state().prefs.folds == folds);
        assert!(h.state().agent_showing());
        assert!((h.state().ws.canvas_rect.width() - wide).abs() < 1.0);
        assert_eq!(kind_of(&h, "sun"), satin);
        assert!(!h.state().teach.shared.lock().unwrap().hold);
        // The agent is told it's over, and not to go on.
        let r = rx.try_recv().unwrap();
        let said = match &r.content[0] {
            crate::mcp::Content::Text(t) => t.clone(),
            _ => panic!(),
        };
        assert!(!r.is_error && said.starts_with("The person ended the lesson") && said.contains("Don't call teach again"), "{said}");
        // Pressed while the teacher is at work, in the middle of a step:
        // over at once, the window theirs.
        teach(&mut h, sun_lesson());
        for _ in 0..600 {
            h.step();
            if matches!(h.state().teach.open.as_ref().map(|r| &r.state), Some(State::Acting(_))) {
                break;
            }
        }
        h.run_steps(4);
        assert!(h.state().teach.shared.lock().unwrap().hold);
        h.get_by_label("End the lesson").click();
        h.run_steps(4);
        assert!(!h.state().teach.is_open());
        assert!(!h.state().teach.shared.lock().unwrap().hold);
        assert_eq!(h.state().ws.tool, Tool::Pen);
        assert!(h.state().agent_showing());
        // A lesson they ended is not given more of while its agent is
        // still at work; once they ask for something, lessons are shown
        // again (no agent is at work here, so this one is).
        h.state_mut().teach.ended = true;
        teach(&mut h, sun_lesson());
        assert!(h.state().teach.is_open() && !h.state().teach.ended);
    }

    #[test]
    fn the_agent_hears_how_its_lesson_went() {
        use std::time::{Duration, Instant};
        let call = |args: &Value| {
            let (tx, rx) = std::sync::mpsc::channel();
            let call = crate::mcp::Call {
                name: "teach".into(),
                args: args.clone(),
                reply: tx,
                deadline: Instant::now() + Duration::from_secs(120),
                panel: false,
                remote: None,
            };
            (Parked { call, at: Instant::now() }, rx)
        };
        let text = |r: crate::mcp::ToolResult| match &r.content[0] {
            crate::mcp::Content::Text(t) => t.clone(),
            _ => panic!(),
        };
        // Played through.
        let mut h = harness();
        let lesson = json!({ "steps": [{ "say": "Take Select.", "do": [{ "tool": "Select" }] }] });
        teach(&mut h, lesson.clone());
        let (parked, rx) = call(&lesson);
        h.state_mut().teach.parked = Some(parked);
        h.run_steps(10);
        assert!(rx.try_recv().is_err(), "not before it's over");
        play(&mut h, 3000);
        let r = rx.try_recv().unwrap();
        assert!(!r.is_error && text(r).starts_with("Shown: its one step was carried out"));
        // A step that can't be shown: an error that says why.
        let bad = json!({ "steps": [{ "say": "Press it.", "do": [{ "click": "Flux Capacitor" }] }] });
        teach(&mut h, bad.clone());
        let (parked, rx) = call(&bad);
        h.state_mut().teach.parked = Some(parked);
        play(&mut h, 3000);
        let r = rx.try_recv().unwrap();
        assert!(r.is_error);
        assert!(text(r).contains("Step 1 couldn't be shown"));
        // The person takes it up themselves: said at once.
        let two = json!({ "steps": [
            { "say": "Take Select.", "do": [{ "tool": "Select" }] },
            { "say": "Take Hand.", "do": [{ "tool": "Hand" }] }
        ] });
        teach(&mut h, two.clone());
        let (parked, rx) = call(&two);
        h.state_mut().teach.parked = Some(parked);
        h.run_steps(5);
        h.state_mut().teach_play(false);
        let r = rx.try_recv().unwrap();
        assert!(!r.is_error && text(r).contains("a step at a time"));
        // Closed.
        teach(&mut h, two.clone());
        let (parked, rx) = call(&two);
        h.state_mut().teach.parked = Some(parked);
        h.run_steps(5);
        h.state_mut().teach_end();
        assert!(text(rx.try_recv().unwrap()).contains("closed the lesson"));
    }

    #[test]
    fn a_message_that_asks_to_be_taught_is_the_teachers() {
        for yes in [
            "teach me how to add a border",
            "Can you TEACH me this?",
            "please teach: satin",
            "can you show me how to design a realistic zombie",
            "Show me how you'd fix the trims",
            "walk me through adding a border",
            "a step-by-step for satin lettering please",
            "is there a tutorial for appliqué?",
            "play the lesson again",
            "I don't know how, teach me",
            "Teach me to add ‘Lesson’ to a badge",
            "Enséñame a hacer un borde",
            "Montre-moi comment dessiner",
            "Zeig mir wie ich das mache",
            "サテンの使い方を教えて",
            "教我如何做刺绣",
        ] {
            assert!(asks_to_be_taught(yes), "{yes}");
        }
        for no in [
            "make this line straight",
            "don't teach me, just do it",
            "I don't need you to teach me, do it",
            "Add the word ‘Lesson’ to the badge",
            "Write 'Teach me' around the edge",
            "Ne me montre pas comment dessiner",
            "the teacher's pointer is slow",
            "teaching mode",
            "show me the back of the design",
            "don't show me how, just make it satin",
            "how many stitches is this?",
            "Do it",
        ] {
            assert!(!asks_to_be_taught(no), "{no}");
        }
        // The teacher's brief names no tool it isn't given.
        for name in crate::tools::tool_specs().as_array().unwrap().iter().filter_map(|t| t["name"].as_str()) {
            if !crate::tools::teacher_tool(name) {
                assert!(
                    !TEACHER_BRIEF.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == name),
                    "the teacher isn't given {name}"
                );
            }
        }
        assert!(TEACHER_BRIEF.contains("teach") && TEACHER_BRIEF.contains("gui_guide"));
    }

    /// The lesson of the tests of a video: a tool, an object, a stitch type.
    fn sun_lesson() -> Value {
        json!({
            "title": "The sun as a satin",
            "steps": [
                { "say": "Take the Select tool and click the sun.", "do": [{ "tool": "Select" }, { "click": { "object": "sun" } }] },
                { "say": "Choose Satin in the Stitch panel.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" }, "tip": "Satin sews from side to side across the shape." }] }
            ]
        })
    }

    fn scratch_video(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zigzag-lesson-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_lesson_is_saved_as_a_video_played_from_its_start() {
        let mut h = harness();
        let satin = Some(zigzag::params::Kind::Satin);
        teach(&mut h, sun_lesson());
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), satin);
        h.state_mut().prefs.teach_speed = 2.0;
        let path = scratch_video("sun.gif");
        h.state_mut().teach_film(path.clone());
        // First a notice, with the design as it was before the lesson and
        // nothing taken yet; the window isn't the person's meanwhile.
        h.run_steps(3);
        assert!(matches!(h.state().teach.film.as_ref().unwrap().stage, Stage::Lead(_)));
        assert_ne!(kind_of(&h, "sun"), satin);
        assert!(h.query_by_label("Recording the lesson as a video").is_some());
        assert!(h.state().teach.shared.lock().unwrap().hold);
        // Then the lesson, without its bar (the step's words are drawn
        // over the video's frame instead).
        for _ in 0..400 {
            h.step();
            if matches!(h.state().teach.film.as_ref().map(|f| f.stage), Some(Stage::Rolling)) {
                break;
            }
        }
        h.run_steps(2);
        assert!(h.query_by_label("Recording the lesson as a video").is_none());
        assert!(h.query_by_label("Video…").is_none() && h.query_by_label("Split").is_none());
        // To its end and a little past it. Meanwhile the camera comes in
        // on the panel's control the teacher uses, and not on the design
        // by itself, always within the window; it's played a little
        // faster than a lesson is; and the camera is back out to the whole
        // window before the end.
        let screen = h.ctx.content_rect();
        let (mut closest, mut on_canvas, mut last, mut long) = (1.0f32, 1.0f32, 1.0f32, 0.0);
        for _ in 0..6000 {
            h.step();
            let Some(f) = &h.state().teach.film else { break };
            let part = f.cam.part(screen);
            assert!(screen.expand(0.01).contains_rect(part), "{part:?}");
            assert!((part.width() / part.height() - screen.width() / screen.height()).abs() < 1e-3);
            assert!(f.speed >= FILM_PACE && f.speed <= FILM_FASTEST);
            closest = closest.max(f.cam.z);
            // (The first step ends with a click on the design.)
            if h.state().teach.open.as_ref().unwrap().at == 0 {
                on_canvas = f.cam.z;
            }
            (last, long) = (f.cam.z, f.rec.length());
        }
        assert!(on_canvas < 1.1, "{on_canvas}");
        // (Most of the way in: at twice the speed, as here, the teacher
        // has left the control before an unhurried camera is all the way.)
        assert!(closest > 1.5 && closest <= 2.0, "{closest}");
        assert_eq!(last, 1.0);
        assert!(long > 2.0 && long < FILM_MOST, "{long}");
        assert!(h.state().teach.film.is_none());
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), satin);
        for _ in 0..500 {
            h.step();
            if h.state().teach.film_saving.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(h.state().ws.status.contains("sun.gif"), "{}", h.state().ws.status);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"GIF8");
        // The bar is itself again, at the speed the person had chosen.
        h.run_steps(2);
        assert!(h.query_by_label("Video…").is_some());
        assert_eq!(h.state().prefs.teach_speed, 2.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_lesson_taken_beside_their_own_design_can_be_saved_as_a_video_too() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        h.state_mut().prefs.teach_speed = 2.0;
        let satin = Some(zigzag::params::Kind::Satin);
        let full = h.state().ws.canvas_rect;
        teach(&mut h, sun_lesson());
        // (Stepped through to its end, as it's taken there.)
        for _ in 0..12 {
            play(&mut h, 3000);
            if h.state().teach.finished() {
                break;
            }
            h.run_steps(20);
            if let Some(next) = h.query_by_label("Next Step") {
                next.click();
            }
            h.run_steps(3);
        }
        assert!(h.state().teach.finished());
        // Their own design is theirs: not a satin, and in front.
        for _ in 0..600 {
            h.step();
            if !h.state().teach.copy_in_front() {
                break;
            }
        }
        assert!(h.state().teach.split.is_some() && !h.state().teach.copy_in_front());
        assert_ne!(kind_of(&h, "sun"), satin);
        // The Video button is there to press.
        h.run_steps(3);
        assert!(h.state().teach.seen().iter().any(|s| s.label == "Video…" && !s.disabled));
        let path = scratch_video("beside.gif");
        h.state_mut().teach_film(path.clone());
        // Filmed on the teacher's copy, over the whole canvas, played
        // through without their turns.
        let mut whole = false;
        for _ in 0..40000 {
            h.step();
            let s = h.state();
            if s.teach.film.is_none() {
                break;
            }
            assert!(s.teach.split.is_some() && !s.teach.beside());
            if matches!(s.teach.film.as_ref().map(|f| f.stage), Some(Stage::Rolling)) {
                assert!(s.teach.copy_in_front());
                whole |= (s.ws.canvas_rect.width() - full.width()).abs() < 2.0;
            }
        }
        assert!(whole);
        assert_eq!(h.state().teach.failure(), None);
        for _ in 0..3000 {
            h.step();
            if h.state().teach.film_saving.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(path.exists(), "{}", h.state().ws.status);
        // And then it's the split again: their design in front, as they
        // left it; the lesson done, its pointer gone.
        for _ in 0..600 {
            h.step();
            if !h.state().teach.copy_in_front() {
                break;
            }
        }
        let s = h.state();
        assert!(s.teach.beside() && !s.teach.copy_in_front() && s.teach.finished());
        assert_ne!(kind_of(&h, "sun"), satin);
        assert!(!s.teach.open.as_ref().unwrap().pointer_shows());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_video_is_paced_to_fit_a_minute() {
        let step = |say: &str, acts: usize| Step {
            given: Value::Null,
            say: say.into(),
            acts: (0..acts).map(|_| Act { what: What::Tool(Tool::Select), tip: None, file: None }).collect(),
        };
        // A short lesson is played a little faster than it's taught.
        let short: Vec<Step> = (0..4).map(|_| step("Click the sun.", 2)).collect();
        assert_eq!(film_pace(&short, &[], 0, 0.0), FILM_PACE);
        // A long one as much faster as fits it in the minute, by how long
        // its steps took when they were shown; and no faster than can be
        // followed.
        let long: Vec<Step> = (0..12).map(|_| step("Click the sun.", 3)).collect();
        let took = vec![9.3; 12];
        let pace = film_pace(&long, &took, 0, 0.0);
        assert!(pace > 2.0 && pace < 2.2, "{pace}");
        assert!(12.0 * 10.0 / pace + FILM_TAIL < FILM_MOST);
        // (Part way through and behind, the rest goes faster still.)
        assert!(film_pace(&long, &took, 6, 40.0) > pace);
        assert_eq!(film_pace(&long, &vec![60.0; 12], 0, 0.0), FILM_FASTEST);
        // A step that was never shown is guessed at by what's in it.
        assert!(step_guess(&step("Click the sun.", 3)) > step_guess(&step("Click the sun.", 1)));
    }

    /// A video opens on a card that says what it's about to show: the
    /// words the agent gave for it, or the lesson's title.
    #[test]
    fn a_video_opens_on_what_its_about_to_show() {
        let steps = json!([{ "say": "The Hand.", "do": [{ "tool": "Hand" }] }]);
        let l = Lesson::parse(&json!({ "title": "A Santa", "video_title": " Learn how to make a Santa ornament ", "steps": steps })).unwrap();
        assert_eq!(card_words(&l).as_deref(), Some("Learn how to make a Santa ornament"));
        let l = Lesson::parse(&json!({ "title": "A Santa", "steps": steps })).unwrap();
        assert_eq!(card_words(&l).as_deref(), Some("A Santa"));
        let l = Lesson::parse(&json!({ "steps": steps })).unwrap();
        assert_eq!(card_words(&l), None);
        // Up long enough to read, and never long.
        assert!(card_stays("Satin") >= 0.9 && card_stays(&"word ".repeat(30)) <= 1.5);
        assert!(card_stays("Learn how to make a Santa ornament") > card_stays("A Santa"));
        // In the video: the card first, the lesson's first step after it.
        let mut h = harness();
        teach(&mut h, json!({ "title": "The Hand", "video_title": "Learn how to move around", "steps": steps }));
        play(&mut h, 3000);
        let dir = std::env::temp_dir().join(format!("zigzag-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        h.state_mut().teach_film_here(dir.join("lesson.gif"));
        let mut seen = Vec::new();
        for _ in 0..3000 {
            h.step();
            let s = h.state();
            let Some(f) = &s.teach.film else { break };
            let stage = match f.stage {
                Stage::Lead(_) => 'l',
                Stage::Title(_) => 't',
                Stage::Rolling => 'r',
                Stage::Tail(_) => 'e',
            };
            if seen.last() != Some(&stage) {
                seen.push(stage);
            }
            if stage == 't' {
                assert_eq!(f.card.as_ref().map(|c| c.0.as_str()), Some("Learn how to move around"));
                assert!(matches!(s.teach.open.as_ref().unwrap().state, State::Idle), "the lesson waits under the card");
            }
        }
        assert_eq!(seen, vec!['l', 't', 'r', 'e']);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A step whose every action was left out as already so is left out
    /// of the lesson's video.
    #[test]
    fn a_step_with_nothing_to_do_is_left_out_of_the_video() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Nothing is selected.", "do": [{ "menu": "Edit > Deselect All" }] },
                { "say": "Click the sun.", "do": [{ "tool": "Select" }, { "click": { "object": "sun" } }] },
                { "say": "Let go of it.", "do": [{ "menu": "Edit > Deselect All" }] },
                { "say": "A word and no more." }
            ] }),
        );
        play(&mut h, 6000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let run = s.teach.open.as_ref().unwrap();
        assert_eq!(run.nothing, vec![true, false, false, false]);
        // (Nor the one that's words alone: a video is of things done.)
        assert_eq!(run.worth_filming(), vec![1, 2]);
    }

    /// A step that says which earlier step it puts right is left out of
    /// the video, and that step is done as the fix says it should have
    /// been; the lesson as shown is there to fall back on.
    #[test]
    fn a_video_shows_a_mistake_put_right_as_done_right_the_first_time() {
        let wrong = json!([{ "tool": "Rectangle" }, { "drag": { "from": { "mm": [-30, 24] }, "to": { "mm": [-18, 32] } } }]);
        let right = json!([{ "tool": "Rectangle" }, { "drag": { "from": { "mm": [-20, 24] }, "to": { "mm": [-8, 32] } } }]);
        let lesson = json!({ "steps": [
            { "say": "A box under the sun.", "do": wrong },
            { "say": "The Hand.", "do": [{ "tool": "Hand" }] },
            { "say": "The box belongs further right: drag it there.", "do": [{ "tool": "Select" }, { "drag": { "from": { "mm": [-24, 28] }, "to": { "mm": [-14, 28] } } }],
              "fixes": { "step": 1, "do": right } }
        ] });
        let mut h = harness();
        teach(&mut h, lesson);
        let run = h.state().teach.open.as_ref().unwrap();
        let (steps, took, fixed) = run.film_steps(false);
        assert!(fixed && steps.len() == 2 && took.len() == 2);
        assert_eq!(steps[0], json!({ "say": "A box under the sun.", "do": right }));
        assert_eq!(steps[1]["say"], "The Hand.");
        let (steps, _, fixed) = run.film_steps(true);
        assert!(!fixed && steps.len() == 3 && steps[0]["do"] == wrong && steps[2].get("fixes").is_none());
        h.state_mut().teach_end();
        // A fix of a step that isn't before it changes nothing; one
        // that's malformed is said to the agent.
        let odd = json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }], "fixes": { "step": 4, "do": [{ "tool": "Select" }] } }] });
        teach(&mut h, odd);
        assert_eq!(h.state().teach.open.as_ref().unwrap().film_steps(false).2, false);
        let bad = json!({ "steps": [{ "say": "The Hand.", "do": [{ "tool": "Hand" }], "fixes": { "step": 1 } }] });
        assert!(Lesson::parse(&bad).unwrap_err().contains("`fixes` is"));
    }

    /// A drag whose ends are under the lesson's bar wherever the bar
    /// goes (one at the canvas's top, one at its foot) is still shown:
    /// the view is drawn out until both are clear.
    #[test]
    fn a_drag_from_under_the_bar_to_the_canvass_foot_is_shown() {
        let mut h = harness();
        let (canvas, view) = (h.state().ws.canvas_rect, h.state().ws.view);
        let top = view.to_design(canvas, Pos2::new(canvas.center().x - 60.0, canvas.top() + 30.0)) * 0.1;
        let foot = view.to_design(canvas, Pos2::new(canvas.center().x + 60.0, canvas.bottom() - 30.0)) * 0.1;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "A tall box.", "do": [
                { "tool": "Rectangle" },
                { "drag": { "from": { "mm": [top.x, top.y] }, "to": { "mm": [foot.x, foot.y] } } }
            ] }] }),
        );
        play(&mut h, 8000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), n + 1);
        let b = shape_bounds(s.ed.doc.shapes.last().unwrap());
        assert!((b.min.y / 10.0 - top.y).abs() < 0.5 && (b.max.y / 10.0 - foot.y).abs() < 0.5, "{b:?}");
    }

    /// A spot under the lesson's bar: the canvas is slid down from under
    /// it, and the bar stays at the top where it was.
    #[test]
    fn a_spot_under_the_bar_is_slid_out_from_under_it_and_the_bar_stays() {
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "Wait.", "do": [{ "tool": "Hand" }] }] }));
        play(&mut h, 3000);
        let bar = h.state().teach.open.as_ref().unwrap().bar;
        h.state_mut().teach_end();
        h.run_steps(3);
        let (canvas, view) = (h.state().ws.canvas_rect, h.state().ws.view);
        let under = view.to_design(canvas, Pos2::new(bar.center().x, bar.center().y)) * 0.1;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "A box from under the bar.", "do": [
                { "tool": "Rectangle" },
                { "drag": { "from": { "mm": [under.x, under.y] }, "to": { "mm": [under.x + 8.0, under.y + 8.0] } } }
            ] }] }),
        );
        let mut tops = Vec::new();
        for _ in 0..8000 {
            h.step();
            let t = &h.state().teach;
            if let Some(r) = &t.open
                && r.bar.is_positive()
            {
                tops.push(r.bar.top());
            }
            if t.finished() || t.failure().is_some() {
                break;
            }
        }
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), n + 1);
        let b = shape_bounds(s.ed.doc.shapes.last().unwrap());
        assert!((b.min.y / 10.0 - under.y).abs() < 0.5 && (b.min.x / 10.0 - under.x).abs() < 0.5, "{b:?} {under:?}");
        assert!(tops.iter().all(|t| (t - tops[0]).abs() < 0.5), "the bar never moved: {tops:?}");
        h.state_mut().teach_end();
    }

    /// A video's words are on a band at the top of its frame, wherever
    /// the work is: what's being done, and the pointer, are kept under
    /// it, and the app itself is laid out under it while the video's made.
    #[test]
    fn a_videos_words_are_on_a_band_at_the_top_that_the_work_is_kept_under() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        for shape in Shape::ALL {
            let mut cam = Camera::new(shape);
            cam.band = 0.2;
            let rest = screen.center();
            let mut t = 0.0;
            for (y, near) in [(450.0, 1.0), (800.0, 2.0), (300.0, 2.0), (880.0, 2.0), (520.0, 1.0), (240.0, 2.0)] {
                let b = Rect::from_center_size(Pos2::new(700.0, y), Vec2::splat(28.0));
                for _ in 0..90 {
                    t += 1.0 / 60.0;
                    cam.step(screen, rest, b.center(), Some((b, near)), false, &[], t);
                }
                let part = cam.part(screen);
                let band = part.top() + cam.band * part.height();
                assert!(part.contains_rect(b) && b.top() >= band, "{shape:?} {y}: {b:?} under the band of {part:?}");
            }
        }
        // The app is laid out under the band while a video is made.
        let mut h = harness();
        teach(&mut h, sun_lesson());
        play(&mut h, 3000);
        let before = h.state().ws.canvas_rect;
        h.state_mut().teach_film(scratch_video("sun-band.gif"));
        h.run_steps(3);
        let s = h.state();
        let tall = s.teach.film_band(h.ctx.content_rect()).expect("a band");
        assert!(tall > 40.0 && (s.ws.canvas_rect.top() - before.top() - tall).abs() < 1.0, "{tall} {:?} {before:?}", s.ws.canvas_rect);
    }

    /// Drawn in close on the top of the design, a point of the Pen's
    /// under the Pen's own options (or just out of view): the canvas
    /// makes way, whichever it was.
    #[test]
    fn a_pens_point_at_the_top_of_a_close_view_is_reached() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        let steps: Value = serde_json::from_str(r##"[{"say": "Part 1.", "do": [{"tool": "Rectangle"}, {"drag": {"from": {"mm": [-4, 20]}, "to": {"mm": [4, 33]}}}, {"click": "Thread Color"}, {"click": "Dark Brown (058)"}, {"key": "Escape"}]}, {"say": "Part 2.", "do": [{"menu": "Edit \u203a Deselect All"}, {"tip": "Click the first point again to close a filled shape.", "tool": "Pen"}, {"click": {"mm": [0, -9]}}, {"click": {"mm": [24, 22]}}, {"click": {"mm": [-24, 22]}}, {"click": {"mm": [0, -9]}}, {"click": "Thread Color"}, {"click": "Deep Green (808)"}, {"key": "Escape"}]}, {"say": "Part 3.", "do": [{"menu": "Edit \u203a Deselect All"}, {"tool": "Pen"}, {"click": {"mm": [0, -22]}}, {"click": {"mm": [18, 7]}}, {"click": {"mm": [-18, 7]}}, {"click": {"mm": [0, -22]}}]}, {"say": "Part 4.", "do": [{"menu": "Edit \u203a Deselect All"}, {"tool": "Pen"}, {"click": {"mm": [0, -33]}}, {"click": {"mm": [12, -7]}}, {"click": {"mm": [-12, -7]}}, {"click": {"mm": [0, -33]}}]}, {"say": "Part 5.", "do": [{"menu": "Edit \u203a Deselect All"}, {"zoom": {"across_mm": 28, "mm": [0, -34]}}, {"tool": "Pen"}, {"click": {"mm": [0, -41]}}, {"click": {"mm": [1.5, -36.1]}}, {"click": {"mm": [6.7, -36.1]}}, {"click": {"mm": [2.5, -33]}}, {"click": {"mm": [4.1, -28.1]}}, {"click": {"mm": [0, -31.1]}}, {"click": {"mm": [-4.1, -28.1]}}, {"click": {"mm": [-2.5, -33]}}, {"click": {"mm": [-6.7, -36.1]}}, {"click": {"mm": [-1.5, -36.1]}}, {"click": {"mm": [0, -41]}}]}]"##).unwrap();
        teach(&mut h, json!({ "steps": steps }));
        play(&mut h, 60000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), n + 5);
        let b = shape_bounds(s.ed.doc.shapes.last().unwrap());
        assert!((b.min.y / 10.0 + 41.0).abs() < 0.3 && (b.max.x / 10.0 - 6.7).abs() < 0.3, "{b:?}");
    }

    /// The task bar under the selection is out of the way while the
    /// teacher has the canvas, and back as it was afterwards: its
    /// setting isn't changed.
    #[test]
    fn the_task_bar_is_put_away_for_a_lesson_and_back_after_it() {
        let mut h = harness();
        let sun = h.state().ed.names.iter().position(|x| x == "sun").unwrap();
        h.state_mut().ws.tool = Tool::Select;
        h.state_mut().set_selection(&[sun]);
        h.run_steps(3);
        assert!(h.state().dock.task_bar && h.state().task_bar_shown());
        // Teaching mode on in the Agent panel.
        h.state_mut().prefs.teaching = true;
        assert!(!h.state().task_bar_shown());
        h.state_mut().prefs.teaching = false;
        assert!(h.state().task_bar_shown());
        // A lesson open, to its end and until it's closed.
        teach(&mut h, json!({ "steps": [{ "say": "Its stitches.", "do": [{ "panel": "Stitch" }, { "click": "Satin" }] }] }));
        h.run_steps(3);
        assert!(!h.state().task_bar_shown());
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert!(h.state().teach.finished() && !h.state().task_bar_shown());
        h.state_mut().teach_end();
        h.run_steps(3);
        h.state_mut().ws.tool = Tool::Select;
        h.state_mut().set_selection(&[sun]);
        assert!(h.state().dock.task_bar && h.state().task_bar_shown(), "as it was");
        // Turned off by the person, it stays off.
        h.state_mut().dock.task_bar = false;
        assert!(!h.state().task_bar_shown());
    }

    #[test]
    fn a_windows_caption_band_fits_its_words_in_the_actual_window() {
        let h = harness();
        let short = vec!["Select the sun.".to_string()];
        let long = vec![
            "Select the sun and change its stitching to satin before moving it beneath the lettering near the top of the design.".to_string(),
        ];
        let small = Shape::Window.band(&h.ctx, &short);
        let tall = Shape::Window.band(&h.ctx, &long);
        assert!(small > 0.04 && small < 0.2, "a short caption leaves most of the window for the app: {small}");
        assert!(tall > small, "more lines need a taller band: {small} {tall}");
        for (says, band) in [(&short, small), (&long, tall)] {
            let screen = h.ctx.content_rect();
            let words = film_words(&h.ctx, Shape::Window, screen.width(), &says[0]);
            assert!(words.rect.height() + 2.0 * BAND_PAD <= band * screen.height() + 1.0);
        }
    }

    #[test]
    fn teaching_keeps_the_task_bar_on_the_persons_side_of_split() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        play(&mut h, 3000);
        assert_eq!(h.state().teach.failure(), None);
        h.state_mut().teach_split(true);
        h.state_mut().prefs.teaching = true;
        let sun = h.state().ed.names.iter().position(|x| x == "sun").unwrap();
        h.state_mut().ws.tool = Tool::Select;
        h.state_mut().set_selection(&[sun]);
        assert!(h.state().teach.beside() && !h.state().teach.copy_in_front());
        assert!(h.state().task_bar_shown(), "the person's own side keeps its task bar with teaching mode on");
        h.state_mut().teach_side(true);
        h.state_mut().ws.tool = Tool::Select;
        h.state_mut().set_selection(&[sun]);
        assert!(!h.state().task_bar_shown(), "the teacher's copy keeps the work clear");
        h.state_mut().teach_side(false);
        assert!(h.state().task_bar_shown(), "back on the person's side");
        h.state_mut().dock.task_bar = false;
        assert!(!h.state().task_bar_shown(), "the person's setting still applies");
        h.state_mut().teach_end();
    }

    /// A lesson as the Agent panel's agent gives it: with its card.
    fn carded_lesson(h: &mut Harness<'_, Studio>) -> String {
        h.state_mut().agent.log.push(crate::agent::Entry::You("show me how to make the sun satin".into()));
        teach(
            h,
            json!({
                "title": "The sun as a satin",
                "steps": [
                    { "say": "Click the sun.", "do": [{ "tool": "Select" }, { "click": { "object": "sun" } }] },
                    { "say": "Choose Satin.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" } }] }
                ]
            }),
        );
        h.state_mut().teach.open.as_mut().unwrap().from_panel = true;
        h.run_steps(2);
        play(h, 3000);
        assert!(h.state().teach.finished());
        let cards: Vec<(String, String)> = h
            .state()
            .agent
            .log
            .iter()
            .filter_map(|e| match e {
                crate::agent::Entry::Lesson { id, title, prompt } => {
                    assert_eq!(prompt, "show me how to make the sun satin");
                    Some((id.clone(), title.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(cards.len(), 1, "one card, however many frames");
        assert_eq!(cards[0].1, "The sun as a satin");
        cards[0].0.clone()
    }

    /// A lesson's card opens it again: at its end where the design is as it
    /// left it, from its start where the design is back where it began.
    #[test]
    fn a_lessons_card_opens_it_again_on_the_design_where_it_can() {
        let mut h = harness();
        let first = h.state().ed.doc.clone();
        let id = carded_lesson(&mut h);
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        h.state_mut().teach_end();
        h.run_steps(2);
        assert!(!h.state().teach.is_open());
        assert_eq!(h.state_mut().teach.kept_steps(&id), Some(2));
        // As the lesson left it: open at its end, ready to play again.
        assert!(h.state_mut().teach_reopen(&id, true));
        h.run_steps(2);
        assert!(h.state().teach.finished() && h.state().teach.split.is_none());
        assert_eq!(h.state().teach.open_card(), Some(id.as_str()));
        assert_eq!(h.state().teach.progress(), Some((2, 2)));
        h.state_mut().teach_replay();
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        h.state_mut().teach_end();
        // Back where it began: played from its first step, on the design.
        h.state_mut().set_document(first);
        h.run_steps(2);
        assert_ne!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        assert!(h.state_mut().teach_reopen(&id, true));
        assert!(h.state().teach.split.is_none());
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        h.state_mut().teach_end();
        // Still one card: an opened lesson is the same lesson.
        assert_eq!(h.state().agent.log.iter().filter(|e| matches!(e, crate::agent::Entry::Lesson { .. })).count(), 1);
    }

    /// Asked for more of a lesson that's been shown ("change the bird to
    /// orange"), the teacher changes it with `from` and `more`, then gives
    /// the steps that follow without `from`: they're more of the same
    /// lesson, kept with its card, not a new lesson with a card of its own.
    #[test]
    fn steps_after_a_change_with_more_join_the_same_lesson_and_card() {
        let mut h = harness();
        let id = carded_lesson(&mut h);
        // Their message, about the lesson (each message asks anew).
        h.state_mut().agent.log.push(crate::agent::Entry::You("now make it a running stitch".into()));
        h.state_mut().teach.asked_anew = true;
        // (No agent's turn goes on in a test: its `more` is kept as it is
        // while the teacher is still at work.)
        h.state_mut().teach.open.as_mut().unwrap().from_panel = false;
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "from": 3, "more": true, "steps": [{ "say": "Choose Run.", "do": [{ "click": { "label": "Run", "panel": "Stitch" } }] }] }),
        );
        assert!(!r.is_error, "{:?}", r.content);
        // (The steps that follow come straight after, as they do while
        // the teacher's turn goes on.)
        h.run_steps(2);
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "steps": [{ "say": "And back to Satin.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" } }] }] }),
        );
        assert!(!r.is_error, "{:?}", r.content);
        play(&mut h, 3000);
        assert_eq!(h.state().teach.open_card(), Some(id.as_str()), "the same lesson");
        assert_eq!(h.state().teach.progress().map(|p| p.1), Some(4), "all its steps");
        let cards = h.state().agent.log.iter().filter(|e| matches!(e, crate::agent::Entry::Lesson { .. })).count();
        assert_eq!(cards, 1, "no second card");
        h.state_mut().teach_end();
        assert_eq!(h.state_mut().teach.kept_steps(&id), Some(4), "kept with them");
    }

    /// A lesson whose tab is closed from behind, another in front, is kept
    /// with where it ended on its own design, not the one in front: its
    /// card doesn't open it as done on that one.
    #[test]
    fn a_lesson_closed_from_behind_is_kept_with_its_own_designs_end() {
        let mut h = harness();
        let id = carded_lesson(&mut h);
        let lessons = h.state().active_tab();
        h.state_mut().make_room_for_document();
        h.state_mut().set_document(zigzag::document::Document::empty());
        h.run_steps(2);
        let other = h.state().active_tab();
        assert_ne!(other, lessons);
        h.state_mut().discard_tab(lessons);
        h.run_steps(2);
        assert!(!h.state().teach.is_open());
        assert!(!h.state().teach.away(), "none away with none open");
        assert!(h.state_mut().teach_reopen(&id, false));
        h.run_steps(2);
        assert!(!h.state().teach.finished(), "not opened as done on another design");
        assert_eq!(h.state().teach.progress().map(|p| p.0), Some(1), "from its start");
        h.state_mut().teach_end();
    }

    /// Where the design has changed since, the lesson is opened in a tab
    /// of its own, on where it began, not split; their design, in its own
    /// tab, is left as it is.
    #[test]
    fn a_lesson_opened_again_on_a_changed_design_gets_a_tab_of_its_own() {
        let mut h = harness();
        let id = carded_lesson(&mut h);
        h.state_mut().teach_end();
        // Their own work since.
        let gone = h.state().ed.doc.shapes.len() - 1;
        h.state_mut().set_selection(&[gone]);
        h.state_mut().run_action(Action::Delete);
        h.run_steps(2);
        let theirs = lesson_key(&h.state().ed.doc);
        let (tabs, mine) = (h.state().tab_count(), h.state().active_tab());
        assert!(h.state_mut().teach_reopen(&id, true));
        h.run_steps(2);
        assert!(h.state().teach.split.is_none(), "not split");
        assert_eq!(h.state().tab_count(), tabs + 1);
        assert_ne!(h.state().active_tab(), mine);
        play(&mut h, 3000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        h.state_mut().teach_end();
        h.run_steps(2);
        h.state_mut().switch_tab(mine);
        h.run_steps(2);
        assert_eq!(lesson_key(&h.state().ed.doc), theirs, "theirs as they left it");
    }

    /// Kept from the moment its card is in the chat: a lesson the app was
    /// quit in the middle of still opens from its card after.
    #[test]
    fn a_lesson_quit_in_the_middle_of_still_opens_from_its_card() {
        let dir = std::env::temp_dir().join(format!("zigzag-kept-midway-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = harness();
        h.state_mut().teach.kept_at = Some(dir.clone());
        h.state_mut().agent.log.push(crate::agent::Entry::You("show me the sun as satin".into()));
        teach(
            &mut h,
            json!({ "title": "Midway", "steps": [
                { "say": "Look at the Stitch panel for a good while.", "do": [{ "point": { "label": "Stitch panel" }, "tip": "A long note to read, so that the step lasts: the settings of what's selected are here." }] },
                { "say": "Choose Satin.", "do": [{ "click": { "label": "Satin", "panel": "Stitch" } }] }
            ] }),
        );
        h.state_mut().teach.open.as_mut().unwrap().from_panel = true;
        h.run_steps(3);
        assert!(h.state().teach.acting(), "in the middle of it");
        let id = h.state().teach.open.as_ref().unwrap().card.clone().expect("its card");
        let file = dir.join(&id).join("lesson.json");
        for _ in 0..300 {
            if file.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(file.exists(), "kept as its card was made");
        // The app gone (no End, no end of the lesson): a new one opens it.
        drop(h);
        let mut h = harness();
        h.state_mut().teach.kept_at = Some(dir.clone());
        assert_eq!(h.state_mut().teach.kept_steps(&id), Some(2));
        assert!(h.state_mut().teach_reopen(&id, true));
        h.state_mut().teach_end();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Kept on disk: a card still opens its lesson after a restart.
    #[test]
    fn a_kept_lesson_is_read_back_from_disk() {
        let dir = std::env::temp_dir().join(format!("zigzag-kept-lessons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = harness();
        h.state_mut().teach.kept_at = Some(dir.clone());
        let id = carded_lesson(&mut h);
        h.state_mut().teach_end();
        let file = dir.join(&id).join("lesson.json");
        for _ in 0..200 {
            if file.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(file.exists());
        // And a picture of what it made, for its card.
        let picture = dir.join(&id).join("picture.png");
        for _ in 0..500 {
            if picture.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(picture.exists());
        // As after a restart: nothing of it in memory.
        h.state_mut().teach.kept.clear();
        h.state_mut().teach.kept_seen.clear();
        h.state_mut().teach.pictures.lock().unwrap().clear();
        h.state_mut().teach.picture_tex.clear();
        assert_eq!(h.state_mut().teach.kept_steps(&id), Some(2));
        let ctx = h.ctx.clone();
        assert!(h.state_mut().teach.kept_picture(&ctx, &id).is_some());
        assert_eq!(h.state_mut().teach.kept_steps("not-a-lesson"), None);
        assert!(h.state_mut().teach_reopen(&id, true));
        assert_eq!(h.state().teach.progress().map(|p| p.1), Some(2));
        play(&mut h, 3000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        h.state_mut().teach_end();
        assert!(!h.state_mut().teach_reopen("not-a-lesson", true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lessons_card_is_kept_with_its_chat() {
        let e = crate::agent::Entry::Lesson { id: "abc".into(), title: "The sun".into(), prompt: "show me the sun".into() };
        assert_eq!(crate::history::entry_from(&crate::history::entry_json(&e)), Some(e));
    }

    /// `teach` with `from`: the open lesson changed from one of its steps,
    /// the design back to how it was before it, the same lesson still.
    #[test]
    fn a_lesson_is_changed_from_one_of_its_steps() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        play(&mut h, 4000);
        assert!(h.state().teach.finished());
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        // Step 2 another way: Run in place of Satin.
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "from": 2, "steps": [
                { "say": "Choose Run instead.", "do": [{ "click": { "label": "Run", "panel": "Stitch" } }] },
                { "say": "And look at it.", "do": [{ "panel": "Stitch" }] }
            ] }),
        );
        assert!(!r.is_error, "{:?}", r.content);
        {
            let run = h.state().teach.open.as_ref().unwrap();
            assert_eq!(run.lesson.steps.len(), 3);
            assert_eq!(run.lesson.title, "The sun as a satin");
            assert_eq!(run.at, 1);
        }
        // Back to before step 2: not satin.
        assert_ne!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Satin));
        play(&mut h, 4000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        assert_eq!(kind_of(&h, "sun"), Some(zigzag::params::Kind::Run));
        // Out of range, or with no lesson open: said so.
        let r = h.state_mut().run_tool("teach", &json!({ "from": 9, "steps": [{ "say": "x", "do": [{ "panel": "Stitch" }] }] }));
        assert!(r.is_error);
        h.state_mut().teach_end();
        let r = h.state_mut().run_tool("teach", &json!({ "from": 1, "steps": [{ "say": "x", "do": [{ "panel": "Stitch" }] }] }));
        assert!(r.is_error);
    }

    /// The teacher's answer is at the bar's foot, over the field to write
    /// in, with what was asked: the step's sentence stays at its top.
    #[test]
    fn the_teachers_answer_is_over_the_field_and_the_step_stays_on_top() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        h.run_steps(2);
        h.state_mut().teach_play(false);
        play(&mut h, 600);
        h.state_mut().teach.ask.open = true;
        h.state_mut().teach.ask.reply = Some(("why satin?".into(), "Satin's long stitches catch the light.".into()));
        h.run_steps(3);
        let step = h.get_by_label("Take the Select tool and click the sun.").rect();
        let answer = h.get_by_label("Satin's long stitches catch the light.").rect();
        let next = h.get_by_label("Next Step").rect();
        let field = h.get_by_label("Send").rect();
        assert!(step.bottom() < next.top() && next.bottom() < answer.top(), "the step on top, the answer under the controls");
        assert!(answer.bottom() < field.top(), "then the field");
        // (The answer alone: what it answers is under the pointer.)
        assert!(h.query_by_label("“why satin?”").is_none());
        // Answers before it are paged back to, at the right.
        assert!(h.query_by_label("Previous Answer").is_none(), "one answer: nothing to page");
        h.state_mut().teach.ask.history = vec![
            ("what's a fill?".into(), "A fill covers an area in rows.".into()),
            ("why satin?".into(), "Satin's long stitches catch the light.".into()),
        ];
        h.run_steps(2);
        let back = h.get_by_label("Previous Answer");
        assert!(back.rect().left() > answer.right());
        back.click();
        h.run_steps(2);
        assert!(h.query_by_label("A fill covers an area in rows.").is_some());
        assert!(h.query_by_label("Satin's long stitches catch the light.").is_none());
        h.get_by_label("Next Answer").click();
        h.run_steps(2);
        assert!(h.query_by_label("Satin's long stitches catch the light.").is_some());
        h.state_mut().teach_end();
    }

    /// Collapsed, the bar is in the canvas's corner with the step and its
    /// words and End; expanded again, it's as it was.
    #[test]
    fn the_bar_collapses_into_the_corner_and_back() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        h.run_steps(2);
        h.state_mut().teach_play(false);
        play(&mut h, 600);
        let wide = h.state().teach.open.as_ref().unwrap().bar;
        h.get_by_label("Collapse the Lesson Bar").click();
        h.run_steps(30);
        let s = h.state();
        let small = s.teach.open.as_ref().unwrap().bar;
        assert!(s.teach.collapsed);
        assert!(small.width() < wide.width() && (small.left() - (s.ws.canvas_rect.left() + 10.0)).abs() < 1.5, "{small:?} {wide:?}");
        assert!(h.query_by_label("Take the Select tool and click the sun.").is_some());
        assert!(h.query_by_label("End the lesson").is_some() && h.query_by_label("Next Step").is_none());
        h.get_by_label("Expand the Lesson Bar").click();
        h.run_steps(3);
        assert!(!h.state().teach.collapsed);
        assert!(h.query_by_label("Next Step").is_some());
        h.state_mut().teach_end();
    }

    /// The collapsed bar's End ends the lesson, as the open bar's does.
    #[test]
    fn the_collapsed_bar_can_end_the_lesson() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        h.run_steps(2);
        h.state_mut().teach_play(false);
        h.get_by_label("Collapse the Lesson Bar").click();
        h.run_steps(30);
        assert!(h.state().teach.collapsed);
        h.get_by_label("End the lesson").click();
        h.run_steps(5);
        assert!(h.state().teach.open.is_none(), "the lesson ended");
    }

    /// The tool strip's agent button, in a lesson: the bar's field to the
    /// teacher (the bar expanded, the lesson paused), not the panel.
    #[test]
    fn the_agent_button_opens_the_lesson_bars_field() {
        let mut h = harness();
        let panel = h.state().agent_showing();
        teach(&mut h, sun_lesson());
        h.run_steps(3);
        h.state_mut().teach.collapsed = true;
        h.state_mut().toggle_agent();
        h.run_steps(3);
        let s = h.state();
        assert!(s.teach.ask.open && !s.teach.collapsed, "the bar's field, the bar expanded");
        assert!(!s.teach.open.as_ref().unwrap().playing, "the lesson paused");
        assert_eq!(s.agent_showing(), panel, "the panel as it was");
        h.state_mut().toggle_agent();
        h.run_steps(2);
        assert!(!h.state().teach.ask.open, "and put away again");
        h.state_mut().teach_end();
    }

    /// The bar's field is written in while the teacher has the window:
    /// opened in the middle of a step, the lesson stops there and the
    /// typing goes to the field; Escape puts the field away, and the lesson
    /// stays open.
    #[test]
    fn the_teacher_can_be_written_to_in_the_middle_of_a_step() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Look at the Stitch panel for a good while.", "do": [{ "point": { "label": "Stitch panel" }, "tip": "A long note to read, so that the step lasts: the settings of what's selected are here." }] },
                { "say": "And again.", "do": [{ "point": { "label": "Stitch panel" } }] }
            ] }),
        );
        h.run_steps(20);
        assert!(h.state().teach.acting());
        h.get_by_label("Ask the Teacher").click();
        h.run_steps(3);
        assert!(h.state().teach.ask.open && h.state().teach.acting());
        h.event(egui::Event::Text("why this panel".into()));
        h.run_steps(2);
        assert_eq!(h.state().teach.ask.text, "why this panel");
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(!h.state().teach.ask.open, "the field put away");
        assert!(h.state().teach.is_open(), "the lesson still open");
        h.state_mut().teach_end();
    }

    /// The bar's field open, the keyboard gone from it (a question sent,
    /// a button pressed): the person's keys are held off again, and none
    /// reaches the tools the teacher is working with.
    #[test]
    fn keys_are_held_off_while_the_teacher_works_once_the_field_has_lost_the_keyboard() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Look at the Stitch panel for a good while.", "do": [{ "point": { "label": "Stitch panel" }, "tip": "A long note to read, so that the step lasts: the settings of what's selected are here." }] },
                { "say": "And again.", "do": [{ "point": { "label": "Stitch panel" } }] }
            ] }),
        );
        h.run_steps(20);
        h.get_by_label("Ask the Teacher").click();
        h.run_steps(3);
        assert!(h.state().teach.ask.open && h.state().teach.acting());
        // The keyboard taken from the field, the field still open.
        let id = h.state().teach.ask.field.expect("the field drawn");
        h.ctx.memory_mut(|m| m.surrender_focus(id));
        h.run_steps(2);
        assert!(h.state().teach.ask.open);
        let tool = h.state().ws.tool;
        h.event(egui::Event::Text("p".into()));
        h.key_press(egui::Key::P);
        h.run_steps(2);
        assert_eq!(h.state().ws.tool, tool, "the person's key held off");
        assert!(h.state().teach.ask.text.is_empty(), "nor typed anywhere");
        // Escape puts the field away; the lesson stays.
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(!h.state().teach.ask.open);
        assert!(h.state().teach.is_open());
        h.state_mut().teach_end();
    }

    /// A question from the bar while the stitches are being planned goes
    /// when they're in, in place of nothing: the panel's own unsent words
    /// wait beside it, and are back in its box after.
    #[test]
    fn a_question_from_the_bar_waits_for_the_stitches_without_the_panels_draft() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        h.run_steps(2);
        h.state_mut().teach_play(false);
        let s = h.state_mut();
        s.agent.prompt = "half a thought".into();
        s.ed.planner.pending = true;
        s.teach.ask.open = true;
        s.teach.ask.text = "why satin?".into();
        let ctx = h.ctx.clone();
        let s = h.state_mut();
        s.teach_ask_send(&ctx);
        assert!(s.agent.held.is_some(), "held for the stitches");
        assert_eq!(s.agent.prompt, "why satin?", "the question is what goes");
        assert_eq!(s.agent.set_aside.as_deref(), Some("half a thought"));
        assert!(s.teach.ask.text.is_empty());
        assert!(s.teach.ask.waiting.is_some());
        s.teach_ask_tick();
        assert!(s.teach.ask.waiting.is_some(), "still waiting while it's held");
        s.agent.held = None;
        s.agent.set_aside = None;
        s.agent.prompt.clear();
        s.ed.planner.pending = false;
        s.teach_end();
    }

    /// A message while a lesson is open goes with what it's showing; the
    /// teacher's answer in words is put on the bar.
    #[test]
    fn the_teacher_is_told_of_the_lesson_and_answers_on_its_bar() {
        let mut h = harness();
        assert!(h.state().teach_lesson_note().is_none());
        teach(&mut h, sun_lesson());
        h.run_steps(2);
        h.state_mut().teach_play(false);
        play(&mut h, 600);
        let note = h.state().teach_lesson_note().unwrap();
        assert!(note.contains("\"The sun as a satin\"") && note.contains("`from`") && note.contains("Choose Satin"), "{note}");
        // The bar's Ask the Teacher opens the field, the lesson paused.
        h.state_mut().teach_play(true);
        h.get_by_label("Ask the Teacher").click();
        h.run_steps(3);
        assert!(h.state().teach.ask.open);
        assert!(!h.state().teach.open.as_ref().unwrap().playing);
        // An answer in words, once the turn is over.
        let start = h.state().agent.log.len();
        h.state_mut().teach.ask.waiting = Some(("why satin?".into(), start));
        h.state_mut().agent.log.push(crate::agent::Entry::Said("Satin's long stitches catch the light.".into()));
        h.run_steps(2);
        assert_eq!(
            h.state().teach.ask.reply,
            Some(("why satin?".to_string(), "Satin's long stitches catch the light.".to_string()))
        );
        assert!(h.query_by_label("Satin's long stitches catch the light.").is_some());
        // Steps in place of the rest are its answer instead: none shown.
        let r = h.state_mut().run_tool("teach", &json!({ "from": 2, "steps": [{ "say": "Run.", "do": [{ "click": { "label": "Run", "panel": "Stitch" } }] }] }));
        assert!(!r.is_error, "{:?}", r.content);
        assert!(h.state().teach.ask.reply.is_none());
        h.state_mut().teach_end();
        assert!(!h.state().teach.ask.open);
    }

    /// A lesson drawn over a picture, as reference_shapes gives it: the
    /// picture imported under the drawing, and each part drawn by hand,
    /// back to front, in its thread (a tail's tip a corner, not rounded).
    #[test]
    fn a_picture_is_drawn_over_by_hand_from_its_shapes() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="280" viewBox="0 0 400 280">
            <rect width="400" height="280" fill="#ffffff"/>
            <path d="M300 140 L380 75 L380 205 Z" fill="#e8742a"/>
            <ellipse cx="190" cy="140" rx="125" ry="75" fill="#f28c38"/>
            <circle cx="115" cy="122" r="16" fill="#24303d"/>
        </svg>"##;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let mut pix = resvg::tiny_skia::Pixmap::new(400, 280).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pix.as_mut());
        let dir = std::env::temp_dir().join(format!("zigzag-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("fish.png");
        pix.save_png(&png).unwrap();
        let mut h = harness();
        h.state_mut().egui_ctx = Some(h.ctx.clone());
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let r = h.state_mut().run_tool("reference_shapes", &json!({ "path": png.to_str().unwrap(), "colors": 4 }));
        assert!(!r.is_error, "{:?}", r.content);
        let text = r.content.iter().find_map(|c| match c { crate::mcp::Content::Text(t) => Some(t.clone()), _ => None }).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let shapes = v["shapes"].as_array().unwrap();
        assert_eq!(shapes.len(), 3, "{v}");
        assert_eq!(h.state().ed.doc.shapes.len(), 0, "reading the picture changes nothing");
        // The lesson, as the answer's `how` says.
        let mut steps = vec![json!({ "say": "The picture.", "do": [{ "menu": "File > Import Reference Image…", "file": png.to_str().unwrap() }] })];
        let n = |v: &Value| v.as_f64().unwrap();
        for s in shapes {
            // (A part cut from another is cut once that one's drawn: below.)
            if s.get("cuts").is_some() {
                continue;
            }
            let b = &s["box_mm"];
            let (w, ht) = (n(&b[2]) - n(&b[0]), n(&b[3]) - n(&b[1]));
            let mut acts = Vec::new();
            let small = w.max(ht) < 12.0;
            if small {
                acts.push(json!({ "zoom": { "mm": [(n(&b[0]) + n(&b[2])) / 2.0, (n(&b[1]) + n(&b[3])) / 2.0], "across_mm": w.max(ht) * 2.0 } }));
            }
            match s["draw"].as_str().unwrap() {
                kind @ ("ellipse" | "rectangle") => {
                    acts.push(json!({ "tool": if kind == "ellipse" { "Ellipse" } else { "Rectangle" } }));
                    acts.push(json!({ "drag": { "from": { "mm": [b[0], b[1]] }, "to": { "mm": [b[2], b[3]] } } }));
                }
                _ => {
                    acts.push(json!({ "tool": "Curvature" }));
                    let corners: Vec<u64> = s["corner_points"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                    let pts = s["points_mm"].as_array().unwrap();
                    for (i, p) in pts.iter().enumerate() {
                        acts.push(if corners.contains(&(i as u64 + 1)) { json!({ "click": { "mm": p }, "alt": true }) } else { json!({ "click": { "mm": p } }) });
                    }
                    acts.push(json!({ "click": { "mm": pts[0] } }));
                }
            }
            acts.push(json!({ "click": "Thread Color" }));
            acts.push(json!({ "click": s["thread"] }));
            // The parts cut from it, straight after, while it's selected.
            let cuts: Vec<&Value> = shapes.iter().filter(|c| c["cuts"] == s["n"]).collect();
            for c in &cuts {
                let line = c["cut_mm"].as_array().unwrap();
                let via: Vec<Value> = line[1..line.len() - 1].iter().map(|p| json!({ "mm": p })).collect();
                acts.push(json!({ "tool": "Knife" }));
                acts.push(json!({ "drag": { "from": { "mm": line[0] }, "via": via, "to": { "mm": line[line.len() - 1] } } }));
            }
            for c in &cuts {
                acts.extend([
                    json!({ "menu": "Edit > Deselect All" }), json!({ "tool": "Select" }), json!({ "click": { "mm": c["piece_mm"] } }),
                    json!({ "click": "Thread Color" }), json!({ "click": c["thread"] }),
                ]);
            }
            acts.push(json!({ "key": "Escape" }));
            acts.push(json!({ "menu": "Edit > Deselect All" }));
            if small {
                acts.push(json!({ "menu": "View > Zoom to Fit" }));
            }
            steps.push(json!({ "say": format!("Part {}.", s["n"]), "do": acts }));
        }
        h.state_mut().prefs.teach_speed = 4.0;
        teach(&mut h, json!({ "title": "A fish", "steps": steps }));
        play(&mut h, 40000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        assert_eq!(h.state().image_placements().len(), 1, "the picture under the drawing");
        let s = h.state();
        assert_eq!(s.ed.doc.shapes.len(), 3);
        // Each part in the thread it was read in (the tail as a piece cut
        // off the body: their edge drawn once).
        let threads = s.palettes.colors(s.palettes.source, s.brand);
        let mut want: Vec<[u8; 3]> = shapes.iter().map(|w| threads.iter().find(|(_, n)| n == w["thread"].as_str().unwrap()).unwrap().0).collect();
        let mut have: Vec<[u8; 3]> = s.ed.doc.shapes.iter().map(|sh| sh.color).collect();
        want.sort();
        have.sort();
        assert_eq!(have, want);
        let tail = shapes.iter().find(|s| s.get("cuts").is_some()).expect("the tail is cut off the body");
        assert!(tail["cut_mm"].as_array().is_some_and(|l| l.len() >= 2), "{tail}");
        // The body drawn round both, its tail's tip a corner.
        let body = &shapes[tail["cuts"].as_u64().unwrap() as usize - 1];
        assert_eq!(body["draw"], "path", "{body}");
        assert!(body["corner_points"].as_array().is_some_and(|c| !c.is_empty()), "{body}");
        h.state_mut().teach_end();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A part that's an ellipse but for a piece sticking out of it (an
    /// ornament and its loop) is built up from shapes: the Ellipse tool,
    /// the piece added, the two united into one.
    #[test]
    fn an_ornament_is_built_from_an_ellipse_and_its_loop_united() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="460" viewBox="0 0 400 460">
            <rect width="400" height="460" fill="#ffffff"/>
            <rect x="175" y="20" width="50" height="70" fill="#1f5e3d"/>
            <circle cx="200" cy="40" r="32" fill="#1f5e3d"/>
            <ellipse cx="200" cy="260" rx="150" ry="180" fill="#1f5e3d"/>
        </svg>"##;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let mut pix = resvg::tiny_skia::Pixmap::new(400, 460).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pix.as_mut());
        let dir = std::env::temp_dir().join(format!("zigzag-ornament-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("ornament.png");
        pix.save_png(&png).unwrap();
        let mut h = harness();
        h.state_mut().egui_ctx = Some(h.ctx.clone());
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let r = h.state_mut().run_tool("reference_shapes", &json!({ "path": png.to_str().unwrap(), "colors": 2 }));
        assert!(!r.is_error, "{:?}", r.content);
        let text = r.content.iter().find_map(|c| match c { crate::mcp::Content::Text(t) => Some(t.clone()), _ => None }).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let shapes = v["shapes"].as_array().unwrap();
        assert_eq!(shapes.len(), 1, "{v}");
        let o = &shapes[0];
        assert_eq!(o["draw"], "ellipse", "{o}");
        let add = o["add"].as_array().expect("its loop added").clone();
        assert_eq!(add.len(), 1, "{o}");
        // As the how says.
        let b = o["box_mm"].as_array().unwrap();
        let n = |v: &Value| v.as_f64().unwrap();
        let mut acts = vec![json!({ "tool": "Ellipse" }), json!({ "drag": { "from": { "mm": [b[0], b[1]] }, "to": { "mm": [b[2], b[3]] } } })];
        for a in &add {
            acts.push(json!({ "menu": "Edit > Deselect All" }));
            acts.push(json!({ "tool": "Curvature" }));
            let corners: Vec<u64> = a["corner_points"].as_array().map(|c| c.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            let pts = a["points_mm"].as_array().unwrap();
            for (i, p) in pts.iter().enumerate() {
                acts.push(if corners.contains(&(i as u64 + 1)) { json!({ "click": { "mm": p }, "alt": true }) } else { json!({ "click": { "mm": p } }) });
            }
            acts.push(json!({ "click": { "mm": pts[0] } }));
        }
        let mut unite = vec![json!({ "tool": "Select" }), json!({ "click": { "mm": [(n(&b[0]) + n(&b[2])) / 2.0, (n(&b[1]) + n(&b[3])) / 2.0] } })];
        for a in &add {
            unite.push(json!({ "click": { "mm": a["inside_mm"] }, "shift": true }));
        }
        unite.push(json!({ "click": { "label": "Unite", "panel": "Transform" } }));
        let steps = json!([
            { "say": "The picture.", "do": [{ "menu": "File > Import Reference Image…", "file": png.to_str().unwrap() }] },
            { "say": "The ornament: an ellipse and its loop.", "do": acts },
            { "say": "United.", "do": unite }
        ]);
        teach(&mut h, json!({ "steps": steps }));
        play(&mut h, 40000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), 1, "one shape: {:?}", s.ed.names);
        // As tall as the ornament with its loop (about 80 mm across its
        // 460 px: top of the loop to the foot of the oval).
        let bb = shape_bounds(&s.ed.doc.shapes[0]);
        let tall = (bb.max.y - bb.min.y) / 10.0;
        let want = 80.0 * (440.0 - 8.0) / 460.0;
        assert!((tall - want).abs() < 3.0, "{tall} mm, wanted about {want}");
        h.state_mut().teach_end();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A part that repeats another is shown as the shortcut: the first one
    /// duplicated, flipped where it's a mirror image, and dragged into
    /// place, where the picture has it.
    #[test]
    fn a_repeated_part_is_duplicated_flipped_and_dragged_into_place() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400" viewBox="0 0 600 400">
            <rect width="600" height="400" fill="#ffffff"/>
            <circle cx="200" cy="120" r="30" fill="#24303d"/>
            <circle cx="400" cy="120" r="30" fill="#24303d"/>
            <path d="M120 260 L220 260 L220 300 L180 330 L120 330 Z" fill="#8a4a20"/>
            <path d="M480 260 L380 260 L380 300 L420 330 L480 330 Z" fill="#8a4a20"/>
        </svg>"##;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let mut pix = resvg::tiny_skia::Pixmap::new(600, 400).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pix.as_mut());
        let dir = std::env::temp_dir().join(format!("zigzag-copies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("pairs.png");
        pix.save_png(&png).unwrap();
        let mut h = harness();
        h.state_mut().egui_ctx = Some(h.ctx.clone());
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let r = h.state_mut().run_tool("reference_shapes", &json!({ "path": png.to_str().unwrap(), "colors": 3 }));
        let text = r.content.iter().find_map(|c| match c { crate::mcp::Content::Text(t) => Some(t.clone()), _ => None }).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let shapes = v["shapes"].as_array().unwrap().clone();
        assert_eq!(shapes.iter().filter(|s| s.get("copy_of").is_some()).count(), 2, "{v}");
        let n = |v: &Value| v.as_f64().unwrap();
        let mut steps = Vec::new();
        // (Each part adds one object: part n is object n - 1.)
        for s in &shapes {
            let b = &s["box_mm"];
            let mut acts = Vec::new();
            if let Some(of) = s["copy_of"].as_u64() {
                acts.push(json!({ "tool": "Select" }));
                acts.push(json!({ "click": { "object": of - 1 } }));
                acts.push(json!({ "menu": "Edit > Duplicate" }));
                if s["flip"] == "horizontal" {
                    acts.push(json!({ "menu": "Object > Flip Horizontal" }));
                }
                acts.push(json!({ "drag": { "from": { "mm": s["drag_from_mm"] }, "to": { "mm": s["drag_to_mm"] } } }));
            } else {
                match s["draw"].as_str().unwrap() {
                    kind @ ("ellipse" | "rectangle") => {
                        acts.push(json!({ "tool": if kind == "ellipse" { "Ellipse" } else { "Rectangle" } }));
                        acts.push(json!({ "drag": { "from": { "mm": [b[0], b[1]] }, "to": { "mm": [b[2], b[3]] } } }));
                    }
                    _ => {
                        acts.push(json!({ "tool": "Curvature" }));
                        let corners: Vec<u64> = s["corner_points"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                        let pts = s["points_mm"].as_array().unwrap();
                        for (i, p) in pts.iter().enumerate() {
                            acts.push(if corners.contains(&(i as u64 + 1)) { json!({ "click": { "mm": p }, "alt": true }) } else { json!({ "click": { "mm": p } }) });
                        }
                        acts.push(json!({ "click": { "mm": pts[0] } }));
                    }
                }
                acts.push(json!({ "click": "Thread Color" }));
                acts.push(json!({ "click": s["thread"] }));
                acts.push(json!({ "key": "Escape" }));
            }
            acts.push(json!({ "menu": "Edit > Deselect All" }));
            steps.push(json!({ "say": format!("Part {}.", s["n"]), "do": acts }));
        }
        h.state_mut().prefs.teach_speed = 4.0;
        teach(&mut h, json!({ "title": "Pairs", "steps": steps }));
        play(&mut h, 40000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        let s = h.state();
        assert_eq!(s.ed.doc.shapes.len(), 4, "{:?}", s.ed.doc.object_names());
        // Each copy where the picture has it (within a mm), in its part's thread.
        for (k, want) in shapes.iter().enumerate() {
            let b = shape_bounds(&s.ed.doc.shapes[k]);
            let got = [b.min.x / 10.0, b.min.y / 10.0, b.max.x / 10.0, b.max.y / 10.0];
            for (g, w) in got.iter().zip(want["box_mm"].as_array().unwrap()) {
                assert!((g - n(w)).abs() < 1.0, "part {}: {got:?} vs {}", k + 1, want["box_mm"]);
            }
        }
        h.state_mut().teach_end();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A shape drawn point by point lands where the lesson says, with
    /// Smart Guides on and another shape's corner a hair away: no point is
    /// pulled onto it, and the closing click closes the shape.
    #[test]
    fn a_lessons_points_go_where_its_given_and_its_shape_closes() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.state_mut().prefs.smart_guides = true;
        h.run_steps(3);
        let pts = [[0.1, 0.1], [20.0, 2.0], [8.0, 18.0]];
        let mut acts = vec![
            json!({ "tool": "Rectangle" }),
            json!({ "drag": { "from": { "mm": [-20, -20] }, "to": { "mm": [0, 0] } } }),
            json!({ "menu": "Edit > Deselect All" }),
            json!({ "zoom": { "mm": [5, 5], "across_mm": 40 } }),
            json!({ "tool": "Curvature" }),
        ];
        for p in pts {
            acts.push(json!({ "click": { "mm": p } }));
        }
        acts.push(json!({ "click": { "mm": pts[0] } }));
        acts.push(json!({ "click": "Thread Color" }));
        teach(&mut h, json!({ "steps": [{ "say": "A square, then a triangle by its corner.", "do": acts }] }));
        play(&mut h, 6000);
        assert!(h.state().teach.finished(), "{:?}", h.state().teach.failure());
        let s = h.state();
        assert_eq!(s.ed.doc.shapes.len(), 2);
        let path = s.ed.doc.edit_path(1).unwrap();
        assert!(path.len() == 1 && path[0].closed && path[0].anchors.len() == 3, "{path:?}");
        let first = path[0].anchors.iter().map(|a| a.p).min_by(|a, b| a.dist(P::new(1.0, 1.0)).total_cmp(&b.dist(P::new(1.0, 1.0)))).unwrap();
        assert!(first.dist(P::new(1.0, 1.0)) < 0.05, "pulled onto the square's corner: {first:?}");
        h.state_mut().teach_end();
    }

    /// Next pressed while a drawing step is shown: the rest of that step
    /// carried out as it would be, only quicker (its Deselect All before
    /// the next shape, its thread picked in the picker), and the step
    /// after it shown whole; not the step's clicks landing on the shape
    /// before it, or its thread not found.
    #[test]
    fn next_in_the_middle_of_a_drawing_step_draws_it_as_given() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let shape = |pts: &[[f64; 2]], thread: &str| {
            let mut acts = vec![json!({ "menu": "Edit > Deselect All" }), json!({ "tool": "Curvature" })];
            for p in pts {
                acts.push(json!({ "click": { "mm": p } }));
            }
            acts.push(json!({ "click": { "mm": pts[0] } }));
            acts.push(json!({ "click": "Thread Color" }));
            acts.push(json!({ "click": thread }));
            acts.push(json!({ "key": "Escape" }));
            acts
        };
        let a = [[-20.0, -20.0], [0.0, -25.0], [5.0, -10.0], [-15.0, -5.0]];
        let b = [[-20.0, 10.0], [10.0, 10.0], [15.0, 22.0], [-15.0, 22.0]];
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "The first shape.", "do": shape(&a, "Red (800)") },
                { "say": "The second shape.", "do": shape(&b, "Red (800)") },
                { "say": "The third shape.", "do": shape(&[[20.0, -20.0], [30.0, -20.0], [30.0, -10.0]], "Red (800)") }
            ] }),
        );
        // Into the second step, a few of its clicks along, then Next.
        let mut pressed = false;
        for _ in 0..6000 {
            h.step();
            let s = h.state();
            if let Some(r) = &s.teach.open
                && r.at == 1
                && matches!(r.state, State::Acting(_))
                && s.ed.doc.shapes.len() == 1
                && s.ws.view_tools.curve.pts.len() >= 2
            {
                pressed = true;
                break;
            }
        }
        assert!(pressed, "the second step's clicks never began");
        h.state_mut().teach_next();
        play(&mut h, 6000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), 3, "a shape a step");
        for i in 0..3 {
            let path = s.ed.doc.edit_path(i).unwrap();
            assert!(path.len() == 1 && path[0].closed, "shape {i}: {path:?}");
        }
        assert_eq!(s.ed.doc.edit_path(0).unwrap()[0].anchors.len(), 4, "the first shape left as it was drawn");
        h.state_mut().teach_end();
    }

    /// A drag through several places: the Knife cuts a shape along the
    /// curve they make, not straight from its start to its end.
    #[test]
    fn a_knife_cut_follows_the_places_a_drag_passes_through() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        teach(&mut h, json!({ "steps": [
            { "say": "A box.", "do": [{ "tool": "Rectangle" }, { "drag": { "from": { "mm": [-20, -10] }, "to": { "mm": [20, 10] } } }] },
            { "say": "Cut it along a wave.", "do": [
                { "tool": "Knife" },
                { "drag": { "from": { "mm": [-25, 0] }, "via": [{ "mm": [-10, 6] }, { "mm": [0, -6] }, { "mm": [10, 6] }], "to": { "mm": [25, 0] } } }
            ] }
        ] }));
        play(&mut h, 12000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        eprintln!("NAMES {:?} selected {:?}", s.ed.names, s.sel_indices());
        assert_eq!(s.ed.doc.shapes.len(), 2, "cut in two");
        // Along the wave: the top piece reaches down to y = 6 mm near x = -10,
        // which a straight cut along y = 0 wouldn't.
        let lows: Vec<f64> = s.ed.doc.shapes.iter().map(|sh| shape_bounds(sh).max.y / 10.0).collect();
        let top = lows.iter().cloned().fold(f64::MAX, f64::min);
        assert!(top > 3.0, "the cut followed the wave: {lows:?}");
        h.state_mut().teach_end();
    }

    /// A part cut from the one just drawn: that one still selected (its
    /// thread just picked, the picker open), the Knife cuts it alone, not
    /// what else its line crosses; the new piece is clicked and given a
    /// thread of its own.
    #[test]
    fn a_part_is_cut_from_the_one_just_drawn_and_given_its_own_thread() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        teach(&mut h, json!({ "steps": [
            { "say": "Something the cut line also crosses.", "do": [{ "tool": "Rectangle" }, { "drag": { "from": { "mm": [22, -3] }, "to": { "mm": [30, 3] } } }, { "click": "Thread Color" }, { "click": "Black (900)" }, { "key": "Escape" }] },
            { "say": "The body.", "do": [{ "menu": "Edit > Deselect All" }, { "tool": "Rectangle" }, { "drag": { "from": { "mm": [-20, -10] }, "to": { "mm": [20, 10] } } }, { "click": "Thread Color" }, { "click": "Red (800)" }] },
            { "say": "The belly, cut from the body.", "do": [
                { "tool": "Knife" },
                { "drag": { "from": { "mm": [-25, 0] }, "via": [{ "mm": [-10, 6] }, { "mm": [0, -6] }, { "mm": [10, 6] }], "to": { "mm": [32, 0] } } },
                { "menu": "Edit > Deselect All" }, { "tool": "Select" }, { "click": { "mm": [0, 8] } },
                { "click": "Thread Color" }, { "click": "Black (900)" }, { "key": "Escape" }
            ] }
        ] }));
        play(&mut h, 15000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), 3, "the body in two, the other left whole: {:?}", s.ed.names);
        let red = s.ed.doc.shapes.iter().filter(|sh| sh.color == [237, 23, 31] || sh.color[0] > 200 && sh.color[1] < 60).count();
        assert_eq!(red, 1, "the body's piece red, the belly's its own thread");
        h.state_mut().teach_end();
    }

    /// An object a step names that isn't there (a reference picture took
    /// a number, so the first drawing after it is drawing 2): said as
    /// that, with the names there are, not as one hidden under others.
    #[test]
    fn a_click_on_an_object_that_isnt_there_says_so_and_names_those_that_are() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.state_mut().egui_ctx = Some(h.ctx.clone());
        h.run_steps(3);
        let png = std::env::temp_dir().join(format!("zigzag-ref-{}.png", std::process::id()));
        std::fs::write(&png, vectorcraft_trace::Raster::from_fn(40, 40, |_, _| [200, 20, 20, 255]).encode_png()).unwrap();
        teach(&mut h, json!({ "steps": [
            { "say": "Ref.", "do": [{ "menu": "File > Import Reference Image…", "file": png.to_string_lossy() }] },
            { "say": "Box.", "do": [{ "menu": "Edit > Deselect All" }, { "tool": "Rectangle" }, { "drag": { "from": { "mm": [-5, -5] }, "to": { "mm": [5, 5] } } }] },
            { "say": "The box.", "do": [{ "tool": "Select" }, { "click": { "object": "drawing 1" } }] }
        ] }));
        play(&mut h, 12000);
        assert_eq!(h.state().ed.names, ["drawing 2"]);
        let why = h.state().teach.failure().unwrap_or_default().to_string();
        assert!(why.contains("no object called drawing 1") && why.contains("drawing 2"), "{why}");
        h.state_mut().teach_end();
        let _ = std::fs::remove_file(png);
    }

    /// An object wholly under ones drawn after it is clicked by its row
    /// in the Layers panel (or the Sequence panel, where that's the one
    /// in front), the lesson going on from there.
    #[test]
    fn an_object_under_others_is_clicked_by_its_row() {
        for sequence in [false, true] {
            let mut h = harness();
            h.state_mut().set_document(Document::empty());
            h.run_steps(3);
            let rect = |from: [f64; 2], to: [f64; 2]| {
                json!([{ "menu": "Edit > Deselect All" }, { "tool": "Rectangle" }, { "drag": { "from": { "mm": from }, "to": { "mm": to } } }])
            };
            teach(
                &mut h,
                json!({ "steps": [
                    { "say": "A small box.", "do": rect([-5.0, -5.0], [5.0, 5.0]) },
                    { "say": "A big one over it.", "do": rect([-15.0, -15.0], [15.0, 15.0]) },
                    { "say": "The small one again.", "do": if sequence {
                        json!([{ "panel": "Sequence" }, { "tool": "Select" }, { "click": { "object": "drawing 1" } }])
                    } else {
                        json!([{ "tool": "Select" }, { "click": { "object": "drawing 1" } }])
                    } }
                ] }),
            );
            play(&mut h, 12000);
            let s = h.state();
            assert_eq!(s.teach.failure(), None, "(sequence in front: {sequence})");
            assert_eq!(s.sel_indices(), vec![0], "the small box selected (sequence in front: {sequence})");
            h.state_mut().teach_end();
        }
    }

    /// A step shown through before, shown again (after Back or Replay):
    /// Next in the middle of it puts it as it ended then, at once.
    #[test]
    fn next_on_a_step_seen_before_goes_straight_to_its_end() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let shape = |pts: &[[f64; 2]]| {
            let mut acts = vec![json!({ "menu": "Edit > Deselect All" }), json!({ "tool": "Curvature" })];
            for p in pts {
                acts.push(json!({ "click": { "mm": p } }));
            }
            acts.push(json!({ "click": { "mm": pts[0] } }));
            acts.push(json!({ "key": "Escape" }));
            acts
        };
        let a = [[-20.0, -20.0], [0.0, -25.0], [5.0, -10.0], [-15.0, -5.0]];
        let b = [[-20.0, 10.0], [10.0, 10.0], [15.0, 22.0], [-15.0, 22.0]];
        teach(&mut h, json!({ "steps": [{ "say": "The first shape.", "do": shape(&a) }, { "say": "The second shape.", "do": shape(&b) }] }));
        play(&mut h, 8000);
        assert!(h.state().teach.finished());
        // Back to the second step, played again, and Next part way.
        h.state_mut().teach_back();
        h.run_steps(2);
        h.state_mut().teach_play(true);
        for _ in 0..6000 {
            h.step();
            if h.state().ws.view_tools.curve.pts.len() >= 2 {
                break;
            }
        }
        assert!(h.state().teach.acting() && h.state().ws.view_tools.curve.pts.len() >= 2);
        h.state_mut().teach_next();
        h.step();
        let s = h.state();
        assert!(s.teach.finished(), "at its end at once");
        assert_eq!(s.ed.doc.shapes.len(), 2);
        assert!(s.ed.doc.edit_path(1).unwrap()[0].closed && s.ws.view_tools.curve.pts.is_empty());
        h.state_mut().teach_end();
    }

    /// Back (or Next) pressed while a step is part way through drawing a
    /// shape with Curvature: the points it had placed go with the step,
    /// not on into the next shape's clicks.
    #[test]
    fn back_in_the_middle_of_a_drawing_leaves_no_points_behind() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let shape = |pts: &[[f64; 2]]| {
            let mut acts = vec![json!({ "menu": "Edit > Deselect All" }), json!({ "tool": "Curvature" })];
            for p in pts {
                acts.push(json!({ "click": { "mm": p } }));
            }
            acts.push(json!({ "click": { "mm": pts[0] } }));
            acts.push(json!({ "key": "Escape" }));
            acts
        };
        let a = [[-20.0, -20.0], [0.0, -25.0], [5.0, -10.0], [-15.0, -5.0]];
        let b = [[-20.0, 10.0], [10.0, 10.0], [15.0, 22.0], [-15.0, 22.0]];
        teach(&mut h, json!({ "steps": [{ "say": "The first shape.", "do": shape(&a) }, { "say": "The second shape.", "do": shape(&b) }] }));
        // Part way through the first shape's clicks: Back.
        for _ in 0..6000 {
            h.step();
            if h.state().ws.view_tools.curve.pts.len() >= 2 {
                break;
            }
        }
        assert!(h.state().ws.view_tools.curve.pts.len() >= 2);
        h.state_mut().teach_back();
        h.run_steps(3);
        assert!(h.state().ws.view_tools.curve.pts.is_empty(), "the half-drawn points went with the step");
        h.state_mut().teach_play(true);
        play(&mut h, 8000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.ed.doc.shapes.len(), 2, "a shape a step");
        for i in 0..2 {
            let path = s.ed.doc.edit_path(i).unwrap();
            assert!(path.len() == 1 && path[0].closed && path[0].anchors.len() == 4, "shape {i}: {path:?}");
        }
        h.state_mut().teach_end();
    }

    /// (Investigating only) ZIGZAG_LESSON=lesson.json: the lesson played
    /// with Next pressed at points along `ZIGZAG_NEXT_STEP` (default 2),
    /// what each left.
    #[test]
    #[ignore]
    fn a_kept_lesson_with_next_pressed_along_a_step() {
        let Ok(path) = std::env::var("ZIGZAG_LESSON") else { return };
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let lesson = v["lesson"].clone();
        let at: usize = std::env::var("ZIGZAG_NEXT_STEP").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
        let dt: f32 = std::env::var("ZIGZAG_DT").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0 / 60.0);
        for frames in [2usize, 5, 10, 20, 40, 60, 90] {
            let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
            let mut h = Harness::builder()
                .with_size(Vec2::new(1400.0, 1000.0))
                .with_step_dt(dt)
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
            h.run_steps(6);
            h.state_mut().set_document(Document::empty());
                // (Imports run, as in the window.)
            h.state_mut().egui_ctx = Some(h.ctx.clone());
            h.run_steps(3);
            teach(&mut h, json!({ "steps": lesson["steps"].clone() }));
            // ZIGZAG_BACK_FROM=k: played to step k first, then Back to step `at`.
            if let Some(from) = std::env::var("ZIGZAG_BACK_FROM").ok().and_then(|s| s.parse::<usize>().ok()) {
                for _ in 0..40000 {
                    h.step();
                    if h.state().teach.open.as_ref().is_some_and(|r| r.at + 1 >= from) || h.state().teach.failure().is_some() {
                        break;
                    }
                }
                while h.state().teach.open.as_ref().is_some_and(|r| r.at + 1 > at) {
                    h.state_mut().teach_back();
                    h.run_steps(3);
                }
                h.state_mut().teach_play(true);
            }
            // Into step `at`.
            let mut into = 0;
            for _ in 0..20000 {
                h.step();
                let s = h.state();
                if s.teach.failure().is_some() {
                    break;
                }
                if let Some(r) = &s.teach.open
                    && r.at + 1 == at
                    && matches!(r.state, State::Acting(_))
                {
                    into += 1;
                    if into >= frames {
                        break;
                    }
                }
            }
            h.state_mut().teach_next();
            play(&mut h, 20000);
            let s = h.state();
            let shapes: Vec<String> = (0..s.ed.doc.shapes.len())
                .map(|i| {
                    let p = s.ed.doc.edit_path(i).map(|p| p.iter().map(|sp| format!("{}{}", sp.anchors.len(), if sp.closed { "c" } else { "o" })).collect::<Vec<_>>().join("+")).unwrap_or_default();
                    format!("{}:{p}", s.ed.names[i])
                })
                .collect();
            println!("next after {frames:3} frames into step {at}: failure {:?}\n   {}", s.teach.failure(), shapes.join("  "));
            h.state_mut().teach_end();
        }
    }

    /// A click so close to a point already placed that it would take that
    /// point (or close the shape early) stops the step, saying so, rather
    /// than drawing another shape than the one meant.
    #[test]
    fn a_click_on_a_point_already_placed_is_said_not_drawn() {
        let mut h = harness();
        h.state_mut().set_document(Document::empty());
        h.run_steps(3);
        let acts = json!([
            { "menu": "View > Zoom to Fit" },
            { "tool": "Curvature" },
            { "click": { "mm": [0, 0] } },
            { "click": { "mm": [20, 0] } },
            { "click": { "mm": [20.2, 0.1] } },
            { "click": { "mm": [10, 15] } },
            { "click": { "mm": [0, 0] } }
        ]);
        teach(&mut h, json!({ "steps": [{ "say": "A triangle.", "do": acts }] }));
        play(&mut h, 6000);
        let why = h.state().teach.failure().map(str::to_string).unwrap_or_default();
        assert!(why.contains("so close to point 2") && why.contains("zoom"), "{why}");
        h.state_mut().teach_end();
    }

    #[test]
    fn a_videos_words_are_a_steps_first_clause() {
        assert_eq!(film_say("Make a Santa head to stitch on felt; the white oval forms his beard."), "Make a Santa head to stitch on felt");
        assert_eq!(film_say("Click around a bent red hat with the Pen, then click its first point to close it."), "Click around a bent red hat with the Pen, then click its first point to close it");
        assert_eq!(film_say("Done. Now the next thing is longer."), "Done. Now the next thing is longer");
        assert_eq!(film_say("Set the width to 3 mm (a satin wider than 7 mm is split)."), "Set the width to 3 mm");
    }

    /// Under a step's sentence: the tools, commands and panels it uses,
    /// by their names in the window, unless the sentence names them.
    #[test]
    fn a_step_names_the_tools_it_uses_where_its_words_dont() {
        let tools = |step: Value| step_tools(&Lesson::parse(&json!({ "steps": [step] })).unwrap().steps[0], true);
        let draw = json!([{ "tool": "Pen" }, { "click": { "mm": [0, 0] } }]);
        assert_eq!(tools(json!({ "say": "Draw the hat.", "do": draw })), "Pen Tool");
        assert_eq!(tools(json!({ "say": "Draw the hat with the Pen.", "do": draw })), "");
        // ("open" isn't the Pen.)
        assert_eq!(tools(json!({ "say": "Draw an open line.", "do": draw })), "Pen Tool");
        assert_eq!(
            tools(json!({ "say": "Copy it, then set its stitches.", "do": [
                { "menu": "Edit > Duplicate" }, { "panel": "Stitch" }, { "tool": "Pen" }, { "tool": "Pen" }
            ] })),
            "Edit › Duplicate · Stitch panel · Pen Tool"
        );
        assert_eq!(tools(json!({ "say": "Ellipse for the head.", "do": [{ "tool": "Ellipse" }] })), "");
        assert_eq!(tools(json!({ "say": "Click the sun.", "do": [{ "click": { "mm": [0, 0] } }] })), "");
        // Getting ready isn't named: letting go of the selection, the view.
        assert_eq!(
            tools(json!({ "say": "The boat's hull.", "do": [
                { "menu": "Edit > Deselect All" }, { "zoom": { "mm": [0, 0], "across_mm": 20 } }, { "tool": "Curvature" },
                { "click": { "mm": [0, 0] } }, { "key": "Cmd+Shift+A" }, { "menu": "View > Zoom to Fit" }
            ] })),
            "Curvature Tool"
        );
        // A video has them on a line under its words.
        let step = &Lesson::parse(&json!({ "steps": [{ "say": "Draw the hat. Then more.", "do": draw }] })).unwrap().steps[0];
        assert_eq!(film_line(step), "Draw the hat. Then more\nPen Tool");
    }

    #[test]
    fn the_bar_lists_no_commands_under_a_steps_words() {
        let mut h = harness();
        teach(&mut h, json!({ "steps": [{ "say": "Everything.", "do": [{ "menu": "Edit > Select All" }] }] }));
        h.run_steps(2);
        assert!(h.query_by_label("Everything.").is_some());
        assert!(h.query_by_label("Edit › Select All").is_none());
        h.state_mut().teach_end();
    }

    /// A spot on the canvas under something that floats over it (the
    /// Pen's options, at the canvas's top) isn't a step that can't be
    /// shown: the canvas is slid from under it, and the click lands.
    #[test]
    fn a_spot_under_what_floats_over_the_canvas_is_slid_clear_of_it() {
        let mut h = harness();
        h.state_mut().ws.tool = Tool::Pen;
        h.run_steps(4);
        let (canvas, view) = (h.state().ws.canvas_rect, h.state().ws.view);
        // (Under the lesson's bar too, which makes way by itself.)
        let under = Pos2::new(canvas.center().x, canvas.top() + 24.0);
        assert!(over_at(&h.ctx, under).is_some(), "the Pen's options are over that spot");
        let mm = view.to_design(canvas, under) * 0.1;
        let n = h.state().ed.doc.shapes.len();
        teach(
            &mut h,
            json!({ "steps": [{ "say": "A line from the top.", "do": [
                { "tool": "Pen" },
                { "click": { "mm": [mm.x, mm.y] } },
                { "click": { "mm": [mm.x + 6.0, mm.y + 8.0] } },
                { "key": "Enter" }
            ] }] }),
        );
        let mut slid = false;
        for _ in 0..6000 {
            h.step();
            let s = h.state();
            slid |= (s.ws.view.center.y - view.center.y).abs() > 1.0 || (s.ws.view.center.x - view.center.x).abs() > 1.0;
            if s.teach.finished() || s.teach.failure().is_some() {
                break;
            }
        }
        h.run_steps(60);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert!(slid, "the canvas made way");
        assert_eq!(s.ed.doc.shapes.len(), n + 1, "the line is drawn");
        let b = shape_bounds(s.ed.doc.shapes.last().unwrap());
        assert!((b.min.x / 10.0 - mm.x).abs() < 0.3 && (b.min.y / 10.0 - mm.y).abs() < 0.3, "from where it was asked: {b:?} {mm:?}");
    }

    #[test]
    fn a_video_ends_on_one_of_a_few_short_lines() {
        let all: std::collections::BTreeSet<String> = (0..160).map(closing).collect();
        assert_eq!(all.len(), 16);
        assert!(all.contains("That's it!") && all.contains("It's that easy."));
        assert!(all.iter().all(|l| l.chars().count() <= 28 && !l.contains("whole lesson")), "{all:?}");
    }

    #[test]
    fn a_videos_camera_comes_in_on_the_work_and_stays_in_the_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let mut cam = Camera::new(Shape::Window);
        // On a control in the window's corner: as close as asked, the
        // frame against the window's edges, the control inside it.
        let knob = Rect::from_min_size(Pos2::new(1330.0, 840.0), Vec2::new(50.0, 20.0));
        let mut t = 0.0;
        let mut before = 1.0;
        for _ in 0..120 {
            t += 1.0 / 60.0;
            cam.step(screen, screen.center(), Pos2::ZERO, Some((knob, 2.0)), false, &[], t);
            assert!(cam.z >= before - 1e-4, "it doesn't bounce");
            before = cam.z;
        }
        assert!((cam.z - 2.0).abs() < 0.02, "{}", cam.z);
        let part = cam.part(screen);
        assert!(screen.contains_rect(part) && part.contains_rect(knob));
        assert_eq!(part.right_bottom(), screen.right_bottom());
        // Something wide is shown whole rather than close.
        let wide = Rect::from_min_size(Pos2::new(100.0, 300.0), Vec2::new(1100.0, 200.0));
        for _ in 0..120 {
            t += 1.0 / 60.0;
            cam.step(screen, screen.center(), Pos2::ZERO, Some((wide, 2.0)), false, &[], t);
        }
        assert!(cam.z < 1.05 && cam.part(screen).contains_rect(wide), "{}", cam.z);
        // Between steps it stays where it is; at the end it's the whole
        // window again, exactly.
        cam.step(screen, screen.center(), Pos2::ZERO, Some((knob, 2.0)), false, &[], t + 0.5);
        let held = cam.to;
        cam.step(screen, screen.center(), Pos2::ZERO, None, true, &[], t + 0.6);
        assert_eq!(cam.to, held);
        t += 0.6;
        for _ in 0..120 {
            t += 1.0 / 60.0;
            cam.step(screen, screen.center(), Pos2::ZERO, None, false, &[], t);
        }
        assert_eq!(cam.z, 1.0);
        assert_eq!(cam.part(screen), screen);
        // The lesson's name gives way to the pointer or a note at the
        // middle of the top, and comes back.
        assert!(cam.head > 0.95);
        let over = Rect::from_center_size(Pos2::new(700.0, 40.0), Vec2::splat(28.0));
        for _ in 0..60 {
            t += 1.0 / 60.0;
            cam.step(screen, screen.center(), Pos2::ZERO, None, false, &[over], t);
        }
        assert!(cam.head < 0.05, "{}", cam.head);
        for _ in 0..60 {
            t += 1.0 / 60.0;
            cam.step(screen, screen.center(), Pos2::ZERO, None, false, &[over.translate(Vec2::new(0.0, 300.0))], t);
        }
        assert!(cam.head > 0.95);
    }

    /// The camera comes in on a control only where the teacher is long
    /// enough for it to come in and rest: by a note, where more is done
    /// in the same place, or through the words of a next step.
    /// Not for a tool taken on the way to the design, which it would
    /// start in on and at once come back out from.
    #[test]
    fn a_videos_camera_comes_in_only_where_the_teacher_stays() {
        use PointerButton::Primary;
        let act = |what: What, tip: Option<&str>| Act { what, tip: tip.map(String::from), file: None };
        let click = |at: Where| What::Click { at, double: false, right: false, mods: Modifiers::NONE };
        let step = |say: &str, acts: Vec<Act>| Step { say: say.to_string(), acts, given: Value::Null };
        let tile = Where::Label { label: "Satin".into(), panel: None, role: None };
        let steps = vec![
            step("Pick the sun with the Select tool.", vec![act(What::Tool(Tool::Select), None), act(click(Where::Pick("sun".into())), None)]),
            step("Make it a satin.", vec![act(click(tile.clone()), Some("Satin sews side to side."))]),
            step("Take the Select tool.", vec![act(What::Tool(Tool::Select), None)]),
            step("Set its density.", vec![act(click(tile.clone()), None), act(What::Type { text: "0.4".into(), enter: true }, None)]),
            step("Pick the ring.", vec![act(click(Where::Pick("ring".into())), None)]),
        ];
        let press = |to: Where, note: Option<&str>| {
            let mut ops = VecDeque::from([Op::Go(to)]);
            ops.extend(note.map(|n| Op::Tip(None, n.to_string())));
            ops.extend([Op::Hold(0.22), Op::Down(Primary), Op::Hold(0.13), Op::Up(Primary), Op::Hold(0.25), Op::Read]);
            ops
        };
        let tool = || press(Where::Strip("Select".into(), false), None);
        let seen = |at: usize, k: usize, ops: VecDeque<Op>| stay(&steps, at, &Doing::new(k, ops, 0.0), None) / FILM_PACE;
        // A tool taken, and straight on to the design.
        assert!(seen(0, 0, tool()) < 1.0);
        // A control with a note to read by it.
        assert!(seen(1, 0, press(tile.clone(), Some("Satin sews side to side."))) > CAM_STAY);
        // A tool that's all its step is about: there through the pause
        // and the next step's words, and longer with a note of its own.
        assert!(seen(2, 0, tool()) > 1.4);
        let mut noted = tool();
        noted.insert(1, Op::Tip(None, "The black arrow.".into()));
        assert!(seen(2, 0, noted) > CAM_STAY + 1.0);
        // A field pressed, to be typed in.
        assert!(seen(3, 0, press(tile.clone(), None)) > CAM_STAY);
        // The lesson's last thing: the frame goes back out after it.
        assert!(seen(4, 0, press(tile.clone(), None)) < 1.0);
        // A drag that leaves for the design is over when it sets off.
        let mut off = press(tile.clone(), None);
        off.insert(4, Op::Go(Where::Mm(0.0, 0.0)));
        assert!(seen(2, 0, off) < 1.0);
        // (Played at a video's fastest, a step's end is too short a stay.)
        assert!(stay(&steps, 2, &Doing::new(0, tool(), 0.0), None) / FILM_FASTEST < CAM_STAY);
    }

    #[test]
    fn a_videos_camera_is_unhurried_and_stays_still_for_work_already_in_its_frame() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let mut cam = Camera::new(Shape::Window);
        let knob = Rect::from_min_size(Pos2::new(900.0, 500.0), Vec2::new(50.0, 20.0));
        let mut t = 0.0;
        let mut fastest = 0.0f32;
        let mut last = screen.center();
        for k in 0..150 {
            t += 1.0 / 60.0;
            cam.step(screen, screen.center(), knob.center(), Some((knob, 2.0)), false, &[], t);
            // (A quarter of a second in, it's well short of half way.)
            if k == 14 {
                assert!(cam.z < 1.3, "{}", cam.z);
            }
            fastest = fastest.max((cam.c - last).length() * 60.0);
            last = cam.c;
        }
        assert!((cam.z - 2.0).abs() < 0.02, "there within a couple of seconds: {}", cam.z);
        // (Never across the window faster than about its width a second.)
        assert!(fastest < 0.5 * screen.width(), "{fastest}");
        // Another control a little way off, that would have it a little
        // closer or a little further: it's in the frame, which stays.
        let held = cam.to;
        for (by, size) in [(Vec2::new(40.0, 30.0), Vec2::new(60.0, 24.0)), (Vec2::new(-130.0, -20.0), Vec2::new(300.0, 20.0))] {
            let next = Rect::from_min_size(knob.min + by, size);
            cam.step(screen, screen.center(), next.center(), Some((next, 2.0)), false, &[], t);
            assert_eq!(cam.to, held, "{next:?}");
        }
        // Work on the design beside it, which asks for nothing closer:
        // seen as close as the frame is, which stays.
        let spot = Rect::from_center_size(knob.center() + Vec2::new(-90.0, -40.0), Vec2::splat(28.0));
        cam.step(screen, screen.center(), spot.center(), Some((spot, 1.0)), false, &[], t);
        assert_eq!(cam.to, held);
        // One across the window isn't in the frame, and the frame goes
        // to it: as close as it was, across only.
        let far = Rect::from_min_size(Pos2::new(80.0, 320.0), Vec2::new(50.0, 20.0));
        cam.step(screen, screen.center(), far.center(), Some((far, 2.0)), false, &[], t);
        assert_ne!(cam.to.0, held.0);
        assert_eq!(cam.to.1, held.1);
        // The trip there and back, both ends to be seen at once: out to
        // the whole window, not to some closeness in between.
        let trip = far.union(knob);
        cam.step(screen, screen.center(), far.center(), Some((trip, 2.0)), false, &[], t);
        assert_eq!(cam.to.1, 1.0);
        // From the whole window it comes in only for what wants it a
        // good deal closer: not for work on the design, nor for a thing
        // that would have it in by a quarter.
        let whole = cam.to;
        cam.step(screen, screen.center(), spot.center(), Some((spot, 1.0)), false, &[], t);
        assert_eq!(cam.to, whole);
        let broad = Rect::from_center_size(Pos2::new(700.0, 400.0), Vec2::new(700.0, 60.0));
        cam.step(screen, screen.center(), broad.center(), Some((broad, 2.0)), false, &[], t);
        assert_eq!(cam.to, whole, "1.24 times isn't worth coming in for");
        cam.step(screen, screen.center(), knob.center(), Some((knob, 2.0)), false, &[], t);
        assert_eq!(cam.to.1, 2.0);
    }

    #[test]
    fn a_vertical_videos_camera_keeps_its_shape_and_goes_with_the_pointer() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let canvas = Rect::from_min_max(Pos2::new(60.0, 70.0), Pos2::new(1100.0, 880.0));
        let rest = canvas.center();
        let tall = |part: Rect| {
            assert!((part.width() / part.height() - 9.0 / 16.0).abs() < 1e-3, "{part:?}");
            assert!(screen.expand(0.01).contains_rect(part), "{part:?}");
        };
        let mut cam = Camera::new(Shape::Vertical);
        // At rest: the window's whole height, over the canvas's middle
        // (not the window's).
        cam.step(screen, rest, rest, None, false, &[], 0.0);
        let part = cam.part(screen);
        tall(part);
        assert_eq!(part.height(), 900.0);
        assert!((part.center().x - rest.x).abs() < 0.5);
        assert_eq!(part, Shape::Vertical.rest(screen, canvas));
        // On a panel's control in the window's corner: in on it, the
        // control inside the frame, about 340 points of the window
        // across: the app's own words large enough to read on a phone.
        let knob = Rect::from_min_size(Pos2::new(1330.0, 840.0), Vec2::new(50.0, 20.0));
        let mut t = 0.0;
        for _ in 0..150 {
            t += 1.0 / 60.0;
            cam.step(screen, rest, knob.center(), Some((knob, 2.0)), false, &[], t);
            tall(cam.part(screen));
        }
        assert!((cam.z - 2.0 * 506.25 / NEAR_ACROSS).abs() < 0.02, "{}", cam.z);
        assert!((cam.part(screen).width() - 340.0).abs() < 4.0);
        assert!(cam.part(screen).contains_rect(knob));
        // The pointer sets off across the window, further than the frame
        // is wide: the frame goes with it, the pointer in it all the way.
        let (from, to) = (knob.center(), Pos2::new(140.0, 300.0));
        for k in 0..=90 {
            t += 1.0 / 60.0;
            let at = from.lerp(to, k as f32 / 90.0);
            let b = Rect::from_two_pos(at, to).expand(14.0);
            cam.step(screen, rest, at, Some((b, 1.0)), false, &[], t);
            let part = cam.part(screen);
            tall(part);
            assert!(part.contains(at), "step {k}: {at:?} outside {part:?}");
        }
        for _ in 0..90 {
            t += 1.0 / 60.0;
            cam.step(screen, rest, to, Some((Rect::from_center_size(to, Vec2::splat(28.0)), 1.0)), false, &[], t);
        }
        // (On the design it doesn't come in by itself: out at the whole,
        // where the design was fitted to the frame.)
        assert!((cam.z - 1.0).abs() < 0.02, "{}", cam.z);
        // A square one comes in as far, though its frame at rest is wider.
        let mut square = Camera::new(Shape::Square);
        for k in 0..150 {
            square.step(screen, rest, knob.center(), Some((knob, 2.0)), false, &[], k as f64 / 60.0);
        }
        let part = square.part(screen);
        assert!((part.width() - 340.0).abs() < 4.0 && (part.height() - 340.0).abs() < 4.0, "{part:?}");
        assert!(part.contains_rect(knob));
        for k in 150..300 {
            square.step(screen, rest, to, Some((Rect::from_center_size(to, Vec2::splat(28.0)), 1.0)), false, &[], k as f64 / 60.0);
        }
        assert!((square.z - 1.0).abs() < 0.02, "{}", square.z);
        // Over: back to the canvas's middle, the whole height again.
        for _ in 0..150 {
            t += 1.0 / 60.0;
            cam.step(screen, rest, to, None, false, &[], t);
        }
        assert_eq!(cam.z, 1.0);
        assert!(cam.part(screen).center().distance(Shape::Vertical.rest(screen, canvas).center()) < 1.0);
        // Each shape's frame is as much of the window as has that shape,
        // and its words keep clear of the top and the foot of a vertical
        // one, where a phone's app has its own.
        assert_eq!(Shape::Window.frame(screen), screen.size());
        assert_eq!(Shape::Square.frame(screen), Vec2::new(900.0, 900.0));
        assert_eq!(Shape::Portrait.frame(screen), Vec2::new(720.0, 900.0));
        let (a, b) = Shape::Vertical.clear(0.2);
        assert!(a == 0.2 && b < 0.82 && b - a > 0.35, "{a} {b}");
        for s in Shape::ALL {
            assert_eq!(Shape::from_key(s.key()), Some(s));
        }
    }

    #[test]
    fn a_vertical_video_has_the_design_fitted_to_its_frame() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        play(&mut h, 3000);
        assert!(h.state().teach.finished());
        // The shape is chosen from the Video button's menu, the one used
        // last marked.
        h.state_mut().prefs.teach_shape = Shape::Vertical;
        h.run_steps(2);
        h.get_by_label("Video…").click();
        h.run_steps(4);
        for name in ["As the window", "Square  1:1", "Portrait  4:5", "Vertical  9:16"] {
            assert!(h.query_by_label(name).is_some(), "{name}");
        }
        // The menu is the bar's own: the bar stays where it is while it's
        // open, not sent back and forth out of its way.
        let bar = |h: &Harness<'_, Studio>| h.state().teach.open.as_ref().unwrap().bar;
        let at = bar(&h);
        for _ in 0..6 {
            h.step();
            assert_eq!(bar(&h), at);
        }
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        let before = h.state().ws.view;
        let path = scratch_video("sun-vertical.gif");
        h.state_mut().teach_film(path.clone());
        for _ in 0..400 {
            h.step();
            if matches!(h.state().teach.film.as_ref().map(|f| f.stage), Some(Stage::Rolling)) {
                break;
            }
        }
        // The design is in the frame, between the lesson's name and the
        // step's words: smaller than it was, fitted to the canvas.
        let screen = h.ctx.content_rect();
        let canvas = h.state().ws.canvas_rect;
        let zone = h.state().teach.film_zone(screen, canvas).expect("a zone");
        let frame = Shape::Vertical.rest(screen, canvas);
        assert!(frame.contains_rect(zone) && canvas.contains_rect(zone));
        let (view, b) = (h.state().ws.view, h.state().design_bounds());
        let drawn = Rect::from_two_pos(view.to_screen(canvas, b.min), view.to_screen(canvas, b.max));
        assert!(zone.contains_rect(drawn), "{drawn:?} in {zone:?}");
        assert!((drawn.center().x - frame.center().x).abs() < 2.0);
        assert!(view.scale < before.scale);
        // The frame is 9:16 to the end, and when it's over the view is as
        // it was.
        for _ in 0..6000 {
            h.step();
            let Some(f) = &h.state().teach.film else { break };
            let part = f.cam.part(screen);
            assert!(screen.expand(0.01).contains_rect(part), "{part:?}");
            assert!((part.width() / part.height() - 9.0 / 16.0).abs() < 1e-3);
        }
        assert!(h.state().teach.film.is_none() && h.state().teach.finished());
        let after = h.state().ws.view;
        assert_eq!((after.center, after.scale), (before.center, before.scale));
        for _ in 0..500 {
            h.step();
            if h.state().teach.film_saving.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // And the file is a vertical video's size.
        let d = gif::DecodeOptions::new().read_info(std::fs::File::open(&path).unwrap()).unwrap();
        assert_eq!((d.width(), d.height()), (720, 1280));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn escape_stops_a_video_and_keeps_the_lesson() {
        let mut h = harness();
        teach(&mut h, sun_lesson());
        play(&mut h, 3000);
        let path = scratch_video("stopped.gif");
        h.state_mut().teach_film(path.clone());
        for _ in 0..400 {
            h.step();
            if matches!(h.state().teach.film.as_ref().map(|f| f.stage), Some(Stage::Rolling)) {
                break;
            }
        }
        h.run_steps(20);
        h.key_press(Key::Escape);
        h.run_steps(3);
        let s = h.state();
        assert!(s.teach.film.is_none() && s.teach.film_saving.is_none());
        assert!(s.teach.is_open(), "the lesson is still there");
        assert!(!s.teach.acting());
        assert!(h.query_by_label("Video…").is_some());
        for _ in 0..200 {
            if !path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!path.exists());
        // Closing the lesson drops a video too; and none is made beside
        // the person's own design, or while the teacher is at work.
        h.state_mut().teach_film(scratch_video("closed.gif"));
        h.run_steps(2);
        h.state_mut().teach_end();
        h.run_steps(2);
        assert!(h.state().teach.film.is_none());
        teach(&mut h, sun_lesson());
        h.run_steps(30);
        assert!(h.state().teach.acting());
        h.state_mut().teach_film(scratch_video("busy.gif"));
        assert!(h.state().teach.film.is_none());
    }

    /// Objects of several stitch types selected: the Stitch panel has
    /// none of their settings, and an agent that goes to one is told why
    /// (in the step that stops, in what's on screen, and, beside the
    /// person's own design, of what their side still has selected).
    #[test]
    fn a_setting_asked_for_with_several_stitch_types_selected_says_why() {
        let mut h = harness();
        let at = |h: &Harness<'_, Studio>, n: &str| h.state().ed.names.iter().position(|x| x == n).unwrap();
        let (sun, disc) = (at(&h, "sun"), at(&h, "disc"));
        h.state_mut().ed.doc.shapes[sun].params.kind = Some(zigzag::params::Kind::Fill);
        h.state_mut().ed.doc.shapes[disc].params.kind = Some(zigzag::params::Kind::Satin);
        h.state_mut().set_selection(&[sun, disc]);
        h.run_steps(8);
        let (n, kinds) = h.state().teach_mixed().expect("two types");
        assert_eq!((n, kinds.as_str()), (2, "Fill, Satin"));
        let angle = json!({ "click": { "label": "Angle", "panel": "Stitch", "kind": "field" } });
        // The step that goes to a setting stops, and says what to do.
        teach(&mut h, json!({ "steps": [{ "say": "Its angle.", "do": [angle.clone()] }] }));
        play(&mut h, 3000);
        let said = h.state().teach.failure().expect("no Angle to click").to_string();
        assert!(said.starts_with("Step 1 couldn't be shown: nothing called \"Angle\" is on screen in the Stitch panel. 2 objects of different stitch types are selected (Fill, Satin)"), "{said}");
        assert!(said.contains("Multiple") && said.contains("Select the one object first"), "{said}");
        h.state_mut().teach_end();
        h.run_steps(3);
        // What's on screen says it too, before a lesson is written.
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "gui_guide".into(),
            args: json!({ "topic": "screen" }),
            reply: tx,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        h.state_mut().teach_look(call, std::time::Instant::now());
        h.run_steps(6);
        let r = rx.try_recv().expect("answered");
        let crate::mcp::Content::Text(t) = &r.content[0] else { panic!() };
        let v: Value = serde_json::from_str(t).unwrap();
        assert!(v["selected_note"].as_str().is_some_and(|n| n.contains("2 objects of different stitch types")), "{t}");
        // With the one object selected first, the lesson is shown; and so
        // it is for two of one type.
        h.state_mut().set_selection(&[sun, disc]);
        h.run_steps(4);
        teach(&mut h, json!({ "steps": [{ "say": "The sun alone, and its angle.", "do": [{ "click": { "object": "sun" } }, angle.clone()] }] }));
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!(h.state().sel_indices(), vec![sun]);
        h.state_mut().teach_end();
        h.state_mut().ed.doc.shapes[disc].params.kind = Some(zigzag::params::Kind::Fill);
        h.state_mut().set_selection(&[sun, disc]);
        h.run_steps(8);
        assert!(h.state().teach_mixed().is_none());
        teach(&mut h, json!({ "steps": [{ "say": "Their angle.", "do": [angle] }] }));
        play(&mut h, 4000);
        assert_eq!(h.state().teach.failure(), None);
    }

    #[test]
    fn beside_their_design_the_agent_hears_what_their_side_has_selected() {
        use std::time::{Duration, Instant};
        let mut h = harness();
        let at = |h: &Harness<'_, Studio>, n: &str| h.state().ed.names.iter().position(|x| x == n).unwrap();
        let (sun, disc) = (at(&h, "sun"), at(&h, "disc"));
        h.state_mut().ed.doc.shapes[disc].params.kind = Some(zigzag::params::Kind::Satin);
        h.state_mut().ed.doc.shapes[sun].params.kind = Some(zigzag::params::Kind::Fill);
        h.state_mut().set_selection(&[sun, disc]);
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        h.run_steps(8);
        let lesson = json!({ "steps": [
            { "say": "The sun alone.", "do": [{ "click": { "object": "sun" } }, { "point": { "label": "Angle", "panel": "Stitch", "kind": "field" } }] },
            { "say": "Its angle.", "do": [{ "click": { "label": "Angle", "panel": "Stitch", "kind": "field" } }, { "type": "30" }] }
        ] });
        teach(&mut h, lesson.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let call = crate::mcp::Call {
            name: "teach".into(),
            args: lesson,
            reply: tx,
            deadline: Instant::now() + Duration::from_secs(120),
            panel: false,
            remote: None,
        };
        h.state_mut().teach.parked = Some(Parked { call, at: Instant::now() });
        wait(&mut h);
        assert_eq!(h.state().teach.failure(), None, "the copy's one object is selected by the step");
        let r = rx.try_recv().expect("answered when the person's turn comes");
        let crate::mcp::Content::Text(t) = &r.content[0] else { panic!() };
        assert!(t.contains("open beside the person's own design"), "{t}");
        assert!(t.contains("On their own design 2 objects of different stitch types are still selected"), "{t}");
        assert_eq!(h.state().sel_indices().len(), 2, "theirs is as they had it");
    }

    /// A lesson plays through by itself, beside the person's design too;
    /// paused from the bar, the step it's showing is finished and the
    /// teacher waits there, and Play goes on.
    #[test]
    fn a_lesson_plays_through_unless_its_paused() {
        let two = || {
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "A copy of it.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] })
        };
        // As it comes: played through, on the design.
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        teach(&mut h, two());
        play(&mut h, 6000);
        assert!(h.state().teach.finished() && h.state().teach.failure().is_none());
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        h.state_mut().teach_end();
        // Beside their own design: played through on the copy, theirs
        // as it was.
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        teach(&mut h, two());
        assert!(h.state().teach.beside());
        for _ in 0..8000 {
            h.step();
            let t = &h.state().teach;
            if t.finished() && !t.copy_in_front() || t.failure().is_some() {
                break;
            }
            assert!(!t.waiting(), "no turn of theirs between the steps");
        }
        h.run_steps(3);
        let s = h.state();
        assert!(s.teach.finished() && s.teach.failure().is_none());
        assert_eq!(s.ed.doc.shapes.len(), n, "theirs");
        assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 1, "the copy");
        h.state_mut().teach_end();
        // Paused while a step is shown: stopped where it is, the pointer
        // still, the step not finished; Play, and it goes on from there.
        let mut h = harness();
        teach(&mut h, two());
        h.run_steps(5);
        assert!(h.state().teach.acting());
        h.get_by_label("Pause Lesson").click();
        h.run_steps(2);
        let (at, pointer) = {
            let r = h.state().teach.open.as_ref().unwrap();
            (r.at, r.pointer)
        };
        h.run_steps(240);
        let s = h.state();
        let r = s.teach.open.as_ref().unwrap();
        assert!(s.teach.acting() && r.at == at && r.pointer == pointer && s.ed.doc.shapes.len() == n, "nothing moved while paused");
        assert!(h.query_by_label("Play Lesson").is_some());
        h.get_by_label("Play Lesson").click();
        play(&mut h, 6000);
        assert!(h.state().teach.finished());
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
    }

    /// Split pressed in the middle of a step, the lesson playing or
    /// paused: the step starts again on the teacher's copy, the person's
    /// design left as it was before it; and pressed again in the middle of
    /// one, the lesson goes on on their design.
    #[test]
    fn split_can_be_pressed_in_the_middle_of_a_step() {
        let lesson = || {
            json!({ "steps": [
                { "say": "A copy of the sun, after a good look at it first.", "do": [
                    { "point": { "object": "sun" }, "tip": "A long note to read, so that the step lasts a while before it copies anything." },
                    { "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }
                ] },
                { "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] })
        };
        for paused in [false, true] {
            let mut h = harness();
            let n = h.state().ed.doc.shapes.len();
            teach(&mut h, lesson());
            h.run_steps(20);
            assert!(h.state().teach.acting());
            if paused {
                h.get_by_label("Pause Lesson").click();
                h.run_steps(2);
            }
            h.get_by_label("Split").click();
            h.run_steps(3);
            assert!(h.state().teach.beside(), "split at once (paused: {paused})");
            if paused {
                h.get_by_label("Play Lesson").click();
            }
            for _ in 0..8000 {
                h.step();
                let t = &h.state().teach;
                if t.finished() && !t.copy_in_front() || t.failure().is_some() {
                    break;
                }
            }
            h.run_steps(3);
            let s = h.state();
            assert!(s.teach.finished() && s.teach.failure().is_none(), "{:?}", s.teach.failure());
            assert_eq!(s.ed.doc.shapes.len(), n, "theirs as it was (paused: {paused})");
            assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n + 2, "both copies on the teacher's side");
            h.state_mut().teach_end();
        }
    }

    /// Update, on their side of a split: their design made the teacher's
    /// copy as it is, an edit of theirs that Undo takes back.
    #[test]
    fn update_makes_their_side_the_teachers() {
        let mut h = harness();
        h.state_mut().teach.beside_next = true;
        let n = h.state().ed.doc.shapes.len();
        teach(&mut h, json!({ "steps": [{ "say": "A copy of the sun.", "do": [{ "click": { "object": "sun" } }, { "menu": "Edit > Duplicate" }] }] }));
        for _ in 0..8000 {
            h.step();
            let t = &h.state().teach;
            if t.finished() && !t.copy_in_front() || t.failure().is_some() {
                break;
            }
        }
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n, "theirs as it was");
        h.get_by_label("Update").click();
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1, "theirs made the teacher's");
        h.state_mut().run_action(Action::Undo);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), n, "and taken back");
        h.state_mut().teach_end();
    }

    /// End keeps the work that's the person's: beside their own design,
    /// what they did on their side (the teacher's copy goes); on the
    /// design itself, what the teacher did there.
    #[test]
    fn end_keeps_their_own_work_beside_the_design_and_the_teachers_on_it() {
        let two = || {
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "click": { "object": "sun" } }] },
                { "say": "A copy of it.", "do": [{ "menu": "Edit > Duplicate" }] },
                { "say": "And another.", "do": [{ "menu": "Edit > Duplicate" }] }
            ] })
        };
        // Beside: they take the disc out on their side while the teacher
        // waits, then End while the teacher is at the next step.
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        teach(&mut h, two());
        wait(&mut h);
        assert!(h.state().teach.waiting() && !h.state().teach.copy_in_front());
        let disc = h.state().ed.names.iter().position(|x| x == "disc").unwrap();
        h.state_mut().set_selection(&[disc]);
        h.state_mut().run_action(Action::Delete);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n - 1);
        h.state_mut().teach_next();
        for _ in 0..600 {
            h.step();
            if h.state().teach.copy_in_front() && matches!(h.state().teach.open.as_ref().map(|r| &r.state), Some(State::Acting(_))) {
                break;
            }
        }
        assert!(h.state().teach.copy_in_front(), "the teacher's copy has the window");
        h.get_by_label("End the lesson").click();
        h.run_steps(4);
        let s = h.state();
        assert!(!s.teach.is_open() && !s.teach.beside());
        assert_eq!(s.ed.doc.shapes.len(), n - 1, "what they did on their side is kept; the copy's steps aren't theirs");
        assert!(!s.ed.names.iter().any(|x| x == "disc"));
        assert!(s.ed.modified, "and is theirs to save");
        h.state_mut().run_action(Action::Undo);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), n, "with their own undo");
        // On the design itself: what the teacher did stays when the
        // lesson is ended part way, theirs to undo.
        let mut h = harness();
        h.state_mut().teach.start_paused = true;
        teach(&mut h, two());
        wait(&mut h);
        h.state_mut().teach_next();
        wait(&mut h);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
        h.get_by_label("End the lesson").click();
        h.run_steps(4);
        let s = h.state();
        assert!(!s.teach.is_open());
        assert_eq!(s.ed.doc.shapes.len(), n + 1, "the teacher's work is kept");
        assert!(s.ed.modified);
        h.state_mut().run_action(Action::Undo);
        h.run_steps(2);
        assert_eq!(h.state().ed.doc.shapes.len(), n);
    }

    /// Beside their own design each side has its own tool in hand and its
    /// own path under the Pen: what the person has begun on their side is
    /// still theirs after the teacher's turn, whatever tool the teacher
    /// took on its copy, and after End.
    #[test]
    fn each_side_of_a_split_keeps_its_own_tool_and_the_path_its_drawing() {
        let click = |h: &mut Harness<'_, Studio>, fx: f32, fy: f32| {
            let c = h.state().ws.canvas_rect;
            let at = Pos2::new(c.left() + c.width() * fx, c.top() + c.height() * fy);
            h.hover_at(at);
            h.run_steps(2);
            h.drag_at(at);
            h.run_steps(1);
            h.drop_at(at);
            h.run_steps(3);
        };
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        h.state_mut().teach.beside_next = true;
        h.state_mut().teach.start_paused = true;
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Click the sun.", "do": [{ "tool": "Select" }, { "click": { "object": "sun" } }] },
                { "say": "The hand, to look round.", "do": [{ "tool": "Hand" }] },
                { "say": "Select again, and a copy.", "do": [{ "tool": "Select" }, { "menu": "Edit > Duplicate" }] }
            ] }),
        );
        wait(&mut h);
        // Their turn: three points of a path with the Pen, not finished.
        h.state_mut().set_tool(Tool::Pen);
        h.run_steps(3);
        click(&mut h, 0.80, 0.80);
        click(&mut h, 0.90, 0.85);
        click(&mut h, 0.85, 0.92);
        assert_eq!((h.state().ws.view_tools.pen.len(), h.state().ed.doc.shapes.len()), (3, n));
        // The teacher's: with its own tool, and no path of theirs in it.
        h.state_mut().teach_next();
        for _ in 0..600 {
            h.step();
            if h.state().teach.copy_in_front() && h.state().teach.split.as_ref().is_some_and(|s| s.frames > 2) {
                break;
            }
        }
        assert!(h.state().teach.copy_in_front());
        assert_eq!(h.state().ws.tool, Tool::Select, "the teacher's, as its last step left it");
        assert!(h.state().ws.view_tools.pen.is_empty(), "their path isn't the copy's");
        wait(&mut h);
        let s = h.state();
        assert!(s.teach.failure().is_none() && s.teach.waiting() && !s.teach.copy_in_front());
        assert_eq!(s.ws.tool, Tool::Pen, "theirs again, though the teacher took the Hand");
        assert_eq!((s.ws.view_tools.pen.len(), s.ed.doc.shapes.len()), (3, n), "and their path as far as they'd drawn it");
        assert_eq!(s.teach.split.as_ref().unwrap().other.doc.shapes.len(), n, "none of it went to the copy");
        // End, pressed while the teacher is at its next step: still theirs.
        h.state_mut().teach_next();
        for _ in 0..600 {
            h.step();
            if h.state().teach.copy_in_front() && matches!(h.state().teach.open.as_ref().map(|r| &r.state), Some(State::Acting(_))) {
                break;
            }
        }
        assert!(h.state().teach.copy_in_front());
        h.get_by_label("End the lesson").click();
        h.run_steps(4);
        let s = h.state();
        assert!(!s.teach.is_open() && !s.teach.beside());
        assert_eq!((s.ws.tool, s.ws.view_tools.pen.len(), s.ed.doc.shapes.len()), (Tool::Pen, 3, n));
        // Finished by them, it's an object of their design.
        h.state_mut().finish_pen(false);
        h.run_steps(3);
        assert_eq!(h.state().ed.doc.shapes.len(), n + 1);
    }

    /// On the design itself, a path the teacher was part way through when
    /// the lesson is ended isn't lost: it's kept as far as it was drawn.
    #[test]
    fn a_path_the_teacher_was_drawing_is_kept_when_the_lesson_is_ended() {
        let mut h = harness();
        let n = h.state().ed.doc.shapes.len();
        h.state_mut().set_selection(&[]);
        h.run_steps(2);
        teach(
            &mut h,
            json!({ "steps": [{ "say": "Draw.", "do": [
                { "tool": "Pen" },
                { "click": { "mm": [-8, -8] } },
                { "click": { "mm": [-2, -6] } },
                { "click": { "mm": [-5, -1] } }
            ] }] }),
        );
        play(&mut h, 8000);
        assert_eq!(h.state().teach.failure(), None);
        assert_eq!((h.state().ws.view_tools.pen.len(), h.state().ed.doc.shapes.len()), (3, n), "not finished yet");
        h.get_by_label("End the lesson").click();
        h.run_steps(4);
        let s = h.state();
        assert!(!s.teach.is_open());
        assert_eq!(s.ws.tool, Tool::Select, "the tool they had");
        assert_eq!(s.ed.doc.shapes.len(), n + 1, "and the teacher's path, kept as an object");
    }

    fn harness_of<'a>(file: &str) -> Harness<'a, Studio> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples").join(file);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), Studio::with_file(Some(path), None));
        h.run_steps(6);
        h
    }

    #[test]
    fn a_row_far_down_the_sequence_is_scrolled_to_and_clicked() {
        let mut h = harness_of("bench-grid.svg");
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.run_steps(30);
        assert!(h.state().dock.showing(PanelId::Sequence));
        // A layer whose row isn't among the ones the list has room for.
        let out: Vec<String> =
            h.state().ed.names.iter().filter(|n| h.query_by_label(n.as_str()).is_none()).cloned().collect();
        assert!(out.len() > 5, "most of the list is out of sight: {out:?}");
        let name = out.last().unwrap().clone();
        teach(&mut h, json!({ "steps": [{ "say": "This one.", "do": [{ "click": { "layer": name } }] }] }));
        play(&mut h, 4000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let i = s.ed.names.iter().position(|n| *n == name).unwrap();
        assert_eq!(s.sel_indices(), vec![i], "its row was clicked");
        assert_eq!(s.teach.forced, 0, "by the pointer");
        assert!(h.query_by_label(name.as_str()).is_some(), "and is in sight");
    }

    #[test]
    fn a_row_under_a_closed_color_block_is_opened_to() {
        let mut h = harness_of("bench-grid.svg");
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Sequence);
        h.run_steps(30);
        // Every block closed: no layer has a row.
        let firsts: Vec<String> = h.state().ed.doc.shapes.iter().map(|s| s.uid.to_string()).collect();
        h.state_mut().dock_ui.closed_blocks.extend(firsts);
        h.run_steps(4);
        let name = h.state().ed.names.last().unwrap().clone();
        assert!(h.query_by_label(name.as_str()).is_none());
        teach(&mut h, json!({ "steps": [{ "say": "This one.", "do": [{ "click": { "layer": name } }] }] }));
        play(&mut h, 4000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        let i = s.ed.names.iter().position(|n| *n == name).unwrap();
        assert_eq!(s.sel_indices(), vec![i]);
    }

    #[test]
    fn a_row_in_a_closed_group_is_opened_to_in_layers() {
        let mut h = harness_of("groups.svg");
        h.state_mut().dock.active[PanelId::Objects.index()] = Some(PanelId::Objects);
        h.state_mut().layout.expanded.clear();
        h.state_mut().layout.open_runs.clear();
        h.run_steps(6);
        // One inside a group: its row isn't listed while the group's shut.
        let (i, name) = {
            let s = h.state();
            let i = s.ed.doc.shapes.iter().position(|x| !x.groups.is_empty()).expect("a grouped object");
            (i, s.ed.names[i].clone())
        };
        assert_eq!(h.query_all_by_label(name.as_str()).count(), 0, "{name} is under a closed group");
        teach(&mut h, json!({ "steps": [{ "say": "This one.", "do": [{ "click": { "layer": name } }] }] }));
        play(&mut h, 4000);
        let s = h.state();
        assert_eq!(s.teach.failure(), None);
        assert_eq!(s.sel_indices(), vec![i]);
    }

    #[test]
    fn a_lesson_that_names_no_object_of_the_design_isnt_started() {
        let mut h = harness();
        let ask = |h: &mut Harness<'_, Studio>, lesson: Value| h.state_mut().run_tool("teach", &lesson);
        // Its second step clicks something that isn't there: said before
        // anything is shown.
        let r = ask(
            &mut h,
            json!({ "steps": [
                { "say": "The Select tool.", "do": [{ "tool": "Select" }] },
                { "say": "This one.", "do": [{ "click": { "layer": "trace 25" } }, { "menu": "Edit › Copy" }] },
            ] }),
        );
        assert!(r.is_error);
        let said = format!("{:?}", r.content);
        assert!(said.contains("step 2, action 1") && said.contains("trace 25"), "{said}");
        assert!(said.contains("None of the lesson has been shown"), "{said}");
        assert!(!h.state().teach.is_open(), "no lesson opened");
        // Zoomed to, dragged from, pointed at: the same.
        for act in [
            json!({ "zoom": { "object": "nobody" } }),
            json!({ "point": { "connection": "nobody" } }),
            json!({ "drag": { "from": { "object": "nobody" }, "to": { "mm": [0, 0] } } }),
        ] {
            let r = ask(&mut h, json!({ "steps": [{ "say": "Look.", "do": [act.clone()] }] }));
            assert!(r.is_error, "{act}");
        }
        assert!(!h.state().teach.is_open());
        // After a step that may have made it (a command, something drawn,
        // a name typed), a name is found when its step comes.
        let r = ask(
            &mut h,
            json!({ "steps": [
                { "say": "Copy it.", "do": [{ "menu": "Edit › Select All" }, { "menu": "Edit › Duplicate" }] },
                { "say": "The copy.", "do": [{ "point": { "object": "a copy that will be" } }] },
            ] }),
        );
        assert!(!r.is_error, "{:?}", r.content);
        assert!(h.state().teach.is_open());
    }

    #[test]
    fn mid_step_freeze_clears_on_back_replay_and_from_and_ask_ignores_other_tabs() {
        let mut h = harness();
        teach(
            &mut h,
            json!({ "steps": [
                { "say": "Look at Stitch.", "do": [{ "point": { "label": "Stitch panel" }, "tip": "A long note to read while pausing mid-step." }] },
                { "say": "Look again.", "do": [{ "point": { "label": "Stitch panel" } }] },
            ] }),
        );
        h.run_steps(20);
        assert!(h.state().teach.acting());
        h.state_mut().teach_play(false);
        assert!(h.state().teach.frozen(), "mid-step pause freezes the step");
        assert!(h.state().teach.acting(), "acting stays true while frozen");
        // Replay clears `frozen` so the lesson is not wedged.
        h.state_mut().teach_replay();
        assert!(!h.state().teach.frozen());
        // Freeze again and verify `teach(from: 1)` clears `frozen`.
        h.run_steps(20);
        h.state_mut().teach_play(false);
        assert!(h.state().teach.frozen());
        let r = h.state_mut().run_tool(
            "teach",
            &json!({ "from": 1, "steps": [{ "say": "Updated.", "do": [{ "point": { "label": "Stitch panel" } }] }] }),
        );
        assert!(!r.is_error, "{:?}", r.content);
        assert!(!h.state().teach.frozen());
        // While away on another tab, `teach_ask_tick` must not consume replies from that tab's agent.
        let start = h.state().agent.log.len();
        h.state_mut().teach.away = true;
        h.state_mut().teach.ask.waiting = Some(("why?".into(), start));
        h.state_mut().agent.log.push(crate::agent::Entry::Said("Other tab reply".into()));
        h.state_mut().teach_ask_tick();
        assert!(h.state().teach.ask.reply.is_none());
        assert!(h.state().teach.ask.waiting.is_some());
        h.state_mut().teach.away = false;
        h.state_mut().teach_end();
    }
}
