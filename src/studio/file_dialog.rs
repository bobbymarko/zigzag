//! Open, Place, Save As and Export panels.
//!
//! On macOS a blocking `NSSavePanel` / `NSOpenPanel` (`rfd::FileDialog`)
//! runs its own modal loop from inside winit's event handler. AppKit can
//! spin the default run-loop mode during that loop, which runs the events
//! winit queued meanwhile (mouse motion over the panel, say); those re-enter
//! winit's handler, which panics inside an `extern "C"` callback, and the app
//! aborts ("panic in a function that cannot unwind", under `save_file`).
//!
//! So on macOS the panel is a sheet on the window instead: it returns at
//! once, and the choice comes back through the ordinary event loop, picked
//! up by [`Studio::poll_file_dialog`] on a later frame.
//!
//! On Linux the panel is the desktop's own file chooser: another program's
//! window, asked for over D-Bus. Waiting for it on the UI thread (as
//! `rfd::FileDialog` does, with no limit) left ZigZag's window unable to
//! draw or answer for as long as the chooser was open; and the chooser,
//! told of no window it belonged to, went behind ours at a click on it,
//! where nobody found it: ZigZag "froze". So there the chooser is waited
//! for off the UI thread too, it's given our window as its parent (the
//! desktop keeps it in front of it), nothing in our window answers
//! meanwhile but Esc, and Esc lets go of a chooser that never came.
//!
//! On Windows the blocking dialog runs its own loop over our window, which
//! goes on drawing. Given no owner it opened on the primary monitor, or
//! wherever Windows last put it, not over ZigZag; owned by our window it
//! is modal to it, but Windows still puts it where it was last shown, or
//! near its owner's top-left. So a window hook on the UI thread (see
//! `centre`) waits for the first visible position change, then centres it
//! on ZigZag's window within that monitor's work area. The window is only at
//! hand once a frame is running, so the dialog is shown from the next frame
//! (as on Linux) and answered there.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

#[cfg(any(windows, test))]
mod centre;

use crate::app::Studio;
use zigzag::i18n::tr;
use zigzag::tr;

/// What to do with the path once it's chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    Open,
    Place,
    ImportReference,
    ImportPattern,
    SaveAs {
        tab: u32,
        after: crate::tabs::AfterSave,
    },
    Export(&'static str),
    TestRegion,
    /// File › Export › Export Names…: the folder its files go in, and a list of
    /// names to read.
    NamesFolder,
    NamesList,
    /// Export Sizes' zip.
    SizesZip,
    /// A lesson's video: where it's saved.
    LessonVideo,
    /// Settings › Agent › Exports: the folder agents' files go in.
    ExportsFolder,
    /// File › Browse…: the folder to look in.
    BrowseFolder,
    /// The font menu's Add Fonts: font files, or folders of them.
    AddFonts,
    /// Settings › Checks: a stitch limits file to read, or where to write
    /// one.
    ImportLimits,
    ExportLimits,
    /// Settings › Appearance: a color theme to add, or where to write one
    /// (`SettingsUi::exporting`).
    ImportTheme,
    ExportTheme,
    /// File › Print › Template: where the PDF goes.
    Template { tab: u32 },
}

/// How this system shows a panel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// A sheet on our window (macOS), answered later.
    Sheet,
    /// A dialog that blocks until it's answered, owned by our window
    /// (Windows).
    Blocking,
    /// Another program's window (the desktop's chooser, on Linux and the
    /// like), answered later.
    Apart,
}

const SHOWN: Shown = if cfg!(target_os = "macos") {
    Shown::Sheet
} else if cfg!(windows) {
    Shown::Blocking
} else {
    Shown::Apart
};

/// A panel to show: the open kind, or the save kind.
pub(crate) struct Request {
    save: bool,
    /// A folder to choose, not a file.
    folder: bool,
    /// More than one can be chosen (to open, not to save).
    several: bool,
    filters: Vec<(String, Vec<String>)>,
    file_name: Option<String>,
    directory: Option<PathBuf>,
}

impl Request {
    pub fn open() -> Self {
        Self {
            save: false,
            folder: false,
            several: false,
            filters: Vec::new(),
            file_name: None,
            directory: None,
        }
    }

    pub fn save() -> Self {
        Self {
            save: true,
            ..Self::open()
        }
    }

    /// A folder to choose (made in the panel if it isn't there).
    pub fn folder() -> Self {
        Self {
            folder: true,
            ..Self::open()
        }
    }

    /// Several files (or folders) can be chosen at once.
    pub fn several(mut self) -> Self {
        self.several = true;
        self
    }

    pub fn filter(mut self, name: impl Into<String>, exts: &[&str]) -> Self {
        self.filters
            .push((name.into(), exts.iter().map(|e| e.to_string()).collect()));
        self
    }

    pub fn file_name(mut self, name: impl Into<String>) -> Self {
        self.file_name = Some(name.into());
        self
    }

    pub fn directory(mut self, dir: Option<PathBuf>) -> Self {
        self.directory = dir;
        self
    }

    /// The blocking dialog, owned by `parent` (Windows only: see the module
    /// notes). What was chosen: nothing, if it was cancelled.
    fn run(self, parent: &eframe::Frame) -> Vec<PathBuf> {
        #[cfg(windows)]
        let _centring = window_of(parent).and_then(centre::Centring::over);
        let mut d = rfd::FileDialog::new().set_parent(parent);
        for (name, exts) in &self.filters {
            d = d.add_filter(name, exts);
        }
        if let Some(n) = &self.file_name {
            d = d.set_file_name(n);
        }
        if let Some(dir) = &self.directory {
            d = d.set_directory(dir);
        }
        if self.several {
            let chosen = if self.folder { d.pick_folders() } else { d.pick_files() };
            return chosen.unwrap_or_default();
        }
        let chosen = if self.folder {
            d.pick_folder()
        } else if self.save {
            d.save_file()
        } else {
            d.pick_file()
        };
        chosen.into_iter().collect()
    }

    /// A panel answered later: a sheet on the window, or the desktop's
    /// chooser, kept in front of `parent` (our window).
    fn begin(self, parent: Option<&eframe::Frame>) -> Waiting {
        let mut d = rfd::AsyncFileDialog::new();
        if let Some(parent) = parent {
            d = d.set_parent(parent);
        }
        for (name, exts) in &self.filters {
            d = d.add_filter(name, exts);
        }
        if let Some(n) = &self.file_name {
            d = d.set_file_name(n);
        }
        if let Some(dir) = &self.directory {
            d = d.set_directory(dir);
        }
        let path = |h: Option<rfd::FileHandle>| h.iter().map(|h| h.path().to_path_buf()).collect();
        let paths = |h: Option<Vec<rfd::FileHandle>>| h.iter().flatten().map(|h| h.path().to_path_buf()).collect();
        if self.several && self.folder {
            let f = d.pick_folders();
            Box::pin(async move { paths(f.await) })
        } else if self.several {
            let f = d.pick_files();
            Box::pin(async move { paths(f.await) })
        } else if self.folder {
            let f = d.pick_folder();
            Box::pin(async move { path(f.await) })
        } else if self.save {
            let f = d.save_file();
            Box::pin(async move { path(f.await) })
        } else {
            let f = d.pick_file();
            Box::pin(async move { path(f.await) })
        }
    }
}

#[cfg(windows)]
fn window_of(frame: &eframe::Frame) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as _),
        _ => None,
    }
}

/// What was chosen, once it is: nothing, if it was cancelled.
type Waiting = Pin<Box<dyn Future<Output = Vec<PathBuf>>>>;

/// A panel on screen, or one answered and not yet acted on.
pub(crate) struct Pending {
    then: Then,
    answer: Answer,
    /// The status line as it was, while it says that a chooser is open
    /// (`Shown::Apart`).
    status: Option<String>,
}

enum Answer {
    /// Not shown yet: it's shown from the next frame, which has the window
    /// it's kept in front of (or owned by, on Windows).
    Asked(Request),
    Waiting(Waiting),
}

/// The status line while the desktop's chooser is open.
fn chooser_open() -> &'static str {
    tr("A file dialog is open. Press Esc here to cancel it.")
}

/// Wakes the UI when the sheet closes (the frame is idle until then).
struct Repaint(Option<eframe::egui::Context>);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        if let Some(ctx) = &self.0 {
            ctx.request_repaint();
        }
    }
}

impl Studio {
    /// Show a panel; `then` runs with the chosen path. Nothing happens while
    /// another is open.
    pub(crate) fn file_dialog(&mut self, req: Request, then: Then) {
        if self.file_dialog.is_some() {
            return;
        }
        // A lesson's step, given its file: the panel is the system's, where
        // the teacher's pointer doesn't go, so the file is taken as chosen.
        if !matches!(
            then,
            Then::LessonVideo | Then::ExportsFolder | Then::BrowseFolder
        ) && let Some(path) = self.teach.file.take()
        {
            return self.file_taken(then, Some(path), None);
        }
        // (A lesson's rehearsal has no one to choose a file.)
        if crate::teach::rehearse::stops_at("the system's file dialog") {
            return;
        }
        let mut status = None;
        let answer = match SHOWN {
            Shown::Sheet => Answer::Waiting(req.begin(None)),
            Shown::Blocking => {
                if let Some(ctx) = &self.egui_ctx {
                    ctx.request_repaint();
                }
                Answer::Asked(req)
            }
            Shown::Apart => {
                status = Some(std::mem::replace(&mut self.ws.status, chooser_open().to_string()));
                if let Some(ctx) = &self.egui_ctx {
                    ctx.request_repaint();
                }
                Answer::Asked(req)
            }
        };
        self.file_dialog = Some(Pending { then, answer, status });
        self.poll_file_dialog(None);
    }

    /// A panel is open: the window is the panel's until it closes.
    pub(crate) fn file_dialog_open(&self) -> bool {
        self.file_dialog.is_some()
    }

    /// Act on the panel's answer once there is one. `window` is ours, when
    /// the caller has it: a panel that waits for it is shown.
    pub(crate) fn poll_file_dialog(&mut self, window: Option<&eframe::Frame>) {
        let Some(Pending { then, answer, status }) = self.file_dialog.take() else {
            return;
        };
        let mut waiting = match answer {
            Answer::Asked(req) => match window {
                Some(window) if SHOWN == Shown::Blocking => {
                    return self.files_chosen(then, req.run(window), status);
                }
                Some(window) => req.begin(Some(window)),
                None => {
                    let answer = Answer::Asked(req);
                    self.file_dialog = Some(Pending { then, answer, status });
                    return;
                }
            },
            Answer::Waiting(f) => f,
        };
        let waker = Waker::from(Arc::new(Repaint(self.egui_ctx.clone())));
        match waiting.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(paths) => self.files_chosen(then, paths, status),
            Poll::Pending => {
                let answer = Answer::Waiting(waiting);
                self.file_dialog = Some(Pending { then, answer, status });
            }
        }
    }

    /// While the desktop's chooser is open, nothing in our window answers
    /// (the chooser is another program's window: ours would go on taking
    /// clicks and keys beside it, changing the design a Save As is about to
    /// write). Esc lets go of the chooser: one that never came, or went
    /// where it can't be found, isn't waited for any longer. What ends a
    /// press that began before (a key or button let go) still arrives.
    pub(crate) fn file_dialog_holds_input(&mut self, input: &mut eframe::egui::RawInput) {
        use eframe::egui::{Event, Key};
        if !self.file_dialog.as_ref().is_some_and(|p| p.status.is_some()) {
            return;
        }
        let esc = input.events.iter().any(|e| {
            matches!(e, Event::Key { key: Key::Escape, pressed: true, .. })
        });
        input.events.retain(|e| match e {
            Event::Key { pressed, .. } | Event::PointerButton { pressed, .. } => !pressed,
            Event::PointerGone | Event::WindowFocused(_) => true,
            _ => false,
        });
        input.dropped_files.clear();
        input.hovered_files.clear();
        if esc && let Some(p) = self.file_dialog.take() {
            self.chooser_closed(p.status);
        }
    }

    /// The status line goes back to what it was before the chooser opened
    /// (unless something else has been said since).
    fn chooser_closed(&mut self, status: Option<String>) {
        if let Some(was) = status
            && self.ws.status == chooser_open()
        {
            self.ws.status = was;
        }
    }

    /// The panel closed, with what was chosen in it (several, where the
    /// request says so).
    fn files_chosen(&mut self, then: Then, mut paths: Vec<PathBuf>, status: Option<String>) {
        if then == Then::AddFonts && paths.len() > 1 {
            self.chooser_closed(status);
            return self.add_fonts(paths);
        }
        self.file_chosen(then, paths.pop(), status);
    }

    /// The panel closed, with a path or without.
    pub(crate) fn file_chosen(&mut self, then: Then, path: Option<PathBuf>, status: Option<String>) {
        // (A file is opened, placed or saved in the person's own design;
        // one a lesson's step asked for, to place, in the lesson's.)
        // (And where a lesson's video goes is no change of document, nor
        // where agents' files go.)
        if !(self.teach.acting() && matches!(then, Then::Place | Then::ImportReference))
            && !matches!(
                then,
                Then::LessonVideo
                    | Then::ExportsFolder
                    | Then::BrowseFolder
                    | Then::AddFonts
                    | Then::ImportPattern
                    | Then::ImportLimits
                    | Then::ExportLimits
                    | Then::ImportTheme
                    | Then::ExportTheme
            )
        {
            self.teach_own_design();
        }
        self.file_taken(then, path, status);
    }

    fn file_taken(&mut self, then: Then, path: Option<PathBuf>, status: Option<String>) {
        self.chooser_closed(status);
        if then == Then::TestRegion {
            self.save_test_region(path);
            return;
        }
        let Some(path) = path else {
            return;
        };
        // (An export changes nothing: planning it all again after one, on
        // top of the plan the export itself made, was for nothing.)
        let changes = !matches!(
            then,
            Then::Export(_)
                | Then::Template { .. }
                | Then::LessonVideo
                | Then::NamesFolder
                | Then::NamesList
                | Then::SizesZip
                | Then::ExportsFolder
                | Then::BrowseFolder
                | Then::AddFonts
                | Then::ImportPattern
                | Then::ImportLimits
                | Then::ExportLimits
                | Then::ImportTheme
                | Then::ExportTheme
        );
        match then {
            Then::ImportPattern => self.import_pattern(&path),
            Then::ImportLimits => self.import_limits(&path),
            Then::ExportLimits => self.export_limits(&path),
            Then::ImportTheme => self.import_theme(&path),
            Then::ExportTheme => self.export_theme(&path),
            Then::Open => self.load(&path),
            Then::Place => self.place_svg(&path),
            Then::ImportReference => self.import_reference(path),
            Then::AddFonts => self.add_fonts(vec![path]),
            Then::SaveAs { tab, after } => {
                // The picker may have outlived the tab. Never save a
                // different design to its destination or close that tab.
                if self.session.rec == tab && self.save(Some(&path)) {
                    self.after_save(after);
                }
                // Save handles plan invalidation. A different tab may
                // already be in front.
                return;
            }
            Then::TestRegion => unreachable!("handled cancellation above"),
            Then::Export("all") => {
                self.remember_export_folder(&path);
                self.export_all_in_background(path)
            }
            Then::Export(ext) => {
                self.remember_export_folder(&path);
                self.ws.status = match self.export_to(ext, &path) {
                    Ok(()) => tr!("Exported {file}", file = path.display()),
                    Err(e) => tr!("Couldn't export {file}: {error}", file = path.display(), error = e),
                };
            }
            Then::Template { tab } => {
                // As for Save As, the picker can outlive the tab.
                if self.session.rec == tab {
                    self.save_template(&path);
                }
            }
            Then::LessonVideo => self.teach_film(path),
            Then::NamesFolder => self.names_folder_chosen(path),
            Then::SizesZip => self.sizes_zip_chosen(&path),
            Then::BrowseFolder => self.browse_to(path),
            Then::ExportsFolder => {
                self.prefs.exports_folder = Some(path);
                self.prefs.save();
            }
            Then::NamesList => {
                let now = self.egui_ctx.as_ref().map_or(0.0, |c| c.input(|i| i.time));
                self.names_list_chosen(path, now)
            }
        }
        if changes {
            self.ed.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Event, Key, Modifiers, PointerButton, RawInput};

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn button(pressed: bool) -> Event {
        Event::PointerButton {
            pos: egui::pos2(300.0, 300.0),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// A studio with the desktop's chooser open (and never answered).
    fn choosing() -> Studio {
        let mut s = Studio::with_file(None, None);
        s.file_dialog = Some(Pending {
            then: Then::Open,
            answer: Answer::Waiting(Box::pin(std::future::pending())),
            status: Some("Before.".to_string()),
        });
        s.ws.status = chooser_open().to_string();
        s
    }

    /// With the chooser open the window takes no clicks or keys (it's kept
    /// drawing, and would otherwise go on editing beside the chooser); a key
    /// or button held from before is still let go.
    #[test]
    fn the_window_waits_for_the_chooser() {
        let mut s = choosing();
        let mut input = RawInput {
            events: vec![
                Event::PointerMoved(egui::pos2(300.0, 300.0)),
                button(true),
                button(false),
                key(Key::A, true),
                key(Key::A, false),
                Event::Text("a".to_string()),
            ],
            ..Default::default()
        };
        s.file_dialog_holds_input(&mut input);
        assert_eq!(input.events, vec![button(false), key(Key::A, false)]);
        assert!(s.file_dialog_open());
        // (Waiting on, frame after frame, changes nothing.)
        s.poll_file_dialog(None);
        assert!(s.file_dialog_open());
        assert_eq!(s.ws.status, chooser_open());
    }

    /// Esc in the window lets go of a chooser that never came (or went
    /// where it can't be found): the commands work again, and the status
    /// line says what it said.
    #[test]
    fn esc_lets_go_of_the_chooser() {
        let mut s = choosing();
        let mut input = RawInput {
            events: vec![key(Key::Escape, true)],
            ..Default::default()
        };
        s.file_dialog_holds_input(&mut input);
        assert!(input.events.is_empty());
        assert!(!s.file_dialog_open());
        assert_eq!(s.ws.status, "Before.");
    }

    /// A chooser closed without a file leaves the status line as it was;
    /// one not shown yet waits for the frame that has the window.
    #[test]
    fn a_cancelled_chooser_leaves_no_trace() {
        let mut s = choosing();
        s.file_dialog.as_mut().unwrap().answer = Answer::Waiting(Box::pin(std::future::ready(Vec::new())));
        s.poll_file_dialog(None);
        assert!(!s.file_dialog_open());
        assert_eq!(s.ws.status, "Before.");

        let mut s = choosing();
        s.file_dialog.as_mut().unwrap().answer = Answer::Asked(Request::open());
        s.poll_file_dialog(None);
        assert!(matches!(
            s.file_dialog.as_ref().map(|p| &p.answer),
            Some(Answer::Asked(_))
        ));
    }

    /// A sheet on the window (macOS) holds the window itself: nothing is
    /// taken from the input, and Esc there is the sheet's own.
    #[test]
    fn a_sheet_holds_nothing_back() {
        let mut s = choosing();
        s.file_dialog.as_mut().unwrap().status = None;
        let events = vec![button(true), key(Key::Escape, true)];
        let mut input = RawInput {
            events: events.clone(),
            ..Default::default()
        };
        s.file_dialog_holds_input(&mut input);
        assert_eq!(input.events, events);
        assert!(s.file_dialog_open());
    }
}
