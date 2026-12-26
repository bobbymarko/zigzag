//! Picking up where you left off: what's open (the file, its unsaved
//! changes, the view and the selection) is written to ZigZag's folder
//! as you work, and reopened the next time the app starts, whether it was
//! quit or it crashed. A file opened with the app at launch opens on top
//! of what comes back, rather than in its place.
//!
//! `session.json` says which document and how it was shown; `recovery.svg`
//! holds unsaved changes. Images use private `source-*.asset` sidecars,
//! shared across edits and tabs; the SVG keeps only stable source keys.
//!
//! `sent.json` is the design last sent to the Skitch, so a job survives the
//! app too: at the next launch the Skitch window reopens if it was open,
//! reconnects, and when the machine reports that same design, its progress
//! shows on it as before (the machine itself keeps the design and where
//! the needle is).
//!
//! If the app went down while bringing the last session back (so the
//! document itself may be what crashed it), the next launch doesn't try
//! again: it keeps the recovered document aside as `recovery-crashed.svg`
//! and says so, rather than crashing at every launch.

use crate::app::{Snap, Studio, snap_matches, snapshot_of};
use crate::canvas::View;
use std::path::{Path, PathBuf};
use zigzag::design::{Block, Design, Run};
use zigzag::document::Document;
use zigzag::geom::P;
use zigzag::{tr, trn};

/// How long edits wait before they're written (a burst of them, one write).
const SETTLE_S: f64 = 1.5;
/// A write waits for the hand to be off the mouse for this long: it stops
/// the frame for as long as the disk takes to say the file is safe (ten or
/// twenty milliseconds each, on a fast one), which shows as a stutter in
/// the middle of a drag, a pan or a zoom.
const QUIET_S: f64 = 0.4;
/// But a change never waits longer than this, however long the gesture.
const LONGEST_S: f64 = 10.0;

/// Zero-allocation comparison key for one tab's entry in `session.json`.
#[derive(Clone, Debug, PartialEq)]
struct TabMetaKey {
    path: Option<PathBuf>,
    name: String,
    recovery: bool,
    rec: u32,
    view: (f64, f64, f32),
    selected: Option<usize>,
}

/// Zero-allocation comparison key for `session.json`, checked every frame
/// without constructing `serde_json::Value`.
#[derive(Clone, Debug, PartialEq)]
struct SessionMetaKey {
    skitch: bool,
    active: usize,
    tabs: Vec<TabMetaKey>,
}

enum FileOp {
    Source {
        path: PathBuf,
        source: std::sync::Arc<str>,
    },
    CleanSources {
        dir: PathBuf,
    },
    /// Required atomic write: without it, what it's part of isn't kept.
    Write { path: PathBuf, bytes: Vec<u8> },
    /// Best-effort atomic write (plan cache).
    WriteBestEffort { path: PathBuf, bytes: Vec<u8> },
    /// Remove recovery SVG and its plan file.
    RemoveRecovery { svg: PathBuf },
}

enum DocAckUpdate {
    Written {
        rev: u64,
        snap: Snap,
        plan_key: u64,
        plan_kept: bool,
    },
    Removed,
    PlanKept {
        plan_key: u64,
    },
}

struct DocAck {
    rec: u32,
    update: DocAckUpdate,
}

/// What came of a job.
struct SavedAck {
    docs: Vec<DocAck>,
    /// None unless all of it was written: it's written again.
    meta: Option<SessionMetaKey>,
    unkept: Vec<Unkept>,
}

struct Unkept {
    rec: u32,
    name: String,
    /// It as it was then, where it's what's in it: tried again once it's
    /// changed. (Nothing where the disk wouldn't take it: tried again.)
    at: Option<(u64, Snap)>,
    why: String,
}

impl Unkept {
    fn new(doc: &Document, rec: u32, e: anyhow::Error) -> Unkept {
        Unkept { rec, name: doc.name.clone(), at: Some((doc.rev(), snapshot_of(doc))), why: format!("{e:#}") }
    }
}

/// What's written for one document.
struct DocJob {
    name: String,
    ops: Vec<FileOp>,
    ack: DocAck,
}

struct SessionJob {
    id: u64,
    /// Each on its own: one that can't be written keeps no other from being.
    docs: Vec<DocJob>,
    /// `session.json`, then what's cleared out after it.
    ops: Vec<FileOp>,
    meta: SessionMetaKey,
    /// The documents whose changes can't be written, and why: the rest are.
    unkept: Vec<Unkept>,
    wake: Option<eframe::egui::Context>,
}

fn execute_job(job: SessionJob) -> (u64, SavedAck) {
    let SessionJob { id, docs, ops, meta, mut unkept, .. } = job;
    let mut acks = Vec::with_capacity(docs.len());
    let mut whole = true;
    for DocJob { name, ops, ack } in docs {
        match execute_ops(ops) {
            Ok(()) => acks.push(ack),
            Err(e) => {
                whole = false;
                unkept.push(Unkept { rec: ack.rec, name, at: None, why: e.to_string() });
            }
        }
    }
    whole &= execute_ops(ops).is_ok();
    (id, SavedAck { docs: acks, meta: whole.then_some(meta), unkept })
}

fn execute_ops(ops: Vec<FileOp>) -> std::io::Result<()> {
    for op in ops {
        match op {
            FileOp::Source { path, source } => {
                // Only the writer touches assets. Snapshots share the source Arc;
                // settled edits neither clone its bytes nor rewrite the asset.
                match std::fs::symlink_metadata(&path) {
                    Ok(meta) if meta.file_type().is_file() => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        write_atomic_as(&path, source.as_bytes(), true)?;
                    }
                    Err(e) => return Err(e),
                    Ok(_) => return Err(std::io::ErrorKind::AlreadyExists.into()),
                }
            }
            FileOp::CleanSources { dir } => clean_sources(&dir),
            FileOp::Write { path, bytes } => write_atomic_as(&path, &bytes, false)?,
            FileOp::WriteBestEffort { path, bytes } => {
                let _ = write_atomic_as(&path, &bytes, false);
            }
            FileOp::RemoveRecovery { svg } => {
                remove_recovery(&svg);
            }
        }
    }
    Ok(())
}

/// Persistent background `"zigzag-session"` thread that runs atomic file writes
/// and `sync_all()` off the UI thread and sends completion acks back.
struct SessionWriter {
    tx: Option<std::sync::mpsc::Sender<SessionJob>>,
    rx: std::sync::mpsc::Receiver<(u64, SavedAck)>,
    handle: Option<std::thread::JoinHandle<()>>,
    in_flight: Option<u64>,
    next_id: u64,
}

impl SessionWriter {
    fn spawn() -> Option<Self> {
        let (tx, job_rx) = std::sync::mpsc::channel::<SessionJob>();
        let (ack_tx, rx) = std::sync::mpsc::channel::<(u64, SavedAck)>();
        let handle = std::thread::Builder::new()
            .name("zigzag-session".into())
            .spawn(move || {
                while let Ok(mut job) = job_rx.recv() {
                    let wake = job.wake.take();
                    let res = execute_job(job);
                    if ack_tx.send(res).is_err() {
                        break;
                    }
                    if let Some(ctx) = wake {
                        ctx.request_repaint();
                    }
                }
            })
            .ok()?;
        Some(SessionWriter {
            tx: Some(tx),
            rx,
            handle: Some(handle),
            in_flight: None,
            next_id: 1,
        })
    }
}

impl Drop for SessionWriter {
    fn drop(&mut self) {
        // Close the job channel first so the worker finishes any in-flight write
        // and exits its loop cleanly instead of being aborted on process exit.
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[derive(Default)]
pub struct SessionState {
    /// Where the session is kept (None: not kept, as in tests).
    dir: Option<PathBuf>,
    /// When the next write is due (egui time), if something changed.
    due: Option<f64>,
    /// A document that isn't in front was changed (an agent working on
    /// it): that's to be written too.
    pub(crate) behind: bool,
    /// When the change that's waiting to be written was noticed.
    since: Option<f64>,
    /// The document in front as last written to its recovery file.
    saved_doc: Option<(u64, Snap)>,
    /// The recovery file of the document in front (see [`recovery_file`]);
    /// each tab has its own.
    pub(crate) rec: u32,
    /// The document in front's plan as kept beside its recovery file.
    pub(crate) plan: KeptPlan,
    /// What `session.json` last acknowledged writing.
    saved_meta: Option<SessionMetaKey>,
    /// Documents whose unsaved changes couldn't be written down.
    unkept: Vec<Unkept>,
    /// Background disk writer (spawned lazily on first async write).
    writer: Option<SessionWriter>,
    /// In tests, opt into the threaded `SessionWriter` path from `keep_session_at`.
    #[cfg(test)]
    async_writes: bool,
    /// The last session is being brought back: the first frame that
    /// completes clears the `restoring` marker.
    restoring: bool,
    /// The Skitch window was open with a design on the machine: reopen it
    /// (and reconnect) once there's an egui context.
    pub resume_skitch: bool,
    /// What the last restore said in the status bar is something gone
    /// wrong (a session it wouldn't reopen, changes it couldn't read),
    /// to be kept in sight. (Known here, not read from the message: it's
    /// in the interface's language.)
    trouble: bool,
}

/// Marks that a restore is under way (present at launch: the last one
/// never finished).
const RESTORING: &str = "restoring";

/// A tab's recovery file: `recovery.svg` for the first, `recovery-N.svg`
/// for the others.
pub(crate) fn recovery_file(rec: u32) -> String {
    if rec == 0 {
        "recovery.svg".into()
    } else {
        format!("recovery-{rec}.svg")
    }
}

/// A recovery file's kept plan (see `plan_keep.rs`): `recovery-3.plan`
/// beside `recovery-3.svg`.
fn plan_file(svg: &Path) -> PathBuf {
    svg.with_extension("plan")
}

/// Where a document's plan stands with the file kept beside its recovery
/// file (each tab has its own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeptPlan {
    /// The `plan_keep::key_of` of its recovery file as written (or read).
    pub(crate) key: Option<u64>,
    /// Its plan for that is kept (or was tried and couldn't be).
    pub(crate) kept: bool,
}

impl KeptPlan {
    /// Whether there's a plan to keep, given that `current` says the plan
    /// shown is the document's as it is.
    fn wanted(&self, current: bool) -> bool {
        current && self.key.is_some() && !self.kept
    }
}

fn source_file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("source-{key}.asset"))
}

/// How a recovery names a picture kept beside it (see
/// `zigzag::document::references::recovery_source_key`).
const SOURCE_ADDRESS: &str = "zigzag-session:";

/// Assets stay while any recovery (including a quarantined crash) needs them.
/// Undo owns its source Arcs and can persist a collected asset again.
fn clean_sources(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let Ok(files) = entries
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()
    else {
        return;
    };
    let named = |path: &PathBuf| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // (Nothing kept beside the recoveries: none of them is read for it.)
    if !files.iter().any(|path| named(path).starts_with("source-")) {
        return;
    }
    let mut used = std::collections::HashSet::new();
    for path in &files {
        let name = named(path);
        if name.starts_with("recovery") && name.ends_with(".svg") {
            // (One that can't be read may need any of them: all stay.)
            let Ok(xml) = std::fs::read(path) else {
                return;
            };
            // Its text is searched, not parsed: a recovery set aside
            // because it wouldn't load still names the pictures it needs.
            let xml = String::from_utf8_lossy(&xml);
            for at in xml.match_indices(SOURCE_ADDRESS).map(|(at, _)| at) {
                let rest = &xml[at..];
                let end = rest[SOURCE_ADDRESS.len()..]
                    .find(|c: char| !c.is_ascii_hexdigit())
                    .map_or(rest.len(), |n| SOURCE_ADDRESS.len() + n);
                if let Some(key) =
                    zigzag::document::references::recovery_source_key(&rest[..end])
                {
                    used.insert(key.to_owned());
                }
            }
        }
    }
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some(rest) = name.strip_prefix("source-") else {
            continue;
        };
        let (key, temporary) = if let Some(key) = rest.strip_suffix(".asset") {
            (key, false)
        } else if let Some(key) = rest.strip_suffix(".tmp") {
            (key, true)
        } else {
            continue;
        };
        if zigzag::document::references::recovery_source_key(&format!("zigzag-session:{key}"))
            .is_some()
            && (temporary || !used.contains(key))
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `doc` as its recovery file says it, the writes of its pictures added to
/// `ops`: none of them if it can't be written.
fn recovery_ops(doc: &Document, svg: &Path, ops: &mut Vec<FileOp>) -> anyhow::Result<String> {
    let dir = svg.parent().ok_or_else(|| anyhow::anyhow!("missing session folder"))?;
    let mut sources = Vec::new();
    let text = doc.recovery_with_sources(|source| {
        sources.push(FileOp::Source {
            path: source_file(dir, source.key()),
            source: source.source.clone(),
        });
    })?;
    ops.append(&mut sources);
    Ok(text)
}

fn read_recovery(
    xml: &str,
    name: &str,
    path: Option<PathBuf>,
    file: &Path,
) -> anyhow::Result<Document> {
    let mut doc = Document::from_svg(xml, name, path)?;
    let dir = file
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing session folder"))?;
    doc.resolve_recovery_sources(|key| {
        let asset = source_file(dir, key);
        // Never follow an injected symlink out of the session folder.
        anyhow::ensure!(
            std::fs::symlink_metadata(&asset)?.file_type().is_file(),
            "invalid session asset"
        );
        Ok(std::sync::Arc::from(std::fs::read_to_string(asset)?))
    })?;
    Ok(doc)
}

/// A document written to `svg` as a recovery of it is, its pictures
/// beside it: for a copy of ZigZag to read with [`read_copy`] (a lesson's
/// rehearsal).
pub(crate) fn write_copy(doc: &Document, svg: &Path) -> std::io::Result<()> {
    let mut ops = Vec::new();
    let xml = recovery_ops(doc, svg, &mut ops)
        .map_err(|e| std::io::Error::other(format!("{e:#}")))?;
    for op in ops {
        if let FileOp::Source { path, source } = op
            && !path.exists()
        {
            // Content-addressed by source key: write atomically once so
            // concurrent readers never see a truncated asset and multi-step
            // rehearsals don't rewrite multi-MB images on every step.
            let part = path.with_extension(format!("asset.{}.part", std::process::id()));
            std::fs::write(&part, source.as_bytes())?;
            std::fs::rename(&part, &path)?;
        }
    }
    let part = svg.with_extension(format!("svg.{}.part", std::process::id()));
    std::fs::write(&part, xml)?;
    std::fs::rename(&part, svg)
}

pub(crate) fn read_copy(svg: &Path, name: &str) -> anyhow::Result<Document> {
    let xml = std::fs::read_to_string(svg)?;
    read_recovery(&xml, name, None, svg)
}

/// A recovery file and the plan kept beside it go.
fn remove_recovery(svg: &Path) {
    let _ = std::fs::remove_file(svg);
    let _ = std::fs::remove_file(plan_file(svg));
}

/// The recovery number in a recovery file's name.
fn recovery_number(name: &str) -> Option<u32> {
    if name == "recovery.svg" {
        return Some(0);
    }
    name.strip_prefix("recovery-")?
        .strip_suffix(".svg")?
        .parse()
        .ok()
}

/// `recovery-3.svg` kept aside as `recovery-3-crashed.svg` (or
/// `recovery-3-crashed-2.svg`: one kept before is never written over).
fn aside(f: &Path, why: &str) -> PathBuf {
    let stem = f
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "recovery".into());
    let first = f.with_file_name(format!("{stem}-{why}.svg"));
    std::iter::once(first)
        .chain((2..).map(|n| f.with_file_name(format!("{stem}-{why}-{n}.svg"))))
        .find(|p| !p.exists())
        .unwrap_or_else(|| f.to_path_buf())
}

impl SessionState {
    /// Kept in ZigZag's settings folder.
    pub fn in_config() -> SessionState {
        SessionState::in_dir(crate::dock::config_file("session.json").and_then(|f| {
            let d = f.parent()?.to_path_buf();
            Some(d)
        }))
    }

    pub fn in_dir(dir: Option<PathBuf>) -> SessionState {
        SessionState {
            dir,
            ..Default::default()
        }
    }

    pub(crate) fn file(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(name))
    }

    /// Swap what's kept about the document in front with a tab's (see
    /// `tabs.rs`).
    pub(crate) fn swap_doc(
        &mut self,
        saved: &mut Option<(u64, Snap)>,
        rec: &mut u32,
        plan: &mut KeptPlan,
    ) {
        std::mem::swap(&mut self.saved_doc, saved);
        std::mem::swap(&mut self.rec, rec);
        std::mem::swap(&mut self.plan, plan);
    }

    /// A tab was closed: its unsaved changes go with it.
    pub(crate) fn forget_recovery(&mut self, rec: u32) {
        // Wait for any in-flight background write so we don't race with it.
        if let Some(w) = &mut self.writer {
            while w.in_flight.is_some() {
                match w.rx.recv() {
                    Ok((id, _)) => {
                        if w.in_flight == Some(id) {
                            w.in_flight = None;
                        }
                    }
                    Err(_) => {
                        w.in_flight = None;
                    }
                }
            }
        }
        if let Some(f) = self.file(&recovery_file(rec)) {
            remove_recovery(&f);
            if let Some(dir) = f.parent() {
                clean_sources(dir);
            }
        }
        if rec == self.rec {
            self.saved_doc = None;
            self.plan = KeptPlan::default();
        }
    }
}

/// Write `text` to `path` whole or not at all (a crash mid-write leaves the
/// old file).
pub(crate) fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Cloud downloads may replace a file in a user-chosen directory.
    // Never reuse or remove a sibling file that may belong to the user.
    loop {
        let tmp = path.with_extension(format!(
            "zigzag-tmp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if !tmp.exists() {
            return write_atomic_to(path, &tmp, text.as_bytes(), false);
        }
    }
}

/// `write_atomic`, for a file only this user may read (on Unix `0600`,
/// whatever the umask; elsewhere the settings folder is the user's own).
pub(crate) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    write_atomic_as(path, text.as_bytes(), true)
}

fn write_atomic_as(path: &Path, text: &[u8], private: bool) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    // Session files have reserved names. A crash can leave a temp file;
    // unlink it before create_new so a symlink cannot redirect our writes.
    let _ = std::fs::remove_file(&tmp);
    write_atomic_to(path, &tmp, text, private)
}

fn write_atomic_to(path: &Path, tmp: &Path, text: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if private {
            open.mode(0o600);
        }
    }
    let permissions = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Some(meta.permissions()),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "cannot replace a symbolic link",
            ));
        }
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut f = open.open(tmp)?;
    let result = (|| {
        if !private && let Some(permissions) = permissions {
            f.set_permissions(permissions)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if private {
                f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            }
        }
        #[cfg(not(unix))]
        let _ = private;
        f.write_all(text)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result?;
    // Persist the new directory entry before a recovery SVG can refer to it.
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

/// What `session.json` says about one tab.
fn tab_meta(
    doc: &Document,
    recovery: bool,
    rec: u32,
    view: &View,
    selected: Option<usize>,
) -> serde_json::Value {
    serde_json::json!({
        "path": doc.path.as_ref().map(|p| p.to_string_lossy()),
        "name": doc.name,
        "recovery": recovery,
        "recovery_file": recovery_file(rec),
        "view": [view.center.x, view.center.y, view.scale],
        "selected": selected,
    })
}

fn tab_meta_key(
    doc: &Document,
    recovery: bool,
    rec: u32,
    view: &View,
    selected: Option<usize>,
) -> TabMetaKey {
    TabMetaKey {
        path: doc.path.clone(),
        name: doc.name.clone(),
        recovery,
        rec,
        view: (view.center.x, view.center.y, view.scale),
        selected,
    }
}

fn tab_meta_matches(
    doc: &Document,
    recovery: bool,
    rec: u32,
    view: &View,
    selected: Option<usize>,
    saved: &TabMetaKey,
) -> bool {
    saved.recovery == recovery
        && saved.rec == rec
        && saved.selected == selected
        && saved.view == (view.center.x, view.center.y, view.scale)
        && saved.name == doc.name
        && saved.path == doc.path
}

impl Studio {
    fn session_meta_key(&self, recovery: bool) -> SessionMetaKey {
        let tabs = (0..self.tab_count())
            .map(|i| {
                if i == self.tabs.active {
                    tab_meta_key(
                        &self.ed.doc,
                        recovery,
                        self.session.rec,
                        &self.ws.view,
                        self.sel_index(),
                    )
                } else {
                    let t = &self.tabs.list[i];
                    tab_meta_key(&t.doc, t.modified, t.rec, &t.view, t.sel_index())
                }
            })
            .collect();
        SessionMetaKey {
            skitch: self.machine.open && self.machine.sent.is_some(),
            active: self.tabs.active,
            tabs,
        }
    }

    fn session_meta_matches(&self, recovery: bool, saved: &SessionMetaKey) -> bool {
        let skitch = self.machine.open && self.machine.sent.is_some();
        if saved.skitch != skitch
            || saved.active != self.tabs.active
            || saved.tabs.len() != self.tab_count()
        {
            return false;
        }
        for (i, k) in saved.tabs.iter().enumerate() {
            let ok = if i == self.tabs.active {
                tab_meta_matches(
                    &self.ed.doc,
                    recovery,
                    self.session.rec,
                    &self.ws.view,
                    self.sel_index(),
                    k,
                )
            } else {
                let t = &self.tabs.list[i];
                tab_meta_matches(&t.doc, t.modified, t.rec, &t.view, t.sel_index(), k)
            };
            if !ok {
                return false;
            }
        }
        true
    }

    fn session_meta(&self, recovery: bool) -> serde_json::Value {
        let front = tab_meta(
            &self.ed.doc,
            recovery,
            self.session.rec,
            &self.ws.view,
            self.sel_index(),
        );
        let tabs: Vec<serde_json::Value> = (0..self.tab_count())
            .map(|i| {
                let (mut entry, rec) = if i == self.tabs.active {
                    (front.clone(), self.session.rec)
                } else {
                    let t = &self.tabs.list[i];
                    (tab_meta(&t.doc, t.modified, t.rec, &t.view, t.sel_index()), t.rec)
                };
                let file = if i == self.tabs.active { &self.ed.doc.path } else { &self.tabs.list[i].doc.path };
                entry["file"] = self.on_disk.to_json(rec, file.as_deref());
                if let Some(link) = self.pattern_tabs.get(&rec).and_then(|p| p.recovery(self)) {
                    entry["pattern"] = link;
                }
                entry
            })
            .collect();
        // The document in front at the top level too (what older versions
        // read).
        let mut meta = front;
        meta["skitch"] = (self.machine.open && self.machine.sent.is_some()).into();
        #[cfg(all(target_os = "macos", feature = "mac-app-store"))]
        {
            let paths = tabs.iter().filter_map(|t| t["path"].as_str().map(Path::new));
            meta = crate::mac_store::with_bookmarks(meta, paths);
        }
        meta["tabs"] = tabs.into();
        meta["active"] = self.tabs.active.into();
        meta
    }

    /// Call every frame: notes changes and writes them once they settle
    /// (or at once, when the window is closing).
    pub(crate) fn keep_session(&mut self, ctx: &eframe::egui::Context) {
        let now = ctx.input(|i| i.time);
        let closing = ctx.input(|i| i.viewport().close_requested())
            && self.tabs.quit != crate::tabs::Quit::Asking;
        // A gesture under way: a button held, or the view being scrolled
        // or zoomed.
        let busy = ctx.input(|i| {
            i.pointer.any_down()
                || i.smooth_scroll_delta != eframe::egui::Vec2::ZERO
                || i.zoom_delta() != 1.0
        });
        if let Some(wait) = self.keep_session_at(now, closing, busy) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
    }

    /// [`Studio::keep_session`] at time `now`: how long until a write is
    /// due, if one is waiting. `busy`: a gesture is under way, and the
    /// write waits for it to end (see [`QUIET_S`]).
    fn keep_session_at(&mut self, now: f64, closing: bool, busy: bool) -> Option<f64> {
        if self.session.dir.is_none() {
            return None;
        }
        // A lesson's copy is in front, in the person's design's place:
        // it isn't theirs to keep, and theirs was written before it came.
        if self.teach.copy_in_front() {
            return None;
        }
        if closing {
            // Never quit while a background write is still in flight, even if
            // a preview is open or nothing new has changed since it started.
            self.wait_session_writer();
        }
        if self.previewing() {
            if !closing {
                return None;
            }
            // On the way out a preview is let go (it was never applied),
            // and what was changed before it opened is written: skipping
            // the write here lost the last edits when quitting with a
            // preview window open.
            self.cancel_previews();
        }
        self.poll_session_writer();
        // A whole frame went by with the restored documents: they're safe.
        self.restore_survived();
        if !closing
            && self
                .session
                .writer
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
        {
            return None;
        }
        // (The tabs not in front can only have changed on their way to the
        // back, and that changes which one is in front.)
        let changed = std::mem::take(&mut self.session.behind)
            || !self.known_unkept()
                && (self.doc_unsaved_changed()
                    || (self.ed.modified && self.session.plan.wanted(self.plan_is_current())))
            || !self
                .session
                .saved_meta
                .as_ref()
                .is_some_and(|m| self.session_meta_matches(self.ed.modified, m));
        if changed && self.session.due.is_none() {
            self.session.due = Some(now + SETTLE_S);
            self.session.since = Some(now);
        }
        let t = self.session.due?;
        if !closing
            && busy
            && now + QUIET_S > t
            && self.session.since.is_some_and(|s| now - s < LONGEST_S)
        {
            self.session.due = Some(now + QUIET_S);
            return Some(QUIET_S);
        }
        if closing {
            self.write_session();
            None
        } else if now >= t {
            #[cfg(test)]
            if self.session.async_writes {
                self.write_session_async();
            } else {
                self.write_session_sync();
            }
            #[cfg(not(test))]
            self.write_session_async();
            None
        } else {
            Some(t - now)
        }
    }

    /// On the way out: write what the last moments changed, without
    /// waiting for it to settle.
    pub(crate) fn flush_session(&mut self) {
        self.wait_session_writer();
        // (Documents just restored, not yet through a frame, stay as kept.)
        if !self.session.restoring {
            self.keep_session_at(f64::INFINITY, true, false);
        }
    }

    /// Unsaved changes that the recovery file doesn't have yet.
    fn doc_unsaved_changed(&self) -> bool {
        if !self.ed.modified {
            return self.session.saved_doc.is_some();
        }
        match &self.session.saved_doc {
            Some((rev, snap)) => *rev != self.ed.doc.rev() || !snap_matches(&self.ed.doc, snap),
            None => true,
        }
    }

    /// Drain completed background session writes and apply only acknowledged ones.
    fn poll_session_writer(&mut self) {
        let mut acks = Vec::new();
        if let Some(w) = &mut self.session.writer {
            while let Ok((id, res)) = w.rx.try_recv() {
                if w.in_flight == Some(id) {
                    w.in_flight = None;
                }
                acks.push(res);
            }
        }
        for ack in acks {
            self.apply_session_ack(ack);
        }
    }

    /// Wait for any in-flight background session write to finish before a
    /// synchronous shutdown write.
    fn wait_session_writer(&mut self) {
        let mut acks = Vec::new();
        if let Some(w) = &mut self.session.writer {
            while w.in_flight.is_some() {
                match w.rx.recv() {
                    Ok((id, res)) => {
                        if w.in_flight == Some(id) {
                            w.in_flight = None;
                        }
                        acks.push(res);
                    }
                    Err(_) => {
                        w.in_flight = None;
                    }
                }
            }
        }
        for ack in acks {
            self.apply_session_ack(ack);
        }
    }

    fn apply_session_ack(&mut self, ack: SavedAck) {
        for doc_ack in ack.docs {
            if doc_ack.rec == self.session.rec {
                match doc_ack.update {
                    DocAckUpdate::Written {
                        rev,
                        snap,
                        plan_key,
                        plan_kept,
                    } => {
                        self.session.saved_doc = Some((rev, snap));
                        self.session.plan = KeptPlan {
                            key: Some(plan_key),
                            kept: plan_kept,
                        };
                    }
                    DocAckUpdate::Removed => {
                        self.session.saved_doc = None;
                        self.session.plan = KeptPlan::default();
                    }
                    DocAckUpdate::PlanKept { plan_key } => {
                        if self.session.plan.key == Some(plan_key) {
                            self.session.plan.kept = true;
                        }
                    }
                }
            } else if let Some((_, t)) = self
                .tabs
                .list
                .iter_mut()
                .enumerate()
                .find(|(i, t)| *i != self.tabs.active && t.rec == doc_ack.rec)
            {
                match doc_ack.update {
                    DocAckUpdate::Written {
                        rev,
                        snap,
                        plan_key,
                        plan_kept,
                    } => {
                        t.saved = Some((rev, snap));
                        t.plan = KeptPlan {
                            key: Some(plan_key),
                            kept: plan_kept,
                        };
                    }
                    DocAckUpdate::Removed => {
                        t.saved = None;
                        t.plan = KeptPlan::default();
                    }
                    DocAckUpdate::PlanKept { plan_key } => {
                        if t.plan.key == Some(plan_key) {
                            t.plan.kept = true;
                        }
                    }
                }
            }
        }
        if let Some(meta) = ack.meta {
            self.session.saved_meta = Some(meta);
        }
        self.note_unkept(ack.unkept);
    }

    /// Build the disk operations and acknowledgement payload for the current session.
    fn build_session_job(&self, id: u64, wake: Option<eframe::egui::Context>) -> Option<SessionJob> {
        let (json, svg) = (
            self.session.file("session.json")?,
            self.session.file(&recovery_file(self.session.rec))?,
        );
        let recovery = self.ed.modified;
        let mut docs = Vec::new();
        // (One that can't be written, however it came about, doesn't keep
        // the others from being.)
        let mut unkept = Vec::new();

        // Front tab recovery SVG + plan cache.
        if self.doc_unsaved_changed() {
            let name = self.ed.doc.name.clone();
            let mut ops = Vec::new();
            if recovery {
                match recovery_ops(&self.ed.doc, &svg, &mut ops) {
                    Err(e) => unkept.push(Unkept::new(&self.ed.doc, self.session.rec, e)),
                    Ok(text) => {
                        let plan_key = crate::plan_keep::key_of(&text, &self.ed.limits);
                        ops.push(FileOp::Write {
                            path: svg.clone(),
                            bytes: text.into_bytes(),
                        });
                        let plan_kept = if self.plan_is_current() {
                            let bytes = crate::plan_keep::encode(
                                plan_key,
                                self.ed.doc.offset,
                                &self.ed.design,
                                &self.ed.issues,
                            );
                            ops.push(FileOp::WriteBestEffort {
                                path: plan_file(&svg),
                                bytes,
                            });
                            true
                        } else {
                            false
                        };
                        let update = DocAckUpdate::Written {
                            rev: self.ed.doc.rev(),
                            snap: snapshot_of(&self.ed.doc),
                            plan_key,
                            plan_kept,
                        };
                        docs.push(DocJob { name, ops, ack: DocAck { rec: self.session.rec, update } });
                    }
                }
            } else {
                ops.push(FileOp::RemoveRecovery { svg });
                let update = DocAckUpdate::Removed;
                docs.push(DocJob { name, ops, ack: DocAck { rec: self.session.rec, update } });
            }
        } else if recovery
            && self.session.plan.wanted(self.plan_is_current())
            && let Some(plan_key) = self.session.plan.key
        {
            let bytes = crate::plan_keep::encode(
                plan_key,
                self.ed.doc.offset,
                &self.ed.design,
                &self.ed.issues,
            );
            docs.push(DocJob {
                name: self.ed.doc.name.clone(),
                ops: vec![FileOp::WriteBestEffort { path: plan_file(&svg), bytes }],
                ack: DocAck { rec: self.session.rec, update: DocAckUpdate::PlanKept { plan_key } },
            });
        }

        // Back tabs, each in its own recovery file.
        let active = self.tabs.active;
        for (i, t) in self.tabs.list.iter().enumerate() {
            if i == active {
                continue;
            }
            let Some(f) = self.session.file(&recovery_file(t.rec)) else {
                continue;
            };
            if t.modified {
                let stale = t
                    .saved
                    .as_ref()
                    .is_none_or(|(rev, snap)| *rev != t.doc.rev() || !snap_matches(&t.doc, snap));
                if stale {
                    let mut ops = Vec::new();
                    let text = match recovery_ops(&t.doc, &f, &mut ops) {
                        Ok(text) => text,
                        Err(e) => {
                            unkept.push(Unkept::new(&t.doc, t.rec, e));
                            continue;
                        }
                    };
                    let plan_key = crate::plan_keep::key_of(&text, &self.ed.limits);
                    ops.push(FileOp::Write {
                        path: f.clone(),
                        bytes: text.into_bytes(),
                    });
                    let plan_kept = if t.plan_is_current() {
                        let (design, issues) = t.plan_shown();
                        let bytes =
                            crate::plan_keep::encode(plan_key, t.doc.offset, design, issues);
                        ops.push(FileOp::WriteBestEffort {
                            path: plan_file(&f),
                            bytes,
                        });
                        true
                    } else {
                        false
                    };
                    let update = DocAckUpdate::Written {
                        rev: t.doc.rev(),
                        snap: snapshot_of(&t.doc),
                        plan_key,
                        plan_kept,
                    };
                    docs.push(DocJob { name: t.doc.name.clone(), ops, ack: DocAck { rec: t.rec, update } });
                } else if t.plan.wanted(t.plan_is_current())
                    && let Some(plan_key) = t.plan.key
                {
                    let (design, issues) = t.plan_shown();
                    let bytes = crate::plan_keep::encode(plan_key, t.doc.offset, design, issues);
                    docs.push(DocJob {
                        name: t.doc.name.clone(),
                        ops: vec![FileOp::WriteBestEffort { path: plan_file(&f), bytes }],
                        ack: DocAck { rec: t.rec, update: DocAckUpdate::PlanKept { plan_key } },
                    });
                }
            } else if t.saved.is_some() {
                docs.push(DocJob {
                    name: t.doc.name.clone(),
                    ops: vec![FileOp::RemoveRecovery { svg: f }],
                    ack: DocAck { rec: t.rec, update: DocAckUpdate::Removed },
                });
            }
        }

        let meta_val = self.session_meta(recovery);
        let meta_text = serde_json::to_string_pretty(&meta_val).ok()?;
        let meta_key = self.session_meta_key(recovery);
        let mut ops = vec![FileOp::Write {
            path: json,
            bytes: meta_text.into_bytes(),
        }];
        if docs.iter().any(|d| {
            matches!(
                d.ack.update,
                DocAckUpdate::Written { .. } | DocAckUpdate::Removed
            )
        }) {
            ops.push(FileOp::CleanSources {
                dir: self.session.dir.clone()?,
            });
        }
        Some(SessionJob {
            id,
            docs,
            ops,
            meta: meta_key,
            unkept,
            wake,
        })
    }

    /// The documents just found that can't be written to their recovery
    /// files: said once each, and not tried again until they're changed
    /// (where the disk wouldn't take them, tried until it does).
    fn note_unkept(&mut self, now: Vec<Unkept>) {
        for u in &now {
            if !self.session.unkept.iter().any(|was| was.rec == u.rec) {
                self.ws.status = tr!(
                    "Couldn't keep the unsaved changes to {name}: {error}",
                    name = u.name,
                    error = u.why
                );
            }
        }
        self.session.unkept = now;
    }

    /// The document in front, as it is, is one of those.
    fn known_unkept(&self) -> bool {
        self.session.unkept.iter().any(|u| {
            u.rec == self.session.rec
                && u.at.as_ref().is_some_and(|(rev, snap)| *rev == self.ed.doc.rev() && snap_matches(&self.ed.doc, snap))
        })
    }

    /// Write the session synchronously (shutdown & tests).
    fn write_session_sync(&mut self) -> bool {
        self.session.due = None;
        self.session.since = None;
        let Some(job) = self.build_session_job(0, None) else {
            return false;
        };
        let (_, ack) = execute_job(job);
        let kept = ack.meta.is_some() && ack.unkept.is_empty();
        self.apply_session_ack(ack);
        kept
    }

    /// An update closes the editor without a Save dialog. Refuse to do that
    /// unless the recovery writer can commit all modified tabs.
    pub(crate) fn save_for_update(&mut self) -> bool {
        self.keep_unsaved()
    }

    /// Write the unsaved changes of every document down for the next
    /// launch, now: false if they couldn't be.
    pub(crate) fn keep_unsaved(&mut self) -> bool {
        self.teach_end();
        if self.previewing() {
            self.cancel_previews();
        }
        // As for Save, finish input that still lives outside the document
        // before deciding which tabs need recovery files.
        self.cancel_point_drag();
        self.finish_document_input();
        self.wait_session_writer();
        self.unsaved_tabs().is_empty() || self.write_session_sync()
    }

    /// Offload atomic writes and `sync_all()` to the background `"zigzag-session"`
    /// thread; `saved_meta` / `saved_doc` are only updated for what its ack says was written.
    #[cfg_attr(test, allow(dead_code))]
    fn write_session_async(&mut self) {
        self.session.due = None;
        self.session.since = None;
        if self.session.writer.is_none() {
            self.session.writer = SessionWriter::spawn();
        }
        let Some(id) = self.session.writer.as_mut().map(|w| {
            let id = w.next_id;
            w.next_id += 1;
            id
        }) else {
            // Fallback to synchronous write if spawning failed.
            self.write_session_sync();
            return;
        };
        let Some(job) = self.build_session_job(id, self.egui_ctx.clone()) else {
            return;
        };
        if let Some(w) = &mut self.session.writer {
            if w.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok()) {
                w.in_flight = Some(id);
            } else {
                // Worker disconnected: drop it so next write respawns.
                self.session.writer = None;
            }
        }
    }

    /// Write the session now.
    pub(crate) fn write_session(&mut self) {
        self.wait_session_writer();
        self.write_session_sync();
    }

    /// At launch: what was open last time comes back (when `reopen`), and
    /// a file asked for (on the command line, or opened with ZigZag from
    /// the desktop) opens on top of it, in a tab of its own, or its tab
    /// comes forward if it was open already. Either way nothing that was
    /// open is lost.
    pub(crate) fn start_with(&mut self, paths: &[PathBuf], select: Option<usize>, reopen: bool) {
        let mut notice = None;
        if reopen {
            let before = self.ws.status.clone();
            self.restore_session();
            // What the restore had to say (a session it wouldn't reopen,
            // changes it couldn't read) still shows once the file is open.
            if self.ws.status != before && self.session.trouble {
                notice = Some(self.ws.status.clone());
            }
        }
        if !paths.is_empty() {
            // The tabs that came back are all in; should a file asked for
            // take the app down, that's the file's doing, not the session's,
            // so the next launch still brings the session back.
            self.restore_survived();
            for p in paths {
                self.load(p);
            }
            if let Some(i) = select.filter(|&i| i < self.ed.doc.shapes.len()) {
                self.select_index(Some(i));
            }
            if let Some(n) = notice {
                self.ws.status = format!("{} {n}", self.ws.status);
            }
        }
    }

    /// The documents just restored got through: no longer marked as being
    /// restored (see [`RESTORING`]).
    fn restore_survived(&mut self) {
        if self.session.restoring {
            self.session.restoring = false;
            if let Some(m) = self.session.file(RESTORING) {
                let _ = std::fs::remove_file(m);
            }
        }
    }

    /// Reopen what was open last time: every tab, the one in front in
    /// front. False if there was nothing to open.
    pub(crate) fn restore_session(&mut self) -> bool {
        let Some(meta) = self
            .session
            .file("session.json")
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            return false;
        };
        // (A session from before tabs: just the one document.)
        let entries: Vec<serde_json::Value> = match meta["tabs"].as_array() {
            Some(v) if !v.is_empty() => v.clone(),
            _ => vec![meta.clone()],
        };
        let front = (meta["active"].as_u64().unwrap_or(0) as usize).min(entries.len() - 1);
        let rec_of = |e: &serde_json::Value| {
            e["recovery_file"]
                .as_str()
                .and_then(recovery_number)
                .unwrap_or(0)
        };
        let name_of = |e: &serde_json::Value| e["name"].as_str().unwrap_or("untitled").to_string();
        let names = entries.iter().map(name_of).collect::<Vec<_>>();
        self.session.trouble = false;
        let what = if names.len() == 1 {
            names[0].clone()
        } else {
            trn!("your {n} document", "your {n} documents", n = names.len())
        };
        let marker = self.session.file(RESTORING);
        if let Some(m) = marker.as_ref().filter(|m| m.exists()) {
            // The last launch went down bringing this back. Don't go round
            // again: keep what there was, aside, and start fresh.
            let _ = std::fs::remove_file(m);
            let kept: Vec<PathBuf> = entries
                .iter()
                .filter(|e| e["recovery"].as_bool().unwrap_or(false))
                .filter_map(|e| {
                    let svg = self.session.file(&recovery_file(rec_of(e)))?;
                    let aside = aside(&svg, "crashed");
                    let _ = std::fs::remove_file(plan_file(&svg));
                    std::fs::rename(&svg, &aside).ok().map(|_| aside)
                })
                .collect();
            self.session.saved_doc = None;
            self.session.saved_meta = None;
            self.ws.status = match kept.as_slice() {
                [] => tr!(
                    "The app went down last time while reopening {what}, so it wasn't reopened.",
                    what = what
                ),
                [one] => tr!(
                    "The app went down last time while reopening {what}, so it wasn't reopened. Its unsaved changes are kept in {file}.",
                    what = what,
                    file = one.display()
                ),
                many => tr!(
                    "The app went down last time while reopening {what}, so they weren't reopened. Their unsaved changes are kept in {folder}.",
                    what = what,
                    folder = many[0]
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default()
                ),
            };
            self.session.trouble = true;
            return false;
        }
        if let Some(m) = &marker {
            let _ = std::fs::write(m, names.join("\n"));
            self.session.restoring = true;
        }
        self.tabs.next_rec = entries
            .iter()
            .map(|e| rec_of(e) + 1)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut opened = 0;
        let mut front_tab = None;
        let mut notes: Vec<String> = Vec::new();
        for (k, e) in entries.iter().enumerate() {
            if opened > 0 {
                self.new_tab();
            }
            self.session.rec = rec_of(e);
            let troubled = std::mem::take(&mut self.session.trouble);
            if self.restore_tab(e) {
                opened += 1;
                if k == front {
                    front_tab = Some(self.tabs.active);
                }
                if self.session.trouble {
                    notes.push(self.ws.status.clone());
                }
            } else {
                // (Why not is said, whichever tab it was: the first too.)
                if self.session.trouble {
                    notes.push(self.ws.status.clone());
                }
                // Nothing to show in the tab made for it.
                if opened > 0 {
                    self.discard_tab(self.tabs.active);
                }
            }
            self.session.trouble |= troubled;
        }
        if opened == 0 {
            self.session.restoring = false;
            if let Some(m) = &marker {
                let _ = std::fs::remove_file(m);
            }
            return false;
        }
        // The owner may follow its canvas after reordering the tabs.
        for entry in &entries {
            if entry["recovery"].as_bool() == Some(true) && entry["pattern"].is_object() {
                self.restore_pattern_link(rec_of(entry), &entry["pattern"]);
            }
        }
        if let Some(i) = front_tab {
            self.switch_tab(i);
        }
        if opened > 1 && notes.is_empty() {
            self.ws.status = trn!(
                "Picked up where you left off: {n} document.",
                "Picked up where you left off: {n} documents.",
                n = opened
            );
        } else if let Some(n) = notes.into_iter().next() {
            self.ws.status = n;
        }
        self.session.resume_skitch = meta["skitch"].as_bool().unwrap_or(false);
        self.session.saved_meta = Some(self.session_meta_key(self.ed.modified));
        true
    }

    /// Reopen one tab from its `session.json` entry into the document in
    /// front (an empty one). False if there was nothing to open.
    fn restore_tab(&mut self, e: &serde_json::Value) -> bool {
        let path = e["path"].as_str().map(PathBuf::from);
        let name = e["name"].as_str().unwrap_or("untitled").to_string();
        let recovery = e["recovery"].as_bool().unwrap_or(false);
        let references_omitted = e["references_omitted"].as_bool().unwrap_or(false);
        let recovery_file = recovery
            .then(|| self.session.file(&recovery_file(self.session.rec)))
            .flatten();
        let mut unreadable = None;
        let recovered = recovery_file.as_ref().and_then(|f| {
            let xml = match std::fs::read_to_string(f) {
                Ok(xml) => xml,
                Err(e) => {
                    // The file as saved opens instead: not without a word.
                    unreadable = Some(tr!("Couldn't open {file}: {error}", file = f.display(), error = e));
                    return None;
                }
            };
            // Never overwrite the original from an older development build's
            // stripped recovery. Such a recovery can still be saved as a copy.
            let recovered_path = if references_omitted { None } else { path.clone() };
            let recovered = read_recovery(&xml, &name, recovered_path, f);
            match recovered {
                Ok(doc) => {
                    // Its stitches as they were, if they were kept for it.
                    // (Under the limits it was kept under: the person's and
                    // its machine's, which the editor hasn't been given
                    // yet at launch.)
                    let key = crate::plan_keep::key_of(&xml, &self.limits_for(&doc));
                    let kept = std::fs::read(plan_file(f)).ok().and_then(|b| {
                        crate::plan_keep::decode(&b, key, doc.shapes.len(), doc.offset)
                    });
                    Some((doc, key, kept))
                }
                Err(e) => {
                    // Unreadable: keep it rather than lose it, and say so.
                    let kept = aside(f, "unreadable");
                    let _ = std::fs::remove_file(plan_file(f));
                    let _ = std::fs::rename(f, &kept);
                    unreadable = Some(tr!(
                        "Couldn't read the unsaved changes to {name} ({error}); they're kept in {file}.",
                        name = name,
                        error = format!("{e:#}"),
                        file = kept.display()
                    ));
                    None
                }
            }
        });
        let opened = if let Some((doc, key, kept)) = recovered {
            // (Its file may have been changed while ZigZag was closed.)
            let file = doc.path.clone();
            self.set_document(doc);
            if let Some(p) = &file {
                self.on_disk.restore(self.session.rec, p, &e["file"]);
            }
            self.ed.modified = true;
            self.session.plan = KeptPlan {
                key: Some(key),
                kept: kept.is_some(),
            };
            if let Some((design, issues)) = kept {
                // Shown while it's planned again, on the worker: the first
                // plan of a launch can take seconds (its letters split for
                // the first time).
                self.ed.design = design;
                self.ed.issues = issues;
                self.ed.names = self.ed.doc.object_names();
                self.ed.replans += 1;
                self.ed.planner.expect_slow();
            }
            self.ws.status = tr!(
                "Picked up where you left off: {name}, with its unsaved changes.",
                name = name
            );
            true
        } else if let Some(p) = path.as_ref().filter(|p| crate::app::not_downloaded(p)) {
            // Kept in the cloud and not on this disk: fetched off the
            // window's thread and opened when it's here (in a tab of its
            // own, after the rest), not waited for with the app frozen.
            self.fetch_then_open(p);
            false
        } else if let Some(p) = path.filter(|p| p.exists()) {
            self.load(&p);
            let opened = !self.tab_is_blank() || self.ed.doc.path.is_some();
            if !opened && unreadable.is_none() {
                // (Why it couldn't be opened, as `load` said it: kept in
                // sight, not replaced by "Picked up where you left off".)
                self.session.trouble = true;
            } else {
                self.session.trouble = unreadable.is_some();
                self.ws.status = unreadable
                    .take()
                    .unwrap_or_else(|| tr!("Picked up where you left off: {name}.", name = name));
            }
            opened
        } else {
            // Neither its file nor its unsaved changes: say which is gone.
            if let Some(why) = unreadable.take().or_else(|| {
                let p = e["path"].as_str()?;
                let error = std::fs::metadata(p).err()?;
                Some(tr!("Couldn't open {file}: {error}", file = p, error = error))
            }) {
                self.ws.status = why;
                self.session.trouble = true;
            }
            false
        };
        if !opened {
            return false;
        }
        if let Some(v) = e["view"].as_array()
            && let [Some(x), Some(y), Some(s)] = [0, 1, 2].map(|k| v.get(k)?.as_f64())
            && s > 0.0
        {
            self.ws.view = View {
                center: P { x, y },
                scale: s as f32,
            };
            self.fit_pending = false;
        }
        if let Some(i) = e["selected"].as_u64() {
            self.select_index(Some(i as usize).filter(|&i| i < self.ed.doc.shapes.len()));
        }
        // What's on disk is what's open: nothing to write until it changes.
        self.session.saved_doc = self
            .ed.modified
            .then(|| (self.ed.doc.rev(), snapshot_of(&self.ed.doc)));
        self.ed.dirty = true;
        true
    }
}

// ------------------------------------------------- the design on the machine

/// A stitch plan as JSON (its blocks: what drawing it and matching the
/// machine's progress to it need), read back exactly.
fn design_json(d: &Design) -> serde_json::Value {
    serde_json::json!({
        "name": d.name,
        "blocks": d.blocks.iter().map(|b| serde_json::json!({
            "color": b.color,
            "runs": b.runs.iter().map(|r| serde_json::json!({
                "trim": r.trim_before,
                "pts": r.pts.iter().flat_map(|p| [p.x, p.y]).collect::<Vec<f64>>(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn design_from_json(v: &serde_json::Value) -> Option<Design> {
    let color = |c: &serde_json::Value| -> Option<[u8; 3]> {
        let c = c.as_array()?;
        Some([
            c.first()?.as_u64()? as u8,
            c.get(1)?.as_u64()? as u8,
            c.get(2)?.as_u64()? as u8,
        ])
    };
    let blocks = v["blocks"]
        .as_array()?
        .iter()
        .map(|b| {
            let runs = b["runs"]
                .as_array()?
                .iter()
                .map(|r| {
                    let xs: Vec<f64> = r["pts"]
                        .as_array()?
                        .iter()
                        .map(|x| x.as_f64())
                        .collect::<Option<_>>()?;
                    Some(Run {
                        pts: xs.chunks_exact(2).map(|c| P::new(c[0], c[1])).collect(),
                        trim_before: r["trim"].as_bool().unwrap_or(false),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(Block {
                color: color(&b["color"])?,
                runs,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Design {
        name: v["name"].as_str().unwrap_or_default().to_string(),
        blocks,
        ..Design::default()
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

impl Studio {
    /// Keep what was just sent to the machine (`sent.json`), so the job
    /// can be picked up if the app quits or crashes. Written off the UI
    /// thread: a big design is a few megabytes of JSON.
    pub(crate) fn keep_sent(&self) {
        let (Some(file), Some(sent)) = (self.session.file("sent.json"), &self.machine.sent) else {
            return;
        };
        let (design, uuid, centered) = (sent.design.clone(), sent.uuid, sent.centered);
        let write = move || {
            let v = serde_json::json!({
                "uuid": hex(&uuid),
                "centered": centered,
                "design": design_json(&design),
            });
            if let Ok(text) = serde_json::to_string(&v) {
                let _ = write_atomic(&file, &text);
            }
        };
        if std::thread::Builder::new()
            .name("keep-sent".into())
            .spawn(write.clone())
            .is_err()
        {
            write();
        }
    }

    /// The job is over (the design was taken off the machine).
    pub(crate) fn forget_sent(&self) {
        if let Some(f) = self.session.file("sent.json") {
            let _ = std::fs::remove_file(f);
        }
    }

    /// Bring back the design last sent to the machine, if the job wasn't
    /// ended. The machine's progress on it shows again once it's connected
    /// and reports the same design.
    pub(crate) fn restore_sent(&mut self) -> bool {
        let Some(v) = self
            .session
            .file("sent.json")
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            return false;
        };
        let (Some(uuid), Some(design)) = (
            v["uuid"].as_str().and_then(unhex),
            design_from_json(&v["design"]),
        ) else {
            return false;
        };
        if design.blocks.is_empty() {
            return false;
        }
        let pen = zigzag::formats::pen::encode(&design);
        self.machine.sent = Some(crate::machine::Sent {
            pen: std::sync::Arc::new(pen),
            bounds: design.bounds(),
            design: std::sync::Arc::new(design),
            uuid,
            centered: v["centered"].as_bool().unwrap_or(false),
        });
        self.machine.follow = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio_in(dir: &Path) -> Studio {
        let mut s = Studio::with_file(None, None);
        s.session = SessionState::in_dir(Some(dir.to_path_buf()));
        s
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tl-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
<rect id="box" x="5" y="5" width="30" height="20" fill="#c0392b"/>
<circle id="dot" cx="45" cy="20" r="8" fill="#2c3e50"/>
</svg>"##;

    /// Quitting with a preview window open keeps the changes made before
    /// it opened (the write was skipped while a preview showed), and not
    /// the preview, which was never applied.
    #[test]
    fn quitting_with_a_preview_open_keeps_the_unsaved_changes() {
        let dir = temp_dir("preview");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.structural(|d| d.delete(0)).unwrap();
        a.open_design_dialog();
        assert!(a.previewing());
        a.flush_session();
        assert!(!a.previewing(), "the preview is let go");
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert_eq!(b.ed.doc.shapes.len(), 1, "the delete came back");
    }

    fn reference_doc(path: Option<PathBuf>) -> Document {
        let mut d = Document::from_svg(SVG, "reference", path).unwrap();
        let id = d
            .add_reference(
                std::sync::Arc::from("data:image/png;base64,PRIVATE_IMAGE"),
                200.,
                100.,
            )
            .unwrap();
        d.transform_images(&[id], zigzag::geom::translation(P::new(70., 40.)))
            .unwrap();
        d
    }

    #[test]
    fn references_recovery_roundtrips_named_and_unnamed_tabs() {
        let dir = temp_dir("reference-roundtrip");
        let file = dir.join("logo.svg");
        let mut a = studio_in(&dir);
        let named = reference_doc(Some(file.clone()));
        let original = named.to_svg().unwrap();
        std::fs::write(&file, &original).unwrap();
        a.set_document(named);
        a.structural(|d| d.delete(0)).unwrap();
        let expected = a.ed.doc.images().unwrap()[0].corners;
        a.new_tab();
        a.set_document(reference_doc(None));
        a.ed.modified = true;
        let unnamed = a.ed.doc.images().unwrap()[0].corners;
        a.write_session_async();
        a.wait_session_writer();
        assert!(a.session.saved_meta.is_some());
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.path, None);
        assert_eq!(b.ed.doc.images().unwrap()[0].corners, unnamed);
        b.switch_tab(0);
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.path.as_deref(), Some(file.as_path()));
        assert_eq!(
            &*b.ed.doc.references[0].source,
            "data:image/png;base64,PRIVATE_IMAGE"
        );
        for (p, q) in b.ed.doc.images().unwrap()[0].corners.iter().zip(expected) {
            assert!(
                (*p - q).len() < 0.001,
                "reference placement survives changed artwork bounds"
            );
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        assert!(b.save(None));
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("PRIVATE_IMAGE")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reference_assets_are_shared_across_edits_tabs_cleanup_and_undo() {
        use crate::app::History;
        let dir = temp_dir("reference-assets");
        let mut a = studio_in(&dir);
        a.set_document(reference_doc(None));
        a.ed.modified = true;
        let id = a.ed.doc.images().unwrap()[0].id.clone();
        let source = a.ed.doc.references[0].source.clone();
        let key = a.ed.doc.references[0].key().to_owned();
        let asset = source_file(&dir, &key);
        a.write_session();
        let modified = std::fs::metadata(&asset).unwrap().modified().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&asset).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        for _ in 0..5 {
            a.structural(|d| {
                d.transform_images(&[id.clone()], zigzag::geom::translation(P::new(5., 7.)))
            })
            .unwrap();
            let job = a.build_session_job(1, None).unwrap();
            for op in job.docs.iter().flat_map(|d| &d.ops).chain(&job.ops) {
                match op {
                    FileOp::Source { source: shared, .. } => {
                        assert!(std::sync::Arc::ptr_eq(&source, shared))
                    }
                    FileOp::Write { bytes, path }
                        if path.extension().is_some_and(|e| e == "svg") =>
                    {
                        let xml = std::str::from_utf8(bytes).unwrap();
                        assert!(xml.contains("<image"));
                        assert!(!xml.contains("PRIVATE_IMAGE"));
                        assert!(xml.contains(&key));
                    }
                    _ => {}
                }
            }
            a.write_session();
            assert_eq!(
                std::fs::metadata(&asset).unwrap().modified().unwrap(),
                modified
            );
        }
        let shared = a.ed.doc.clone();
        a.new_tab();
        a.set_document(shared);
        a.ed.modified = true;
        a.write_session();
        a.structural(|d| d.delete_images(&[id.clone()])).unwrap();
        a.write_session();
        assert!(asset.exists(), "other tab still owns the asset");
        a.switch_tab(0);
        a.structural(|d| d.delete_images(&[id.clone()])).unwrap();
        a.write_session();
        assert!(!asset.exists(), "last persisted use was removed");
        a.apply_history(History::Undo);
        a.write_session();
        assert_eq!(std::fs::read_to_string(&asset).unwrap(), &*source);
        a.session.forget_recovery(a.session.rec);
        assert!(!asset.exists(), "closed tab releases its recovery assets");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reference_session_view_changes_do_not_scan_recovery_assets() {
        let dir = temp_dir("reference-view-only");
        let mut a = studio_in(&dir);
        a.set_document(reference_doc(None));
        a.ed.modified = true;
        a.write_session();
        a.ws.view.scale *= 1.25;
        let job = a.build_session_job(1, None).unwrap();
        assert!(!job.docs.iter().flat_map(|d| &d.ops).chain(&job.ops).any(|op| {
            matches!(op, FileOp::Source { .. } | FileOp::CleanSources { .. })
        }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reference_asset_failure_does_not_ack_and_private_paths_are_validated() {
        let dir = temp_dir("reference-asset-failure");
        let mut a = studio_in(&dir);
        a.set_document(reference_doc(None));
        a.ed.modified = true;
        let asset = source_file(&dir, a.ed.doc.references[0].key());
        std::fs::create_dir(&asset).unwrap();
        a.write_session_async();
        a.wait_session_writer();
        assert!(a.session.saved_doc.is_none());
        assert!(a.session.saved_meta.is_none());
        assert!(!dir.join("recovery.svg").exists());
        std::fs::remove_dir(&asset).unwrap();
        a.write_session_async();
        a.wait_session_writer();
        assert!(a.session.saved_doc.is_some());
        let file = dir.join("recovery.svg");
        let bad = r#"<svg xmlns="http://www.w3.org/2000/svg"><image width="10" height="10" href="zigzag-session:../../secret"/></svg>"#;
        assert!(read_recovery(bad, "bad", None, &file).is_err());
        // Quarantined recovery still needs its private assets.
        std::fs::rename(&file, aside(&file, "crashed")).unwrap();
        clean_sources(&dir);
        assert!(asset.exists());
        // One set aside because it wouldn't load needs its own too, and
        // doesn't keep the others' from being cleared out.
        let unread = dir.join("recovery-7-unreadable.svg");
        let other = source_file(&dir, &"ab".repeat(16));
        std::fs::write(&unread, format!("<svg><image href=\"zigzag-session:{}\"", "ab".repeat(16))).unwrap();
        std::fs::write(&other, "x").unwrap();
        let stray = source_file(&dir, &"cd".repeat(16));
        std::fs::write(&stray, "x").unwrap();
        clean_sources(&dir);
        assert!(asset.exists() && other.exists() && !stray.exists());
        std::fs::remove_file(&unread).unwrap();
        clean_sources(&dir);
        assert!(asset.exists() && !other.exists());
        #[cfg(unix)]
        {
            std::fs::remove_file(&asset).unwrap();
            std::os::unix::fs::symlink(dir.join("secret"), &asset).unwrap();
            let xml = a.ed.doc.to_recovery_svg().unwrap();
            assert!(read_recovery(&xml, "bad", None, &file).is_err());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unsaved_changes_come_back_after_a_crash() {
        let dir = temp_dir("crash");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();

        let mut a = studio_in(&dir);
        a.load(&file);
        a.replan();
        let n = a.ed.doc.shapes.len();
        a.structural(|d| d.delete(0)).unwrap();
        a.select_index(Some(0));
        a.ws.view.scale = 3.25;
        a.write_session();
        // (No save: the app went away.)
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert_eq!(b.ed.doc.shapes.len(), n - 1, "the delete came back");
        assert!(b.ed.modified, "still unsaved");
        assert_eq!(
            b.ed.doc.path.as_deref(),
            Some(file.as_path()),
            "saves to the same file"
        );
        assert_eq!(b.ed.doc.name, "logo");
        assert_eq!(b.ws.view.scale, 3.25);
        assert_eq!(b.sel_index(), Some(0));
        assert!(!b.fit_pending);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            SVG,
            "the file itself is untouched"
        );
    }

    /// A document that crashes the app while it's being brought back is
    /// not brought back again at the next launch: it's kept aside instead.
    #[test]
    fn a_restore_that_crashed_is_not_tried_again() {
        let dir = temp_dir("loop");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.structural(|d| d.delete(0)).unwrap();
        a.write_session();
        drop(a);

        // Launch 1: restores, then goes down before its first frame ends.
        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(dir.join(RESTORING).exists(), "marked while restoring");
        drop(b);

        // Launch 2: doesn't reopen it; keeps the unsaved changes aside.
        let mut c = studio_in(&dir);
        assert!(!c.restore_session(), "not reopened");
        assert!(c.ws.status.contains("went down last time"), "{}", c.ws.status);
        assert!(dir.join("recovery-crashed.svg").exists());
        assert!(!dir.join("recovery.svg").exists());
        assert!(!dir.join(RESTORING).exists());
        assert_eq!(c.ed.doc.shapes.len(), 0, "starts fresh");

        // A restore that gets through its first frame clears the mark.
        std::fs::rename(dir.join("recovery-crashed.svg"), dir.join("recovery.svg")).unwrap();
        let mut d = studio_in(&dir);
        assert!(d.restore_session());
        assert!(d.keep_session_at(0.0, false, false).is_none());
        assert!(!dir.join(RESTORING).exists(), "cleared after a frame");
        let mut e = studio_in(&dir);
        assert!(e.restore_session(), "reopens as usual");
        assert_eq!(e.ed.doc.shapes.len(), 1);
    }

    /// Unsaved changes that can't be read back aren't thrown away.
    #[test]
    fn an_unreadable_recovery_is_kept_aside() {
        let dir = temp_dir("unreadable");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.structural(|d| d.delete(0)).unwrap();
        a.write_session();
        std::fs::write(dir.join("recovery.svg"), "<svg").unwrap();
        let mut b = studio_in(&dir);
        assert!(b.restore_session(), "the file itself still opens");
        assert_eq!(b.ed.doc.shapes.len(), 2);
        assert!(b.ws.status.contains("kept in"), "{}", b.ws.status);
        assert!(dir.join("recovery-unreadable.svg").exists());
    }

    #[test]
    fn sent_job_ids_must_be_hex() {
        let uuid = [0xab; 16];
        assert_eq!(unhex(&hex(&uuid)), Some(uuid));
        // Still 32 bytes, but the first byte pair cuts through the é.
        assert_eq!(unhex(&format!("0é{}", "0".repeat(29))), None);
        assert_eq!(unhex(&format!("+a{}", "0".repeat(30))), None);
    }

    /// The design on the machine comes back after a restart, and is
    /// recognized as the machine's (same id, same stitches) so its
    /// progress can show on it again.
    #[test]
    fn the_design_on_the_machine_comes_back() {
        let dir = temp_dir("sent");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.replan();
        let pen = zigzag::formats::pen::encode(&a.ed.design);
        a.machine
            .send(&a.ed.design, pen, &eframe::egui::Context::default());
        let sent = a.machine.sent.clone().unwrap();
        a.keep_sent();
        // (Written on a thread.)
        for _ in 0..200 {
            if dir.join("sent.json").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_sent());
        let back = b.machine.sent.as_ref().unwrap();
        assert_eq!(back.uuid, sent.uuid);
        assert_eq!(back.pen.bytes, sent.pen.bytes, "the same stream");
        assert_eq!(back.pen.design_at, sent.pen.design_at);
        assert_eq!(back.design.stitch_count(), sent.design.stitch_count());
        // The machine reports that design: it's ours.
        let mut snap = b.machine.snapshot();
        snap.uuid = Some(sent.uuid);
        assert!(b.machine.ours(&snap).is_some());
        snap.uuid = Some([9; 16]);
        assert!(b.machine.ours(&snap).is_none());

        // Ending the job forgets it.
        b.forget_sent();
        let mut c = studio_in(&dir);
        assert!(!c.restore_sent());
    }

    #[test]
    fn edits_are_written_once_they_settle() {
        let dir = temp_dir("settle");
        let file = dir.join("cap.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        let at = |a: &mut Studio, t: f64| a.keep_session_at(t, false, false);
        at(&mut a, 0.0);
        at(&mut a, 2.0);
        assert!(dir.join("session.json").exists(), "the open file is noted");
        a.structural(|d| d.delete(0)).unwrap();
        at(&mut a, 2.5);
        assert!(
            !dir.join("recovery.svg").exists(),
            "waits for the edits to settle"
        );
        at(&mut a, 2.5 + SETTLE_S);
        assert!(dir.join("recovery.svg").exists());
        // Closing writes at once.
        a.structural(|d| d.delete(0)).unwrap();
        assert!(at(&mut a, 10.0).is_some());
        assert_eq!(a.keep_session_at(10.1, true, false), None);
        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert_eq!(b.ed.doc.shapes.len(), a.ed.doc.shapes.len());
    }

    #[test]
    fn a_write_waits_for_the_gesture_to_end() {
        let dir = temp_dir("quiet");
        let file = dir.join("cap.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.keep_session_at(0.0, false, false);
        a.keep_session_at(2.0, false, false);
        a.structural(|d| d.delete(0)).unwrap();
        let rec = dir.join("recovery.svg");
        // Dragging on past the time the write was due: it waits.
        assert!(a.keep_session_at(3.0, false, true).is_some());
        assert!(a.keep_session_at(4.6, false, true).is_some());
        assert!(a.keep_session_at(6.0, false, true).is_some());
        assert!(!rec.exists(), "not in the middle of a drag");
        // The button's up: a moment later it's written.
        assert!(a.keep_session_at(6.1, false, false).is_some());
        assert!(!rec.exists());
        assert_eq!(a.keep_session_at(6.0 + QUIET_S, false, false), None);
        assert!(rec.exists());
        // A gesture that never ends doesn't keep a change waiting for ever.
        assert!(a.apply_history(crate::app::History::Undo));
        let before = std::fs::read_to_string(&rec).unwrap();
        let mut t = 10.0;
        while t < 10.0 + LONGEST_S + 1.0 {
            a.keep_session_at(t, false, true);
            t += 0.1;
        }
        assert_ne!(std::fs::read_to_string(&rec).unwrap(), before);
        // Closing never waits.
        assert!(a.apply_history(crate::app::History::Redo));
        let before = std::fs::read_to_string(&rec).unwrap();
        a.keep_session_at(30.0, false, true);
        assert_eq!(a.keep_session_at(30.1, true, true), None);
        assert_ne!(std::fs::read_to_string(&rec).unwrap(), before);
    }

    #[test]
    fn a_saved_document_just_reopens() {
        let dir = temp_dir("saved");
        let file = dir.join("hat.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.structural(|d| d.delete(1)).unwrap();
        a.write_session();
        assert!(dir.join("recovery.svg").exists());
        a.save(None);
        a.write_session();
        assert!(
            !dir.join("recovery.svg").exists(),
            "saved: nothing to recover"
        );

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(!b.ed.modified);
        assert_eq!(b.ed.doc.shapes.len(), a.ed.doc.shapes.len());
    }

    /// Every tab comes back, in order, each with its own unsaved changes,
    /// view and selection, and the one that was in front is in front.
    #[test]
    fn every_tab_comes_back() {
        let dir = temp_dir("tabs");
        let (one, two, three) = (
            dir.join("one.svg"),
            dir.join("two.svg"),
            dir.join("three.svg"),
        );
        for f in [&one, &two, &three] {
            std::fs::write(f, SVG).unwrap();
        }
        let mut a = studio_in(&dir);
        a.load(&one);
        a.structural(|d| d.delete(0)).unwrap();
        a.ws.view.scale = 2.5;
        a.load(&two);
        a.select_index(Some(1));
        a.load(&three);
        a.structural(|d| d.delete(1)).unwrap();
        a.switch_tab(1);
        a.write_session();
        assert!(dir.join("recovery.svg").exists(), "one's changes");
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with("recovery-"))
                .count()
                == 1,
            "and three's, in a file of its own"
        );
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        // (A first frame: the restore got through.)
        b.keep_session_at(0.0, false, false);
        let names: Vec<String> = b.tab_infos().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["one", "two", "three"]);
        assert_eq!(b.active_tab(), 1, "two in front, as it was");
        assert_eq!(b.sel_index(), Some(1));
        assert!(!b.ed.modified);
        b.switch_tab(0);
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.shapes.len(), 1, "one's delete came back");
        assert_eq!(b.ws.view.scale, 2.5);
        b.switch_tab(2);
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.shapes.len(), 1, "three's too");
        assert!(b.ws.status.contains("3 documents"), "{}", b.ws.status);

        // Closing a tab with changes, without saving, lets them go.
        b.discard_tab(2);
        b.write_session();
        let mut c = studio_in(&dir);
        assert!(c.restore_session());
        assert_eq!(c.tab_count(), 2);
        assert!(
            !std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().starts_with("recovery-")),
            "three's recovery is gone"
        );
    }

    /// A document that comes back with unsaved changes shows the stitches
    /// it had straight away, kept beside its recovery file, while they're
    /// planned again; kept stitches that aren't for what's in the recovery
    /// file aren't shown.
    #[test]
    fn unsaved_changes_come_back_with_their_stitches() {
        let dir = temp_dir("kept-plan");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.structural(|d| d.delete(0)).unwrap();
        a.write_session();
        let plan = dir.join("recovery.plan");
        assert!(!plan.exists(), "not until it's planned");
        a.replan();
        assert!(a.plan_is_current());
        a.keep_session_at(0.0, false, false);
        a.keep_session_at(100.0, false, false);
        assert!(plan.exists(), "kept once it's planned");
        let issues = a.ed.issues.clone();
        let pts = |d: &Design| -> Vec<P> {
            d.blocks
                .iter()
                .flat_map(|b| &b.runs)
                .flat_map(|r| r.pts.iter().copied())
                .collect()
        };
        let count = a.ed.design.stitch_count();
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(b.ed.dirty, "planned again all the same");
        assert_eq!(b.ed.design.stitch_count(), count, "shown at once");
        assert_eq!(b.ed.issues, issues);
        // Where the document read back plans them (its artwork, one object
        // gone, is placed again when it's read).
        let shown = pts(&b.ed.design);
        b.replan();
        let now = pts(&b.ed.design);
        assert_eq!(now.len(), shown.len());
        let worst = now
            .iter()
            .zip(&shown)
            .map(|(p, q)| (*p - *q).len())
            .fold(0.0, f64::max);
        assert!(worst < 1e-6, "{worst}");
        // (A first frame: the restore got through.)
        b.keep_session_at(0.0, false, false);
        drop(b);

        // The recovery file changed (and its plan wasn't kept again): what's
        // kept is for something else.
        let svg = dir.join("recovery.svg");
        let text = std::fs::read_to_string(&svg).unwrap();
        std::fs::write(&svg, text.replace("#2c3e50", "#27ae60")).unwrap();
        let mut c = studio_in(&dir);
        assert!(c.restore_session());
        c.keep_session_at(0.0, false, false);
        assert_eq!(c.ed.design.stitch_count(), 0, "nothing kept for this");

        // Its changes let go: the kept plan goes with them.
        c.replan();
        c.write_session();
        assert!(plan.exists());
        c.discard_tab(0);
        c.write_session();
        assert!(!plan.exists() && !svg.exists());
    }

    /// Bringing such a tab forward shows its stitches in that frame, and
    /// plans it again on the worker rather than holding the window up,
    /// however quick the plans of the tab it came from were.
    #[test]
    fn a_tab_with_kept_stitches_comes_forward_at_once() {
        use eframe::egui::Vec2;
        let dir = temp_dir("kept-switch");
        let (one, two) = (dir.join("one.svg"), dir.join("two.svg"));
        std::fs::write(&one, SVG).unwrap();
        std::fs::write(&two, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&one);
        a.load(&two);
        a.structural(|d| d.delete(0)).unwrap();
        a.replan();
        a.write_session();
        a.switch_tab(0);
        a.replan();
        a.write_session();
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().ends_with(".plan")),
            "two's stitches kept"
        );
        drop(a);

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert_eq!(b.active_tab(), 0);
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), b);
        h.state_mut().ed.planner.timed = true;
        h.run_steps(3);
        // (One's plans are quick: they're made here.)
        h.state_mut().ed.planner.took(1.0);
        h.state_mut().tabs.pending = Some(crate::tabs::TabOp::Switch(1));
        h.step();
        let s = h.state();
        assert_eq!(s.active_tab(), 1);
        assert!(s.ed.design.stitch_count() > 0, "its stitches show");
        assert!(s.ed.planner.pending, "planned again on the worker");
        for _ in 0..400 {
            h.step();
            if !h.state().ed.planner.pending {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!h.state().ed.planner.pending && !h.state().ed.dirty);
    }

    /// Opening a file with ZigZag (from the command line, or the desktop's
    /// Open With) doesn't lose the tabs that were open: they come back,
    /// with the file on top; one already open just comes forward.
    #[test]
    fn opening_a_file_at_launch_keeps_the_other_tabs() {
        let dir = temp_dir("launchfile");
        let (one, two, three) = (
            dir.join("one.svg"),
            dir.join("two.svg"),
            dir.join("three.svg"),
        );
        for f in [&one, &two, &three] {
            std::fs::write(f, SVG).unwrap();
        }
        let mut a = studio_in(&dir);
        a.load(&one);
        a.structural(|d| d.delete(0)).unwrap();
        a.load(&two);
        a.write_session();
        drop(a);

        let mut b = studio_in(&dir);
        b.start_with(std::slice::from_ref(&three), Some(1), true);
        b.keep_session_at(0.0, false, false);
        let names: Vec<String> = b.tab_infos().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["one", "two", "three"]);
        assert_eq!(b.ed.doc.name, "three", "the file asked for is in front");
        assert_eq!(b.sel_index(), Some(1));
        b.switch_tab(0);
        assert!(b.ed.modified, "one's unsaved changes are still there");
        b.write_session();
        drop(b);

        // A file that's open already comes forward: no second tab.
        let mut c = studio_in(&dir);
        c.start_with(std::slice::from_ref(&one), None, true);
        assert_eq!(c.tab_count(), 3);
        assert_eq!(c.ed.doc.name, "one");
        assert!(c.ed.modified);

        // A script taking pictures of a file gets just that file.
        let mut d = studio_in(&dir);
        d.start_with(std::slice::from_ref(&two), None, false);
        assert_eq!(d.tab_count(), 1);
        assert_eq!(d.ed.doc.name, "two");
    }

    /// A file opened at launch that takes the app down isn't blamed on the
    /// session that came back with it; and when the session isn't reopened
    /// (the launch before went down restoring it), opening the file doesn't
    /// hide why.
    #[test]
    fn a_file_opened_at_launch_and_a_crash() {
        let dir = temp_dir("launchcrash");
        let (one, two) = (dir.join("one.svg"), dir.join("two.svg"));
        for f in [&one, &two] {
            std::fs::write(f, SVG).unwrap();
        }
        let mut a = studio_in(&dir);
        a.load(&one);
        a.structural(|d| d.delete(0)).unwrap();
        a.write_session();
        drop(a);

        // The session is in before the file is opened: no longer marked.
        let mut b = studio_in(&dir);
        b.start_with(std::slice::from_ref(&two), None, true);
        assert!(!dir.join(RESTORING).exists(), "{}", b.ws.status);
        assert_eq!(b.tab_count(), 2);
        drop(b);

        // Went down restoring (marked, no frame): the next launch with a
        // file says so beside "Opened".
        let mut c = studio_in(&dir);
        assert!(c.restore_session());
        drop(c);
        let mut d = studio_in(&dir);
        d.start_with(std::slice::from_ref(&two), None, true);
        assert!(d.ws.status.starts_with("Opened"), "{}", d.ws.status);
        assert!(d.ws.status.contains("went down last time"), "{}", d.ws.status);
        assert_eq!(d.ed.doc.name, "two");
    }

    #[test]
    fn whats_kept_aside_is_never_written_over() {
        let dir = temp_dir("aside");
        let f = dir.join("recovery-3.svg");
        for want in ["recovery-3-crashed.svg", "recovery-3-crashed-2.svg", "recovery-3-crashed-3.svg"] {
            let to = aside(&f, "crashed");
            assert_eq!(to, dir.join(want));
            std::fs::write(&to, "kept").unwrap();
        }
    }

    #[test]
    fn unsaved_changes_that_cant_be_kept_are_not_called_safe() {
        let dir = temp_dir("unkept");
        let mut s = studio_in(&dir);
        s.set_document(Document::from_svg(SVG, "logo", None).unwrap());
        s.ed.modified = true;
        assert!(s.keep_unsaved());
        // (A folder where the recovery file goes: it can't be written.)
        let f = dir.join(recovery_file(s.session.rec));
        std::fs::remove_file(&f).unwrap();
        std::fs::create_dir_all(f.join("in the way")).unwrap();
        s.structural(|d| d.delete(0)).unwrap();
        assert!(!s.keep_unsaved());
    }

    #[test]
    fn a_document_that_cant_be_written_keeps_no_other_from_being() {
        let dir = temp_dir("one-bad");
        let mut s = studio_in(&dir);
        s.set_document(Document::from_svg(SVG, "good", None).unwrap());
        s.ed.modified = true;
        let good = s.session.rec;
        s.new_tab();
        s.set_document(Document::from_svg(SVG, "bad", None).unwrap());
        s.ed.modified = true;
        s.ed.doc.xml = "<svg".into();
        assert!(s.ed.doc.recovery_with_sources(|_| {}).is_err(), "this one can't be written");
        s.write_session();
        assert!(dir.join(recovery_file(good)).is_file(), "the good one is kept");
        assert!(s.ws.status.contains("bad"), "it's said: {}", s.ws.status);
        // Said once, and not tried over and over.
        assert_eq!(s.keep_session_at(100.0, false, false), None);
        s.ws.status.clear();
        assert!(!s.keep_unsaved(), "quitting would lose it");
        assert_eq!(s.ws.status, "");
        drop(s);
        let mut back = studio_in(&dir);
        back.start_with(&[], None, true);
        assert!((0..back.tab_count()).any(|i| {
            back.switch_tab(i);
            back.ed.doc.name == "good" && back.ed.modified
        }));
    }

    #[test]
    fn a_recovery_file_that_cant_be_written_keeps_no_other_from_being() {
        // (Whichever is in front.)
        for front in [0, 1] {
            let dir = temp_dir(&format!("one-blocked-{front}"));
            let mut s = studio_in(&dir);
            s.session.async_writes = true;
            for name in ["good", "blocked"] {
                s.set_document(Document::from_svg(SVG, name, None).unwrap());
                s.ed.modified = true;
                if name == "good" {
                    s.new_tab();
                }
            }
            let bad = dir.join(recovery_file(s.session.rec));
            std::fs::create_dir_all(bad.join("in the way")).unwrap();
            s.switch_tab(front);
            let good = dir.join(recovery_file(s.session.rec.min(s.tabs.list[1 - front].rec)));
            assert!(s.keep_session_at(0.0, false, false).is_some());
            assert!(s.keep_session_at(2.0, false, false).is_none());
            s.wait_session_writer();
            assert!(good.is_file(), "the good one is kept");
            assert!(s.ws.status.contains("blocked"), "it's said: {}", s.ws.status);
            // Tried again, said once.
            s.ws.status.clear();
            assert!(s.keep_session_at(3.0, false, false).is_some());
            assert!(!s.keep_unsaved(), "quitting would lose it");
            assert_eq!(s.ws.status, "");
            std::fs::remove_dir_all(&bad).unwrap();
            assert!(s.keep_unsaved());
            assert!(bad.is_file());
            assert!(s.keep_session_at(9.0, false, false).is_none(), "nothing left to write");
        }
    }

    #[test]
    fn dont_save_asks_again_when_the_changes_cant_be_kept() {
        use crate::tabs::Quit;
        use egui_kittest::kittest::Queryable;
        let dir = temp_dir("asks-again");
        let mut s = studio_in(&dir);
        s.set_document(Document::from_svg(SVG, "logo", None).unwrap());
        s.structural(|d| d.delete(0)).unwrap();
        let f = dir.join(recovery_file(s.session.rec));
        std::fs::create_dir_all(f.join("in the way")).unwrap();
        let mut h = egui_kittest::Harness::builder()
            .with_size(eframe::egui::vec2(1200.0, 800.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.state_mut().request_quit();
        h.run_steps(3);
        let lost = "Your changes will be lost if you don't save them.";
        assert!(h.query_by_label(lost).is_none());
        h.get_by_label("Don't Save").click();
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, Quit::Asking);
        h.get_by_label(lost);
        // Told so, it's theirs to throw away.
        h.get_by_label("Don't Save").click();
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, Quit::Go);
    }

    #[test]
    fn a_file_changed_while_zigzag_was_closed_is_asked_about() {
        let dir = temp_dir("outside");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        a.structural(|d| d.delete(0)).unwrap();
        assert!(a.keep_unsaved());
        std::fs::write(&file, SVG.replace("c0392b", "123456")).unwrap();
        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(b.ed.modified);
        assert!(!b.save(None));
        assert_eq!(b.tabs.outside, Some(crate::tabs::AfterSave::Stay));
    }

    #[test]
    fn a_document_that_cant_come_back_is_said() {
        let dir = temp_dir("gone");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let mut a = studio_in(&dir);
        a.load(&file);
        assert!(a.write_session_sync());
        std::fs::remove_file(&file).unwrap();
        let mut b = studio_in(&dir);
        assert!(!b.restore_session());
        assert!(b.session.trouble);
        assert!(b.ws.status.contains("logo.svg"), "{}", b.ws.status);
    }

    /// A session written before tabs (one document) still opens.
    #[test]
    fn a_session_from_before_tabs_opens() {
        let dir = temp_dir("oldformat");
        let file = dir.join("logo.svg");
        std::fs::write(&file, SVG).unwrap();
        let meta = serde_json::json!({
            "path": file.to_string_lossy(),
            "name": "logo",
            "recovery": false,
            "view": [0.0, 0.0, 1.5],
            "selected": null,
            "skitch": false,
        });
        std::fs::write(dir.join("session.json"), meta.to_string()).unwrap();
        let mut a = studio_in(&dir);
        assert!(a.restore_session());
        assert_eq!(a.tab_count(), 1);
        assert_eq!(a.ed.doc.name, "logo");
        assert_eq!(a.ws.view.scale, 1.5);
    }

    #[test]
    fn untitled_work_comes_back_and_nothing_is_nothing() {
        let dir = temp_dir("untitled");
        let mut fresh = studio_in(&dir);
        assert!(!fresh.restore_session(), "first run: nothing to reopen");

        let mut a = studio_in(&dir);
        let svg = Document::from_svg(SVG, "drawing", None).unwrap();
        a.set_document(svg);
        a.ed.modified = true;
        a.write_session();

        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.path, None);
        assert_eq!(b.ed.doc.shapes.len(), 2);

        // An untitled document with nothing in it isn't worth reopening.
        let mut c = studio_in(&dir);
        c.write_session();
        let mut d = studio_in(&dir);
        assert!(!d.restore_session());
    }

    #[test]
    fn an_update_keeps_a_path_still_being_drawn() {
        use zigzag::{bezier::Anchor, geom::P};
        let dir = temp_dir("update-pen");
        let mut a = studio_in(&dir);
        a.set_tool(crate::app::Tool::Pen);
        a.ws.view_tools.pen = vec![
            Anchor::corner(P::new(0.0, 0.0)),
            Anchor::corner(P::new(50.0, 0.0)),
        ];
        assert!(a.unsaved_tabs().is_empty() && a.ws.can_finish_pen(false));
        assert!(a.save_for_update());
        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.shapes.len(), 1);
    }

    /// The new version is in place, and the unsaved changes can't be written
    /// down (a full disk, say): ZigZag stays open and says so, and quits once
    /// they can be.
    #[test]
    #[cfg(not(windows))]
    fn an_update_never_quits_over_changes_it_couldnt_keep() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let dir = std::env::temp_dir().join(format!("zigzag-update-unkept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // (A folder where the recovery file goes: it can't be written.)
        let blocker = dir.join("recovery.svg");
        std::fs::create_dir_all(&blocker).unwrap();
        let mut s = Studio::with_file(None, None);
        s.session.dir = Some(dir.clone());
        let svg = "<svg xmlns='http://www.w3.org/2000/svg'><rect width='20' height='20'/></svg>";
        s.set_document(zigzag::document::Document::from_svg(svg, "drawing", None).unwrap());
        s.ed.modified = true;
        let mut h = Harness::builder()
            .with_size(eframe::egui::Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.state_mut().updater.show(crate::update::Status::Relaunch([99, 0, 0]));
        h.run_steps(4);
        assert_eq!(h.state().updater.status(), crate::update::Status::Unkept([99, 0, 0]));
        assert_eq!(h.state().tabs.quit, crate::tabs::Quit::No);
        assert!(h.query_by_label("ZigZag couldn't keep your unsaved changes. Save your documents and try again.").is_some());
        std::fs::remove_dir(&blocker).unwrap();
        h.get_by_label("Quit ZigZag").click();
        h.run_steps(4);
        assert_eq!(h.state().tabs.quit, crate::tabs::Quit::Go);
        assert!(blocker.is_file(), "the changes are written down");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_waits_for_unsaved_tabs_to_be_recoverable() {
        let dir = temp_dir("update-recovery");
        let mut a = studio_in(&dir);
        a.set_document(Document::from_svg(SVG, "drawing", None).unwrap());
        a.ed.modified = true;
        let blocker = dir.join("recovery.svg");
        std::fs::create_dir_all(&blocker).unwrap();
        assert!(!a.save_for_update());
        assert!(a.ed.modified && a.session.saved_doc.is_none());
        std::fs::remove_dir(&blocker).unwrap();
        assert!(a.save_for_update());
        let mut b = studio_in(&dir);
        assert!(b.restore_session());
        assert!(b.ed.modified);
        assert_eq!(b.ed.doc.name, a.ed.doc.name);
    }

    #[test]
    fn failed_recovery_write_leaves_saved_meta_unset_and_retries() {
        let dir = temp_dir("failed-write-ack");
        let mut a = studio_in(&dir);
        let svg = Document::from_svg(SVG, "drawing", None).unwrap();
        a.set_document(svg);
        a.ed.modified = true;

        // Block `recovery.svg` with a directory so atomic rename fails on Unix.
        let blocker = dir.join("recovery.svg");
        std::fs::create_dir_all(&blocker).unwrap();

        // Exercise the background SessionWriter path directly.
        a.write_session_async();
        a.wait_session_writer();
        assert!(
            a.session.saved_meta.is_none(),
            "saved_meta must NOT be updated when writing fails"
        );
        assert!(
            a.session.saved_doc.is_none(),
            "saved_doc must NOT be updated when writing fails"
        );
        // Next frame must still detect unsaved changes and schedule a retry.
        assert!(
            a.keep_session_at(1.0, false, false).is_some(),
            "recovery must schedule a retry after a failed write"
        );

        // Once the failure clears, the background write succeeds and acks saved_meta/saved_doc.
        std::fs::remove_dir_all(&blocker).unwrap();
        a.write_session_async();
        a.wait_session_writer();
        assert!(a.session.saved_meta.is_some());
        assert!(a.session.saved_doc.is_some());
        assert!(a.keep_session_at(5.0, false, false).is_none());
    }

    #[test]
    fn threaded_frame_loop_tab_reorder_lands_ack_on_right_tab() {
        let dir = temp_dir("threaded-tab-reorder");
        let mut a = studio_in(&dir);
        a.session.async_writes = true;
        // Tab 0 (rec 0): modified unsaved document.
        a.set_document(Document::from_svg(SVG, "first", None).unwrap());
        a.ed.modified = true;
        // Open tab 1 (rec 1): swap_live leaves tab 1's active husk with rec 0,
        // matching the real background tab now parked at index 0.
        a.new_tab();
        a.set_document(Document::from_svg(SVG, "second", None).unwrap());
        a.ed.modified = true;
        // Reorder so the active husk (rec 0) sits at index 0 BEFORE the real
        // background tab (also rec 0) at index 1.
        a.move_tab(1, 0);
        assert_eq!(a.tabs.active, 0);
        assert_eq!(a.tabs.list[0].rec, 0);
        assert_eq!(a.tabs.list[1].rec, 0);

        // Drive the frame loop (`keep_session_at`) so the threaded writer runs.
        assert!(a.keep_session_at(0.0, false, false).is_some());
        assert!(a.keep_session_at(SETTLE_S + 1.0, false, false).is_none());
        a.wait_session_writer();
        assert!(
            a.tabs.list[1].saved.is_some(),
            "ack must land on the real background tab, not the active husk"
        );
        assert!(
            a.tabs.list[0].saved.is_none(),
            "active husk must not swallow the background tab's ack"
        );
        // Subsequent frame loop must see everything clean and schedule nothing.
        assert!(
            a.keep_session_at(SETTLE_S + 2.0, false, false).is_none(),
            "clean session must not rewrite recovery files on every frame"
        );
        assert!(dir.join("recovery.svg").exists());
        assert!(dir.join("recovery-1.svg").exists());
    }

    #[test]
    fn closing_waits_for_in_flight_background_write_even_without_pending_due() {
        let dir = temp_dir("closing-waits-in-flight");
        let mut a = studio_in(&dir);
        a.session.async_writes = true;
        a.set_document(Document::from_svg(SVG, "drawing", None).unwrap());
        a.ed.modified = true;

        // Trigger an async write from the frame loop (`due` becomes None while
        // `in_flight` becomes Some).
        assert!(a.keep_session_at(0.0, false, false).is_some());
        assert!(a.keep_session_at(SETTLE_S + 1.0, false, false).is_none());
        assert!(a.session.due.is_none());
        assert!(
            a.session
                .writer
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
        );

        // Quitting immediately (closing = true) must wait for the in-flight
        // background write to finish and apply its ack before returning.
        assert!(a.keep_session_at(SETTLE_S + 1.1, true, false).is_none());
        assert!(
            a.session
                .writer
                .as_ref()
                .is_none_or(|w| w.in_flight.is_none()),
            "closing frame must drain in-flight session writer"
        );
        assert!(a.session.saved_meta.is_some());
        assert!(a.session.saved_doc.is_some());
        assert!(dir.join("recovery.svg").exists());
        assert!(dir.join("session.json").exists());

        // Also verify `flush_session()` waits when a write is in flight.
        a.ed.doc.shapes[0].params.angle = Some(25.0);
        assert!(a.keep_session_at(SETTLE_S + 2.0, false, false).is_some());
        assert!(a.keep_session_at(SETTLE_S + 2.0 + SETTLE_S, false, false).is_none());
        a.flush_session();
        assert!(
            a.session
                .writer
                .as_ref()
                .is_none_or(|w| w.in_flight.is_none()),
            "flush_session must drain in-flight session writer"
        );
        assert!(a.keep_session_at(SETTLE_S + 10.0, false, false).is_none());
    }
}
