//! Every menu command in one place. The same list drives the macOS menu bar,
//! the in-window menus on other systems, and keyboard shortcuts.

use crate::app::{History, Studio, Tool};
use crate::dock::PanelId;
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use zigzag::document::{Pathfinder, Sewn};
use zigzag::geom::{rotate_about, scale_about, translation};
use zigzag::i18n::tr;
use zigzag::params::Kind;
use zigzag::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Stitch › Route Thread Along Path, Edit Thread Route, Clear Thread Route.
    RouteThread,
    /// Object › Create Pattern….
    CreatePattern,
    EditRoute,
    ClearRoute,
    New,
    Open,
    /// File › Open Recent: the file at this place in the list (see
    /// `recent.rs`), and Clear Menu at its foot.
    OpenRecent(usize),
    ClearRecent,
    /// File › Open Recent › Show More…: the designs window on its Recent tab.
    ShowRecent,
    /// File › Close: the tab in front (asks first if it has unsaved changes).
    CloseTab,
    NextTab,
    PreviousTab,
    Place,
    ImportReference,
    Save,
    SaveAs,
    Export(&'static str),
    /// File › Print › Worksheet: the worksheet opened in the browser, which
    /// prints it or saves it as a PDF.
    PrintWorksheet,
    /// File › Print › Template…: a sheet at actual size to place the hoop by.
    PrintTemplate,
    /// File › Export › Export Names…: one machine file for each name on a list,
    /// set in the design's text (see `personalise`).
    ExportNames,
    /// The design at the size of each hoop chosen, in one zip (see
    /// `sizes`).
    ExportSizes,
    ExportTestRegion,
    /// File › Share…: a page for the design at zigzag.diy.
    Share,
    /// File › Open from Cloud…: your designs kept online, in your zigzag.diy account.
    OpenFromCloud,
    /// File › Browse…: the embroidery files on this computer, as pictures.
    Browse,
    /// File › Save to Cloud: the design in front, into it.
    SaveToCloud,
    SendToMachine,
    /// File › Export's first row: the file the document's machine reads
    /// (see `machine_export`).
    ExportForMachine,
    Undo,
    Redo,
    Copy,
    Paste,
    /// Edit › Paste in Front, in Back and in Place (Illustrator's, by
    /// VectorCraft's rules): the copy where the original was, sewn just
    /// after the selection, just before it, or last.
    PasteInFront,
    PasteInBack,
    PasteInPlace,
    Duplicate,
    Delete,
    SelectAll,
    Deselect,
    Kind(Kind),
    FlipH,
    FlipV,
    RotateLeft,
    RotateRight,
    CenterInHoop,
    FitToHoop,
    BringToFront,
    BringForward,
    SendBackward,
    SendToBack,
    /// Object › Group / Ungroup: a group made of the selection, or the
    /// selection taken out of its group.
    Group,
    Ungroup,
    /// Object › Rename (F2): the name of the object or group selected as a
    /// field in Layers.
    Rename,
    GroupColors,
    RecolorArtwork,
    AddText,
    FontExplorer,
    Tool(Tool),
    ToggleGrid,
    ToggleSnapToGrid,
    ToggleRulers,
    ToggleGuides,
    LockGuides,
    ToggleSmartGuides,
    /// Show lengths in this unit (View › Units).
    Units(crate::units::Unit),
    /// The contextual task bar under the selection.
    ToggleTaskBar,
    /// Collapse the right dock to icons (or expand it).
    IconicPanels,
    /// Put every panel back where it started.
    ResetPanels,
    /// Show the prompt bar and put the cursor in it.
    AskAgent,
    /// Open the issues list (in the status bar).
    ShowIssues,
    TransformAgain,
    /// Object › Rotate…: the Rotate tool's window, for an exact angle.
    RotateDialog,
    Pathfinder(zigzag::document::Pathfinder),
    /// Object › Pathfinder › Repeat: the last Pathfinder operation again.
    RepeatPathfinder,
    OffsetPath,
    OutlineStroke,
    /// Object › Path › Narrow to Satin Width: a stroke wider in places
    /// than a satin's stitches go, drawn in to that width there.
    NarrowToSatin,
    /// Object › Path › Add Outline: a stroke along a filled shape's edge,
    /// an object of its own to sew.
    AddOutline,
    /// Object › Path › Remove Outline: a shape's outline, taken off.
    RemoveOutline,
    DetachOutline,
    MakeRipple,
    /// Stitch › Break into Columns: a satin shape as the columns it's sewn
    /// as, two-rail satins of their own to adjust.
    BreakIntoColumns,
    BreakApartApplique,
    AddAppliqueAround,
    SewAppliqueTogether,
    SewAppliqueEachPiece,
    FindStitch,
    /// Into the selected object's stitches, to edit its needle points one
    /// by one; and its stitches made from its shape and settings again.
    EditStitches,
    DiscardStitchEdits,
    /// Object › Path › Release Compound Path: one object per separate shape.
    ReleaseCompound,
    SimplifyPath,
    /// Object › Distort & Transform: one of Illustrator's seven effects,
    /// kept live with the paths it distorts.
    Distort(zigzag::distort::Kind),
    /// Object › Distort & Transform › Remove Effect.
    RemoveEffect,
    /// Stitch › Simplify Design…: fewer threads, small details and trims.
    SimplifyDesign,
    /// Stitch › Fix Issues: every issue's first fix made, as the Issues
    /// list's Fix All does (see `Studio::auto_fix_issues`).
    FixIssues,
    RoundCorners,
    /// Edit › Copy / Paste Stitch Settings (Ink/Stitch's Duplicate Params).
    CopySettings,
    PasteSettings,
    /// Edit › Select Same Stitch Type.
    SelectSameKind,
    /// Object › Path › Reverse Direction: sew the selection's paths the
    /// other way (a satin from its other end).
    ReversePath,
    /// Object › Path › Merge Run Segments: touching running-stitch pieces
    /// in one thread become one object.
    MergeRuns,
    /// Stitch › Test Swatches….
    TestSwatches,
    /// Type › Create Outlines: lettering into plain paths.
    CreateOutlines,
    /// Type › Convert to Text: outlines made from text back into text.
    ConvertToText,
    /// Type › Change Case.
    ChangeCase(zigzag::document::Case),
    /// Type › Align.
    AlignText(zigzag::document::Align),
    /// Type › Type on a Path: the selected text onto the selected path.
    TypeOnPath,
    CleanUp,
    ToggleShapes,
    /// View › Thread: the view between Shapes and Stitch Lines.
    ShowThread,
    ToggleStitchLines,
    TogglePoints,
    ToggleJumps,
    ToggleSewingArea,
    /// Draw the stitches as realistic thread, or plainly (View ›
    /// Realistic Thread; on the GPU only).
    ToggleRealisticThread,
    /// Show the connections between objects, and a selected fill's
    /// direction line (View › Connections, View › Stitch Direction).
    ToggleEditConnections,
    ToggleEditDirection,
    /// Tint where stitches pile up (View › Density Map).
    ToggleDensity,
    /// Number the objects in sewing order on the canvas.
    ToggleOrder,
    /// Draw the stitches on the GPU (off: egui's painter, as before; for
    /// comparing the two, or a GL driver that gets the shader wrong).
    /// ZigZag › Settings… (in Edit where there's no app menu).
    Settings,
    /// Edit › Keyboard Shortcuts…
    KeyboardShortcuts,
    /// Object › Lock, Unlock All, Hide, Show All (Illustrator's, with
    /// its ⌘2 and ⌘3): what's locked can't be selected on the canvas;
    /// what's hidden isn't shown or sewn.
    Lock,
    UnlockAll,
    Hide,
    ShowAll,
    /// ZigZag › Check for Updates… (in Help where there's no app menu).
    CheckForUpdates,
    /// Help › Report an Issue…: a new issue on GitHub, in the browser.
    ReportIssue,
    /// Help › Contact Support…: a message to ZigZag's people, by way of
    /// zigzag.diy (see `support.rs`).
    ContactSupport,
    /// Help › Getting Started: the beginner's guide on zigzag.diy.
    GettingStarted,
    /// Help › What's New in ZigZag: this version's changes.
    WhatsNew,
    /// Help › Tools Glossary: every tool and stitch type, on zigzag.diy.
    ToolsGlossary,
    /// Help › ZigZag on GitHub: its page there, in the browser.
    GitHub,
    /// Help › Show Crash Logs: the folder they're kept in.
    CrashLogs,
    /// About ZigZag (the app menu's on a Mac, Help's elsewhere).
    About,
    /// Quit ZigZag (the app menu's on a Mac, File's elsewhere): asks
    /// about unsaved changes first.
    Quit,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    ActualSize,
    PlayPause,
    /// View › Previous Stop / Next Stop: the stitch-out's needle to
    /// where a stop begins or ends.
    PrevStop,
    NextStop,
    Panel(PanelId),
    ToggleLeftDock,
    ToggleRightDock,
}

/// A keyboard shortcut. `cmd` is ⌘ on macOS and Ctrl elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sc {
    pub key: Key,
    pub cmd: bool,
    pub shift: bool,
    pub alt: bool,
}

const fn cmd(key: Key) -> Option<Sc> {
    Some(Sc {
        key,
        cmd: true,
        shift: false,
        alt: false,
    })
}
const fn cmd_shift(key: Key) -> Option<Sc> {
    Some(Sc {
        key,
        cmd: true,
        shift: true,
        alt: false,
    })
}
const fn plain(key: Key) -> Option<Sc> {
    Some(Sc {
        key,
        cmd: false,
        shift: false,
        alt: false,
    })
}

impl Sc {
    pub fn egui(&self) -> KeyboardShortcut {
        let mut m = Modifiers::NONE;
        if self.cmd {
            m |= Modifiers::COMMAND;
        }
        if self.shift {
            m |= Modifiers::SHIFT;
        }
        if self.alt {
            m |= Modifiers::ALT;
        }
        KeyboardShortcut::new(m, self.key)
    }
}

pub enum Entry {
    Item(Action, &'static str, Option<Sc>),
    Sep,
    Sub(&'static str, Vec<Entry>),
    /// File › Open Recent: a submenu of the files in `Studio::recent`,
    /// filled in when it's shown (its labels aren't known here).
    Recent,
    /// File › Export's first row: the document's machine, with its file
    /// ("JEF (Janome Memory Craft 550E)…", ⌘E), and a line under it; not
    /// there with no machine whose file is known (see
    /// `Studio::machine_export_label`).
    Machine,
}

/// The machine row's action and shortcut (its label is the machine's).
pub const MACHINE_ITEM: (Action, Option<Sc>) = (Action::ExportForMachine, cmd(Key::E));
/// The machine row's name where one is needed with no machine to name
/// (the menu search, the list of every command).
pub const MACHINE_LABEL: &str = "Your Machine…";

/// The Open Recent submenu's title, and the item that empties it.
pub const RECENT_TITLE: &str = "Open Recent";
pub const CLEAR_RECENT: &str = "Clear Menu";
pub const SHOW_MORE_RECENT: &str = "Show More…";

use Entry::{Item, Sep, Sub};
use Entry::Recent as RecentMenu;
use Entry::Machine as MachineRow;

pub fn menus() -> Vec<(&'static str, Vec<Entry>)> {
    let mut export: Vec<Entry> = vec![MachineRow];
    export.extend(
        zigzag::formats::export_formats()
            .map(|(ext, label)| Item(Action::Export(ext), label, None)),
    );
    export.push(Sep);
    export.push(Item(
        Action::Export("html"),
        "Production Worksheet (HTML)…",
        None,
    ));
    export.push(Sep);
    export.push(Item(Action::ExportTestRegion, "Export Test Area…", None));
    export.push(Item(Action::Export("all"), "Export All Formats…", None));
    export.push(Item(Action::ExportNames, "Export Names…", None));
    export.push(Item(Action::ExportSizes, "Export Sizes…", None));
    let kinds = vec![
        Item(Action::Kind(Kind::Fill), "Fill", plain(Key::F)),
        Item(Action::Kind(Kind::Satin), "Satin", plain(Key::S)),
        Item(Action::Kind(Kind::Run), "Run", plain(Key::R)),
        Item(Action::Kind(Kind::Contour), "Contour Fill", plain(Key::C)),
        Item(Action::Kind(Kind::Blanket), "Blanket", None),
        Item(Action::Kind(Kind::Applique), "Appliqué", None),
        Item(Action::Kind(Kind::Meander), "Meander Fill", None),
        Item(Action::Kind(Kind::Cross), "Cross-Stitch", None),
        Item(Action::Kind(Kind::Tartan), "Tartan", None),
        Item(Action::Kind(Kind::Motif), "Pattern Fill", None),
        Item(Action::Kind(Kind::Couching), "Couching", None),
        Item(Action::Kind(Kind::Manual), "Manual Stitches", None),
        Sep,
        Item(Action::Kind(Kind::Skip), "Don't Stitch", plain(Key::X)),
    ];
    let mut all = vec![
        (
            "File",
            vec![
                Item(Action::New, "New", cmd(Key::N)),
                Item(Action::Open, "Open…", cmd(Key::O)),
                RecentMenu,
                Item(Action::Browse, "Browse…", None),
                Sep,
                // Into the design that's open. (Illustrator's Place, and its
                // key; embroidery software says Import.)
                Item(Action::Place, "Import…", cmd_shift(Key::P)),
                Item(Action::ImportReference, "Import Reference Image…", None),
                Sep,
                Item(Action::CloseTab, "Close", cmd(Key::W)),
                Item(Action::Save, "Save", cmd(Key::S)),
                Item(Action::SaveAs, "Save As…", cmd_shift(Key::S)),
                Sep,
                Item(Action::OpenFromCloud, "Open from Cloud…", None),
                Item(Action::SaveToCloud, "Save to Cloud", None),
                Item(Action::Share, "Share…", None),
                Sub("Export", export),
                Sub(
                    "Print",
                    vec![
                        Item(Action::PrintWorksheet, "Worksheet…", cmd(Key::P)),
                        Item(Action::PrintTemplate, "Template…", None),
                    ],
                ),
                Item(Action::SendToMachine, "Send to Machine…", None),
            ]
            .into_iter()
            // (On a Mac, Quit is in the ZigZag menu: see `native_menu`.)
            .chain(if cfg!(target_os = "macos") {
                vec![]
            } else {
                vec![Sep, QUIT_ITEM]
            })
            .collect(),
        ),
        (
            "Edit",
            vec![
                Item(Action::Undo, "Undo", cmd(Key::Z)),
                Item(Action::Redo, "Redo", cmd_shift(Key::Z)),
                Sep,
                Item(Action::Copy, "Copy", cmd(Key::C)),
                Item(Action::Paste, "Paste", cmd(Key::V)),
                Item(Action::PasteInFront, "Paste in Front", cmd(Key::F)),
                Item(Action::PasteInBack, "Paste in Back", cmd(Key::B)),
                Item(Action::PasteInPlace, "Paste in Place", cmd_shift(Key::V)),
                Item(Action::Duplicate, "Duplicate", None),
                Item(Action::Delete, "Delete", plain(Key::Backspace)),
                Sep,
                Item(Action::CopySettings, "Copy Stitch Settings", None),
                Item(Action::PasteSettings, "Paste Stitch Settings", None),
                Sep,
                Item(Action::SelectAll, "Select All", cmd(Key::A)),
                Item(Action::Deselect, "Deselect All", cmd_shift(Key::A)),
                Item(Action::SelectSameKind, "Select Same Stitch Type", None),
                Sep,
                Sub(
                    "Edit Colors",
                    vec![Item(Action::RecolorArtwork, "Recolor Artwork…", None)],
                ),
                Sep,
                Item(Action::KeyboardShortcuts, "Keyboard Shortcuts…", None),
            ]
            .into_iter()
            // (On a Mac, Settings is in the ZigZag menu: see `native_menu`.)
            .chain(if cfg!(target_os = "macos") {
                vec![]
            } else {
                vec![Sep, SETTINGS_ITEM]
            })
            .collect(),
        ),
        (
            // What a shape is and where it goes. (How it's sewn: Stitch.)
            "Object",
            vec![
                Item(Action::TransformAgain, "Transform Again", cmd(Key::D)),
                // (The Rotate tool is in the tool strip, and the quarter
                // turns in its window and the Transform panel: see
                // `PANEL_ACTIONS`.)
                Item(Action::RotateDialog, "Rotate…", None),
                Item(Action::FlipH, "Flip Horizontal", None),
                Item(Action::FlipV, "Flip Vertical", None),
                Item(Action::CenterInHoop, "Center in Hoop", None),
                Item(Action::FitToHoop, "Fit to Hoop", None),
                Sep,
                Item(Action::Group, "Group", cmd(Key::G)),
                Item(Action::Ungroup, "Ungroup", cmd_shift(Key::G)),
                Item(Action::Rename, "Rename", plain(Key::F2)),
                Sep,
                Item(Action::Lock, "Lock", cmd(Key::Num2)),
                Item(Action::UnlockAll, "Unlock All", None),
                Item(Action::Hide, "Hide", cmd(Key::Num3)),
                Item(Action::ShowAll, "Show All", None),
                Sep,
                Sub(
                    "Path",
                    vec![
                        Item(Action::OffsetPath, "Offset Path…", None),
                        Item(Action::AddOutline, "Add Outline", None),
                        Item(Action::DetachOutline, "Detach Outline", None),
                        Item(Action::MakeRipple, "Ripple Between Lines", None),
                        Item(Action::RemoveOutline, "Remove Outline", None),
                        Item(Action::OutlineStroke, "Outline Stroke", None),
                        Item(Action::NarrowToSatin, "Narrow to Satin Width", None),
                        Item(Action::ReleaseCompound, "Release Compound Path", None),
                        Item(Action::MergeRuns, "Merge Run Segments", cmd_shift(Key::J)),
                        Item(Action::SimplifyPath, "Simplify…", None),
                        Item(Action::RoundCorners, "Round Corners…", None),
                        Item(Action::ReversePath, "Reverse Direction", None),
                        Sep,
                        Item(Action::CleanUp, "Clean Up…", None),
                    ],
                ),
                Sub(
                    "Pathfinder",
                    Pathfinder::SHAPE_MODES
                        .iter()
                        .map(|&op| Item(Action::Pathfinder(op), op.label(), None))
                        .chain([Sep])
                        .chain(
                            Pathfinder::PATHFINDERS
                                .iter()
                                .map(|&op| Item(Action::Pathfinder(op), op.label(), None)),
                        )
                        .chain([
                            Sep,
                            Item(
                                Action::RepeatPathfinder,
                                "Repeat Pathfinder",
                                cmd(Key::Num4),
                            ),
                        ])
                        .collect(),
                ),
                Sub(
                    "Distort & Transform",
                    zigzag::distort::Kind::ALL
                        .iter()
                        .map(|&k| Item(Action::Distort(k), crate::distort::menu_label(k), None))
                        .chain([Sep, Item(Action::RemoveEffect, "Remove Effect", None)])
                        .collect(),
                ),
                Item(Action::CreatePattern, "Create Pattern…", None),
            ],
        ),
        (
            "Type",
            vec![
                Item(Action::AddText, "Add Text…", None),
                Item(Action::FontExplorer, "Font Explorer…", None),
                Item(Action::TypeOnPath, "Type on a Path", None),
                Sep,
                Sub(
                    "Change Case",
                    vec![
                        Item(
                            Action::ChangeCase(zigzag::document::Case::Upper),
                            "UPPERCASE",
                            None,
                        ),
                        Item(
                            Action::ChangeCase(zigzag::document::Case::Lower),
                            "lowercase",
                            None,
                        ),
                        Item(
                            Action::ChangeCase(zigzag::document::Case::Title),
                            "Title Case",
                            None,
                        ),
                        Item(
                            Action::ChangeCase(zigzag::document::Case::AsTyped),
                            "As Typed",
                            None,
                        ),
                    ],
                ),
                Sub(
                    "Align",
                    vec![
                        Item(
                            Action::AlignText(zigzag::document::Align::Left),
                            "Left",
                            None,
                        ),
                        Item(
                            Action::AlignText(zigzag::document::Align::Center),
                            "Center",
                            None,
                        ),
                        Item(
                            Action::AlignText(zigzag::document::Align::Right),
                            "Right",
                            None,
                        ),
                    ],
                ),
                Sep,
                Item(Action::CreateOutlines, "Create Outlines", cmd_shift(Key::O)),
                Item(Action::ConvertToText, "Convert to Text", None),
            ],
        ),
        (
            // How it's sewn. (After Type: "Stitch" beside "Type" would read
            // as its own first command.)
            "Stitch",
            vec![
                Sub("Stitch Type", kinds),
                Sep,
                Item(Action::FindStitch, "Find Stitch…", cmd_shift(Key::F)),
                Item(Action::EditStitches, "Edit Stitches", None),
                Item(Action::DiscardStitchEdits, "Discard Stitch Edits", None),
                Sep,
                Item(Action::BreakIntoColumns, "Break into Columns", None),
                Sub(
                    "Appliqué",
                    vec![
                        Item(Action::AddAppliqueAround, "Add Appliqué Around", None),
                        Sep,
                        Item(Action::BreakApartApplique, "Break Apart Appliqué", None),
                        Sub(
                            "Sew Appliqué Steps Together",
                            vec![
                                Item(Action::SewAppliqueTogether, "All Fabric at Once", None),
                                Item(Action::SewAppliqueEachPiece, "One Piece at a Time", None),
                            ],
                        ),
                    ],
                ),
                Sep,
                Sub(
                    "Sewing Order",
                    vec![
                        Item(
                            Action::BringToFront,
                            "Sew Last (on Top)",
                            cmd_shift(Key::CloseBracket),
                        ),
                        Item(Action::BringForward, "Sew Later", cmd(Key::CloseBracket)),
                        Item(Action::SendBackward, "Sew Earlier", cmd(Key::OpenBracket)),
                        Item(Action::SendToBack, "Sew First", cmd_shift(Key::OpenBracket)),
                        Sep,
                        Item(Action::GroupColors, "Group Colors", None),
                    ],
                ),
                Sub(
                    "Thread Route",
                    vec![
                        Item(Action::RouteThread, "Route Thread Along Path", None),
                        Item(Action::EditRoute, "Edit Thread Route as Path", None),
                        Item(Action::ClearRoute, "Clear Thread Route", None),
                    ],
                ),
                Sep,
                Item(Action::SimplifyDesign, "Simplify Design…", None),
                Item(Action::FixIssues, "Fix Issues", None),
                Item(Action::TestSwatches, "Test Swatches…", None),
            ],
        ),
        (
            "View",
            vec![
                Item(Action::ZoomIn, "Zoom In", cmd(Key::Equals)),
                Item(Action::ZoomOut, "Zoom Out", cmd(Key::Minus)),
                Item(Action::ZoomFit, "Zoom to Fit", cmd(Key::Num0)),
                Item(Action::ActualSize, "Actual Size", cmd(Key::Num1)),
                Sep,
                // How the design is shown: one of the three, as in the
                // status bar.
                Item(Action::ToggleShapes, "Shapes", None),
                Item(Action::ShowThread, "Thread", None),
                Item(Action::ToggleStitchLines, "Stitch Lines", cmd(Key::Y)),
                Sep,
                // What helps to place things.
                Item(Action::ToggleRulers, "Rulers", cmd(Key::R)),
                Item(Action::ToggleGuides, "Guides", None),
                Item(Action::LockGuides, "Lock Guides", None),
                Item(Action::ToggleGrid, "Grid", cmd(Key::Quote)),
                Item(Action::ToggleSnapToGrid, "Snap to Grid", None),
                Item(Action::ToggleSmartGuides, "Smart Guides", cmd(Key::U)),
                Sub(
                    "Units",
                    crate::units::Unit::ALL
                        .iter()
                        .map(|&u| Item(Action::Units(u), u.label(), None))
                        .collect(),
                ),
                Sep,
                // What's drawn of the stitches, and over them.
                Item(Action::ToggleRealisticThread, "Realistic Thread", None),
                Item(Action::TogglePoints, "Needle Points", None),
                Item(Action::ToggleJumps, "Jump Stitches", None),
                Item(Action::ToggleSewingArea, "Sewing Area", None),
                Item(Action::ToggleDensity, "Density Map", None),
                Item(Action::ToggleOrder, "Sewing Order", None),
                Sep,
                // What the pointer can take hold of.
                Item(Action::ToggleEditDirection, "Editable Stitch Direction", None),
                Item(Action::ToggleEditConnections, "Editable Connections", None),
                Item(Action::ToggleTaskBar, "Contextual Task Bar", None),
                Sep,
                Item(Action::PlayPause, "Play Stitch-Out", plain(Key::Space)),
                Item(Action::PrevStop, "Previous Stop", plain(Key::Comma)),
                Item(Action::NextStop, "Next Stop", plain(Key::Period)),
            ],
        ),
        (
            "Window",
            vec![
                Item(Action::ToggleLeftDock, "Left Dock", None),
                Item(Action::ToggleRightDock, "Panels", None),
                Item(Action::IconicPanels, "Collapse Panels to Icons", None),
                Item(Action::ResetPanels, "Reset Panels", None),
                Item(Action::AskAgent, "Ask Agent…", cmd(Key::K)),
                Sep,
                // (Also ⌃Tab and ⌃⇧Tab.)
                Item(Action::NextTab, "Next Document", None),
                Item(Action::PreviousTab, "Previous Document", None),
                Sep,
                Item(Action::Panel(PanelId::Objects), "Layers", None),
                Item(Action::Panel(PanelId::Sequence), "Sequence", None),
                Item(Action::ShowIssues, "Issues", None),
                Item(Action::Panel(PanelId::Stitch), "Stitch", None),
                Item(Action::Panel(PanelId::Transform), "Transform", None),
                Item(Action::Panel(PanelId::Lettering), "Lettering", None),
                Item(Action::Panel(PanelId::Threads), "Threads", None),
                Item(Action::Panel(PanelId::Document), "Document", None),
                Item(Action::Panel(PanelId::Agent), "Agent", None),
            ],
        ),
        (
            "Help",
            // (On a Mac, Check for Updates is in the ZigZag menu: see
            // `native_menu`.)
            {
                let mut help = if cfg!(target_os = "macos") {
                    Vec::new()
                } else {
                    vec![UPDATES_ITEM, Sep]
                };
                help.extend([
                    Item(Action::WhatsNew, "What's New in ZigZag", None),
                    Item(Action::GettingStarted, "Getting Started", None),
                    Item(Action::ToolsGlossary, "Tools Glossary", None),
                    Sep,
                    Item(Action::GitHub, "ZigZag on GitHub", None),
                    Item(Action::ReportIssue, "Report an Issue…", None),
                    Item(Action::ContactSupport, "Contact Support…", None),
                    Item(Action::CrashLogs, "Show Crash Logs", None),
                ]);
                // (On a Mac, About is in the ZigZag menu too.)
                if !cfg!(target_os = "macos") {
                    help.extend([Sep, ABOUT_ITEM]);
                }
                help
            },
        ),
    ];
    // Only what this kind of device has.
    for (_, entries) in &mut all {
        keep_only(entries, offered);
    }
    all
}

/// Whether a command is one of the AI features' (see `ai`).
pub fn of_ai(a: Action) -> bool {
    matches!(a, Action::AskAgent | Action::Panel(PanelId::Agent))
}

/// Take out of a menu the commands `keep` says no to, and any rule left
/// with nothing on one side of it.
fn keep_only(entries: &mut Vec<Entry>, keep: impl Fn(Action) -> bool) {
    entries.retain(|e| !matches!(e, Item(a, ..) if !keep(*a)));
    entries.dedup_by(|b, a| matches!((a, b), (Sep, Sep)));
    while matches!(entries.first(), Some(Sep)) {
        entries.remove(0);
    }
    while matches!(entries.last(), Some(Sep)) {
        entries.pop();
    }
}

/// Whether a command is one this kind of device has (see `platform`):
/// the agent where agents can run, Check for Updates where ZigZag updates
/// itself, Quit and the crash logs where an app is quit.
pub fn offered(a: Action) -> bool {
    match a {
        a if of_ai(a) => crate::platform::PROGRAMS,
        Action::CheckForUpdates => crate::platform::UPDATES,
        Action::Quit | Action::CrashLogs => crate::platform::QUITS,
        _ => true,
    }
}

/// Where Help › Report an Issue… goes: a new issue on GitHub, started with
/// headings to write under and which ZigZag on what this is (the two
/// things every report gets asked for).
pub fn issue_url() -> String {
    let body = format!(
        "**What happened**\n\n\n**What you expected**\n\n\n**Steps, and the design if you can share it**\n\n\n---\nZigZag {} on {} ({})\n",
        env!("CARGO_PKG_VERSION"),
        match std::env::consts::OS {
            "macos" => "macOS",
            "windows" => "Windows",
            "linux" => "Linux",
            other => other,
        },
        std::env::consts::ARCH,
    );
    let mut url = String::from("https://github.com/simpsoka/zigzag/issues/new?body=");
    for b in body.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                url.push(b as char)
            }
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// Tools, with their single-key shortcuts (handled with the rest). The
/// names are translated where they're shown, as `trc("tool", name)` (the
/// tool "Type" isn't the menu "Type").
pub const TOOLS: [(Tool, &str, Key); 12] = [
    (Tool::Select, "Select", Key::V),
    (Tool::Direct, "Direct Selection", Key::A),
    (Tool::Hand, "Hand", Key::H),
    (Tool::Pen, "Pen", Key::P),
    (Tool::Brush, "Brush", Key::B),
    (Tool::Shape, "Shape", Key::M),
    (Tool::Angle, "Fill Angle", Key::G),
    (Tool::Measure, "Measure", Key::I),
    (Tool::Text, "Type", Key::T),
    // (In groups: the tool strip shows them in their group's slot.)
    (Tool::Lasso, "Lasso", Key::Q),
    (Tool::Knife, "Knife", Key::K),
    (Tool::Eyedropper, "Eyedropper", Key::E),
];

fn walk(entries: &[Entry], out: &mut Vec<(Action, &'static str, Option<Sc>)>) {
    for e in entries {
        match e {
            Item(a, l, s) => out.push((*a, *l, *s)),
            Sub(_, v) => walk(v, out),
            MachineRow => out.push((MACHINE_ITEM.0, MACHINE_LABEL, MACHINE_ITEM.1)),
            Sep | RecentMenu => {}
        }
    }
}

/// Commands with a button and no row in the menus (the quarter turns, in the
/// Transform panel and the Rotate window). They can still be given a shortcut, listed with
/// the menu named here (see `shortcuts::bindings`).
pub const PANEL_ACTIONS: [(Action, &str, &str); 2] = [
    (Action::RotateLeft, "Rotate Left 90°", "Object"),
    (Action::RotateRight, "Rotate Right 90°", "Object"),
];

/// Actions grouped by their existing menus, including the app menu on a Mac.
pub fn action_groups() -> Vec<(&'static str, Vec<(Action, &'static str, Option<Sc>)>)> {
    let mut groups: Vec<_> = menus()
        .into_iter()
        .map(|(name, entries)| {
            let mut actions = Vec::new();
            walk(&entries, &mut actions);
            (name, actions)
        })
        .collect();
    if cfg!(target_os = "macos") {
        let mut actions = Vec::new();
        walk(&[ABOUT_ITEM, UPDATES_ITEM, SETTINGS_ITEM, QUIT_ITEM], &mut actions);
        actions.retain(|(action, ..)| offered(*action));
        groups.push(("ZigZag", actions));
    }
    groups
}

/// Every action with its label and shortcut, flattened (cached once).
pub fn all_actions() -> &'static [(Action, &'static str, Option<Sc>)] {
    static ALL: std::sync::OnceLock<Vec<(Action, &'static str, Option<Sc>)>> =
        std::sync::OnceLock::new();
    ALL.get_or_init(|| action_groups().into_iter().flat_map(|(_, actions)| actions).collect())
}

/// About ZigZag: the app menu's on a Mac, the foot of Help elsewhere.
pub const ABOUT_ITEM: Entry = Item(Action::About, "About ZigZag", None);

/// Check for Updates…: the app menu's on a Mac, the head of Help elsewhere.
pub const UPDATES_ITEM: Entry = Item(Action::CheckForUpdates, "Check for Updates…", None);

/// Settings…, ⌘, : the app menu's on a Mac, at the foot of Edit elsewhere.
pub const SETTINGS_ITEM: Entry = Item(Action::Settings, "Settings…", cmd(Key::Comma));

/// Quit ZigZag, ⌘Q: the app menu's on a Mac, at the foot of File elsewhere.
pub const QUIT_ITEM: Entry = Item(Action::Quit, "Quit ZigZag", cmd(Key::Q));

/// Locked, or hidden: the Layers list's two columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Lock,
    Hide,
}

impl Studio {
    /// Lock or unlock, hide or show, the objects `of`. What's locked or
    /// hidden isn't selected any more: it can't be on the canvas.
    pub(crate) fn set_flag(&mut self, of: &[usize], flag: Flag, on: bool) {
        let mut members = of.to_vec();
        self.ed.doc.expand_traces(&mut members);
        for i in members {
            if let Some(s) = self.ed.doc.shapes.get_mut(i) {
                let to = on.then_some(true);
                match flag {
                    Flag::Lock => s.params.lock = to,
                    Flag::Hide => s.params.hide = to,
                }
            }
        }
        if on {
            let keep: Vec<usize> = self
                .sel_indices()
                .into_iter()
                .filter(|&i| self.free(i))
                .collect();
            let images = std::mem::take(&mut self.ed.images);
            self.set_selection(&keep);
            self.ed.images = images;
        }
    }

    /// Every object and image in the design locked or hidden (or not).
    pub(crate) fn flag_all(&mut self, flag: Flag, on: bool) {
        let all: Vec<usize> = (0..self.ed.doc.shapes.len()).collect();
        let images: Vec<_> = self.image_placements().iter().map(|i| i.id.clone()).collect();
        self.flag_objects(&all, &images, flag, on);
    }

    fn flag_objects(&mut self, of: &[usize], images: &[String], flag: Flag, on: bool) {
        if images.is_empty() {
            self.set_flag(of, flag, on);
            return;
        }
        let result = self.structural(|d| {
            let mut members = of.to_vec();
            d.expand_traces(&mut members);
            for i in members {
                if let Some(s) = d.shapes.get_mut(i) {
                    match flag {
                        Flag::Lock => s.params.lock = on.then_some(true),
                        Flag::Hide => s.params.hide = on.then_some(true),
                    }
                }
            }
            d.image_flag(images, flag == Flag::Lock, on)
        });
        if let Err(e) = result {
            self.ws.status = tr!("Couldn't change it: {error}", error = e);
        } else if on {
            self.set_selection(&[]);
        }
    }

    /// Whether every one of `of` is locked (hidden).
    pub(crate) fn flagged(&self, of: &[usize], flag: Flag) -> bool {
        !of.is_empty()
            && of.iter().all(|&i| {
                self.ed.doc.shapes.get(i).is_some_and(|s| match flag {
                    Flag::Lock => s.params.locked(),
                    Flag::Hide => s.params.hidden(),
                })
            })
    }
}

/// Precomputed document/selection snapshot shared across all menu items in one
/// menu sync or menu popup pass (eliminates repeated `sel_indices()` /
/// `subjects()` / shape scans per item).
pub struct MenuState {
    has_sel: bool,
    has_objects: bool,
    has_design: bool,
    has_locked: bool,
    has_hidden: bool,
    has_records_text: bool,
    lettering_count: usize,
    sel_len: usize,
    has_via: bool,
    subjects_len: usize,
    any_grouped: bool,
    can_rename: bool,
    has_removable_outline: bool,
    can_detach: bool,
    can_ripple: bool,
    has_route_pair: bool,
    can_create_pattern: bool,
    has_sel_fill: bool,
    has_sel_stroke: bool,
    has_sel_photo: bool,
    run_selected: usize,
}

impl Studio {
    pub fn menu_state(&self) -> MenuState {
        let sel = self.sel_indices();
        let has_sel = !sel.is_empty();
        let has_objects = self.has_selection();
        let has_design = !self.ed.design.blocks.is_empty();
        let images = self.image_placements();
        let mut has_locked = images.iter().any(|i| i.locked);
        let mut has_hidden = images.iter().any(|i| i.hidden);
        let mut stroke_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for s in &self.ed.doc.shapes {
            has_locked |= s.params.locked();
            has_hidden |= s.params.hidden();
            if s.part == zigzag::svg::Part::Stroke
                && s.params.kind != Some(zigzag::params::Kind::Skip)
            {
                stroke_ids.insert(s.id.as_str());
            }
        }
        let mut has_records_text = false;
        let mut lettering_count = 0usize;
        let mut has_via = false;
        let mut has_sel_fill = false;
        let mut has_sel_stroke = false;
        let mut has_sel_photo = false;
        let mut run_selected = 0usize;
        for &i in &sel {
            let s = &self.ed.doc.shapes[i];
            if !has_records_text && self.ed.doc.records_text(i) {
                has_records_text = true;
            }
            if self.ed.doc.is_lettering(i) {
                lettering_count += 1;
            }
            if s.params.kind == Some(zigzag::params::Kind::Run) {
                run_selected += 1;
            }
            has_via |= s.params.via.is_some();
            match s.geometry {
                zigzag::svg::Geometry::Fill { .. } => {
                    has_sel_fill = true;
                    has_sel_photo |= s.photo.is_some();
                }
                zigzag::svg::Geometry::Stroke { .. } => has_sel_stroke = true,
            }
        }
        let subjects = if has_sel { self.subjects() } else { Vec::new() };
        let has_removable_outline = subjects
            .iter()
            .any(|&i| self.takes_outline(i) && stroke_ids.contains(self.ed.doc.shapes[i].id.as_str()));
        let any_grouped = has_sel && self.any_grouped(&sel);
        let has_route_pair = sel.len() == 2 && self.route_pair().is_some();
        let can_create_pattern = self.pattern_source().is_some();
        MenuState {
            has_sel,
            has_objects,
            has_design,
            has_locked,
            has_hidden,
            has_records_text,
            lettering_count,
            sel_len: sel.len(),
            has_via,
            subjects_len: subjects.len(),
            any_grouped,
            can_rename: self.rename_target().is_some(),
            has_removable_outline,
            can_detach: has_removable_outline || sel.iter().any(|&i| self.ed.doc.shapes[i].outline),
            can_ripple: self.ed.doc.can_make_ripple(&subjects),
            has_route_pair,
            can_create_pattern,
            has_sel_fill,
            has_sel_stroke,
            has_sel_photo,
            run_selected,
        }
    }

    pub fn action_enabled_with(&self, a: Action, ms: &MenuState) -> bool {
        if self.library.open && matches!(a, Action::SelectAll | Action::Deselect) {
            return self.browse_can_select();
        }
        if !offered(a) || (of_ai(a) && !self.ai()) {
            return false;
        }
        let has_sel = ms.has_sel;
        let has_objects = ms.has_objects;
        let has_design = ms.has_design;
        match a {
            Action::ImportReference => !self.images.import_busy(),
            Action::ToggleRealisticThread => self.realistic_thread_possible(),
            Action::Lock | Action::Hide => has_objects,
            Action::UnlockAll => ms.has_locked,
            Action::ShowAll => ms.has_hidden,
            Action::OpenRecent(i) => i < self.recent.files().len(),
            Action::ClearRecent | Action::ShowRecent => !self.recent.files().is_empty(),
            Action::Undo => !self.ed.undo.is_empty(),
            Action::Redo => !self.ed.redo.is_empty(),
            Action::Copy | Action::Duplicate => has_sel,
            Action::Delete | Action::Deselect => has_objects,
            Action::CopySettings
            | Action::SelectSameKind
            | Action::ReversePath
            | Action::TestSwatches => has_sel,
            Action::MergeRuns => ms.run_selected >= 2,
            Action::PasteSettings => has_sel && self.layout.settings_clip.is_some(),
            Action::ConvertToText => ms.has_records_text,
            Action::CreateOutlines | Action::ChangeCase(_) | Action::AlignText(_) => {
                ms.lettering_count > 0
            }
            Action::TypeOnPath => ms.sel_len == 2 && ms.lettering_count == 1,
            Action::RouteThread => ms.has_route_pair,
            Action::CreatePattern => ms.can_create_pattern,
            Action::EditRoute | Action::ClearRoute => ms.has_via,
            // Plain Paste stays enabled so clipboard images from other apps
            // can always be pasted via Edit › Paste and macOS ⌘V.
            Action::Paste => true,
            Action::PasteInFront | Action::PasteInBack | Action::PasteInPlace => {
                !self.layout.clipboard.is_empty()
            }
            Action::SelectAll => !self.ed.doc.shapes.is_empty() || !self.image_placements().is_empty(),
            Action::FitToHoop => has_objects || !self.ed.doc.shapes.is_empty(),
            Action::GroupColors | Action::RecolorArtwork | Action::CleanUp | Action::SimplifyDesign => {
                !self.ed.doc.shapes.is_empty()
            }
            Action::FixIssues => self.can_auto_fix(),
            Action::Export(_) | Action::ExportTestRegion | Action::PrintWorksheet | Action::PrintTemplate | Action::PlayPause => has_design,
            Action::ExportNames => !self.ed.doc.text_objects().is_empty(),
            Action::ExportSizes => !self.ed.doc.shapes.is_empty(),
            Action::FindStitch => self.can_find_stitch(),
            Action::PrevStop => has_design && self.player != Some(0),
            Action::NextStop => has_design && self.player.is_some(),
            Action::Share | Action::SaveToCloud => !self.ed.doc.shapes.is_empty(),
            // (Only for a machine ZigZag sends to.)
            Action::SendToMachine => has_design && self.send_target().is_some(),
            Action::ExportForMachine => has_design && self.machine_format().is_some(),
            Action::FlipH
            | Action::FlipV
            | Action::RotateLeft
            | Action::RotateRight
            | Action::CenterInHoop
            | Action::TransformAgain
            | Action::RotateDialog => has_objects,
            Action::BreakApartApplique => self.can_break_apart_applique(),
            Action::AddAppliqueAround => has_objects,
            Action::SewAppliqueTogether | Action::SewAppliqueEachPiece => self.can_sew_applique_together(),
            Action::EditStitches => self.can_edit_stitches(),
            Action::DiscardStitchEdits => self.has_stitch_edits(),
            Action::OffsetPath
            | Action::OutlineStroke
            | Action::NarrowToSatin
            | Action::AddOutline
            | Action::BreakIntoColumns
            | Action::ReleaseCompound
            | Action::SimplifyPath
            | Action::Distort(_)
            | Action::RoundCorners
            | Action::BringToFront
            | Action::BringForward
            | Action::SendBackward
            | Action::SendToBack => has_sel,
            Action::RemoveEffect => has_sel && self.ed.doc.has_effects(),
            Action::Pathfinder(op) => ms.subjects_len >= op.min_objects(),
            Action::RepeatPathfinder => self
                .layout
                .last_pathfinder
                .is_some_and(|op| ms.subjects_len >= op.min_objects()),
            // (A shape and its own outline are one thing: not a group.)
            Action::Group => ms.subjects_len >= 2,
            Action::Ungroup => ms.any_grouped,
            Action::Rename => ms.can_rename,
            Action::DetachOutline => ms.can_detach,
            Action::MakeRipple => ms.can_ripple,
            Action::RemoveOutline => ms.has_removable_outline,
            Action::NextTab | Action::PreviousTab => self.tab_count() > 1,
            Action::Kind(Kind::Photo) => ms.has_sel_photo,
            Action::Kind(k) => {
                ms.has_sel_fill
                    || (ms.has_sel_stroke
                        && matches!(
                            k,
                            Kind::Satin | Kind::Run | Kind::Blanket | Kind::Couching | Kind::Manual | Kind::Skip
                        ))
            }
            _ => true,
        }
    }

    /// Whether the stitches can be drawn as realistic thread: on the GPU,
    /// where its shader built.
    pub(crate) fn realistic_thread_possible(&self) -> bool {
        self.ws.view_tools.gpu_stitches
            && self.gpu.as_ref().is_some_and(|g| g.borrow().realistic())
    }

    pub fn action_enabled(&self, a: Action) -> bool {
        if self.library.open && matches!(a, Action::SelectAll | Action::Deselect) {
            return self.browse_can_select();
        }
        if !offered(a) || (of_ai(a) && !self.ai()) {
            return false;
        }
        let has_sel = !self.sel_indices().is_empty();
        let has_objects = self.has_selection();
        let has_design = !self.ed.design.blocks.is_empty();
        match a {
            Action::ImportReference => !self.images.import_busy(),
            Action::ToggleRealisticThread => self.realistic_thread_possible(),
            Action::Lock | Action::Hide => has_objects,
            Action::UnlockAll => {
                self.ed.doc.shapes.iter().any(|s| s.params.locked())
                    || self.image_placements().iter().any(|i| i.locked)
            }
            Action::ShowAll => {
                self.ed.doc.shapes.iter().any(|s| s.params.hidden())
                    || self.image_placements().iter().any(|i| i.hidden)
            }
            Action::OpenRecent(i) => i < self.recent.files().len(),
            Action::ClearRecent | Action::ShowRecent => !self.recent.files().is_empty(),
            Action::Undo => !self.ed.undo.is_empty(),
            Action::Redo => !self.ed.redo.is_empty(),
            Action::Copy | Action::Duplicate => has_sel,
            Action::Delete | Action::Deselect => has_objects,
            Action::CopySettings
            | Action::SelectSameKind
            | Action::ReversePath
            | Action::TestSwatches => has_sel,
            Action::MergeRuns => {
                self.sel_indices()
                    .iter()
                    .filter(|&&i| {
                        self.ed.doc.shapes.get(i).is_some_and(|s| {
                            s.params.kind == Some(zigzag::params::Kind::Run)
                        })
                    })
                    .count()
                    >= 2
            }
            Action::PasteSettings => has_sel && self.layout.settings_clip.is_some(),
            Action::ConvertToText => self.sel_indices().iter().any(|&i| self.ed.doc.records_text(i)),
            Action::CreateOutlines | Action::ChangeCase(_) | Action::AlignText(_) => self
                .sel_indices()
                .iter()
                .any(|&i| self.ed.doc.lettering(i).is_some()),
            Action::TypeOnPath => {
                let sel = self.sel_indices();
                sel.len() == 2
                    && sel
                        .iter()
                        .filter(|&&i| self.ed.doc.lettering(i).is_some())
                        .count()
                        == 1
            }
            Action::RouteThread => self.route_pair().is_some(),
            Action::CreatePattern => self.pattern_source().is_some(),
            Action::EditRoute | Action::ClearRoute => self
                .sel_indices()
                .iter()
                .any(|&i| self.ed.doc.shapes[i].params.via.is_some()),
            // Plain Paste stays enabled so clipboard images from other apps
            // can always be pasted via Edit › Paste and macOS ⌘V.
            Action::Paste => true,
            Action::PasteInFront | Action::PasteInBack | Action::PasteInPlace => {
                !self.layout.clipboard.is_empty()
            }
            Action::SelectAll => !self.ed.doc.shapes.is_empty() || !self.image_placements().is_empty(),
            Action::FitToHoop => has_objects || !self.ed.doc.shapes.is_empty(),
            Action::GroupColors | Action::RecolorArtwork | Action::CleanUp | Action::SimplifyDesign => {
                !self.ed.doc.shapes.is_empty()
            }
            Action::FixIssues => self.can_auto_fix(),
            Action::Export(_) | Action::ExportTestRegion | Action::PrintWorksheet | Action::PrintTemplate | Action::PlayPause => has_design,
            Action::ExportNames => !self.ed.doc.text_objects().is_empty(),
            Action::ExportSizes => !self.ed.doc.shapes.is_empty(),
            Action::FindStitch => self.can_find_stitch(),
            Action::PrevStop => has_design && self.player != Some(0),
            Action::NextStop => has_design && self.player.is_some(),
            Action::Share | Action::SaveToCloud => !self.ed.doc.shapes.is_empty(),
            // (Only for a machine ZigZag sends to.)
            Action::SendToMachine => has_design && self.send_target().is_some(),
            Action::ExportForMachine => has_design && self.machine_format().is_some(),
            Action::FlipH
            | Action::FlipV
            | Action::RotateLeft
            | Action::RotateRight
            | Action::CenterInHoop
            | Action::TransformAgain
            | Action::RotateDialog => has_objects,
            Action::BreakApartApplique => self.can_break_apart_applique(),
            Action::AddAppliqueAround => has_objects,
            Action::SewAppliqueTogether | Action::SewAppliqueEachPiece => self.can_sew_applique_together(),
            Action::EditStitches => self.can_edit_stitches(),
            Action::DiscardStitchEdits => self.has_stitch_edits(),
            Action::OffsetPath
            | Action::OutlineStroke
            | Action::NarrowToSatin
            | Action::AddOutline
            | Action::BreakIntoColumns
            | Action::ReleaseCompound
            | Action::SimplifyPath
            | Action::Distort(_)
            | Action::RoundCorners
            | Action::BringToFront
            | Action::BringForward
            | Action::SendBackward
            | Action::SendToBack => has_sel,
            Action::RemoveEffect => has_sel && self.ed.doc.has_effects(),
            Action::Pathfinder(op) => self.pathfinder_ready(op),
            Action::RepeatPathfinder => self
                .layout
                .last_pathfinder
                .is_some_and(|op| self.pathfinder_ready(op)),
            // (A shape and its own outline are one thing: not a group.)
            Action::Group => self.subjects().len() >= 2,
            Action::Ungroup => has_sel && self.any_grouped(&self.sel_indices()),
            Action::Rename => self.rename_target().is_some(),
            Action::DetachOutline => self.sel_indices().iter().any(|&i|
                self.ed.doc.shapes[i].outline || self.outline_index(i).is_some()),
            Action::MakeRipple => self.ed.doc.can_make_ripple(&self.subjects()),
            Action::RemoveOutline => {
                let subjects = self.subjects();
                if subjects.is_empty() {
                    false
                } else {
                    let stroke_ids: std::collections::HashSet<&str> = self
                        .ed.doc
                        .shapes
                        .iter()
                        .filter(|o| {
                            o.part == zigzag::svg::Part::Stroke
                                && o.params.kind != Some(zigzag::params::Kind::Skip)
                        })
                        .map(|o| o.id.as_str())
                        .collect();
                    subjects
                        .iter()
                        .any(|&i| self.takes_outline(i) && stroke_ids.contains(self.ed.doc.shapes[i].id.as_str()))
                }
            }
            Action::NextTab | Action::PreviousTab => self.tab_count() > 1,
            Action::Kind(k) => self
                .sel_indices()
                .iter()
                .any(|&i| zigzag::editor::objects::takes_kind(&self.ed.doc.shapes[i], k)),
            _ => true,
        }
    }

    pub fn action_checked(&self, a: Action) -> Option<bool> {
        Some(match a {
            Action::ToggleRulers => self.ws.view_tools.rulers,
            Action::ToggleGuides => !self.ws.view_tools.hide_guides,
            Action::LockGuides => self.ws.view_tools.lock_guides,
            Action::ToggleGrid => self.ws.view_tools.grid,
            Action::ToggleSnapToGrid => self.prefs.snap_to_grid,
            Action::ToggleSmartGuides => self.prefs.smart_guides,
            Action::Units(u) => self.dock.units == u,
            Action::ChangeCase(c) => {
                let i = self.sel_index()?;
                self.ed.doc.lettering(i)?.case == c
            }
            Action::AlignText(a) => {
                let i = self.sel_index()?;
                self.ed.doc.lettering(i)?.align == a
            }
            Action::ToggleTaskBar => self.dock.task_bar,
            Action::IconicPanels => self.dock.iconic[1],
            Action::ToggleShapes => {
                self.ws.view_tools.stitch_view == crate::canvas::StitchView::Shapes
            }
            Action::ShowThread => {
                self.ws.view_tools.stitch_view == crate::canvas::StitchView::Thread
            }
            Action::ToggleStitchLines => {
                self.ws.view_tools.stitch_view == crate::canvas::StitchView::Lines
            }
            Action::TogglePoints => self.ws.view_tools.points,
            Action::ToggleJumps => self.prefs.show_jumps,
            Action::ToggleSewingArea => self.prefs.show_sewing_area,
            Action::ToggleRealisticThread => self.prefs.realistic_thread && self.realistic_thread_possible(),
            Action::ToggleEditConnections => self.prefs.edit_connections,
            Action::ToggleEditDirection => self.prefs.edit_direction,
            Action::ToggleDensity => self.ws.view_tools.density,
            Action::ToggleOrder => self.ws.view_tools.order_labels,
            Action::Panel(p) => self.dock.visible(p),
            Action::ToggleLeftDock => self.dock.left,
            Action::ToggleRightDock => self.dock.right,
            Action::Tool(t) => self.ws.tool == t,
            Action::Kind(k) => self
                .outline_only(&self.subjects()).or_else(|| self.sel_index())
                .is_some_and(|i| {
                    zigzag::editor::objects::shown_kind(&self.ed.doc.shapes[i]) == k
                }),
            _ => return None,
        })
    }

    pub fn run_action(&mut self, a: Action) {
        // (On the person's own design, not a lesson's copy of it.)
        if crate::teach::of_files(a) {
            self.teach_own_design();
        }
        if a == Action::ImportReference && self.reject_busy_reference_import() {
            return;
        }
        // An Open / Save panel is up (a sheet, on macOS, which leaves the
        // menu bar live): the window waits for it.
        if self.file_dialog_open() || !self.action_enabled(a) {
            return;
        }
        if self.run_satin_guide_action(a) {
            return;
        }
        // With the Gradient tool it's the selected color that goes, and
        // never the object behind it.
        if a == Action::Delete && self.ws.tool == Tool::Gradient && self.has_gradient_selected() {
            self.gradient_delete = true;
            return;
        }
        // Menu, shortcuts and both delete keys act on the same selection.
        // Never fall through to the object if a point edit cannot be made.
        if a == Action::Delete && matches!(self.ws.tool, Tool::Direct | Tool::Lasso | Tool::Angle) {
            if self.ws.path_edit.drag.is_some() || !self.ws.view_tools.lasso.is_empty() {
                return;
            }
            if !self.ws.path_edit.selected.is_empty() {
                self.delete_selected_points();
                return;
            }
            if self.ws.tool == Tool::Angle && self.ws.selected_fill(&self.ed).is_some() {
                return;
            }
        }
        let c = self.selection_bounds().center();
        match a {
            Action::New => {
                self.new_tab();
                self.ws.status = tr("New document.").into();
            }
            Action::CloseTab => {
                // The last, empty tab: ⌘W closes the window, as on macOS.
                if self.tab_count() == 1 && self.tab_is_blank() {
                    if let Some(ctx) = &self.egui_ctx {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                } else {
                    self.close_tab(self.active_tab());
                }
            }
            Action::NextTab => {
                let n = self.tab_count();
                self.tabs.pending = Some(crate::tabs::TabOp::Switch((self.active_tab() + 1) % n));
            }
            Action::PreviousTab => {
                let n = self.tab_count();
                self.tabs.pending =
                    Some(crate::tabs::TabOp::Switch((self.active_tab() + n - 1) % n));
            }
            Action::Open => {
                let mut exts = vec!["svg"];
                exts.extend(zigzag::formats::READABLE_FORMATS);
                exts.extend(zigzag::trace::IMAGE_FORMATS);
                exts.extend(crate::fonts::ADDABLE);
                let req = crate::file_dialog::Request::open()
                    .filter(tr("Designs"), &exts)
                    .filter(tr("SVG artwork"), &["svg"])
                    .filter(tr("Images to trace"), &zigzag::trace::IMAGE_FORMATS)
                    .filter(tr("Machine files"), &zigzag::formats::READABLE_FORMATS)
                    .filter(tr("Fonts"), &crate::fonts::ADDABLE);
                self.file_dialog(req, crate::file_dialog::Then::Open);
            }
            Action::OpenRecent(i) => {
                let Some(path) = self.recent.files().get(i).cloned() else {
                    return;
                };
                if path.exists() {
                    self.load(&path);
                } else {
                    // Moved or deleted since: not offered again.
                    self.recent.forget(&path);
                    self.recent_changed();
                    self.ws.status = tr!("{file} isn't there any more.", file = path.display());
                }
            }
            Action::ClearRecent => {
                self.recent.clear();
                self.recent_changed();
            }
            Action::ShowRecent => self.open_recent_gallery(),
            Action::Place => {
                let mut exts = vec!["svg"];
                exts.extend(zigzag::trace::IMAGE_FORMATS);
                let mut all = exts.clone();
                all.extend(zigzag::formats::READABLE_FORMATS);
                let req = crate::file_dialog::Request::open()
                    .filter(tr("Artwork and machine files"), &all)
                    .filter(tr("Artwork"), &exts)
                    .filter(tr("Machine files"), &zigzag::formats::READABLE_FORMATS);
                self.file_dialog(req, crate::file_dialog::Then::Place);
            }
            Action::ImportReference => {
                let req = crate::file_dialog::Request::open()
                    .filter(tr("Image"), &zigzag::trace::IMAGE_FORMATS);
                self.file_dialog(req, crate::file_dialog::Then::ImportReference);
            }
            Action::Save => {
                if self.ed.doc.path.is_some() || self.is_pattern_tab() {
                    self.save(None);
                } else {
                    self.save_as_dialog()
                }
            }
            Action::SaveAs => self.save_as_dialog(),
            Action::Export(ext) => self.export_dialog(ext),
            Action::PrintWorksheet => self.print_worksheet(),
            Action::PrintTemplate => self.open_template(),
            Action::ExportNames => self.open_names_window(),
            Action::ExportSizes => self.open_sizes_window(),
            Action::ExportTestRegion => self.open_test_region(),
            Action::Share => self.open_share(),
            Action::OpenFromCloud => self.open_library(),
            Action::Browse => self.open_browse(),
            Action::SaveToCloud => self.save_to_library(),
            Action::SendToMachine => self.send_action(),
            Action::ExportForMachine => {
                if let Some(ext) = self.machine_format() {
                    self.export_dialog(ext);
                }
            }
            Action::Undo => self.ed.pending_history = Some(History::Undo),
            Action::Redo => self.ed.pending_history = Some(History::Redo),
            Action::Copy => self.copy_selected(),
            Action::Paste => {
                // Ask the OS clipboard first when running in a window so images
                // copied from other apps open Trace Image even after an internal
                // shape was copied earlier in the session (macOS ⌘V / Edit › Paste).
                #[cfg(all(target_os = "macos", not(test)))]
                if self.native_menu.is_some() && let Some(svg) = crate::layout::native_svg() {
                    self.paste_text(&svg);
                    return;
                }
                if let Some(ctx) = self.egui_ctx.clone() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    ctx.request_repaint();
                } else {
                    self.paste();
                }
            }
            Action::PasteInFront => self.paste_at(crate::layout::PasteAt::Front),
            Action::PasteInBack => self.paste_at(crate::layout::PasteAt::Back),
            Action::PasteInPlace => self.paste_at(crate::layout::PasteAt::InPlace),
            Action::Duplicate => self.duplicate_selected(),
            Action::Delete => self.delete_selection(),
            Action::SelectAll if self.library.open => self.browse_select_all(),
            Action::Deselect if self.library.open => self.browse_deselect_all(),
            Action::SelectAll => {
                // Inside a group, Select All means everything in it.
                // (Not what's locked or hidden.)
                let idx: Vec<usize> = (0..self.ed.doc.shapes.len())
                    .filter(|&i| self.in_scope(i) && self.free(i))
                    .collect();
                self.set_selection(&idx);
                self.ed.images = self
                    .image_placements()
                    .iter()
                    .filter(|i| !i.hidden && !i.locked)
                    .map(|i| i.id.clone())
                    .collect();
            }
            Action::Deselect => self.set_selection(&[]),
            Action::Kind(k) => self.set_kind_selected(k),
            Action::FlipH => {
                self.transform_selected(scale_about(c, -1.0, 1.0), "Flipped");
            }
            Action::FlipV => {
                self.transform_selected(scale_about(c, 1.0, -1.0), "Flipped");
            }
            Action::RotateLeft => {
                self.transform_selected(rotate_about(c, -90.0), "Rotated");
            }
            Action::RotateRight => {
                self.transform_selected(rotate_about(c, 90.0), "Rotated");
            }
            Action::FitToHoop => {
                self.fit_to_hoop(false);
            }
            Action::CenterInHoop => {
                self.transform_selected(translation(zigzag::geom::P::default() - c), "Centered");
            }
            Action::Group => self.group_selected(),
            Action::Ungroup => self.ungroup_selected(),
            Action::Rename => self.start_rename(),
            Action::BringToFront => self.move_selected_to(false),
            Action::SendToBack => self.move_selected_to(true),
            Action::BringForward => self.move_selected(1),
            Action::SendBackward => self.move_selected(-1),
            Action::GroupColors => self.group_colors(),
            Action::RecolorArtwork => self.open_recolor(),
            Action::RouteThread => self.route_along_selected(),
            Action::CreatePattern => self.create_pattern(),
            Action::EditRoute => self.edit_route_as_path(),
            Action::ClearRoute => self.clear_routes(),
            Action::AddText => self.open_text_window(),
            Action::FontExplorer => self.open_font_explorer(),
            Action::Tool(t) => self.set_tool(t),
            Action::ToggleRulers => {
                self.ws.view_tools.rulers = !self.ws.view_tools.rulers;
                self.keep_view();
            }
            Action::ToggleGuides => {
                self.ws.view_tools.hide_guides = !self.ws.view_tools.hide_guides;
                self.keep_view();
            }
            Action::LockGuides => {
                self.ws.view_tools.lock_guides = !self.ws.view_tools.lock_guides;
                self.keep_view();
            }
            Action::ToggleGrid => {
                self.ws.view_tools.grid = !self.ws.view_tools.grid;
                self.keep_view();
            }
            Action::ToggleSnapToGrid => {
                self.prefs.snap_to_grid = !self.prefs.snap_to_grid;
                self.prefs.save();
            }
            Action::Units(u) => self.set_units(u),
            Action::ToggleSmartGuides => {
                self.prefs.smart_guides = !self.prefs.smart_guides;
                self.prefs.save();
            }
            Action::TransformAgain => self.transform_again(),
            Action::RotateDialog => self.open_rotate_dialog(None),
            Action::ToggleTaskBar => self.dock.task_bar = !self.dock.task_bar,
            Action::IconicPanels => {
                self.dock.iconic[1] = !self.dock.iconic[1];
                self.dock_ui.flyout = None;
            }
            Action::ResetPanels => {
                self.dock.reset_layout();
                self.dock_ui.flyout = None;
                self.dock_ui.reset_widths = true;
            }
            Action::AskAgent => {
                if self.teach_bar_asks() {
                    self.teach_ask_toggle();
                } else {
                    self.ask_agent();
                }
            }
            Action::ShowIssues => self.open_issues = true,
            Action::Pathfinder(op) => self.pathfinder_selected(op),
            Action::RepeatPathfinder => {
                if let Some(op) = self.layout.last_pathfinder {
                    self.pathfinder_selected(op);
                }
            }
            Action::OffsetPath => self.layout.offset_dialog = Some(1.0),
            Action::OutlineStroke => self.outline_stroke_selected(),
            Action::NarrowToSatin => self.narrow_to_satin_selected(),
            Action::AddOutline => self.add_outline_selected(),
            Action::BreakIntoColumns => self.break_into_columns_selected(),
            Action::BreakApartApplique => self.break_apart_applique_selected(Sewn::Apart),
            Action::AddAppliqueAround => self.add_applique_around_selected(),
            Action::SewAppliqueTogether => self.break_apart_applique_selected(Sewn::Together),
            Action::SewAppliqueEachPiece => self.break_apart_applique_selected(Sewn::EachPiece),
            Action::FindStitch => self.open_find_stitch(),
            Action::EditStitches => self.enter_stitch_edit(),
            Action::DiscardStitchEdits => self.discard_stitch_edits(),
            Action::RemoveOutline => self.remove_outline_selected(),
            Action::DetachOutline => self.detach_outline_selected(),
            Action::MakeRipple => self.ripple_selected(),
            Action::ReleaseCompound => self.release_compound_selected(),
            Action::SimplifyPath => self.open_simplify_dialog(),
            Action::Distort(kind) => self.open_distort_dialog(kind),
            Action::RemoveEffect => self.remove_effect_selected(),
            Action::CleanUp => self.open_cleanup_dialog(),
            Action::SimplifyDesign => self.open_design_dialog(),
            Action::FixIssues => {
                // (The Issues list's Fix All: every issue's first fix.)
                self.auto_fix_issues();
            }
            Action::CopySettings => {
                if let Some(i) = self.sel_index() {
                    self.layout.settings_clip = Some(self.ed.doc.shapes[i].params.clone());
                    self.ws.status = tr(
                        "Stitch settings copied. Select other objects and Paste Stitch Settings.",
                    )
                    .into();
                }
            }
            Action::PasteSettings => self.paste_settings(),
            Action::SelectSameKind => self.select_same_kind(),
            Action::ReversePath => self.reverse_paths(),
            Action::MergeRuns => self.merge_runs_selected(),
            Action::TestSwatches => self.open_swatch_dialog(),
            Action::CreateOutlines => self.create_outlines(),
            Action::ConvertToText => self.convert_to_text(),
            Action::ChangeCase(c) => self.edit_selected_text(|t| t.case = c),
            Action::AlignText(a) => self.edit_selected_text(|t| t.align = a),
            Action::TypeOnPath => self.type_on_selected_path(),
            Action::RoundCorners => self.open_corner_dialog(),
            Action::ToggleStitchLines => {
                use crate::canvas::StitchView;
                // (Off: back to the view it was turned on in.)
                self.set_stitch_view(match self.ws.view_tools.stitch_view {
                    StitchView::Lines => self.ws.view_tools.before_lines,
                    _ => StitchView::Lines,
                });
            }
            Action::ShowThread => self.set_stitch_view(crate::canvas::StitchView::Thread),
            Action::ToggleShapes => {
                use crate::canvas::StitchView;
                self.set_stitch_view(match self.ws.view_tools.stitch_view {
                    StitchView::Shapes => StitchView::Thread,
                    _ => StitchView::Shapes,
                });
            }
            Action::TogglePoints => {
                self.ws.view_tools.points = !self.ws.view_tools.points;
                self.keep_view();
            }
            Action::ToggleJumps => {
                self.prefs.show_jumps = !self.prefs.show_jumps;
                self.prefs.save();
            }
            Action::ToggleSewingArea => {
                self.prefs.show_sewing_area = !self.prefs.show_sewing_area;
                self.prefs.save();
            }
            Action::ToggleRealisticThread => {
                if self.realistic_thread_possible() {
                    self.prefs.realistic_thread = !self.prefs.realistic_thread;
                    self.prefs.save();
                }
            }
            Action::ToggleEditConnections => {
                self.prefs.edit_connections = !self.prefs.edit_connections;
                self.prefs.save();
            }
            Action::ToggleEditDirection => {
                self.prefs.edit_direction = !self.prefs.edit_direction;
                self.prefs.save();
            }
            Action::Settings => self.open_settings(self.settings_ui.section),
            Action::KeyboardShortcuts => self.open_keys_dialog(),
            Action::ReportIssue => crate::sew::open_url(&issue_url()),
            Action::ContactSupport => self.open_support(),
            Action::GettingStarted => crate::sew::open_url(crate::about::GETTING_STARTED_URL),
            Action::WhatsNew => self.updater.whats_new = true,
            Action::ToolsGlossary => crate::sew::open_url(crate::about::TOOLS_GLOSSARY_URL),
            Action::GitHub => crate::sew::open_url(crate::about::GITHUB_URL),
            Action::CrashLogs => self.show_crash_logs(),
            Action::About => self.about = true,
            Action::Quit => self.request_quit(),
            Action::Lock => {
                let sel = self.sel_indices();
                let images = self.selected_images();
                self.flag_objects(&sel, &images, Flag::Lock, true);
            }
            Action::Hide => {
                let sel = self.sel_indices();
                let images = self.selected_images();
                self.flag_objects(&sel, &images, Flag::Hide, true);
            }
            Action::UnlockAll => {
                let all: Vec<usize> = (0..self.ed.doc.shapes.len()).collect();
                let images: Vec<_> = self.image_placements().iter().map(|i| i.id.clone()).collect();
                self.flag_objects(&all, &images, Flag::Lock, false);
            }
            Action::ShowAll => self.flag_all(Flag::Hide, false),
            Action::CheckForUpdates => {
                let ctx = self.egui_ctx.clone().unwrap_or_default();
                self.updater.check(&ctx, true);
            }
            Action::ToggleDensity => {
                self.ws.view_tools.density = !self.ws.view_tools.density;
                if self.ws.view_tools.density {
                    let m = self.density_map();
                    let peak = format!("{:.0}", m.peak());
                    let (all, thick, piled) = m.counts();
                    let (from, past) = m.bands();
                    let share = |n: usize| format!("{:.0}", 100.0 * n as f64 / all.max(1) as f64);
                    self.ws.status = if thick == 0 {
                        tr!("Nothing thick: at most {peak} mm of thread a square millimetre.", peak = peak)
                    } else {
                        tr!(
                            "Yellow: over {thick} mm of thread a square millimetre, {yellow}% of the stitching. Red: over {piled}, where Issues says it piles up, {red}% (most {peak}).",
                            thick = format!("{from:.0}"),
                            yellow = share(thick - piled),
                            piled = format!("{past:.0}"),
                            red = share(piled),
                            peak = peak
                        )
                    };
                }
            }
            Action::ToggleOrder => self.ws.view_tools.order_labels = !self.ws.view_tools.order_labels,
            Action::ZoomIn => self.zoom_by(1.25),
            Action::ZoomOut => self.zoom_by(0.8),
            Action::ZoomFit => self.request_fit(),
            Action::ActualSize => self.zoom_key(100.0),
            Action::PlayPause => self.toggle_play(),
            Action::PrevStop => self.jump_stop(false),
            Action::NextStop => self.jump_stop(true),
            Action::Panel(p) => self.dock.toggle(p),
            Action::ToggleLeftDock => self.dock.left = !self.dock.left,
            Action::ToggleRightDock => self.dock.right = !self.dock.right,
        }
    }

    pub fn set_tool(&mut self, t: Tool) {
        // The window's part: the Agent panel put away, typing ended, the
        // tool strip's slot showing the tool chosen.
        if t != self.ws.tool {
            self.gradient_aim = None;
            self.auto_hide_agent();
        }
        if self.ws.tool.types() && t != self.ws.tool {
            self.finish_typing();
        }
        if let Some(slot) = crate::flyout::Group::of(t).and_then(|g| crate::flyout::slot(&mut self.ws.view_tools, g)) {
            *slot = t;
        }
        // The rest is the workspace's (see `Workspace::change_tool`).
        self.tell_ws();
        self.ws.change_tool(&mut self.ed, t);
        self.after_ws();
    }

    /// Quit's key alone, for while a window that takes every other one is
    /// up. (With the Mac's menu bar it comes from there.)
    pub(crate) fn quit_shortcut(&mut self, ctx: &egui::Context) {
        if self.native_menu_active() || !ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) {
            return;
        }
        let quit = crate::shortcuts::bindings()
            .into_iter()
            .find(|b| b.target.action() == Some(Action::Quit))
            .and_then(|b| Some((b, b.effective(&self.prefs.shortcuts)?)));
        if let Some((b, sc)) = quit
            && sc.cmd
            && ctx.input(|i| i.events.iter().any(|e| b.matches(e, sc)))
        {
            self.run_action(Action::Quit);
        }
    }

    /// Keyboard shortcuts for every action. With the macOS menu bar active,
    /// ⌘-shortcuts arrive as menu events instead and are skipped here.
    pub fn action_shortcuts(&mut self, ctx: &egui::Context) {
        // Typing with the Type tool: every key is text.
        if self.lettering.typing.is_some() {
            return;
        }
        let typing = crate::stitch_bar::typing(ctx);
        let native = self.native_menu_active();
        let mut todo = Vec::new();
        // No registry construction on frames without keyboard input.
        if !ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        }) {
            return;
        }
        // 1, 2 and 3: the real size and the two zooms set in Settings ›
        // General, as Wilcom's 1 is Zoom 1:1. The same key again goes back.
        if !typing {
            let key = ctx.input_mut(|i| {
                [(1, Key::Num1), (2, Key::Num2), (3, Key::Num3)]
                    .into_iter()
                    .find(|(_, k)| i.consume_key(Modifiers::NONE, *k))
                    .map(|(n, _)| n)
            });
            if let Some(n) = key {
                self.zoom_key(self.zoom_key_percent(n));
                return;
            }
        }
        let bindings = crate::shortcuts::bindings();
        ctx.input_mut(|i| {
            for binding in &bindings {
                let Some(sc) = binding.effective(&self.prefs.shortcuts) else {
                    continue;
                };
                let action = binding.target.action();
                // Space still pans; the canvas handles its tap-to-play default.
                if action == Some(Action::PlayPause) && Some(sc) == binding.default {
                    continue;
                }
                if (native && binding.menu && sc.cmd)
                    || (typing
                        && (!sc.cmd
                            || !matches!(
                                action,
                                Some(
                                    Action::Save
                                        | Action::SaveAs
                                        | Action::Open
                                        | Action::New
                                        | Action::CloseTab
                                )
                            )))
                {
                    continue;
                }
                let mut pressed = false;
                i.events.retain(|e| {
                    let hit = binding.matches(e, sc);
                    pressed |= hit;
                    !hit
                });
                if pressed {
                    todo.push(binding.target);
                }
            }
        });
        for target in todo {
            match target {
                crate::shortcuts::Target::Action(a) => self.run_action(a),
                crate::shortcuts::Target::Shape(kind) => {
                    self.ws.shapes.kind = kind;
                    self.set_tool(Tool::Shape);
                }
                crate::shortcuts::Target::IgnoreSnapping => {}
            }
        }
    }

    /// The menus as they are here: without the agents' commands when the
    /// AI features are off.
    pub(crate) fn menus(&self) -> Vec<(&'static str, Vec<Entry>)> {
        let mut all = menus();
        if !self.ai() {
            for (_, entries) in &mut all {
                keep_only(entries, |a| !of_ai(a));
            }
        }
        all
    }

    /// In-window menus (Linux, Windows). macOS uses the real menu bar.
    pub fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Plain menu buttons (not a MenuBar, which claims the whole row).
        ui.scope(|ui| {
            ui.visuals_mut().button_frame = false;
            ui.spacing_mut().item_spacing.x = 12.0;
            // Without a MenuBar egui doesn't roll over from one open menu to
            // the next, so the bar remembers which of its titles had its menu
            // open (and forgets it once that menu has closed, so hovering
            // opens nothing until the next click).
            let open_title = ui.scope_id().with("menu-bar-open-title");
            let was_open = ui
                .data(|d| d.get_temp::<Option<egui::Id>>(open_title))
                .flatten()
                .filter(|id| egui::Popup::is_id_open(&ctx, *id));
            // A lesson's pointer really moves, and on its way from the open
            // title into its menu it clips the next title, which would swap
            // the menu from under it: the teacher's menus don't roll over.
            let rolls_over = !self.teach.acting();
            let mut now_open = None;
            for (title, entries) in self.menus() {
                // A menu hangs from its title, so it has the window below
                // that to open in: more rows than fit there scroll. The
                // title's bottom edge is last frame's (it was drawn before
                // it could be clicked), measured and not worked out from
                // the bar: the titles sit centred in a taller title bar,
                // and a menu thought to have more room than it has opens
                // beside its title, over the next ones.
                let hangs_from = egui::Id::unique(("menu-title-bottom", title));
                let top = ui
                    .data(|d| d.get_temp::<f32>(hangs_from))
                    .unwrap_or_else(|| ui.max_rect().bottom());
                let max_h = menu_max_height(ui, top);
                // Frameless buttons have no hover look, so it's painted here,
                // behind the label (the slot is filled once the response is
                // known).
                let backdrop = ui.painter().add(egui::Shape::Noop);
                let title_resp = ui
                    .menu_button(tr(title), |ui| {
                        menu_scrolled(ui, max_h, |ui| self.menu_entries(ui, &ctx, &entries));
                    })
                    .response;
                ui.data_mut(|d| d.insert_temp(hangs_from, title_resp.rect.bottom()));
                if self.capture.as_ref().and_then(|c| c.menu.as_deref())
                    .is_some_and(|m| m.split(" › ").next() == Some(title))
                {
                    egui::Popup::open_id(&ctx, egui::Popup::menu(&title_resp).get_id());
                }

                let popup_id = egui::Popup::default_response_id(&title_resp);
                if title_resp.hovered()
                    && !title_resp.clicked()
                    // (A finger is over a title only as it presses it: its
                    // tap opens the menu, and would shut one open by then.)
                    && !title_resp.is_pointer_button_down_on()
                    && rolls_over
                    && was_open.is_some_and(|open| open != popup_id)
                {
                    egui::Popup::open_id(&ctx, popup_id);
                }
                if egui::Popup::is_id_open(&ctx, popup_id) {
                    now_open = Some(popup_id);
                }
                if title_resp.hovered() || now_open == Some(popup_id) {
                    // The palette's tint, as on the menu rows: the theme's hovered
                    // fill is all but the bar's own colour in the light theme.
                    let corner_radius = ui.visuals().widgets.hovered.corner_radius;
                    ui.painter().set(
                        backdrop,
                        egui::Shape::rect_filled(
                            title_resp.rect.expand2(egui::vec2(MENU_TITLE_PAD, 0.0)),
                            corner_radius,
                            crate::theme::pal_ui(ui).pressed,
                        ),
                    );
                }
            }
            ui.data_mut(|d| d.insert_temp(open_title, now_open));
        });
    }

    fn menu_entries(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, entries: &[Entry]) {
        let ms = self.menu_state();
        self.menu_entries_with(ui, ctx, entries, &ms);
    }

    fn menu_entries_with(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        entries: &[Entry],
        ms: &MenuState,
    ) {
        ui.set_min_width(220.0);
        // The theme's hovered fill is for buttons on the dock and is all but
        // the menu's own fill in the light theme, so a row showed nothing.
        let hover = crate::theme::pal_ui(ui).pressed;
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.hovered.weak_bg_fill = hover;
        widgets.open.weak_bg_fill = hover;
        // A column for check marks, only in a menu that has something to
        // check, and the same width on every row of it (submenus too), so
        // the labels line up. Not spaces: their width is the font's, and
        // a submenu's title had none.
        let checks = entries
            .iter()
            .any(|e| matches!(e, Item(a, _, _) if self.action_checked(*a).is_some()));
        let row = |checked: bool, label: egui::Atom<'static>| -> egui::Atoms<'static> {
            let mut atoms = egui::Atoms::default();
            if checks {
                atoms.push_right(egui::Atom::paint(
                    egui::Vec2::splat(MENU_CHECK),
                    move |ui, args| {
                        if checked {
                            crate::icons::paint(
                                ui.painter(),
                                args.rect,
                                crate::icons::Icon::Check,
                                args.fallback_text_color,
                            );
                        }
                    },
                ));
            }
            atoms.push_right(label);
            atoms
        };
        for e in entries {
            match e {
                Sep => {
                    ui.separator();
                }
                Sub(title, v) => {
                    let sub = ui
                        .menu_button(row(false, tr(*title).into()), |ui| {
                            menu_scrolled(ui, submenu_max_height(ui), |ui| {
                                self.menu_entries_with(ui, ctx, v, ms);
                            });
                        })
                        .response;
                    self.menu_reveal(&sub, tr(*title));
                    if self.capture.as_ref().and_then(|c| c.menu.as_deref())
                        .is_some_and(|m| m.split(" › ").nth(1) == Some(*title))
                    {
                        let id = egui::containers::menu::SubMenu::id_from_widget_id(sub.id);
                        egui::containers::menu::MenuState::mark_shown(ctx, id);
                        egui::containers::menu::MenuState::from_ui(ui, |state, _| state.open_item = Some(id));
                    }
                }
                MachineRow => {
                    if let Some(label) = self.machine_export_label() {
                        let (a, sc) = MACHINE_ITEM;
                        let mut b = egui::Button::new(row(false, label.clone().into()));
                        if let Some(sc) = self.shortcut_for_action(a, sc) {
                            b = b.shortcut_text(ctx.format_shortcut(&sc.egui()));
                        }
                        let resp = ui.add_enabled(self.action_enabled_with(a, ms), b);
                        self.menu_reveal(&resp, &label);
                        if resp.clicked() {
                            self.run_action(a);
                            ui.close();
                        }
                        ui.separator();
                    }
                }
                RecentMenu => {
                    let submenu = ui.menu_button(row(false, tr(RECENT_TITLE).into()), |ui| {
                        menu_scrolled(ui, submenu_max_height(ui), |ui| {
                            ui.set_min_width(220.0);
                            for (i, label) in self.recent.labels().into_iter().take(crate::recent::MENU).enumerate() {
                                let full = self.recent.files()[i].display().to_string();
                                if ui.button(label).on_hover_text(full).clicked() {
                                    self.run_action(Action::OpenRecent(i));
                                    ui.close();
                                }
                            }
                            if !self.recent.files().is_empty() {
                                ui.separator();
                            }
                            let more = egui::Button::new(tr(SHOW_MORE_RECENT));
                            if ui
                                .add_enabled(
                                    self.action_enabled_with(Action::ShowRecent, ms),
                                    more,
                                )
                                .clicked()
                            {
                                self.run_action(Action::ShowRecent);
                                ui.close();
                            }
                            let clear = egui::Button::new(tr(CLEAR_RECENT));
                            if ui
                                .add_enabled(
                                    self.action_enabled_with(Action::ClearRecent, ms),
                                    clear,
                                )
                                .clicked()
                            {
                                self.run_action(Action::ClearRecent);
                                ui.close();
                            }
                        });
                    });
                    // (Held open for a screenshot: `ZIGZAG_CAPTURE_MENU="File › Open Recent"`.)
                    if self.capture.as_ref().and_then(|c| c.menu.as_deref())
                        .is_some_and(|m| m.split(" › ").nth(1) == Some(RECENT_TITLE))
                    {
                        let id = egui::containers::menu::SubMenu::id_from_widget_id(submenu.response.id);
                        egui::containers::menu::MenuState::mark_shown(ctx, id);
                        egui::containers::menu::MenuState::from_ui(ui, |state, _| state.open_item = Some(id));
                    }
                }
                Item(a, label, sc) => {
                    // The check is drawn, not typed: the fallback UI fonts
                    // (Arial on Windows) have no ✓ and show a box instead.
                    let checked = self.action_checked(*a).unwrap_or(false);
                    let mut b = egui::Button::new(row(checked, tr(*label).into()));
                    if let Some(sc) = self.shortcut_for_action(*a, *sc) {
                        b = b.shortcut_text(ctx.format_shortcut(&sc.egui()));
                    }
                    let resp = ui.add_enabled(self.action_enabled_with(*a, ms), b);
                    self.menu_reveal(&resp, tr(*label));
                    if resp.clicked() {
                        self.run_action(*a);
                        ui.close();
                    }
                }
            }
        }
    }

    /// A menu's row the teacher is looking for (see `Teach::menu_reveal`):
    /// the menu is scrolled to it, where it's longer than the window has
    /// room for.
    fn menu_reveal(&mut self, row: &egui::Response, label: &str) {
        let Some((name, since)) = &self.teach.menu_reveal else { return };
        if row.ctx.input(|i| i.time) - since > 1.5 {
            self.teach.menu_reveal = None;
        } else if *name == crate::teach::plain(label) {
            row.scroll_to_me(Some(egui::Align::Center));
            row.ctx.request_repaint();
            self.teach.menu_reveal = None;
        }
    }

    pub fn zoom_by(&mut self, f: f32) {
        let rect = self.ws.canvas_rect;
        if rect.width() > 0.0 {
            self.ws.view.zoom_at(rect, rect.center(), f);
        }
    }

    pub fn native_menu_active(&self) -> bool {
        self.native_menu.is_some()
    }
}

/// The width of the check-mark column in an in-window menu.
const MENU_CHECK: f32 = 12.0;

/// Horizontal padding of a menu title's highlight: the titles sit 12 px apart, so 5 px a side leaves 2 px between neighbours.
const MENU_TITLE_PAD: f32 = 5.0;

/// The least of a menu's rows shown, however short the window: two rows.
const MENU_MIN_HEIGHT: f32 = 40.0;

/// The most room the rows of an in-window menu get when the menu opens at
/// `top`: the window from there down, less the menu's own frame and a
/// little air under it. (egui has no such limit: a menu taller than the
/// window is moved up over the bar and its last rows can't be reached.)
fn menu_max_height(ui: &egui::Ui, top: f32) -> f32 {
    let frame = ui.spacing().menu_margin.sum().y;
    let air = crate::theme::space::M;
    (ui.ctx().content_rect().bottom() - top - frame - air).max(MENU_MIN_HEIGHT)
}

/// The same for a submenu, which opens beside its row and is moved up to
/// fit: the whole window, with air above as well.
fn submenu_max_height(ui: &egui::Ui) -> f32 {
    menu_max_height(ui, ui.ctx().content_rect().top() + crate::theme::space::M)
}

/// A menu's rows, scrolling once there are more than `max_h` of them. A
/// menu that fits is laid out as it was without this. One that doesn't
/// shows a thin scroll bar from the start, and not only once the pointer
/// is over it, to say there's more below; the bar has a strip of its
/// own, clear of the shortcuts and the submenu arrows.
fn menu_scrolled(ui: &mut egui::Ui, max_h: f32, add: impl FnOnce(&mut egui::Ui)) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.dormant_handle_opacity = 0.5;
    scroll.floating_allocated_width = 6.0;
    egui::ScrollArea::vertical()
        .max_height(max_h)
        .min_scrolled_height(max_h)
        .show(ui, add);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couching_is_available_for_a_stroke_in_both_menus() {
        let mut s = crate::app::Studio::with_file(None, None);
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"><path id="line" fill="none" stroke="red" d="M2 2L50 20"/></svg>"#;
        s.set_document(zigzag::document::Document::from_svg(svg, "line", None).unwrap());
        s.set_selection(&[0]);
        let action = Action::Kind(Kind::Couching);
        assert!(s.action_enabled(action));
        assert!(s.action_enabled_with(action, &s.menu_state()));
    }

    #[test]
    fn merge_run_segments_is_a_command_with_a_shortcut() {
        let mut s = crate::app::Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="a" d="M10 10 L30 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 10 L50 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
        </svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "runs", None).unwrap());
        s.set_selection(&[0, 1]);
        assert!(s.action_enabled(Action::MergeRuns));
        assert!(s.action_enabled_with(Action::MergeRuns, &s.menu_state()));
        assert!(
            crate::shortcuts::bindings()
                .iter()
                .any(|b| b.target == crate::shortcuts::Target::Action(Action::MergeRuns))
        );
        s.run_action(Action::MergeRuns);
        assert_eq!(s.ed.doc.shapes.len(), 1);
        assert_eq!(s.sel_indices(), vec![0]);
        assert!(s.ws.status.contains("Merged"), "{}", s.ws.status);
        assert_eq!(s.ed.undo.len(), 1, "one undo step");
    }

    #[test]
    fn merge_run_segments_needs_two_run_objects_selected() {
        let mut s = crate::app::Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <rect id="fill" x="5" y="5" width="20" height="20" fill="#cc0000"/>
            <path id="a" d="M10 30 L30 30" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 30 L50 30" fill="none" stroke="#0000cc" stroke-width="0.3"/>
            <text id="words" x="5" y="25" font-size="5" fill="#000000">Hi</text>
        </svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "runs", None).unwrap());
        let at = |s: &crate::app::Studio, name: &str| {
            let ids: Vec<String> = s.ed.doc.shapes.iter().map(|x| x.id.clone()).collect();
            ids.iter().position(|id| id.starts_with(name)).unwrap()
        };
        for one in ["fill", "words", "a"] {
            let i = at(&s, one);
            s.set_selection(&[i]);
            assert!(
                !s.action_enabled(Action::MergeRuns),
                "{one} alone isn't enough"
            );
            assert!(!s.action_enabled_with(Action::MergeRuns, &s.menu_state()));
        }
        s.set_selection(&[at(&s, "a"), at(&s, "b")]);
        assert!(s.action_enabled(Action::MergeRuns));
        assert!(s.action_enabled_with(Action::MergeRuns, &s.menu_state()));
    }

    #[test]
    fn merge_run_segments_explains_cause_and_solution_when_it_fails() {
        let mut s = crate::app::Studio::with_file(None, None);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="a" d="M10 10 L20 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 10 L40 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
        </svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "runs", None).unwrap());
        s.set_selection(&[0, 1]);
        assert!(s.action_enabled(Action::MergeRuns));
        s.run_action(Action::MergeRuns);
        assert_eq!(s.ed.doc.shapes.len(), 2, "nothing changed");
        let err = s.layout.merge_error.as_ref().expect("an error dialog");
        assert!(
            err.message.contains("aren't touching within 0.1 mm"),
            "{}",
            err.message
        );
        assert!(err.message.contains("Move or extend"), "{}", err.message);
        assert!(s.ws.status.contains("Couldn't merge"), "{}", s.ws.status);
        // Different threads show why they can't merge either.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
            <path id="a" d="M10 10 L30 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <path id="b" d="M30 10 L50 10" fill="none" stroke="#0000cc" stroke-width="0.3"/>
        </svg>"##;
        s.layout.merge_error = None;
        s.set_document(zigzag::document::Document::from_svg(svg, "runs", None).unwrap());
        s.set_selection(&[0, 1]);
        s.run_action(Action::MergeRuns);
        let err = s.layout.merge_error.as_ref().expect("an error dialog");
        assert!(
            err.message.contains("same thread and drawing kind"),
            "{}",
            err.message
        );
        assert!(
            err.message.contains("all lines or all filled shapes"),
            "{}",
            err.message
        );
        // Ones that do touch aren't told to be moved until they do: a stop
        // between them, or something sewn between them.
        let runs = r##"<path id="a" d="M10 10 L30 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
            <rect id="leaf" x="30" y="5" width="20" height="10" fill="#00aa00"/>
            <path id="b" d="M30 10 L50 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>"##;
        for (stop, says) in [(true, "Turn off that Stop"), (false, "in the sewing order")] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">{runs}</svg>"##
            );
            s.layout.merge_error = None;
            s.set_document(zigzag::document::Document::from_svg(&svg, "runs", None).unwrap());
            s.ed.doc.shapes[0].params.stop = stop.then_some(true);
            s.set_selection(&[0, 2]);
            s.run_action(Action::MergeRuns);
            let err = s.layout.merge_error.as_ref().expect("an error dialog");
            assert!(err.message.contains(says), "{}", err.message);
            assert!(!err.message.contains("Move or extend"), "{}", err.message);
        }
    }

    #[test]
    fn view_has_the_three_views_and_one_of_them_is_ticked() {
        use crate::canvas::StitchView;
        let mut s = crate::app::Studio::with_file(None, None);
        let views = [Action::ToggleShapes, Action::ShowThread, Action::ToggleStitchLines];
        let ticked = |s: &crate::app::Studio| views.map(|a| s.action_checked(a) == Some(true));
        s.run_action(Action::ToggleShapes);
        assert_eq!(ticked(&s), [true, false, false]);
        s.run_action(Action::ToggleStitchLines);
        assert_eq!(ticked(&s), [false, false, true]);
        s.run_action(Action::ShowThread);
        assert_eq!(ticked(&s), [false, true, false]);
        // (It's a choice, not a switch: chosen again, it stays.)
        s.run_action(Action::ShowThread);
        assert_eq!(s.ws.view_tools.stitch_view, StitchView::Thread);
    }

    #[test]
    fn the_menus_have_each_command_once() {
        let mut seen = std::collections::HashSet::new();
        for (a, label, _) in all_actions() {
            assert!(seen.insert(*a), "{label} is in the menus twice");
        }
        // One way to turn things in the menus: the dialog.
        let turns: Vec<_> = all_actions().iter().filter(|(_, l, _)| l.starts_with("Rotate")).map(|(_, l, _)| *l).collect();
        assert_eq!(turns, ["Rotate…"]);
    }

    #[test]
    fn realistic_thread_needs_stitches_drawn_on_the_gpu() {
        // No GPU (as on a computer whose graphics can't draw them): View ›
        // Realistic Thread is off and can't be turned on; the choice kept
        // for when it can is left as it was.
        let mut s = crate::app::Studio::with_file(None, None);
        assert!(s.gpu.is_none() && s.prefs.realistic_thread);
        assert!(!s.action_enabled(Action::ToggleRealisticThread));
        assert_eq!(s.action_checked(Action::ToggleRealisticThread), Some(false));
        s.run_action(Action::ToggleRealisticThread);
        assert!(s.prefs.realistic_thread);
    }

    #[test]
    fn a_menu_without_some_commands_has_no_stray_rules() {
        // As on a device with no agents, no Quit and its own updates.
        let gone = |a: Action| {
            matches!(
                a,
                Action::AskAgent
                    | Action::Panel(PanelId::Agent)
                    | Action::CheckForUpdates
                    | Action::Quit
                    | Action::CrashLogs
                    | Action::About
            )
        };
        let mut left = 0;
        for (title, mut entries) in menus() {
            // (Whatever the menus are on the computer the test runs on:
            // the Mac's keep Quit and About elsewhere.)
            entries.extend([Sep, QUIT_ITEM, Sep, Sep, UPDATES_ITEM]);
            entries.insert(0, ABOUT_ITEM);
            keep_only(&mut entries, |a| !gone(a));
            assert!(!entries.is_empty(), "{title}");
            assert!(
                !entries.iter().any(|e| matches!(e, Item(a, ..) if gone(*a))),
                "{title}"
            );
            assert!(!matches!(entries.first(), Some(Sep)), "{title}");
            assert!(!matches!(entries.last(), Some(Sep)), "{title}");
            assert!(
                !entries.windows(2).any(|w| matches!(w, [Sep, Sep])),
                "{title}"
            );
            left += entries.len();
        }
        assert!(left > 60, "the rest is all still there: {left}");
        assert_eq!(offered(Action::AskAgent), crate::platform::PROGRAMS);
        assert_eq!(offered(Action::Quit), crate::platform::QUITS);
        assert_eq!(offered(Action::CheckForUpdates), crate::platform::UPDATES);
    }

    /// Where `text` is drawn in the last frame, from its painted shapes.
    fn text_left(h: &egui_kittest::Harness<'_, crate::app::Studio>, text: &str) -> Option<f32> {
        fn find(shape: &egui::Shape, text: &str) -> Option<f32> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos.x),
                egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
                _ => None,
            }
        }
        h.output().shapes.iter().find_map(|c| find(&c.shape, text))
    }

    #[test]
    fn in_window_menu_labels_line_up_with_and_without_checks_and_submenus() {
        use egui_kittest::kittest::Queryable;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::Vec2::new(900.0, 700.0))
            .build_ui_state(
                |ui, s: &mut crate::app::Studio| s.menu_bar(ui),
                crate::app::Studio::with_file(None, None),
            );
        h.get_by_label("View").click();
        h.run_steps(4);
        // A checked toggle, an unchecked one and a submenu: one column.
        let grid = text_left(&h, "Grid").expect("Grid is drawn");
        let guides = text_left(&h, "Smart Guides").expect("Smart Guides is drawn");
        let units = text_left(&h, "Units").expect("Units is drawn");
        assert!((grid - guides).abs() < 0.5, "Grid at {grid}, Smart Guides at {guides}");
        assert!((grid - units).abs() < 0.5, "Grid at {grid}, the Units submenu at {units}");
        // With room for the check mark before them.
        let left = h.get_by_label("View").rect().left() as f32;
        assert!(grid > left + MENU_CHECK, "no room for a check: {grid} vs {left}");
    }

    #[test]
    fn open_recent_lists_what_was_opened_and_opens_it_again() {
        use egui_kittest::kittest::Queryable;
        let dir = std::env::temp_dir().join(format!("zigzag-open-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = |name: &str| {
            let f = dir.join(name);
            std::fs::write(
                &f,
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect x="5" y="5" width="30" height="30" fill="#c33"/></svg>"##,
            )
            .unwrap();
            f
        };
        let (one, two) = (svg("one.svg"), svg("two.svg"));
        let mut s = crate::app::Studio::with_file(None, None);
        assert!(!s.action_enabled(Action::ClearRecent));
        s.load(&one);
        s.load(&two);
        assert_eq!(s.recent.labels(), ["two.svg", "one.svg"]);
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::Vec2::new(900.0, 700.0))
            .build_ui_state(|ui, s: &mut crate::app::Studio| s.menu_bar(ui), s);
        h.get_by_label("File").click();
        h.run_steps(4);
        h.get_by_label("Open Recent").click();
        h.run_steps(4);
        h.get_by_label("Clear Menu");
        h.get_by_label("one.svg").click();
        h.run_steps(4);
        // Its tab is in front, and it's the newest on the list now.
        let s = h.state_mut();
        assert_eq!(s.ed.doc.path.as_deref(), Some(one.as_path()));
        assert_eq!(s.recent.labels(), ["one.svg", "two.svg"]);
        // A file that's gone is taken off the list, not opened.
        std::fs::remove_file(&two).unwrap();
        s.run_action(Action::OpenRecent(1));
        assert_eq!(s.recent.labels(), ["one.svg"]);
        assert!(s.ws.status.contains("isn't there any more"), "{}", s.ws.status);
        s.run_action(Action::ClearRecent);
        assert!(s.recent.files().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn show_more_opens_the_recent_tab_and_the_menu_lists_only_ten() {
        use egui_kittest::kittest::Queryable;
        let mut s = crate::app::Studio::with_file(None, None);
        assert!(!s.action_enabled(Action::ShowRecent));
        let dir = std::env::temp_dir().join("zigzag-show-more");
        for i in 0..12 {
            s.recent.note(&dir.join(format!("design{i:02}.svg")));
        }
        assert!(s.action_enabled(Action::ShowRecent));
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::Vec2::new(900.0, 900.0))
            .build_ui_state(|ui, s: &mut crate::app::Studio| s.menu_bar(ui), s);
        h.get_by_label("File").click();
        h.run_steps(4);
        h.get_by_label("Open Recent").click();
        h.run_steps(4);
        assert!(h.query_by_label("design11.svg").is_some());
        assert!(h.query_by_label("design02.svg").is_some());
        assert!(h.query_by_label("design01.svg").is_none());
        h.get_by_label("Show More…").click();
        h.run_steps(4);
        let s = h.state();
        assert!(s.library.open);
        assert_eq!(s.library.tab, crate::browse::Tab::Recent);
    }

    #[test]
    fn help_reports_an_issue_on_github_saying_which_zigzag() {
        let help = menus().pop().unwrap();
        assert_eq!(help.0, "Help");
        let has = |a: Action| help.1.iter().any(|e| matches!(e, Item(x, _, _) if *x == a));
        assert!(has(Action::ReportIssue) && has(Action::GitHub) && has(Action::CrashLogs));
        assert!(has(Action::ContactSupport) && has(Action::GettingStarted));
        assert!(has(Action::ToolsGlossary));
        // About is in Help where there's no app menu for it: once, anywhere.
        assert_eq!(has(Action::About), !cfg!(target_os = "macos"));
        assert_eq!(
            all_actions()
                .iter()
                .filter(|a| a.0 == Action::About)
                .count(),
            1
        );
        // The App Store handles updates in the sandboxed build.
        assert_eq!(
            all_actions()
                .iter()
                .filter(|a| a.0 == Action::CheckForUpdates)
                .count(),
            usize::from(crate::platform::UPDATES)
        );
        let url = issue_url();
        let (page, body) = url.split_once("?body=").unwrap();
        assert_eq!(page, "https://github.com/simpsoka/zigzag/issues/new");
        // One word to the browser: nothing in it that ends or splits a URL.
        assert!(
            body.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b))
        );
        assert!(body.contains(&format!("ZigZag%20{}%20on", env!("CARGO_PKG_VERSION"))));
        assert!(body.starts_with("%2A%2AWhat%20happened%2A%2A%0A"));
    }

    /// The Object menu's rows in a window `size`, the bar laid out by
    /// `bar`: where "Object" ends, and the first and last rows before and
    /// after the wheel is turned over the menu.
    fn object_menu_in(
        size: egui::Vec2,
        bar: impl FnMut(&mut egui::Ui, &mut crate::app::Studio),
    ) -> (f32, [egui::Rect; 2], [egui::Rect; 2]) {
        use egui_kittest::kittest::Queryable;
        let mut h = egui_kittest::Harness::builder()
            .with_size(size)
            .build_ui_state(bar, crate::app::Studio::with_file(None, None));
        let menus = h.state().menus();
        let (_, object) = menus.iter().find(|(t, _)| *t == "Object").unwrap();
        // (Commands with no shortcut: their label is the whole of their text.)
        let plain = |e: &Entry| match e {
            Item(_, label, None) => Some(*label),
            _ => None,
        };
        let first = object.iter().find_map(plain).unwrap();
        let last = object.last().and_then(plain).expect("the Object menu ends with a command with no shortcut");
        let rect = |h: &egui_kittest::Harness<'_, crate::app::Studio>, label: &str| {
            let r = h.get_by_label(label).rect();
            egui::Rect::from_min_max(
                egui::pos2(r.left() as f32, r.top() as f32),
                egui::pos2(r.right() as f32, r.bottom() as f32),
            )
        };
        let title = rect(&h, "Object");
        h.get_by_label("Object").click();
        h.run_steps(6);
        let before = [rect(&h, first), rect(&h, last)];
        h.hover_at(before[0].center());
        h.run_steps(2);
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -2000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(8);
        (title.bottom(), before, [rect(&h, first), rect(&h, last)])
    }

    #[test]
    fn a_menu_taller_than_the_window_stays_under_its_title_and_scrolls() {
        // The bar as the title bar lays it out (the titles centred in a
        // strip taller than they are), and as a plain row.
        for in_titlebar in [true, false] {
            for height in [260.0, 340.0] {
                let (title_bottom, before, after) =
                    object_menu_in(egui::Vec2::new(600.0, height), move |ui, s| {
                        if in_titlebar {
                            egui::Panel::top("titlebar")
                                .exact_size(crate::chrome::Bars::STANDARD.titlebar)
                                .show(ui, |ui| ui.horizontal_centered(|ui| s.menu_bar(ui)));
                        } else {
                            ui.horizontal(|ui| s.menu_bar(ui));
                        }
                    });
                let name = if in_titlebar { "title bar" } else { "row" };
                let at = format!("{name}, {height} high");
                // Under "Object", not over the bar or beside the title.
                assert!(
                    before[0].top() >= title_bottom,
                    "{at}: the menu opens at {}, its title ends at {title_bottom}",
                    before[0].top()
                );
                // Its last command starts out past the window's edge,
                assert!(before[1].bottom() > height, "{at}: the menu fits, nothing to test");
                // and the wheel brings it in.
                assert!(
                    after[1].bottom() <= height,
                    "{at}: the last command is still out of reach at {}",
                    after[1].bottom()
                );
                assert!(after[0].top() < before[0].top(), "{at}: the rows didn't move");
            }
        }
    }

    #[test]
    fn a_menu_that_fits_has_all_its_rows_showing() {
        let (title_bottom, before, after) = object_menu_in(egui::Vec2::new(600.0, 1000.0), |ui, s| {
            ui.horizontal(|ui| s.menu_bar(ui));
        });
        assert!(before[0].top() >= title_bottom);
        assert!(before[1].bottom() < 1000.0, "the last row ends at {}", before[1].bottom());
        // Nothing to scroll: the wheel leaves it where it is.
        assert_eq!(before, after);
    }

    /// A bar in a plain row, and for each menu a row that is only showing
    /// while that menu is open: its first submenu or command with no
    /// shortcut (whose label is the whole of its text).
    fn menu_bar_harness() -> (egui_kittest::Harness<'static, crate::app::Studio>, Vec<&'static str>) {
        let h = egui_kittest::Harness::builder()
            .with_size(egui::Vec2::new(600.0, 600.0))
            .build_ui_state(
                |ui, s: &mut crate::app::Studio| {
                    ui.horizontal(|ui| s.menu_bar(ui));
                },
                crate::app::Studio::with_file(None, None),
            );
        let firsts = h
            .state()
            .menus()
            .iter()
            .map(|(_, entries)| {
                entries
                    .iter()
                    .find_map(|e| match e {
                        Sub(label, _) | Item(_, label, None) => Some(*label),
                        _ => None,
                    })
                    .expect("a menu with a row that has no shortcut beside it")
            })
            .collect();
        (h, firsts)
    }

    fn is_showing(h: &egui_kittest::Harness<'_, crate::app::Studio>, label: &str) -> bool {
        use egui_kittest::kittest::Queryable;
        h.query_by_label(label).is_some()
    }

    fn title_center(h: &egui_kittest::Harness<'_, crate::app::Studio>, title: &str) -> egui::Pos2 {
        use egui_kittest::kittest::Queryable;
        let r = h.get_by_label(title).rect();
        egui::pos2((r.left() + r.right()) as f32 / 2.0, (r.top() + r.bottom()) as f32 / 2.0)
    }

    #[test]
    fn hovering_a_title_with_no_menu_open_opens_nothing() {
        let (mut h, firsts) = menu_bar_harness();
        h.hover_at(title_center(&h, "Edit"));
        h.run_steps(6);
        assert!(!is_showing(&h, firsts[0]), "File opened");
        assert!(!is_showing(&h, firsts[1]), "Edit opened");
    }

    #[test]
    fn hovering_another_title_after_a_click_rolls_the_menu_over() {
        use egui_kittest::kittest::Queryable;
        let (mut h, firsts) = menu_bar_harness();
        h.get_by_label("File").click();
        h.run_steps(6);
        assert!(is_showing(&h, firsts[0]));
        h.hover_at(title_center(&h, "Edit"));
        h.run_steps(3);
        assert!(!is_showing(&h, firsts[0]), "File's menu is still open");
        assert!(is_showing(&h, firsts[1]), "Edit's menu didn't open");
    }

    #[test]
    fn hovering_titles_opens_nothing_once_the_menu_is_closed() {
        use egui_kittest::kittest::Queryable;
        let (mut h, firsts) = menu_bar_harness();
        h.get_by_label("File").click();
        h.run_steps(6);
        assert!(is_showing(&h, firsts[0]));
        h.key_press(egui::Key::Escape);
        h.run_steps(6);
        assert!(!is_showing(&h, firsts[0]), "Escape left File open");
        h.hover_at(title_center(&h, "Edit"));
        h.run_steps(30);
        assert!(!is_showing(&h, firsts[0]));
        assert!(!is_showing(&h, firsts[1]), "Edit opened without a click");
    }

    fn filled_rects(shape: &egui::Shape, out: &mut Vec<(egui::Rect, egui::Color32)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| filled_rects(s, out)),
            egui::Shape::Rect(r) => out.push((r.rect, r.fill)),
            _ => {}
        }
    }

    fn fill_behind(h: &egui_kittest::Harness<'_, crate::app::Studio>, row: egui::Rect) -> Vec<egui::Color32> {
        let mut rects = Vec::new();
        for clipped in &h.output().shapes {
            filled_rects(&clipped.shape, &mut rects);
        }
        rects
            .into_iter()
            .filter(|(r, fill)| row.contains_rect(r.shrink(1.0)) && r.width() > row.width() * 0.5 && *fill != egui::Color32::TRANSPARENT)
            .map(|(_, fill)| fill)
            .collect()
    }

    fn title_fill(h: &egui_kittest::Harness<'_, crate::app::Studio>, title: egui::Rect) -> Option<egui::Rect> {
        let pressed = crate::theme::pal(&h.ctx).pressed;
        let mut rects = Vec::new();
        for clipped in &h.output().shapes {
            filled_rects(&clipped.shape, &mut rects);
        }
        rects
            .into_iter()
            .find(|(r, fill)| *fill == pressed && r.contains_rect(title) && r.width() < title.width() + 4.0 * MENU_TITLE_PAD)
            .map(|(r, _)| r)
    }

    #[test]
    fn a_hovered_menu_row_is_highlighted_in_both_themes() {
        use egui_kittest::kittest::Queryable;
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let (mut h, firsts) = menu_bar_harness();
            crate::theme::install_look(&h.ctx);
            h.ctx.set_theme(theme);
            h.get_by_label("File").click();
            h.run_steps(6);
            let row = h.get_by_label(firsts[0]).rect();
            h.hover_at(row.center());
            h.run_steps(3);
            assert!(
                fill_behind(&h, row).contains(&crate::theme::pal(&h.ctx).pressed),
                "{theme:?}: no hovered fill behind the row at {row:?}"
            );
        }
    }

    /// A finger arrives over a title in the moment it presses it, and is
    /// gone as it lifts: each tap opens that title's menu.
    #[test]
    fn tapping_from_title_to_title_opens_each_menu() {
        use egui_kittest::kittest::Queryable;
        let (mut h, firsts) = menu_bar_harness();
        h.run_steps(3);
        for (i, title) in [(0, "File"), (1, "Edit"), (0, "File")] {
            let pos = h.get_by_label(title).rect().center();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            h.input_mut().events.extend([egui::Event::PointerMoved(pos), button(true)]);
            h.step();
            h.step();
            h.input_mut().events.extend([button(false), egui::Event::PointerGone]);
            h.run_steps(5);
            assert!(is_showing(&h, firsts[i]), "{title} isn't open after a tap");
            assert!(!is_showing(&h, firsts[1 - i]), "two menus are open");
        }
    }

    #[test]
    fn a_hovered_or_open_menu_title_is_highlighted_in_both_themes() {
        use egui_kittest::kittest::Queryable;
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let (mut h, firsts) = menu_bar_harness();
            crate::theme::install_look(&h.ctx);
            h.ctx.set_theme(theme);
            h.run_steps(3);
            let edit = h.get_by_label("Edit").rect();
            h.hover_at(edit.center());
            h.run_steps(3);
            let fill = title_fill(&h, edit)
                .unwrap_or_else(|| panic!("{theme:?}: no fill behind the hovered Edit title at {edit:?}"));
            assert!(
                (fill.left() - (edit.left() - MENU_TITLE_PAD)).abs() < 0.5
                    && (fill.right() - (edit.right() + MENU_TITLE_PAD)).abs() < 0.5,
                "{theme:?}: Edit fill {fill:?} is not padded by {MENU_TITLE_PAD} either side of {edit:?}"
            );
            assert!((fill.height() - edit.height()).abs() < 0.5, "{theme:?}: fill height changed");

            h.get_by_label("File").click();
            h.run_steps(6);
            let file = h.get_by_label("File").rect();
            let row = h.get_by_label(firsts[0]).rect();
            h.hover_at(row.center());
            h.run_steps(3);
            assert!(
                title_fill(&h, file).is_some(),
                "{theme:?}: the open File title lost its fill at {file:?}"
            );
        }
    }
}
