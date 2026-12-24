//! The Send to Machine window: for a machine that takes a design as a
//! file and then works it on its own screen. It sends over the local
//! network to a Brother or Baby Lock machine with Wireless LAN, or to a
//! USB drive (a stick, or a machine plugged in by its cable that shows up
//! as one) for any machine whose file ZigZag writes. Unlike the Skitch
//! window there's no job to follow: find where to send, check the design
//! fits, send, and say where it is.
//!
//! The work runs on threads (searching the network takes a few seconds, a
//! sleeping machine answers slowly, a drive can be slow to write); the
//! window reads the latest [`Snap`].

mod connect;
mod queue;

use crate::app::Studio;
use crate::icons::Icon;
use crate::sew::{card, n, numbered};
use crate::theme::{caption, pal_ui, space};
use eframe::egui::{self, Color32, Pos2, RichText, Vec2};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(any(test, debug_assertions))]
use zigzag::machine::usb::SimDrives;
use zigzag::machine::usb::{self, Drive, Drives};
use zigzag::machine::SendStop;
#[cfg(any(test, debug_assertions))]
use zigzag::machine::wlan::SimMachine;
use zigzag::machine::wlan::{self, Found, Memory, Receipt, Wlan};
use zigzag::{i18n::{tr, trc}, tr, trn};

/// A message in the language in use when `shown` (for the window), else
/// in English (for agents, who are told only English). Both are written
/// out, so the `tr` one is collected for translating.
macro_rules! said {
    ($shown:expr, $tr:expr, $en:expr) => {
        if $shown {
            String::from($tr)
        } else {
            String::from($en)
        }
    };
}

/// The simulated machine's address. (The simulated machine is for tests
/// and for screenshots from a development build: a release build has no
/// way to it, so nobody sees it.)
#[cfg(any(test, debug_assertions))]
pub const SIM_HOST: &str = "192.168.0.250";

/// Where a design goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Dest {
    /// A machine on the network, by its address.
    Wifi(String),
    /// A USB drive, by where it's mounted.
    Drive(PathBuf),
    /// A paired ZigZag Connect stick, by its server ID.
    Stick(String),
}

/// The last send.
#[derive(Clone, Debug)]
pub struct Sent {
    finished: Instant,
    pub to: Dest,
    /// What it was sent to, by name.
    pub label: String,
    /// The file sent.
    pub name: String,
    /// What it's called there (the machine's name for it, or the file
    /// written on the drive), or why it didn't send.
    pub result: Result<Option<String>, String>,
}

/// The least time a search is shown as under way.
const SEARCH_SHOWN: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(test) { 0 } else { 600 });

/// What's known, as last heard.
#[derive(Clone, Default)]
pub struct Snap {
    /// Searching the network: (looked at, of).
    pub searching: Option<(usize, usize)>,
    /// A search has finished (so "none found" can be said).
    pub searched: bool,
    /// How many addresses the last search looked at.
    pub looked: usize,
    /// When the last search finished.
    pub searched_at: Option<Instant>,
    /// A search under way that the window doesn't show: a look again
    /// it makes by itself (see [`WlanSend::keep_looking`]).
    pub looking_again: bool,
    pub found: Vec<Found>,
    /// Those of `found` the last look didn't reach (their hosts): known
    /// from before, shown greyed, with Connect to ask one again.
    pub missing: Vec<String>,
    /// The machine Connect last asked, when it didn't answer.
    pub unanswered: Option<String>,
    /// The machines added by an address typed in (their hosts): a search
    /// may not reach them, so it keeps them.
    pub typed: Vec<String>,
    /// Each machine's memory, by host (or why it couldn't be read).
    pub memory: Vec<(String, Result<Memory, String>)>,
    /// Machines whose memory was read since the search under way began
    /// (its older readings don't replace those).
    memory_newer: Vec<String>,
    /// Looking up an address typed in.
    pub looking_up: Option<String>,
    /// Why the last address typed in didn't answer.
    pub lookup_problem: Option<String>,
    /// Sending (the file's name).
    pub sending: Option<String>,
    stop: SendStop,
    /// Only this stick owns the progress button, even if USB also appears.
    sending_stick: Option<String>,
    checking_receipt: bool,
    connect_batch: Option<Arc<connect::Batch>>,
    /// The last send.
    pub sent: Option<Sent>,
    /// The USB drives plugged in, as last looked.
    pub drives: Vec<Drive>,
    /// Drives have been looked for (so "no drive" can be said).
    pub drives_listed: bool,
    /// Ejecting a drive, then how it went.
    pub ejecting: bool,
    pub ejected: Option<Result<(), String>>,
    /// Counts drive changes (an eject): a listing begun before one is
    /// out of date.
    drives_gen: u64,
}

impl Snap {
    fn begin_send(&mut self, name: String, shown: bool) -> Result<SendStop, String> {
        if self.ejecting {
            return Err(said!(shown, tr("Ejecting…"), "Ejecting…"));
        }
        if self.sending.is_some() {
            return Err(said!(shown, tr("It's sending already."), "It's sending already."));
        }
        self.stop = SendStop::default();
        self.sending_stick = None;
        self.checking_receipt = false;
        self.connect_batch = None;
        self.sending = Some(name);
        self.sent = None;
        self.ejected = None;
        Ok(self.stop.clone())
    }

    pub fn memory_of(&self, host: &str) -> Option<&Result<Memory, String>> {
        self.memory.iter().find(|m| m.0 == host).map(|m| &m.1)
    }

    /// A machine that answered (one to send to).
    pub fn machine(&self, host: &str) -> Option<&Found> {
        self.live().find(|f| f.host == host)
    }

    /// The machines that answered the last look.
    pub fn live(&self) -> impl Iterator<Item = &Found> {
        self.found.iter().filter(|f| !self.missing.contains(&f.host))
    }

    pub fn none_live(&self) -> bool {
        self.live().next().is_none()
    }

    pub fn drive(&self, path: &std::path::Path) -> Option<&Drive> {
        self.drives.iter().find(|d| d.path == path)
    }

    /// The last send went wrong.
    pub fn failed(&self) -> bool {
        self.sent.as_ref().is_some_and(|x| x.result.is_err())
            || self.connect_batch.as_ref().is_some_and(|b| b.failed())
    }
}

/// The Send to Machine window's pages: as a phone's settings go, one takes
/// the place of the last, named in the title bar, with Back at its left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Main,
    /// What to check when no machine's found.
    Help,
    /// Where macOS's Local Network switch is.
    Permission,
    Connect,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Main => tr("Send to Machine"),
            Page::Help => tr("Instructions"),
            Page::Permission => tr("Local Network Permission"),
            Page::Connect => connect::NAME,
        }
    }
}

/// A machine connected to before, as much as is needed to list it.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub host: String,
    pub name: String,
    pub field_mm: Option<(f64, f64)>,
}

impl Saved {
    fn found(&self) -> Found {
        Found {
            host: self.host.clone(),
            info: wlan::Info {
                name: self.name.clone(),
                model: None,
                firmware: String::new(),
                serial: String::new(),
                field_mm: self.field_mm,
                max_bytes: None,
                takes_designs: true,
            },
        }
    }
}

/// What a picture of the design was drawn for: the plan, the cloth and
/// its size in pixels.
type ThumbKey = (u64, [u8; 3], u32);

struct ThumbJob {
    generation: u64,
    key: ThumbKey,
    design: Arc<zigzag::design::Design>,
    opt: zigzag::formats::preview::PreviewOptions,
    px: u32,
    ctx: egui::Context,
}

pub struct WlanSend {
    pub open: bool,
    queue: Option<queue::Queue>,
    pub shared: Arc<Mutex<Snap>>,
    /// The simulated machine, when that's what's in use (tests and
    /// development builds only).
    #[cfg(any(test, debug_assertions))]
    pub sim: Option<SimMachine>,
    /// The machine chosen to send to (its host).
    pub chosen: Option<String>,
    /// The drive chosen to send to, instead (where it's mounted).
    pub drive: Option<PathBuf>,
    /// Simulated drives (tests and development builds only).
    #[cfg(any(test, debug_assertions))]
    pub sim_drives: Option<SimDrives>,
    /// When drives were last looked for (they're looked for again every
    /// few seconds while the window's open: one may be plugged in).
    pub listed_at: Option<Instant>,
    /// What was mounted when they were (`Drives::mounted`): while it's the
    /// same, the list stands and the system isn't asked again.
    mounted: Option<u64>,
    /// Drives are being looked for now (so one look at a time).
    pub listing: Arc<std::sync::atomic::AtomicBool>,
    /// Since when the window has been open with no machine answering (or
    /// not the one chosen): it looks again every so often for a while.
    looking_since: Option<Instant>,
    /// The network side, kept: it remembers which form each machine's
    /// requests take, so none is asked the wrong way twice.
    wire: std::sync::OnceLock<Wlan>,
    /// The page the window's on: Send to Machine itself, or one of the
    /// pages of help that take its place (with a way back).
    pub page: Page,
    /// The page last drawn, and the one being slid away from since when
    /// (seconds, egui's clock), while the window goes from one to another.
    pub shown_page: Page,
    pub slide: Option<(Page, f64)>,
    /// How tall each page was when last drawn.
    pub heights: [f32; 4],
    connect: connect::Panel,
    setup: connect::Flow,
    /// The address field.
    pub address: String,
    /// The machines connected to before, kept between runs: listed
    /// (greyed) when a look doesn't find them.
    pub saved: Vec<Saved>,
    /// Machines removed from the list (their hosts): not shown, found or
    /// not, until added by address again or all shown again.
    pub hidden: Vec<String>,
    /// The design's picture, for the plan, cloth and size it was drawn at.
    #[allow(clippy::type_complexity)]
    pub thumb: std::cell::RefCell<Option<(ThumbKey, Option<egui::TextureHandle>)>>,
    /// The picture being drawn (on a thread: a big design takes a while),
    /// and the one that's done and not yet taken.
    thumb_drawing: std::cell::Cell<Option<ThumbKey>>,
    thumb_gen: Arc<std::sync::atomic::AtomicU64>,
    #[allow(clippy::type_complexity)]
    thumb_drawn: Arc<Mutex<Option<(u64, ThumbKey, Option<egui::ColorImage>)>>>,
    /// Persistent coalescing `"send-picture"` worker channel.
    thumb_worker: std::cell::RefCell<Option<std::sync::mpsc::Sender<ThumbJob>>>,
}

impl Default for WlanSend {
    fn default() -> Self {
        let (saved, hidden) = stored_machines();
        WlanSend {
            saved,
            hidden,
            open: false,
            queue: Default::default(),
            shared: Default::default(),
            #[cfg(any(test, debug_assertions))]
            sim: None,
            chosen: remembered(),
            drive: None,
            #[cfg(any(test, debug_assertions))]
            sim_drives: None,
            listed_at: None,
            mounted: None,
            listing: Default::default(),
            looking_since: None,
            wire: Default::default(),
            page: Page::Main,
            shown_page: Page::Main,
            slide: None,
            heights: [0.0; 4],
            connect: Default::default(),
            setup: Default::default(),
            address: String::new(),
            thumb: Default::default(),
            thumb_drawing: Default::default(),
            thumb_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            thumb_drawn: Default::default(),
            thumb_worker: Default::default(),
        }
    }
}

/// What's kept beside the panel layouts (`wlan.json`): the machine last
/// sent to, those connected to before, and those removed from the list.
fn stored() -> serde_json::Value {
    if cfg!(test) {
        return serde_json::Value::Null;
    }
    crate::dock::config_file("wlan.json")
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(serde_json::Value::Null)
}

fn store(change: impl FnOnce(&mut serde_json::Value)) {
    if cfg!(test) {
        return;
    }
    let mut v = stored();
    if !v.is_object() {
        v = serde_json::json!({});
    }
    change(&mut v);
    if let Some(path) = crate::dock::config_file("wlan.json") {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = zigzag::safe_write::write(path.as_ref(), v.to_string().as_bytes());
    }
}

fn remembered() -> Option<String> {
    stored()["last"].as_str().map(String::from)
}

fn remember(host: &str) {
    store(|v| v["last"] = host.into());
}

fn stored_machines() -> (Vec<Saved>, Vec<String>) {
    let v = stored();
    let saved = v["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(Saved {
                host: m["host"].as_str()?.to_string(),
                name: m["name"].as_str().unwrap_or_default().to_string(),
                field_mm: m["field_mm"][0].as_f64().zip(m["field_mm"][1].as_f64()),
            })
        })
        .collect();
    let hidden = v["hidden"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| h.as_str().map(String::from))
        .collect();
    (saved, hidden)
}


impl WlanSend {
    pub fn snapshot(&self) -> Snap {
        self.shared.lock().unwrap().clone()
    }

    fn link(&self) -> Wlan {
        #[cfg(any(test, debug_assertions))]
        if let Some(s) = &self.sim {
            return Wlan::new(Arc::new(s.clone()));
        }
        self.wire.get_or_init(Wlan::real).clone()
    }

    fn drives(&self) -> Arc<dyn Drives> {
        #[cfg(any(test, debug_assertions))]
        if let Some(d) = &self.sim_drives {
            return Arc::new(d.clone());
        }
        // (Tests never look at this computer's own drives.)
        #[cfg(test)]
        return Arc::new(SimDrives::new());
        #[cfg(not(test))]
        Arc::new(usb::System)
    }

    /// Look for USB drives (on a thread: it asks the system about each).
    pub fn list_drives(&mut self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering;
        self.listed_at = Some(Instant::now());
        // (One look at a time: a slow one isn't piled on.)
        if self.listing.swap(true, Ordering::SeqCst) {
            return;
        }
        let drives = self.drives();
        let shared = self.shared.clone();
        let listing = self.listing.clone();
        let listed_gen = shared.lock().unwrap().drives_gen;
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("usb".into())
            .spawn({
                let listing = listing.clone();
                move || {
                    // (Machines only: a stick is Export's.)
                    let v: Vec<Drive> = drives
                        .list()
                        .into_iter()
                        .filter(Drive::is_machine)
                        .collect();
                    listing.store(false, Ordering::SeqCst);
                    let mut s = shared.lock().unwrap();
                    // (An eject meanwhile: this list is from before it.)
                    if s.drives_gen == listed_gen && (s.drives != v || !s.drives_listed) {
                        s.drives = v;
                        s.drives_listed = true;
                        ctx.request_repaint();
                    }
                }
            });
        if spawned.is_err() {
            listing.store(false, Ordering::SeqCst);
        }
    }

    /// Look for USB drives if it's time to, and anything may have changed:
    /// every few seconds where the system says cheaply what's mounted (and
    /// only when that's changed is each drive asked about), less often
    /// where asking is the only way to know.
    pub fn look_for_drives(&mut self, ctx: &egui::Context) {
        if crate::teach::rehearse::on() {
            return;
        }
        let Some(last) = self.listed_at else {
            self.mounted = self.drives().mounted();
            return self.list_drives(ctx);
        };
        if last.elapsed() <= DRIVES_EVERY {
            return;
        }
        match self.drives().mounted() {
            Some(now) if self.mounted == Some(now) => self.listed_at = Some(Instant::now()),
            Some(now) => {
                self.mounted = Some(now);
                self.list_drives(ctx);
            }
            None if last.elapsed() > DRIVES_EVERY_ASKING => self.list_drives(ctx),
            None => {}
        }
    }

    /// Search the network again if it's time to: while the window's open
    /// with no machine answering, or not the one chosen, every so often
    /// for a while (a machine just switched on can take minutes to join
    /// the network). Quietly: the window shows what it found last until
    /// one answers.
    pub fn keep_looking(&mut self, ctx: &egui::Context) {
        if crate::teach::rehearse::on() {
            return;
        }
        let s = self.snapshot();
        let waiting = s.none_live() || self.chosen.as_ref().is_some_and(|h| s.missing.contains(h));
        if !waiting {
            self.looking_since = None;
            return;
        }
        let since = *self.looking_since.get_or_insert_with(Instant::now);
        let Some(at) = s.searched_at else { return };
        if s.searching.is_none() && !s.looking_again && retry_due(ctx, since, at) {
            self.look(ctx, true);
        }
    }

    /// Look for USB drives now, waiting for the answer (for agents).
    pub fn list_drives_now(&mut self) {
        self.listed_at = Some(Instant::now());
        let v: Vec<Drive> = self
            .drives()
            .list()
            .into_iter()
            .filter(Drive::is_machine)
            .collect();
        let mut s = self.shared.lock().unwrap();
        s.drives = v;
        s.drives_listed = true;
    }

    /// Write the files to the chosen drive: `files` are (extension, bytes),
    /// the machine file first.
    pub fn send_to_drive(
        &mut self,
        stem: String,
        files: Vec<(&'static str, Vec<u8>)>,
        ctx: &egui::Context,
        shown: bool,
    ) -> Result<(), String> {
        let path = self.drive.clone().ok_or_else(|| {
            said!(
                shown,
                tr("Pick the drive to send to first."),
                "Pick the drive to send to first."
            )
        })?;
        let label = self
            .snapshot()
            .drive(&path)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| path.display().to_string());
        let name = format!("{}.{}", usb::machine_name(&stem), files[0].0);
        let stop = self.shared.lock().unwrap().begin_send(name.clone(), shown)?;
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("usb".into())
            .spawn(move || {
                let r = usb::send_cancellable(&path, &stem, &files, &stop)
                    .map(|w| {
                        w.files
                            .first()
                            .and_then(|f| f.file_name())
                            .map(|f| f.to_string_lossy().into_owned())
                    })
                    .map_err(|e| format!("{e:#}"));
                let mut s = shared.lock().unwrap();
                s.sending = None;
                s.sent = Some(Sent {
                    finished: Instant::now(),
                    to: Dest::Drive(path),
                    label,
                    name,
                    result: r,
                });
                ctx.request_repaint();
            });
        if let Err(e) = started {
            self.shared.lock().unwrap().sending = None;
            return Err(e.to_string());
        }
        Ok(())
    }

    /// Eject the drive last sent to.
    pub fn eject(&mut self, path: PathBuf, ctx: &egui::Context) {
        {
            let mut s = self.shared.lock().unwrap();
            if s.ejecting || s.sending.is_some() { return; }
            s.ejecting = true;
            s.ejected = None;
        }
        let drives = self.drives();
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("usb".into())
            .spawn(move || {
                let r = drives.eject(&path).map_err(|e| format!("{e:#}"));
                let left: Vec<Drive> = drives
                    .list()
                    .into_iter()
                    .filter(Drive::is_machine)
                    .collect();
                let mut s = shared.lock().unwrap();
                s.ejecting = false;
                s.ejected = Some(r);
                s.drives = left;
                s.drives_gen += 1;
                ctx.request_repaint();
            });
        if let Err(e) = started {
            let mut s = self.shared.lock().unwrap();
            s.ejecting = false;
            s.ejected = Some(Err(e.to_string()));
        }
    }

    /// Talking to the simulated machine (never, in a release build).
    pub fn simulated(&self) -> bool {
        #[cfg(any(test, debug_assertions))]
        return self.sim.is_some();
        #[cfg(not(any(test, debug_assertions)))]
        false
    }

    /// Run `f` on a thread, waking the window as it reports.
    fn spawn(
        &self,
        ctx: &egui::Context,
        f: impl FnOnce(Wlan, &(dyn Fn(&mut dyn FnMut(&mut Snap)) + Sync)) + Send + 'static,
    ) -> std::io::Result<()> {
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        let w = self.link();
        std::thread::Builder::new()
            .name("wlan".into())
            .spawn(move || {
                let update = |g: &mut dyn FnMut(&mut Snap)| {
                    g(&mut shared.lock().unwrap());
                    ctx.request_repaint();
                };
                f(w, &update);
            })
            .map(|_| ())
    }

    /// Search the network (and ask the machine last used, which may be
    /// on another network the search doesn't cover).
    pub fn search(&mut self, ctx: &egui::Context) {
        self.look(ctx, false);
    }

    /// Search, shown as under way unless `quietly` (a look again the
    /// window makes by itself: No machine found stays as it is until one
    /// answers).
    fn look(&mut self, ctx: &egui::Context, quietly: bool) {
        if crate::teach::rehearse::stops_at("a search for machines on the network") {
            return;
        }
        {
            let mut s = self.shared.lock().unwrap();
            if s.searching.is_some() {
                return;
            }
            if s.looking_again {
                // (Asked for while a quiet one is under way: that one is
                // shown from now on.)
                if !quietly {
                    s.searching = Some((0, 0));
                }
                return;
            }
            if quietly {
                s.looking_again = true;
            } else {
                s.searching = Some((0, 0));
            }
            s.memory_newer.clear();
        }
        let began = std::time::Instant::now();
        let looked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let last = self.chosen.clone();
        let known: Vec<Found> = self.saved.iter().map(Saved::found).collect();
        let hidden = self.hidden.clone();
        let typed = self.shared.lock().unwrap().typed.clone();
        let _ = self.spawn(ctx, move |w, update| {
            // The one last used and those typed in may be on a network the
            // search doesn't cover: asked themselves, once each, while the
            // search goes on (one that's off takes its whole time to say
            // nothing, and they'd add up after it).
            let mut asked: Vec<String> = Vec::new();
            for h in last.into_iter().chain(typed) {
                if !hidden.contains(&h) && !asked.contains(&h) {
                    asked.push(h);
                }
            }
            let (mut found, answered) = std::thread::scope(|scope| {
                let asking: Vec<_> = asked
                    .iter()
                    .map(|h| {
                        let w = w.clone();
                        scope.spawn(move || {
                            w.info_within(h, ASK_WITHIN)
                                .ok()
                                .filter(|i| i.takes_designs)
                                .map(|info| Found { host: h.clone(), info })
                        })
                    })
                    .collect();
                let found = w.find(&|k, of| {
                    looked.store(of, std::sync::atomic::Ordering::Relaxed);
                    // (Not every address: a repaint each few is plenty.)
                    if k % 16 == 0 || k == of {
                        // (Threads finish out of order: the count never goes
                        // back. A quiet look isn't shown.)
                        update(&mut |s| {
                            if let Some((was, _)) = s.searching {
                                s.searching = Some((k.max(was), of));
                            }
                        });
                    }
                });
                let answered: Vec<Found> = asking
                    .into_iter()
                    .filter_map(|t| t.join().ok().flatten())
                    .collect();
                (found, answered)
            });
            for f in answered {
                if !found.iter().any(|k| k.host == f.host) {
                    found.push(f);
                }
            }
            found.retain(|f| !hidden.contains(&f.host));
            let memory: Vec<_> = found
                .iter()
                .map(|f| {
                    (
                        f.host.clone(),
                        w.memory(&f.host).map_err(|e| format!("{e:#}")),
                    )
                })
                .collect();
            // (A network just searched answers again in a tenth of a
            // second: every address already known to be empty. Shown
            // searching a moment anyway, or Refresh looks to do nothing.)
            if let Some(left) = SEARCH_SHOWN.checked_sub(began.elapsed()) {
                std::thread::sleep(left);
            }
            let looked = looked.load(std::sync::atomic::Ordering::Relaxed);
            update(&mut |s| {
                s.searching = None;
                s.looking_again = false;
                s.searched = true;
                s.searched_at = Some(Instant::now());
                s.looked = looked;
                // (One listed before, or connected to on another day,
                // that didn't answer is off, asleep or away: kept, greyed.
                // The search is one pass, so it's Connect that asks again.)
                let mut kept: Vec<Found> = Vec::new();
                for k in s.found.iter().chain(&known) {
                    if !hidden.contains(&k.host)
                        && !found.iter().any(|f| f.host == k.host)
                        && !kept.iter().any(|f| f.host == k.host)
                    {
                        kept.push(k.clone());
                    }
                }
                s.missing = kept.iter().map(|k| k.host.clone()).collect();
                s.found = found.iter().cloned().chain(kept).collect();
                // (Those not found any more have none; those read since the
                // search began keep theirs.)
                let newer = s.memory_newer.clone();
                s.memory.retain(|k| newer.contains(&k.0) || found.iter().any(|f| f.host == k.0));
                for (host, m) in &memory {
                    if !newer.contains(host) {
                        s.memory.retain(|k| k.0 != *host);
                        s.memory.push((host.clone(), m.clone()));
                    }
                }
            });
        });
    }

    /// Take a machine off the list, and keep it off (found or not) until
    /// it's added by its address or the removed ones are shown again.
    pub fn remove(&mut self, host: &str) {
        self.saved.retain(|k| k.host != host);
        if !self.hidden.iter().any(|h| h == host) {
            self.hidden.push(host.to_string());
        }
        if self.chosen.as_deref() == Some(host) {
            self.chosen = None;
        }
        {
            let mut s = self.shared.lock().unwrap();
            s.found.retain(|f| f.host != host);
            s.missing.retain(|h| h != host);
            s.typed.retain(|h| h != host);
            s.memory.retain(|m| m.0 != host);
        }
        self.store_machines();
    }

    /// Keep the machines connected to, and those removed, for next time.
    fn store_machines(&self) {
        let machines: Vec<_> = self
            .saved
            .iter()
            .map(|k| {
                serde_json::json!({
                    "host": k.host,
                    "name": k.name,
                    "field_mm": k.field_mm.map(|(w, h)| [w, h]),
                })
            })
            .collect();
        let hidden = self.hidden.clone();
        store(move |v| {
            v["machines"] = machines.into();
            v["hidden"] = hidden.into();
        });
    }

    /// Ask the machine at an address typed in.
    pub fn look_up(&mut self, host: String, ctx: &egui::Context) {
        // (As the host it names: typed with `https://` or a slash, it's
        // the same machine a search finds.)
        let host = wlan::clean_host(&host).to_string();
        if host.is_empty() {
            return;
        }
        {
            let mut s = self.shared.lock().unwrap();
            s.looking_up = Some(host.clone());
            s.lookup_problem = None;
            s.unanswered = None;
        }
        self.chosen = Some(host.clone());
        self.drive = None;
        let _ = self.spawn(ctx, move |w, update| {
            let r = w.info(&host).map_err(|e| format!("{e:#}"));
            let memory = r
                .as_ref()
                .ok()
                .map(|_| w.memory(&host).map_err(|e| format!("{e:#}")));
            update(&mut |s| {
                s.looking_up = None;
                match &r {
                    Ok(info) => {
                        if !s.typed.contains(&host) {
                            s.typed.push(host.clone());
                        }
                        // (Where it was in the list, if it was.)
                        s.missing.retain(|h| *h != host);
                        let new = Found {
                            host: host.clone(),
                            info: info.clone(),
                        };
                        match s.found.iter_mut().find(|f| f.host == host) {
                            Some(f) => *f = new,
                            None => s.found.push(new),
                        }
                        if let Some(m) = &memory {
                            s.memory.retain(|k| k.0 != host);
                            s.memory.push((host.clone(), m.clone()));
                            s.memory_newer.push(host.clone());
                        }
                    }
                    Err(e) => {
                        s.lookup_problem = Some(e.clone());
                        s.unanswered = Some(host.clone());
                    }
                }
            });
        });
    }

    /// Send `bytes` as `name` to the chosen machine.
    pub fn send(
        &mut self,
        name: String,
        bytes: Vec<u8>,
        ctx: &egui::Context,
        shown: bool,
    ) -> Result<(), String> {
        if crate::teach::rehearse::stops_at("a design sent to a machine") {
            return Err("a lesson's rehearsal sends nothing".into());
        }
        let host = self.chosen.clone().ok_or_else(|| {
            said!(
                shown,
                tr("Pick the machine to send to first."),
                "Pick the machine to send to first."
            )
        })?;
        let stop = self.shared.lock().unwrap().begin_send(name.clone(), shown)?;
        if !self.simulated() {
            remember(&host);
        }
        let started = self.spawn(ctx, move |w, update| {
            let r = w.send_with_progress(&host, &name, &bytes, &stop, |_| {})
                .map_err(|e| format!("{e:#}"));
            update(&mut |s| {
                s.sending = None;
                if let Ok(Receipt {
                    memory: Some(m), ..
                }) = &r
                {
                    s.memory.retain(|k| k.0 != host);
                    s.memory.push((host.clone(), Ok(m.clone())));
                    s.memory_newer.push(host.clone());
                }
                let label = s
                    .machine(&host)
                    .map(|f| f.info.label())
                    .unwrap_or(host.clone());
                s.sent = Some(Sent {
                    finished: Instant::now(),
                    to: Dest::Wifi(host.clone()),
                    label,
                    name: name.clone(),
                    result: r.clone().map(|r| r.stored_as),
                });
            });
        });
        if let Err(e) = started {
            self.shared.lock().unwrap().sending = None;
            return Err(e.to_string());
        }
        Ok(())
    }

    /// Use the simulated machine (or stop using it): for tests and capture
    /// mode in development builds only, so the window never offers it.
    #[cfg(any(test, debug_assertions))]
    #[allow(dead_code)]
    pub fn use_sim(&mut self, on: bool, ctx: &egui::Context) {
        *self.shared.lock().unwrap() = Snap::default();
        if on {
            let sim = self
                .sim
                .get_or_insert_with(|| SimMachine::new(SIM_HOST))
                .clone();
            self.chosen = Some(sim.host());
        } else {
            self.sim = None;
            self.chosen = remembered();
        }
        self.search(ctx);
    }
}

/// "Couldn't write the design", in the language in use when `shown`
/// (the window's), else in English (agents').
fn couldnt_write(shown: bool, e: &impl std::fmt::Display) -> String {
    let error = format!("{e:#}");
    said!(
        shown,
        tr!("Couldn't write the design: {error}", error = error),
        format!("Couldn't write the design: {error}")
    )
}

/// Where the needle goes down in `cmds`, tie-ins and tie-offs included.
fn sewn_bounds(cmds: &[zigzag::formats::Cmd]) -> zigzag::geom::Bounds {
    let mut b = zigzag::geom::Bounds::empty();
    for c in cmds.iter().filter(|c| c.op == zigzag::formats::Op::Stitch) {
        b.add(zigzag::geom::P::new(c.x, c.y));
    }
    b
}

/// The format to send: the machine profile's, if these machines read it
/// and ZigZag writes it, else PES.
fn format_for(profile_format: Option<&str>) -> &'static str {
    match profile_format {
        Some("dst") => "dst",
        _ => "pes",
    }
}

impl Studio {
    /// Open (or close) the Send to Machine window; opening searches the
    /// network (for a machine on Wi-Fi) and looks for USB drives.
    pub fn toggle_wlan_window(&mut self) {
        if self.wlan.open {
            self.close_file_send();
            self.wlan.open = false;
            return;
        }
        self.wlan.open = true;
        self.find_send_devices(false);
    }

    fn find_send_devices(&mut self, refresh: bool) {
        // (Opened again, it looks again for a while.)
        self.wlan.looking_since = None;
        let ctx = self.egui_ctx.clone().unwrap_or_default();
        let s = self.wlan.snapshot();
        if self.sends_wifi() && (refresh || !s.searched) && s.searching.is_none() {
            self.wlan.search(&ctx);
        }
        if self.usb_format().is_some() {
            self.wlan.list_drives(&ctx);
        }
    }

    /// The document's machine takes designs over Wi-Fi.
    pub(crate) fn sends_wifi(&self) -> bool {
        matches!(self.direct_link(), Some("brother-wlan" | "brother-wifi"))
    }

    /// Where Send sends: the drive chosen if it's still plugged in, else
    /// the machine on the network chosen if it answered.
    pub(crate) fn wlan_dest(&self, s: &Snap) -> Option<Dest> {
        if let Some(d) = &self.wlan.drive
            && self.usb_format().is_some()
            && s.drive(d).is_some()
        {
            return Some(Dest::Drive(d.clone()));
        }
        self.wlan
            .chosen
            .as_ref()
            .filter(|h| self.sends_wifi() && s.machine(h).is_some())
            .map(|h| Dest::Wifi(h.clone()))
    }

    /// The design's name, for its file.
    fn file_stem(&self) -> String {
        if self.ed.doc.name.trim().is_empty() {
            "design".to_string()
        } else {
            self.ed.doc.name.trim().to_string()
        }
    }

    /// The file for the machine on Wi-Fi: its name and bytes (why not,
    /// in the language in use when `shown`). `field`: the most the machine
    /// sews, in mm.
    pub(crate) fn wlan_file(
        &mut self,
        field: Option<(f64, f64)>,
        shown: bool,
    ) -> Result<(String, Vec<u8>), String> {
        self.require_plan().map_err(|e| couldnt_write(shown, &e))?;
        let profile_format = self
            .ed.doc
            .settings
            .machine
            .as_deref()
            .and_then(|id| self.ws.machines.find(id))
            .and_then(|p| p.format);
        let ext = format_for(profile_format);
        let bytes = self.fitting_file(ext, field, shown)?;
        Ok((format!("{}.{ext}", self.file_stem()), bytes))
    }

    /// The design as an `ext` file, if its stitches fit as they're written:
    /// the plan is checked before ([`Studio::wlan_problem_in`]), but tie-ins
    /// and tie-offs can reach past it.
    fn fitting_file(
        &self,
        ext: &str,
        field: Option<(f64, f64)>,
        shown: bool,
    ) -> Result<Vec<u8>, String> {
        let mut problem = None;
        zigzag::formats::write_format_checked(
            &self.ed.design,
            ext,
            &self.ed.doc.settings.export_options(),
            |cmds| {
                problem = self.too_big(Some(cmds), field, shown);
                anyhow::ensure!(problem.is_none(), "too big");
                Ok(())
            },
        )
        .map_err(|e| problem.take().unwrap_or_else(|| couldnt_write(shown, &e)))
    }

    /// Check the plan while editing, then the actual needle points before
    /// sending. Only the plan gets half a grid step for rounding.
    fn too_big(
        &self,
        cmds: Option<&[zigzag::formats::Cmd]>,
        field: Option<(f64, f64)>,
        shown: bool,
    ) -> Option<String> {
        let (b, over) = match cmds {
            Some(cmds) => (sewn_bounds(cmds), 0.0),
            None => (self.design_bounds(), 0.05),
        };
        // (A millionth of a mm of arithmetic isn't too big.)
        let past = |(w, h): (f64, f64), over: f64| {
            b.width() > (w + over) * 10.0 + 0.001 || b.height() > (h + over) * 10.0 + 0.001
        };
        if let Some((mw, mh)) = field
            && past((mw, mh), over)
        {
            let size = crate::units::fmt_size(mw * 10.0, mh * 10.0);
            return Some(said!(
                shown,
                tr!("Too big for this machine: it sews up to {size}.", size = size),
                format!("Too big for this machine: it sews up to {size}.")
            ));
        }
        // (Against the stitches in a round hoop, or one with rounded
        // corners: a round badge fits where its box's corners don't.)
        let hoop = self.ed.doc.settings.hoop();
        let out = past(hoop.size(), 0.0) || (hoop.shape != zigzag::hoop::HoopShape::Rect && {
            let pts = match cmds {
                Some(cmds) => zigzag::formats::sewn_hull_mm(cmds),
                None => self.ed.design.reach_in(&hoop),
            };
            !hoop.holds(&pts, 0.0, false)
        });
        out.then(|| said!(shown, tr("Too big for the hoop."), "Too big for the hoop."))
    }

    /// The files for a USB drive, in the machine's format, with what goes
    /// beside it (BERNINA's `.inf` colors beside an `.exp`).
    fn usb_files(&mut self, shown: bool) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
        self.require_plan().map_err(|e| couldnt_write(shown, &e))?;
        let ext = self.usb_format().ok_or_else(|| {
            said!(
                shown,
                tr("This machine's file isn't known: set it in Settings › Machines."),
                "This machine's file isn't known: set it in Settings › Machines."
            )
        })?;
        let bytes = self.fitting_file(ext, None, shown)?;
        let mut v = vec![(ext, bytes)];
        v.extend(zigzag::formats::companions(&self.ed.design, ext));
        Ok(v)
    }

    /// Why the design can't go to `found` as it is, if it can't: in
    /// English, for agents (the window's is [`Studio::wlan_problem_shown`]).
    pub(crate) fn wlan_problem(&self, found: Option<&Found>) -> Option<String> {
        self.wlan_problem_in(found, false)
    }

    /// [`Studio::wlan_problem`] in the language in use, for the window.
    pub(crate) fn wlan_problem_shown(&self, found: Option<&Found>) -> Option<String> {
        // Saved files are checked individually by the transfer worker.
        if self.browse_send_open() {
            return None;
        }
        self.wlan_problem_in(found, true)
    }

    fn wlan_problem_in(&self, found: Option<&Found>, shown: bool) -> Option<String> {
        if self.ed.design.blocks.is_empty() || self.ed.design.stitch_count() == 0 {
            return Some(said!(
                shown,
                tr("There's nothing to sew yet."),
                "There's nothing to sew yet."
            ));
        }
        let field = found.and_then(|f| f.info.field_mm);
        // (Half a step over the field may be an exact fit once rounded.)
        self.too_big(None, field, shown)
    }

    /// Send to where's chosen, for agents (why not, in English).
    pub(crate) fn wlan_send_design(&mut self) -> Result<(), String> {
        self.wlan_send_design_in(false)
    }

    /// Send to where's chosen: the window's Send (why not, in the
    /// language in use when `shown`).
    fn wlan_send_design_in(&mut self, shown: bool) -> Result<(), String> {
        if !self.sends_by_window() {
            return Err(said!(
                shown,
                tr("This document's machine isn't one ZigZag sends to over Wi-Fi or by USB (choose one in the Document panel, or set the file it reads in Settings › Machines)."),
                "This document's machine isn't one ZigZag sends to over Wi-Fi or by USB (choose one in the Document panel, or set the file it reads in Settings › Machines)."
            ));
        }
        // (The stitches as the design is now, before checking they fit.)
        self.require_plan().map_err(|e| couldnt_write(shown, &e))?;
        let s = self.wlan.snapshot();
        let ctx = self.egui_ctx.clone().unwrap_or_default();
        match self.wlan_dest(&s) {
            Some(Dest::Drive(_)) => {
                if let Some(why) = self.wlan_problem_in(None, shown) {
                    return Err(why);
                }
                let files = self.usb_files(shown)?;
                let stem = self.file_stem();
                self.wlan.send_to_drive(stem, files, &ctx, shown)
            }
            Some(Dest::Wifi(h)) => {
                if let Some(why) = self.wlan_problem_in(s.machine(&h), shown) {
                    return Err(why);
                }
                let field = s.machine(&h).and_then(|f| f.info.field_mm);
                let (name, bytes) = self.wlan_file(field, shown)?;
                self.wlan.send(name, bytes, &ctx, shown)
            }
            Some(Dest::Stick(_)) | None => Err(said!(
                shown,
                tr("Pick where to send it first."),
                "Pick where to send it first."
            )),
        }
    }

    /// The status bar's machine, for a machine on Wi-Fi: as the Skitch's
    /// (`machine_chip`), with the Send over Wi-Fi window's states and
    /// colors. Click to find the machine (the first time) or to show and
    /// hide the window.
    pub fn wlan_chip(&mut self, ui: &mut egui::Ui) {
        let wifi = self.sends_wifi();
        let s = self.wlan.snapshot();
        let p = pal_ui(ui);
        let t = ui.input(|i| i.time) as f32;
        let connected = (wifi && self
            .wlan
            .chosen
            .as_deref()
            .and_then(|h| s.machine(h))
            .is_some()) || (self.usb_format().is_some() && !s.drives.is_empty() && self.wlan.open);
        let none = wifi && s.searched && s.searching.is_none() && s.none_live();
        let failed = s.failed() && s.connect_batch.as_ref().is_none_or(|b| self.connect_source_matches(b));
        let unconfirmed = failed && s.connect_batch.as_ref().is_some_and(|b| b.checking());
        enum Mark {
            Still,
            Trace,
            Needle,
            /// None found: struck through, as in the window.
            Gone,
        }
        // The state in the icon's color and motion alone; in words, in its
        // tooltip.
        let (ink, state, mark) = if s.sending.is_some() {
            (p.accent, tr("sending"), Mark::Needle)
        } else if unconfirmed {
            (p.warning, tr("Delivery unconfirmed. Check the stick before sending again."), Mark::Still)
        } else if failed {
            (p.error, tr("the last design didn't send"), Mark::Still)
        } else if wifi && s.searching.is_some() {
            (p.secondary, tr("connecting"), Mark::Trace)
        } else if connected {
            (crate::sew::GOOD, tr("connected"), Mark::Still)
        } else if none {
            // (Grey, as the window's: none there, and nothing wrong.)
            (p.secondary, tr("no machine found"), Mark::Gone)
        } else {
            (p.secondary, tr("not connected"), Mark::Still)
        };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(26.0, 22.0), egui::Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, if wifi { tr("Wi-Fi machine status") } else { tr("USB machine status") })
        });
        let lit = resp.hovered() || self.wlan.open;
        if lit {
            ui.painter().rect_filled(r, 5.0, p.hover);
        }
        let icon_r =
            egui::Rect::from_center_size(r.center(), Vec2::splat(crate::theme::STATUS_ICON));
        match mark {
            Mark::Gone => {
                let behind = if lit { p.hover } else { p.toolbar };
                paint_no_machine(ui.painter(), icon_r, ink, behind);
            }
            Mark::Still => crate::sew::paint_machine(ui.painter(), icon_r, ink, None, t),
            Mark::Needle => crate::sew::paint_machine(ui.painter(), icon_r, ink, Some(2.6), t),
            Mark::Trace => crate::sew::paint_machine_trace(
                ui.painter(),
                icon_r,
                p.separator,
                crate::sew::GOOD,
                t,
            ),
        }
        if matches!(mark, Mark::Trace | Mark::Needle) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        let name = self
            .wlan
            .chosen
            .as_deref()
            .and_then(|h| s.machine(h))
            .map(|f| format!(" ({})", f.info.label()))
            .filter(|_| connected)
            .unwrap_or_default();
        let tip = if failed && s.connect_batch.is_some() {
            format!("ZigZag Connect · {state}")
        } else if !wifi {
            format!("{} · ZigZag Connect", tr("Send to Machine"))
        } else if self.wlan.drive.is_some() && connected {
            tr("Send to Machine").to_owned()
        } else if !s.searched && s.searching.is_none() {
            tr("Wi-Fi machine: not connected. Click to find it on this network.").to_string()
        } else if self.wlan.open {
            tr!(
                "Wi-Fi machine: {state}{name}. Click to hide the Send over Wi-Fi window.",
                state = state,
                name = name
            )
        } else {
            tr!(
                "Wi-Fi machine: {state}{name}. Click to show the Send over Wi-Fi window.",
                state = state,
                name = name
            )
        };
        if resp.on_hover_text(tip).clicked() {
            self.toggle_wlan_window();
        }
    }

    fn watch_send_devices(&mut self, ctx: &egui::Context) {
        // (A drive may be plugged in or pulled out: look every few seconds.
        // Not oftener: each look asks the system about every drive.)
        if self.usb_format().is_some() {
            self.wlan.look_for_drives(ctx);
            ctx.request_repaint_after(DRIVES_EVERY);
        }
        if self.sends_wifi() {
            self.wlan.keep_looking(ctx);
        }
    }

    pub fn wlan_window(&mut self, ctx: &egui::Context) {
        let machine_settings = self.settings_ui.open
            && matches!(self.settings_ui.section, crate::settings::Section::Connect | crate::settings::Section::Machines);
        if !machine_settings && !self.wlan.open {
            self.wlan.connect.dismiss();
        }
        if !self.wlan.open || !(self.sends_by_window() || self.offers_connect()) {
            self.wlan.page = Page::Main;
            self.close_file_send();
            self.wlan.open = false;
            return;
        }
        if self.wlan.page == Page::Connect && self.offers_connect() {
            self.connect_setup(ctx);
            return;
        }
        if self.offers_connect() && !self.settings_ui.open {
            self.update_connect(ctx, false);
        }
        self.watch_send_devices(ctx);
        let mut s = self.wlan.snapshot();
        let from_files = self.browse_send_open();
        if let Some(batch) = &s.connect_batch && !self.connect_source_matches(batch) {
            s.sent = None;
            s.connect_batch = None;
        }
        if let Some(q) = &self.wlan.queue
            && q.progress.lock().unwrap().done.is_empty()
        {
            // A previous Send from the editor doesn't describe this selection.
            s.sent = None;
            s.connect_batch = None;
        }
        // With nothing chosen that's there: the one machine found, else the
        // one drive.
        // (Not while the one asked for is being looked up: it's chosen.)
        if self.wlan_dest(&s).is_none()
            && (s.looking_up.is_none() || s.looking_up != self.wlan.chosen)
        {
            self.wlan.drive = None;
            let live: Vec<&Found> = s.live().collect();
            if let ([one], true) = (live.as_slice(), self.sends_wifi()) {
                self.wlan.chosen = Some(one.host.clone());
            } else if let ([one], true) = (s.drives.as_slice(), self.usb_format().is_some()) {
                self.wlan.drive = Some(one.path.clone());
            }
        }
        // (A page of help is for when there's nowhere to send: gone once
        // there is.)
        if self.wlan_dest(&s).is_some() && matches!(self.wlan.page, Page::Help | Page::Permission)
        {
            self.wlan.page = Page::Main;
        }
        // The machine in use is one to list another day, found or not.
        if let Some(f) = self.wlan.chosen.as_deref().and_then(|h| s.machine(h)) {
            let now = Saved {
                host: f.host.clone(),
                name: f.info.label(),
                field_mm: f.info.field_mm,
            };
            // (Not the simulated one: it isn't anyone's machine.)
            if !self.wlan.saved.contains(&now) && (cfg!(test) || !self.wlan.simulated()) {
                self.wlan.saved.retain(|k| k.host != now.host);
                self.wlan.saved.push(now);
                self.wlan.store_machines();
            }
        }
        let page = self.wlan.page;
        if self.wlan.shown_page != page {
            let now = ctx.input(|i| i.time);
            self.wlan.slide = Some((self.wlan.shown_page, now));
            self.wlan.shown_page = page;
        }
        let mut open = true;
        let screen = ctx.content_rect();
        let id = egui::Id::unique("wlan-window");
        let mut window = egui::Window::new(page.title()).id(id);
        let busy = s.sending.is_some() || s.ejecting;
        if from_files {
            // Browse is modal. Put this same window above it until closed.
            let layer = egui::LayerId::new(egui::Order::Foreground, id);
            window = window.order(layer.order);
            if !self.settings_ui.open {
                ctx.memory_mut(|m| m.set_modal_layer(layer));
                if !busy
                    && !egui::Popup::is_any_open(ctx)
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    open = false;
                }
            }
        }
        let closable = !from_files || !busy;
        if closable {
            window = window.open(&mut open);
        }
        let title_frame = crate::theme::title_frame(ctx);
        let shown = window
            .title_frame(title_frame)
            .collapsible(false)
            .resizable(false)
            .default_width(WIDTH)
            .default_pos(Pos2::new(screen.right() - WIDTH - 30.0, 70.0))
            // (No margin of its own: the machine's band runs edge to edge.)
            .frame(egui::Frame::window(&ctx.global_style()).inner_margin(0))
            .show(ctx, |ui| {
                let pad = crate::theme::pad();
                ui.spacing_mut().item_spacing.y = 0.0;
                let wide = WIDTH + (pad.left + pad.right) as f32;
                let top = ui.cursor().min;
                // One page drawn `dx` to the side, seen only through
                // `clip`: how tall it is.
                let draw = |me: &mut Studio, ui: &mut egui::Ui, pg: Page, dx: f32, clip: egui::Rect| {
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(("wlan-page", pg as u8))
                            .max_rect(egui::Rect::from_min_size(
                                top + Vec2::new(dx, 0.0),
                                Vec2::new(wide, 4000.0),
                            ))
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    child.set_clip_rect(clip.intersect(ui.clip_rect()));
                    child.spacing_mut().item_spacing.y = 0.0;
                    me.wlan_page(&mut child, pg, &s);
                    child.min_rect().height()
                };
                // Going to another page: it slides in from the side it's
                // on (a page of help from the right, the window back from
                // the left) as the last slides out, and the window grows
                // or shrinks to it. Quick, as a phone's are.
                let now = ui.input(|i| i.time);
                let sliding = self.wlan.slide.and_then(|(from, began)| {
                    let k = ((now - began) / SLIDE_SECS) as f32;
                    (k < 1.0).then_some((from, k))
                });
                let height = match sliding {
                    Some((from, k)) => {
                        // (Fast at first, settling: ease-out.)
                        let e = 1.0 - (1.0 - k).powi(3);
                        let side = if page == Page::Main { -1.0 } else { 1.0 };
                        let was = self.wlan.heights[from as usize];
                        let to = match self.wlan.heights[page as usize] {
                            h if h > 0.0 => h,
                            _ => was,
                        };
                        let h = was + (to - was) * e;
                        let clip = egui::Rect::from_min_size(top, Vec2::new(wide, h));
                        draw(self, ui, from, -side * e * wide, clip);
                        self.wlan.heights[page as usize] =
                            draw(self, ui, page, side * (1.0 - e) * wide, clip);
                        ui.ctx().request_repaint();
                        h
                    }
                    None => {
                        self.wlan.slide = None;
                        let h = draw(self, ui, page, 0.0, egui::Rect::EVERYTHING);
                        self.wlan.heights[page as usize] = h;
                        h
                    }
                };
                ui.allocate_space(Vec2::new(wide, height));
            });
        // Back, at the title bar's left, on a page of help.
        if let (Some(w), true) = (&shown, page != Page::Main) {
            let bar = w.response.rect;
            let back = egui::Area::new(egui::Id::unique("wlan-back"))
                .order(egui::Order::Foreground)
                .fixed_pos(bar.left_top() + Vec2::new(6.0, 5.0))
                .show(ctx, |ui| {
                    back_button(ui)
                        .on_hover_text(tr("Back to Send to Machine"))
                        .clicked()
                })
                .inner;
            if back {
                self.wlan.page = Page::Main;
            }
        }
        // Refresh and Advanced Options, at the title bar's right (before
        // its close button), on the window itself.
        if let (Some(w), true) = (&shown, page == Page::Main && self.sends_by_window()) {
            let (wifi, usb) = (self.sends_wifi(), self.usb_format().is_some());
            let bar = w.response.rect.shrink(title_frame.stroke.width) - title_frame.inner_margin;
            // (As the close button: a square the heading's height, the
            // title bar's margin in from the edge; these to its left, the
            // same squares, so the three sit level and evenly apart.)
            // (The style read first: the fonts are locked while asked.)
            let heading = egui::TextStyle::Heading.resolve(&ctx.global_style());
            let cell = ctx.fonts_mut(|f| f.row_height(&heading));
            // (With nowhere to send, Refresh is on the No machine found
            // row instead.)
            let none = self.shows_no_machine(&s);
            let n = f32::from(u8::from(wifi) + u8::from(!none));
            let gap = space::XS;
            let close_width = if closable { cell + gap } else { 0. };
            let ink = ctx.global_style().visuals.widgets.inactive.fg_stroke.color;
            let bar_icon = |ui: &mut egui::Ui, icon: Icon, label: &str| {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), egui::Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
                });
                let p = pal_ui(ui);
                if resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(rect, 5.0, p.pressed);
                } else if resp.hovered() && ui.is_enabled() {
                    ui.painter().rect_filled(rect, 5.0, p.hover);
                }
                let c = if ui.is_enabled() { ink } else { p.tertiary };
                crate::icons::paint(
                    ui.painter(),
                    egui::Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
                    icon,
                    c,
                );
                resp
            };
            let (again, advanced) = egui::Area::new(egui::Id::unique("wlan-corner"))
                .order(egui::Order::Foreground)
                .fixed_pos(bar.right_top() - Vec2::new(close_width + n * (cell + gap) - gap, 0.))
                .show(ctx, |ui| {
                    // A default horizontal row is taller than a heading cell.
                    ui.spacing_mut().interact_size.y = cell;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let advanced = wifi
                            && bar_icon(ui, Icon::ViewOptions, tr("Connections"))
                                .on_hover_text(
                                    tr("Connections, in Settings › Machines: add a machine by its address, or remove one"),
                                )
                                .clicked();
                        let again = !none
                            && ui
                                .add_enabled_ui(s.searching.is_none(), |ui| {
                                    bar_icon(ui, Icon::Refresh, tr("Refresh"))
                                })
                                .inner
                                .on_hover_text(if wifi {
                                    tr("Look again for machines on this network and plugged in by USB")
                                } else {
                                    tr("Look again for a machine plugged in by USB")
                                })
                                .clicked();
                        (again, advanced)
                    })
                    .inner
                })
                .inner;
            if advanced {
                self.open_connections();
            }
            if again {
                self.wlan.connect.refresh = None;
                self.wlan.connect.error = None;
                if wifi {
                    self.wlan.search(ctx);
                }
                if usb {
                    self.wlan.list_drives(ctx);
                }
            }
        }
        if !open {
            self.close_file_send();
            self.wlan.open = false;
            self.wlan.page = Page::Main;
        }
    }

    /// One page of the window, drawn in `ui` (the window's width).
    fn wlan_page(&mut self, ui: &mut egui::Ui, page: Page, s: &Snap) {
        let p = pal_ui(ui);
        let pad = crate::theme::pad();
        if page != Page::Main {
            // (A page to read: roomier than the window's rows.)
            let room = egui::Margin::symmetric(PAGE_PAD as i8, PAGE_PAD as i8);
            egui::Frame::new().inner_margin(room).show(ui, |ui| {
                ui.set_width(WIDTH + 2.0 * pad.left as f32 - 2.0 * PAGE_PAD);
                match page {
                    Page::Permission => permission_mock(ui),
                    Page::Connect => {},
                    _ => self.wlan_help(ui),
                }
            });
            return;
        }
        // Connect feedback belongs to the specific stick in the machine list.
        egui::Frame::new().inner_margin(pad).show(ui, |ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = BOX_PAD;
            if s.sending.is_none() && s.sent.as_ref().is_some_and(|s| !matches!(s.to, Dest::Stick(_))) {
                self.wlan_send(ui, s);
            }
            if let Some(q) = &self.wlan.queue {
                let files = q.files.clone();
                let progress = q.progress.clone();
                if let Some(error) = &q.error {
                    crate::theme::callout(ui, p.error, Icon::Warning, error);
                }
                if files.len() > 1 {
                    caption(ui, trn!("{n} design", "{n} designs", n = files.len()));
                }
                const ROWS: usize = 4;
                let stride = PREVIEW + BOX_PAD;
                let mut list = egui::ScrollArea::vertical()
                    .id_salt("send-designs")
                    .max_height(ROWS as f32 * stride - BOX_PAD);
                // Keep the active group visible, with a look ahead when
                // possible. Only move when the target row changes.
                let first = if let Some(previous) = q.follow {
                    let p = progress.lock().unwrap();
                    let first = if p.active.is_empty() && !p.done.is_empty() {
                        previous.min(files.len().saturating_sub(ROWS))
                    } else {
                        let end = p.done.len() + p.active.len();
                        let ahead = usize::from(p.active.len() < ROWS);
                        (end + ahead).min(files.len()).saturating_sub(ROWS)
                    };
                    if first != previous {
                        list = list.vertical_scroll_offset(first as f32 * stride);
                    }
                    Some(first)
                } else {
                    None
                };
                let shown = list.show_rows(ui, PREVIEW, files.len(), |ui, range| {
                    let visible = &files[range.clone()];
                    if matches!(visible.first(), Some(queue::Source::Cloud(_))) {
                        let items = self.library.items.as_deref().unwrap_or_default();
                        let places: Vec<_> = visible.iter().filter_map(|source| match source {
                            queue::Source::Cloud(item) => items.iter().position(|i| i.id == item.id && i.etag == item.etag),
                            _ => None,
                        }).collect();
                        self.want_library_pictures(&places);
                    } else {
                        self.want_browse_pictures(visible.iter().filter_map(|source| match source {
                            queue::Source::Local(file) => Some(file),
                            _ => None,
                        }));
                    }
                    let progress = progress.lock().unwrap();
                    for i in range {
                        self.wlan_design_line(ui, Some((&files[i], progress.state(i))));
                    }
                });
                if let Some(q) = &mut self.wlan.queue
                    && let Some(first) = first
                {
                    // Wheel, trackpad, keyboard and scrollbar drags all
                    // change the actual offset. Once moved, leave it alone.
                    let moved = (shown.state.unclamped_offset().y - first as f32 * stride).abs() > 0.5;
                    q.follow = (!moved).then_some(first);
                }
            } else {
                self.wlan_design_line(ui, None);
            }
        });
        // Where: the machine, with Send at its right, on a light grey band
        // the window's width, under a slightly darker line.
        let radius = ui.visuals().window_corner_radius;
        let band = egui::Frame::new()
            .fill(p.hover)
            .corner_radius(egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: radius.sw.saturating_sub(1),
                se: radius.se.saturating_sub(1),
            })
            .inner_margin(pad)
            .show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = space::S;
                if self.sends_by_window() {
                    self.wlan_machines(ui, s);
                } else if !self.has_connect_stick() && let Some(profile) = self.send_profile() {
                    ui.strong(&profile.name);
                    if self.use_connect_link(ui) {
                        self.start_connect_setup();
                    }
                }
                if self.offers_connect() {
                    self.connect_destinations(ui, s);
                }
                if self.sends_by_window() {
                    self.wlan_notes(ui, s);
                }
            });
        let r = band.response.rect;
        ui.painter()
            .hline(r.x_range(), r.top(), egui::Stroke::new(1.0, p.separator));
    }

    /// The Instructions page: what to check when no machine's found.
    fn wlan_help(&self, ui: &mut egui::Ui) {
        let (wifi, usb) = (self.sends_wifi(), self.usb_format().is_some());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S + 2.0;
            ui.label(
                RichText::new(match (wifi, usb) {
                    (true, true) => tr("Is it on, and on this network or plugged in by USB?"),
                    (true, false) => tr("Is it on, awake, and on this network?"),
                    _ => tr("Is it plugged into this computer with its USB cable?"),
                })
                .size(13.0)
                .strong(),
            );
            let mut steps: Vec<&str> = Vec::new();
            if wifi {
                steps.extend([
                    tr("Wake the machine: turn it on and touch its screen."),
                    tr("In its Settings, turn Wireless LAN Enable on and join this computer's network (2.4 GHz only)."),
                    tr("Still missing? Add it by its address in Settings › Machines, under Connections."),
                ]);
            }
            if usb {
                steps.extend([
                    tr("Plug the machine into this computer with its USB cable (the machine's port for a computer), and turn it on: it shows up as a drive."),
                    tr("For a USB stick, use File › Export instead."),
                ]);
            }
            numbered(ui, &steps);
        });
    }

    /// The design: its name, then its size, stitches and threads.
    fn wlan_design_line(
        &self,
        ui: &mut egui::Ui,
        saved: Option<(&queue::Source, queue::FileState<'_>)>,
    ) {
        let p = pal_ui(ui);
        let b = if saved.is_none() {
            self.design_bounds()
        } else {
            zigzag::geom::Bounds::empty()
        };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            // A picture of the stitches, on the cloth.
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(PREVIEW), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let cloth = if saved.is_some() {
                crate::browse::FABRIC
            } else {
                crate::canvas::color32(self.ed.doc.settings.cloth)
            };
            painter.rect_filled(rect, 6.0, cloth);
            painter.rect_stroke(
                rect,
                6.0,
                egui::Stroke::new(1.0, p.separator),
                egui::StrokeKind::Inside,
            );
            if let Some((file, _)) = &saved {
                match file {
                    queue::Source::Local(file) => self.browse_preview(&painter, file, rect.shrink(4.)),
                    queue::Source::Cloud(item) => self.paint_thumb(&painter, item, rect.shrink(4.)),
                }
            } else if !b.is_empty() {
                // The stitches as the picture renderer draws them (threads
                // their real width, smoothed), not the canvas's mesh: at
                // this size its lines, never thinner than a pixel, ran
                // together. Drawn once for each plan, several times the
                // size and averaged down to the screen's pixels, so rows
                // of stitches come out as the color they'd look, not as a
                // pattern of lines.
                let inner = rect.shrink(4.0);
                let ppp = ui.ctx().pixels_per_point();
                let px = (inner.width() * ppp).round().max(16.0) as u32;
                let key = (self.ed.replans as u64, self.ed.doc.settings.cloth, px);
                let mut thumb = self.wlan.thumb.borrow_mut();
                // (Drawn on a thread, the last one showing meanwhile: every
                // stitch of a big design, at each change to it, isn't the
                // frame's to wait for.)
                if let Some((g, k, image)) = self.wlan.thumb_drawn.lock().unwrap().take()
                    && g == self
                        .wlan
                        .thumb_gen
                        .load(std::sync::atomic::Ordering::Acquire)
                {
                    if self.wlan.thumb_drawing.get() == Some(k) {
                        self.wlan.thumb_drawing.set(None);
                    }
                    let texture = image.map(|i| {
                        ui.ctx().load_texture("send-design", i, egui::TextureOptions::LINEAR)
                    });
                    *thumb = Some((k, texture));
                }
                if thumb.as_ref().is_none_or(|t| t.0 != key)
                    && self.wlan.thumb_drawing.get() != Some(key)
                {
                    // (Framed square on its middle, so it sits in the
                    // middle of the tile.)
                    let side = b.width().max(b.height()) / 2.0;
                    let mid = zigzag::geom::P::new(
                        (b.min.x + b.max.x) / 2.0,
                        (b.min.y + b.max.y) / 2.0,
                    );
                    let mut region = b;
                    region.min = zigzag::geom::P::new(mid.x - side, mid.y - side);
                    region.max = zigzag::geom::P::new(mid.x + side, mid.y + side);
                    let opt = zigzag::formats::preview::PreviewOptions {
                        background: self.ed.doc.settings.cloth,
                        region: Some(region),
                        // (A touch wider than a row of fill, so fills close.)
                        thread_mm: 0.45,
                        ..Default::default()
                    };
                    let generation = self
                        .wlan
                        .thumb_gen
                        .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                        + 1;
                    self.wlan.thumb_drawing.set(Some(key));
                    let design = Arc::new(self.ed.design.clone());
                    let job = ThumbJob {
                        generation,
                        key,
                        design: Arc::clone(&design),
                        opt: opt.clone(),
                        px,
                        ctx: ui.ctx().clone(),
                    };
                    let mut worker = self.wlan.thumb_worker.borrow_mut();
                    let sent = worker.as_ref().is_some_and(|tx| tx.send(job).is_ok());
                    if !sent {
                        let (tx, rx) = std::sync::mpsc::channel::<ThumbJob>();
                        let drawn = self.wlan.thumb_drawn.clone();
                        let gen_arc = self.wlan.thumb_gen.clone();
                        let spawned = std::thread::Builder::new()
                            .name("send-picture".into())
                            .spawn(move || {
                                while let Ok(mut job) = rx.recv() {
                                    // Coalesce queued jobs so rapid edits only render the latest.
                                    while let Ok(newer) = rx.try_recv() {
                                        job = newer;
                                    }
                                    if gen_arc.load(std::sync::atomic::Ordering::Acquire)
                                        != job.generation
                                    {
                                        continue;
                                    }
                                    let img = zigzag::formats::preview::render_rgba(
                                        &job.design,
                                        &job.opt,
                                        job.px * THUMB_OVER,
                                    )
                                    .ok()
                                    .map(|(w, h, rgba)| {
                                        averaged(
                                            w as usize,
                                            h as usize,
                                            &rgba,
                                            THUMB_OVER as usize,
                                        )
                                    });
                                    if gen_arc.load(std::sync::atomic::Ordering::Acquire)
                                        == job.generation
                                    {
                                        *drawn.lock().unwrap() = Some((job.generation, job.key, img));
                                        job.ctx.request_repaint();
                                    }
                                }
                            });
                        if spawned.is_ok() {
                            let job = ThumbJob {
                                generation,
                                key,
                                design,
                                opt,
                                px,
                                ctx: ui.ctx().clone(),
                            };
                            let _ = tx.send(job);
                            *worker = Some(tx);
                        } else {
                            // (No thread to be had: drawn here, as it was.)
                            let img = zigzag::formats::preview::render_rgba(
                                &design,
                                &opt,
                                px * THUMB_OVER,
                            )
                            .ok()
                            .map(|(w, h, rgba)| {
                                averaged(w as usize, h as usize, &rgba, THUMB_OVER as usize)
                            });
                            *self.wlan.thumb_drawn.lock().unwrap() = Some((generation, key, img));
                        }
                    }
                }
                if let Some((_, Some(t))) = thumb.as_ref() {
                    painter.image(
                        t.id(),
                        inner,
                        egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
            two_line_block(
                ui,
                |ui| {
                    let name = saved
                        .as_ref()
                        .map_or_else(|| self.ed.doc.name.trim(), |(f, _)| f.name());
                    let name = if name.is_empty() { tr("Untitled") } else { name };
                    let format = self.connect_format().map(str::to_ascii_uppercase);
                    // Reserve the output format even when the design name is long.
                    let room = (ui.available_width() - if format.is_some() { 48. } else { 0. }).max(1.);
                    ui.scope(|ui| {
                        ui.set_max_width(room);
                        ui.add(egui::Label::new(RichText::new(name).size(13.).strong()).truncate());
                    });
                    if let Some(format) = format {
                        ui.label(RichText::new(format).size(11.).color(p.secondary));
                    }
                },
                // Its size, stitches and colors, and the colors in the
                // order first sewn as round swatches (each named on hover):
                // as many as fit the line, then how many more.
                |ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    let measurements = |w, h, total, colors| {
                        format!(
                            "{} · {} · {}",
                            crate::units::fmt_size(w, h),
                            trn!("{count} stitch", "{count} stitches", n = total, count = n(total)),
                            trn!("{n} color", "{n} colors", n = colors)
                        )
                    };
                    if let Some((file, result)) = saved {
                        let (text, color) = match result {
                            queue::FileState::Active(stage) => {
                                // Milestones, not an estimate of bytes or time left.
                                let (value, label) = match stage {
                                    wlan::SendStage::Checking => (0.25, tr("Checking…")),
                                    wlan::SendStage::Sending => (0.5, tr("Sending…")),
                                    wlan::SendStage::Confirming => (0.75, tr("Saving…")),
                                };
                                ui.label(RichText::new(label).size(11.5).color(p.secondary));
                                ui.add(
                                    egui::ProgressBar::new(value)
                                        .desired_width((ui.available_width() - space::M).max(20.))
                                        .desired_height(5.)
                                        .corner_radius(3)
                                        .fill(p.accent)
                                        .animate(true),
                                );
                                return;
                            }
                            queue::FileState::Finished(Ok(name)) => {
                                (format!("{} · {name}", tr("Sent")), crate::sew::GOOD)
                            }
                            queue::FileState::Finished(Err(e)) => (e.clone(), p.error),
                            queue::FileState::Waiting => (match file {
                                queue::Source::Cloud(_) => tr("Cloud Designs").to_owned(),
                                queue::Source::Local(file) => self.browse_info(file).map_or_else(
                                    || file.ext.to_uppercase(),
                                    |i| {
                                        measurements(
                                            i.w_mm as f64 * 10.,
                                            i.h_mm as f64 * 10.,
                                            i.stitches as usize,
                                            i.colors as usize,
                                        )
                                    },
                                ),
                            }, p.secondary),
                        };
                        ui.add(egui::Label::new(RichText::new(text).size(11.5).color(color)).truncate());
                        return;
                    }
                    // The threads, each color once (in the order first sewn) however
                    // many times it's threaded: (color, stitches, times sewn).
                    let mut colors: Vec<([u8; 3], usize, usize)> = Vec::new();
                    for blk in self.ed.design.blocks.iter().filter(|k| !k.runs.is_empty()) {
                        let count: usize = blk.runs.iter().map(|r| r.pts.len()).sum();
                        match colors.iter_mut().find(|c| c.0 == blk.color) {
                            Some(c) => {
                                c.1 += count;
                                c.2 += 1;
                            }
                            None => colors.push((blk.color, count, 1)),
                        }
                    }
                    caption(
                        ui,
                        measurements(b.width(), b.height(), self.ed.design.stitch_count(), colors.len()),
                    );
                    ui.add_space(space::XS);
                    let said = |c: &([u8; 3], usize, usize)| {
                        let t = self.thread(c.0);
                        let stitches = trn!("{count} stitch", "{count} stitches", n = c.1, count = n(c.1));
                        if c.2 > 1 {
                            tr!("{thread} · {stitches} · sewn {times} times", thread = t.name, stitches = stitches, times = c.2)
                        } else {
                            format!("{} · {stitches}", t.name)
                        }
                    };
                    let shown = swatches_that_fit(ui.available_width(), colors.len());
                    for c in &colors[..shown] {
                        thread_dot(ui, c.0).on_hover_text(said(c));
                    }
                    let rest = &colors[shown..];
                    if !rest.is_empty() {
                        more_dot(ui, rest.len()).on_hover_text(
                            rest.iter().map(said).collect::<Vec<_>>().join("\n"),
                        );
                    }
                },
            );
        });
    }

    /// The machine list has the row with the machine's name, what to check
    /// and Refresh: nothing to send to, or not found yet.
    fn shows_no_machine(&self, s: &Snap) -> bool {
        !self.has_connect_stick()
            && (!self.sends_wifi() || s.none_live())
            && (self.usb_format().is_none() || s.drives.is_empty())
    }

    /// Where to send: one box with the machines found on the network and
    /// those plugged in by USB (pick one), and under them Advanced Options
    /// (adding a machine by its address) and Refresh.
    fn wlan_machines(&mut self, ui: &mut egui::Ui, s: &Snap) {
        let p = pal_ui(ui);
        let ctx = ui.ctx().clone();
        let wifi = self.sends_wifi();
        // (What to say of a search that found none comes with its end, under
        // what's there, and stays while Refresh looks again.)
        let missed = wifi && s.searched;
        let usb = self.usb_format().is_some();
        // A paired stick replaces the empty discovery row. Still list any
        // actual Wi-Fi machines and cable drives alongside it.
        let has_stick = self.has_connect_stick();
        if has_stick && !(wifi && !s.found.is_empty() || usb && !s.drives.is_empty()) {
            return;
        }
        let dest = self.wlan_dest(s);
        // Nowhere to send: no machine answered and none's plugged in, or
        // that isn't known yet (the row's there from the start, so its
        // links don't move when it is).
        let none = self.shows_no_machine(s);
        let known = if wifi {
            s.searched && s.searching.is_none()
        } else {
            !usb || s.drives_listed
        };
        let mut help_toggle = false;
        let mut setup = false;
        let mut permission = false;
        let mut again = false;
        // The machine the window's for (the one designs are set up for),
        // and another chosen in its place, or Settings asked for.
        let here = self.send_profile().map(|p| p.id.clone());
        let name = here
            .as_deref()
            .and_then(|id| self.ws.machines.find(id))
            .map_or_else(|| tr("Machine").to_string(), |m| m.name.clone());
        let mut choose: Option<String> = None;
        let mut settings = false;
        let mut send_to: Option<Dest> = None;
        let mut connect: Option<String> = None;
        // A row's Send: sending or sent there, ready, or why not.
        let send_state = |me: &Studio, to: &Dest, f: Option<&Found>| -> (SendState, String) {
            if s.ejecting {
                return (SendState::Off, tr("Ejecting…").into());
            }
            if s.sending.is_some() {
                return if s.sending_stick.is_none() && dest.as_ref() == Some(to) {
                    if s.stop.requested() {
                        (SendState::Stopping, tr("Stopping…").into())
                    } else {
                        let progress = me
                            .wlan
                            .queue
                            .as_ref()
                            .filter(|q| q.files.len() > 1)
                            .map(|q| q.progress.lock().unwrap().sending_label(q.files.len()));
                        (SendState::Sending(progress), tr("Stop").into())
                    }
                } else {
                    (SendState::Off, tr("Sending to another machine…").into())
                };
            }
            if let Some(why) = me.wlan_problem_shown(f) {
                return (SendState::Off, why);
            }
            if s.sent.as_ref().is_some_and(|x| x.result.is_ok() && x.to == *to)
                && me.wlan.queue.as_ref().is_none_or(|q| q.all_sent())
            {
                (SendState::Sent, tr("Sent. Click to send it again").into())
            } else {
                (SendState::Ready, tr("Send the design to this machine").into())
            }
        };
        dest_box(ui, |ui| {
            // (A line between one row and the next, the box's whole width.)
            let across = ui.max_rect().x_range();
            let mut rows = 0;
            let mut divide = |ui: &mut egui::Ui| {
                if rows > 0 {
                    let (r, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .hline(across, r.center().y, egui::Stroke::new(1.0, p.separator));
                }
                rows += 1;
            };
            ui.horizontal_top(|ui| {
            // Each machine a row, its own Send (or Connect) at its right.
            let rows_w = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(rows_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
            ui.set_width(rows_w);
            ui.spacing_mut().item_spacing.y = space::S;
            if none {
                // The machine by name, which is also the menu to change it
                // (as a print window names the printer and lists the
                // others); under it, that it wasn't found and, as links,
                // what to check (folded) and, on a Mac for the network, the
                // permission to look at. Refresh at the right looks again.
                divide(ui);
                let button = look_width(ui);
                again = slot(ui, across.max, button, s.searching.is_some(), |ui| {
                    let r = mark_tile(ui);
                    // (Grey, struck through: none there, and nothing wrong.
                    // Its outline traced in green while it's looked for.)
                    if known {
                        paint_no_machine(ui.painter(), r, p.secondary, ui.visuals().window_fill);
                    } else if s.searching.is_some() {
                        crate::sew::paint_machine_trace(
                            ui.painter(),
                            r,
                            p.separator,
                            crate::sew::GOOD,
                            ui.input(|i| i.time) as f32,
                        );
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(33));
                    } else {
                        crate::icons::paint(ui.painter(), r, Icon::Machine, p.secondary);
                    }
                    two_line_block(
                        ui,
                        |ui| {
                            let resp = name_menu(ui, &name, button)
                                .on_hover_text(tr("The machine to send to. Click to choose another"));
                            egui::Popup::menu(&resp)
                                // (Opening a brand doesn't close the list:
                                // choosing does.)
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                .show(|ui| {
                                    ui.set_width(NAME_MENU_W);
                                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        choose =
                                            self.machine_list(ui, "send", here.as_deref(), true);
                                        ui.separator();
                                        if ui
                                            .selectable_label(false, tr("Machine Settings…"))
                                            .on_hover_text(tr(
                                                "Your machines: add one, change one, or take one off",
                                            ))
                                            .clicked()
                                        {
                                            settings = true;
                                            ui.close();
                                        }
                                    });
                                });
                        },
                        |ui| {
                            // Keep the links together and leave space for Refresh.
                            // Longer translations and macOS permissions can wrap.
                            let size = Vec2::new(ui.available_width() - button - ROW_GAP, 15.0);
                            let layout = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true);
                            ui.allocate_ui_with_layout(size, layout, |ui| {
                                ui.spacing_mut().item_spacing.x = space::M;
                                // How far it's looked, or that it wasn't found,
                                // in the room of the longest it can say, so the
                                // links after it stay where they are.
                                // (A search that's over at once still went to
                                // every address, so that's said too. Until one
                                // counts them: a network has 254.)
                                let of = match s.searching {
                                    Some((_, of)) if of > 0 => of,
                                    _ if s.looked > 0 => s.looked,
                                    _ => 254,
                                };
                                let not_found = tr("Not found").to_string();
                                let none_of = tr!("0 of {n} found", n = of);
                                let text = |t: &str| RichText::new(t).size(11.5).color(p.secondary);
                                let wide = |ui: &egui::Ui, t: &str| {
                                    egui::WidgetText::from(text(t))
                                        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body)
                                        .size()
                                };
                                let mut room = wide(ui, &not_found);
                                if wifi {
                                    room = room.max(wide(ui, &none_of)).max(wide(ui, &tr!("{n} of {total}", n = of, total = of)));
                                }
                                let (at, _) = ui.allocate_exact_size(
                                    room.min(Vec2::new(ui.available_width(), f32::INFINITY)),
                                    egui::Sense::hover(),
                                );
                                // (A ui of its own, which doesn't move what's next.)
                                let mut cell = ui.new_child(
                                    egui::UiBuilder::new()
                                        .id_salt("looked")
                                        .max_rect(at)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                let mut say = |t: &str| cell.add(egui::Label::new(text(t)).truncate());
                                match s.searching {
                                    Some((k, of)) if wifi && of > 0 => {
                                        let whole = tr!("Looking on this network · {k} of {of} addresses", k = k, of = of);
                                        say(&tr!("{n} of {total}", n = k, total = of)).widget_info(|| {
                                            egui::WidgetInfo::labeled(egui::Role::Label, true, &whole)
                                        });
                                    }
                                    _ if known => {
                                        say(if wifi && s.looked > 0 { &none_of } else { &not_found })
                                            .on_hover_text(tr("Every address on this computer's network was asked whether it's a machine that takes designs. A network searched a moment ago answers at once."));
                                    }
                                    _ => {}
                                }
                                help_toggle = underlined_on(ui, tr("Instructions"), 0.0);
                                setup = self.use_connect_link(ui);
                                if missed
                                    && cfg!(target_os = "macos")
                                    && underlined_on(ui, tr("Local Network Permission"), 0.0)
                                {
                                    open_local_network();
                                    permission = true;
                                }
                            });
                        },
                    );
                });
            }
            if wifi {
                for f in &s.found {
                    let state = if s.missing.contains(&f.host) {
                        Row::Missing {
                            asking: s.looking_up.as_deref() == Some(&f.host),
                            unanswered: s.unanswered.as_deref() == Some(&f.host),
                        }
                    } else {
                        let (state, tip) = send_state(self, &Dest::Wifi(f.host.clone()), Some(f));
                        Row::Live(state, tip)
                    };
                    divide(ui);
                    match machine_row(ui, f, s.memory_of(&f.host), state, across.max) {
                        Click::Send => send_to = Some(Dest::Wifi(f.host.clone())),
                        Click::Stop => s.stop.request(),
                        Click::Connect => connect = Some(f.host.clone()),
                        Click::None => {}
                    }
                }
            }
            if usb {
                for d in &s.drives {
                    let (state, tip) = send_state(self, &Dest::Drive(d.path.clone()), None);
                    divide(ui);
                    match drive_row(ui, d, Row::Live(state, tip), across.max) {
                        Click::Send => send_to = Some(Dest::Drive(d.path.clone())),
                        Click::Stop => s.stop.request(),
                        _ => {}
                    }
                }
            }
                },
            );
          });
        });
        // Searching and connected rows have no Instructions link.
        if setup || (!none && self.use_connect_link(ui)) {
            self.start_connect_setup();
        }
        match &send_to {
            Some(Dest::Wifi(h)) => {
                self.wlan.chosen = Some(h.clone());
                self.wlan.drive = None;
            }
            Some(Dest::Drive(d)) => self.wlan.drive = Some(d.clone()),
            Some(Dest::Stick(_)) | None => {}
        }
        if let Some(h) = connect {
            self.wlan.look_up(h, &ctx);
        }
        if again {
            if wifi {
                self.wlan.search(&ctx);
            }
            if usb {
                self.wlan.list_drives(&ctx);
            }
        }
        if let Some(id) = choose {
            // Another machine: set up for it, and looked for as when the
            // window opens (the last may not have been on Wi-Fi).
            if let Some(q) = &mut self.wlan.queue {
                q.machine = Some(id);
            } else {
                self.choose_machine(Some(&id));
            }
            // (One sent to another way, the Skitch by Bluetooth: its own
            // window, in this one's place.)
            if !self.sends_by_window() && self.sends_direct() {
                self.wlan.open = false;
                if !self.machine.open {
                    self.toggle_machine_window();
                }
            }
            let snap = self.wlan.snapshot();
            if self.sends_wifi() && !snap.searched && snap.searching.is_none() {
                self.wlan.search(&ctx);
            }
            if self.usb_format().is_some() {
                self.wlan.list_drives(&ctx);
            }
        }
        if settings {
            self.open_settings(crate::settings::Section::Machines);
        }
        if help_toggle {
            self.wlan.page = Page::Help;
        }
        if permission {
            self.wlan.page = Page::Permission;
        }
        if let Some(dest) = send_to {
            if self.browse_send_open() {
                if let Err(e) = self.start_queue(&ctx, dest)
                    && let Some(q) = &mut self.wlan.queue
                {
                    q.error = Some(e);
                }
            } else if let Err(e) = self.wlan_send_design_in(true) {
                self.ws.status = e;
            }
        }
    }

    /// Open Settings › Machines at the machine's Connections: the one in
    /// use, sent to over Wi-Fi.
    pub(crate) fn open_connections(&mut self) {
        self.open_settings(crate::settings::Section::Machines);
        if let Some(id) = self.ed.doc.settings.machine.clone().or(self.ws.machines.current.clone()) {
            self.settings_ui.machine = Some(id);
        }
        self.settings_ui.to_connections = true;
    }

    /// A Wi-Fi machine's Connections, in Settings › Machines: adding one by
    /// its address, and those found or added, each with Remove. (Before
    /// any look at the network, those kept from other days.)
    pub(crate) fn settings_connections(&mut self, ui: &mut egui::Ui) {
        use crate::settings::{note, row};
        let mut snap = self.wlan.snapshot();
        if !snap.searched {
            for k in &self.wlan.saved {
                if !snap.found.iter().any(|f| f.host == k.host) {
                    snap.found.push(k.found());
                    snap.missing.push(k.host.clone());
                }
            }
        }
        let looked = snap.searched;
        let s = &snap;
        let p = pal_ui(ui);
        let ctx = ui.ctx().clone();
        let mut add = false;
        let mut remove: Option<String> = None;
        let mut show_removed = false;
        row(ui, tr("Address"), |ui, lid| {
            let button_w = 104.0;
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut self.wlan.address)
                        .hint_text(tr("e.g. 192.168.1.50"))
                        .desired_width(ui.available_width() - button_w - space::S),
                )
                .labelled_by(lid);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            add = ui
                .add_enabled(
                    !self.wlan.address.trim().is_empty() && s.looking_up.is_none(),
                    egui::Button::new(tr("Add Machine")).min_size(Vec2::new(button_w, 0.0)),
                )
                .clicked()
                || enter;
        });
        if let Some(h) = &s.looking_up {
            row(ui, "", |ui, _| {
                ui.spinner();
                caption(ui, tr!("Asking {host}…", host = h));
            });
        } else if let Some(e) = &s.lookup_problem {
            row(ui, "", |ui, _| crate::theme::callout(ui, p.error, Icon::Warning, e));
        } else {
            note(
                ui,
                tr("A machine not found by itself, added by the address it shows in its Settings, under Wireless LAN › Others."),
            );
        }
        row(ui, tr("Found"), |ui, _| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::XS;
                if s.found.is_empty() {
                    caption(ui, tr("None yet: one found or added is listed here."));
                }
                for (k, f) in s.found.iter().enumerate() {
                    if k > 0 {
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .hline(r.x_range(), r.center().y, egui::Stroke::new(1.0, p.separator));
                    }
                    let name = f.info.label();
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(&name).size(13.0));
                            caption(
                                ui,
                                if !looked && s.missing.contains(&f.host) {
                                    f.host.clone()
                                } else if s.missing.contains(&f.host) {
                                    tr!("{host} · not found", host = f.host)
                                } else {
                                    tr!("{host} · on this network", host = f.host)
                                },
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let b = ui
                                .button(tr("Remove"))
                                .on_hover_text(tr("Take it off the list, whether or not it's found"));
                            b.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    tr!("Remove {name}", name = name),
                                )
                            });
                            if b.clicked() {
                                remove = Some(f.host.clone());
                            }
                        });
                    });
                }
                if !self.wlan.hidden.is_empty() {
                    let n = self.wlan.hidden.len();
                    show_removed = underlined_on(
                        ui,
                        &trn!("Show the machine removed", "Show the {n} machines removed", n = n),
                        0.0,
                    );
                }
            });
        });
        if add {
            let a = std::mem::take(&mut self.wlan.address);
            let host = wlan::clean_host(&a).to_string();
            if self.wlan.hidden.contains(&host) {
                self.wlan.hidden.retain(|h| *h != host);
                self.wlan.store_machines();
            }
            self.wlan.look_up(a, &ctx);
        }
        if let Some(h) = remove {
            self.wlan.remove(&h);
        }
        if show_removed {
            self.wlan.hidden.clear();
            self.wlan.store_machines();
            self.wlan.search(&ctx);
        }
    }

    /// Show the receipt once the whole transfer has finished. During
    /// a send the design rows and the machine button show progress.
    fn wlan_send(&mut self, ui: &mut egui::Ui, s: &Snap) {
        let p = pal_ui(ui);
        let ctx = ui.ctx().clone();
        let mut eject = None;
        if let Some(sent) = &s.sent {
            match &sent.result {
                Ok(stored) => {
                    let file = stored.as_ref().unwrap_or(&sent.name);
                    let mut detail = file.clone();
                    let mut complete = true;
                    if let Some(q) = &self.wlan.queue {
                        let progress = q.progress.lock().unwrap();
                        let count = progress.done.iter().filter(|r| r.is_ok()).count();
                        complete = count == q.files.len();
                        if q.files.len() > 1 {
                            detail = format!("{count}/{}", q.files.len());
                        }
                    }
                    let drive = match &sent.to {
                        Dest::Drive(d) => Some(d.clone()),
                        Dest::Wifi(_) => None,
                        Dest::Stick(_) => return,
                    };
                    if complete && drive.is_none() && self.wlan.queue.is_some()
                        && !self.prefs.fold_open(FOLD_INSTRUCTIONS, false)
                    {
                        let left = Duration::from_secs(5).saturating_sub(sent.finished.elapsed());
                        if left.is_zero() {
                            return;
                        }
                        ctx.request_repaint_after(left);
                    }
                    let tint = if complete { crate::sew::GOOD } else { p.warning };
                    card(ui, Some(tint), |ui| {
                        // One line: what happened and the file, with how
                        // to sew it at the right, for whoever needs telling.
                        let (title, toggle) = status_line(
                            ui,
                            if tint == p.warning {
                                Icon::Warning
                            } else {
                                Icon::Check
                            },
                            tint,
                            &tr!("Sent to {machine}", machine = sent.label),
                            Some(&detail),
                        );
                        title.on_hover_text(if self.wlan.queue.as_ref().is_some_and(|q| q.files.len() > 1) {
                            detail
                        } else if drive.is_some() {
                            tr!("On the machine (by its USB cable) as {file}", file = file)
                        } else {
                            tr!(
                                "In its Wi-Fi pocket as {file}, sent as {sent}",
                                file = file,
                                sent = sent.name
                            )
                        });
                        if toggle {
                            let open = self.prefs.fold_open(FOLD_INSTRUCTIONS, false);
                            self.prefs.set_fold(FOLD_INSTRUCTIONS, !open);
                        }
                        if self.prefs.fold_open(FOLD_INSTRUCTIONS, false) {
                            if drive.is_some() {
                                numbered(
                                    ui,
                                    &[
                                        tr("On the machine, open the designs from the computer and pick it."),
                                        tr("Thread the first color, hoop, and sew."),
                                        tr("Eject before unplugging the cable."),
                                    ],
                                );
                                caption(
                                    ui,
                                    tr("Designs from the computer are gone when the machine turns off: save it to the machine's memory to keep it."),
                                );
                            } else {
                                numbered(
                                    ui,
                                    &[
                                        tr("On the machine: pocket key › Wi-Fi pocket › the design › Set."),
                                        tr("Thread the first color, hoop, and sew."),
                                    ],
                                );
                                caption(
                                    ui,
                                    tr("The Wi-Fi pocket empties when the machine sleeps or turns off: save the design to its memory to keep it."),
                                );
                            }
                        }
                        // A drive: eject it here, so it's safe to pull out.
                        if let Some(d) = drive {
                            ui.horizontal(|ui| {
                                ui.add_space(14.0 + space::XS + 2.0);
                                match &s.ejected {
                                    Some(Ok(())) => {
                                        caption(ui, tr("Ejected: you can unplug the cable."));
                                    }
                                    _ if s.ejecting => {
                                        ui.spinner();
                                        caption(ui, tr("Ejecting…"));
                                    }
                                    other => {
                                        if ui.button(tr("Eject")).clicked() {
                                            eject = Some(d.clone());
                                        }
                                        if let Some(Err(e)) = other {
                                            caption(ui, tr!("Couldn't eject it: {error}", error = e));
                                        }
                                    }
                                }
                            });
                        }
                    });
                }
                Err(e) if s.stop.requested() && e == tr("Stopped") => {
                    caption(ui, tr("Stopped"));
                }
                Err(e) if matches!(sent.to, Dest::Stick(_)) => {
                    crate::theme::callout(ui, p.error, Icon::Warning, e);
                }
                Err(e) => {
                    crate::theme::callout(ui, p.error, Icon::Warning, &tr!("Didn't send: {error}", error = e));
                }
            }
        }
        if let Some(d) = eject {
            self.wlan.eject(d, &ctx);
        }
    }

    /// Under the machine: why the design can't go, or that there's a
    /// machine to pick.
    fn wlan_notes(&mut self, ui: &mut egui::Ui, s: &Snap) {
        let p = pal_ui(ui);
        let dest = self.wlan_dest(s);
        let found = match &dest {
            Some(Dest::Wifi(h)) => s.machine(h).cloned(),
            _ => None,
        };
        let problem = self.wlan_problem_shown(found.as_ref());
        if let Some(why) = &problem {
            crate::theme::callout(ui, p.error, Icon::Warning, why);
        }
    }
}

/// A card's one-line heading: a state icon, the title and (smaller) a
/// detail on one baseline, and Instructions at the right. Returns the
/// title's response and whether Instructions was clicked.
fn status_line(
    ui: &mut egui::Ui,
    icon: Icon,
    tint: Color32,
    title: &str,
    detail: Option<&str>,
) -> (egui::Response, bool) {
    let p = pal_ui(ui);
    let mut toggle = false;
    let title = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS + 2.0;
            let (c, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
            crate::icons::paint(ui.painter(), c, icon, tint);
            // The title and the detail in one piece of text, so they
            // share a baseline.
            let strong = ui.visuals().strong_text_color();
            let mut job = egui::text::LayoutJob::default();
            job.append(title, 0.0, text_format(14.0, strong));
            if let Some(d) = detail {
                job.append(d, space::S, text_format(11.0, p.secondary));
            }
            let r = ui.label(job);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                toggle = underlined_on(ui, tr("Instructions"), 14.0)
            });
            r
        })
        .inner;
    (title, toggle)
}

/// Text in `size`, `color`, on the baseline of the line it's in.
fn text_format(size: f32, color: Color32) -> egui::TextFormat {
    egui::TextFormat {
        font_id: egui::FontId::proportional(size),
        color,
        valign: egui::Align::BOTTOM,
        ..Default::default()
    }
}

/// The Mac's Local Network switches. (Privacy & Security: macOS has no
/// address for that page itself, tried on macOS 26; one that takes this
/// one lands on it.)
fn open_local_network() {
    let _ = std::process::Command::new(crate::teach::rehearse::program("open"))
        .arg("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_LocalNetwork")
        .spawn();
}

/// Small underlined text that opens or closes a section (true when
/// clicked), on a line as tall as text of `line` points (when it's
/// beside bigger text), so the two sit on one baseline.
fn underlined_on(ui: &mut egui::Ui, text: &str, line: f32) -> bool {
    let p = pal_ui(ui);
    let mut job = egui::text::LayoutJob::default();
    if line > 0.0 {
        // (An unseen space in the bigger size makes the line that tall.)
        job.append(" ", 0.0, text_format(line, Color32::TRANSPARENT));
    }
    let mut f = text_format(11.5, p.secondary);
    f.underline = egui::Stroke::new(1.0, p.secondary);
    job.append(text, 0.0, f);
    // (Shortened, whole on hover, when a language's words don't fit.)
    let r = ui.add(egui::Label::new(job).sense(egui::Sense::click()).truncate());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The sections that fold, kept open or folded as every fold is (see
/// `Prefs::fold_open`).
const FOLD_INSTRUCTIONS: &str = "wlan-instructions";

/// How many times its shown size (each way) the design's picture is drawn
/// at before it's averaged down.
const THUMB_OVER: u32 = 6;

/// An RGBA picture (premultiplied) `w` by `h`, made `k` times smaller each
/// way: each pixel the average of the `k` by `k` it stands for.
fn averaged(w: usize, h: usize, rgba: &[u8], k: usize) -> egui::ColorImage {
    let (ow, oh) = ((w / k).max(1), (h / k).max(1));
    let mut out = Vec::with_capacity(ow * oh * 4);
    for oy in 0..oh {
        for ox in 0..ow {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for y in oy * k..((oy + 1) * k).min(h) {
                for x in ox * k..((ox + 1) * k).min(w) {
                    let i = (y * w + x) * 4;
                    for c in 0..4 {
                        sum[c] += rgba[i + c] as u32;
                    }
                    n += 1;
                }
            }
            out.extend(sum.map(|v| (v / n.max(1)) as u8));
        }
    }
    egui::ColorImage::from_rgba_premultiplied([ow, oh], &out)
}

/// How long going from one page to another takes, seconds.
const SLIDE_SECS: f64 = 0.24;

/// The space round a page of help.
const PAGE_PAD: f32 = 20.0;

/// Back, at a page's top left: an arrow and the word, as a phone has it.
fn back_button(ui: &mut egui::Ui) -> egui::Response {
    let p = pal_ui(ui);
    let galley = ui.painter().layout_no_wrap(
        tr("Back").into(),
        egui::FontId::proportional(13.0),
        p.accent,
    );
    let (arrow, gap, side) = (11.0, 2.0, 6.0);
    let (r, resp) = ui.allocate_exact_size(
        Vec2::new(side + arrow + gap + galley.size().x + side + 2.0, 22.0),
        egui::Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Back")));
    if resp.hovered() {
        ui.painter().rect_filled(r, 6.0, p.hover);
    }
    let a = egui::Rect::from_center_size(
        Pos2::new(r.left() + side + arrow / 2.0, r.center().y),
        Vec2::splat(arrow),
    );
    crate::icons::paint(ui.painter(), a, Icon::ChevronLeft, p.accent);
    ui.painter().galley(
        Pos2::new(a.right() + gap, r.center().y - galley.size().y / 2.0),
        galley,
        p.accent,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// ZigZag's own icon, as a texture: the app's, small (made from
/// `packaging/macos/AppIcon.png` by `make-icons.sh`), light or dark as the
/// app is.
fn app_icon(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let dark = ctx.theme() == egui::Theme::Dark;
    let id = egui::Id::unique(("zigzag-app-icon", dark));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let png: &[u8] = if dark {
        include_bytes!("AppIcon-dark-128.png")
    } else {
        include_bytes!("AppIcon-128.png")
    };
    let t = resvg::tiny_skia::Pixmap::decode_png(png).ok().map(|pm| {
        ctx.load_texture(
            "zigzag-app-icon",
            egui::ColorImage::from_rgba_premultiplied(
                [pm.width() as usize, pm.height() as usize],
                pm.data(),
            ),
            egui::TextureOptions::LINEAR,
        )
    });
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// A page of System Settings in little, the box's width: its name, then
/// one row, which `row` draws (in the rectangle it's given).
fn settings_card(
    ui: &mut egui::Ui,
    page: &str,
    said: &str,
    row: impl FnOnce(&egui::Painter, egui::Rect),
) {
    let p = pal_ui(ui);
    const HEAD: f32 = 28.0;
    const ROW: f32 = 46.0;
    let (r, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEAD + ROW),
        egui::Sense::hover(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, said));
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 8.0, ui.visuals().window_fill);
    painter.text(
        Pos2::new(r.left() + CARD_PAD, r.top() + HEAD / 2.0),
        egui::Align2::LEFT_CENTER,
        page,
        egui::FontId::proportional(10.5),
        p.secondary,
    );
    painter.hline(
        r.x_range(),
        r.top() + HEAD,
        egui::Stroke::new(1.0, p.separator),
    );
    row(
        &painter,
        egui::Rect::from_min_max(Pos2::new(r.left(), r.top() + HEAD), r.max),
    );
    painter.rect_stroke(
        r,
        8.0,
        egui::Stroke::new(1.0, p.separator),
        egui::StrokeKind::Inside,
    );
}

/// The space inside a settings card's edge.
const CARD_PAD: f32 = 14.0;

/// Where the Local Network switch is, as System Settings shows it, in two
/// steps: the Local Network row on the Privacy & Security page (pressed,
/// again and again), then ZigZag's row there with its switch being turned
/// on. (Pictures to follow, not the real switch.)
fn permission_mock(ui: &mut egui::Ui) {
    let p = pal_ui(ui);
    let t = ui.input(|i| i.time) as f32;
    // One round: the row pressed, then the switch slid on and left on.
    let phase = t % 4.4;
    let ease = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let pressed = ease((phase - 0.4) / 0.2) * (1.0 - ease((phase - 1.1) / 0.3));
    let on = ease((phase - 1.7) / 0.22) * (1.0 - ease((phase - 4.1) / 0.22));
    let strong = ui.visuals().strong_text_color();
    let zigzag_icon = app_icon(ui.ctx());
    let step = |ui: &mut egui::Ui, k: usize, text: &str| {
        crate::sew::step_line(ui, k, text, 13.0);
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S + 2.0;
        step(ui, 1, tr("System Settings opens at Privacy & Security. Open Local Network there."));
        settings_card(
            ui,
            tr("Privacy & Security"),
            tr("Privacy & Security: open Local Network"),
            |painter, row| {
                painter.rect_filled(
                    row.shrink2(Vec2::new(4.0, 4.0)),
                    6.0,
                    p.accent.gamma_multiply(0.28 * pressed),
                );
                let cy = row.center().y;
                // (Its icon there: a blue square with a network's rings.)
                let icon = egui::Rect::from_center_size(
                    Pos2::new(row.left() + CARD_PAD + 13.0, cy),
                    Vec2::splat(22.0),
                );
                painter.rect_filled(icon, 5.5, Color32::from_rgb(10, 132, 255));
                for rad in [3.0, 6.5] {
                    painter.circle_stroke(
                        icon.center(),
                        rad,
                        egui::Stroke::new(1.3, Color32::WHITE),
                    );
                }
                painter.text(
                    Pos2::new(icon.right() + space::S, cy),
                    egui::Align2::LEFT_CENTER,
                    tr("Local Network"),
                    egui::FontId::proportional(13.0),
                    strong,
                );
                let arrow = egui::Rect::from_center_size(
                    Pos2::new(row.right() - CARD_PAD - 5.0, cy),
                    Vec2::splat(10.0),
                );
                crate::icons::paint(painter, arrow, Icon::ChevronRight, p.secondary);
            },
        );
        ui.add_space(space::M + space::S);
        step(ui, 2, tr("Turn ZigZag on. Then come back here and Refresh."));
        settings_card(
            ui,
            tr("Privacy & Security  ›  Local Network"),
            tr("Local Network: ZigZag's switch turned on"),
            |painter, row| {
                let cy = row.center().y;
                // ZigZag's own icon, as System Settings shows it.
                let icon = egui::Rect::from_center_size(
                    Pos2::new(row.left() + CARD_PAD + 13.0, cy),
                    Vec2::splat(26.0),
                );
                match &zigzag_icon {
                    Some(t) => painter.image(
                        t.id(),
                        icon,
                        egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    ),
                    None => painter.rect_filled(icon.shrink(2.0), 5.5, p.accent),
                };
                painter.text(
                    Pos2::new(icon.right() + space::S, cy),
                    egui::Align2::LEFT_CENTER,
                    "ZigZag",
                    egui::FontId::proportional(13.0),
                    strong,
                );
                let track = egui::Rect::from_center_size(
                    Pos2::new(row.right() - CARD_PAD - 17.0, cy),
                    Vec2::new(34.0, 20.0),
                );
                let mix = |a: Color32, b: Color32| {
                    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * on).round() as u8;
                    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
                };
                let off = if p.dark {
                    Color32::from_rgb(86, 86, 90)
                } else {
                    Color32::from_rgb(200, 200, 204)
                };
                painter.rect_filled(track, 10.0, mix(off, Color32::from_rgb(52, 199, 89)));
                painter.circle_filled(
                    Pos2::new(track.left() + 10.0 + 14.0 * on, cy),
                    8.0,
                    Color32::WHITE,
                );
            },
        );
    });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}

/// How often drives are looked for while the window's open.
const DRIVES_EVERY: Duration = Duration::from_secs(5);

/// How often they're looked for where finding out what's mounted means
/// asking about every drive (Windows, by PowerShell).
const DRIVES_EVERY_ASKING: Duration = Duration::from_secs(20);

/// How often the network is searched again while no machine answers,
/// and for how long after the window opens: a machine just switched on
/// can take minutes to join the network (a BP1530L takes several).
const LOOK_AGAIN_EVERY: Duration = Duration::from_secs(20);
const KEEP_LOOKING: Duration = Duration::from_secs(10 * 60);

pub(crate) fn still_looking(since: Instant) -> bool {
    since.elapsed() <= KEEP_LOOKING
}

/// Both send windows allow time for a newly powered machine to join Wi-Fi.
/// Each caller retains its own protocol, cancellation and device selection.
pub(crate) fn retry_due(ctx: &egui::Context, since: Instant, last: Instant) -> bool {
    if !still_looking(since) {
        return false;
    }
    match LOOK_AGAIN_EVERY.checked_sub(last.elapsed()) {
        None => true,
        Some(left) => {
            ctx.request_repaint_after(left);
            false
        }
    }
}

/// How long a machine asked by its address alongside a search has to
/// answer (as long as the search gives one it finds).
const ASK_WITHIN: Duration = Duration::from_secs(6);

/// The design's picture, points square.
const PREVIEW: f32 = 40.0;

/// The window's content width.
const WIDTH: f32 = 420.0;

/// A row in the machine list: the icon, then what's beside it. Hovered,
/// a soft highlight behind it reaching to the box's padding.
fn slot_framed(
    ui: &mut egui::Ui,
    hovered: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::InnerResponse<()> {
    let p = pal_ui(ui);
    // (Painted under the row once its size is known.)
    let behind = ui.painter().add(egui::Shape::Noop);
    let inner = ui.horizontal_top(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        add(ui);
    });
    if hovered {
        ui.painter().set(
            behind,
            egui::Shape::rect_filled(
                inner.response.rect.expand2(Vec2::new(6.0, 4.0)),
                6.0,
                p.pressed,
            ),
        );
    }
    inner
}

/// The send button: as tall as the corner icons, wide enough for its
/// icon and word.
const SEND_SIZE: f32 = CORNER_ICON;
const SEND_W: f32 = 76.0;

/// Where the send button is.
#[derive(Clone, PartialEq)]
enum SendState {
    /// Nowhere to send yet, or the design can't go.
    Off,
    Ready,
    Retry,
    Check,
    /// Show progress without offering Stop: a single Connect upload, or
    /// a search.
    Working(&'static str),
    /// A stoppable transfer, optionally with progress text.
    Sending(Option<String>),
    Stopping,
    /// A native destination can send again from the green check.
    Sent,
    /// Connect holds its acknowledgement briefly before enabling Send.
    Confirmed,
}

/// A stick's button is as wide as what it says now, and eases to its
/// next width (growing leftward: its right edge stays put) rather than
/// keeping room for its longest label around a short one.
fn stick_button_width(ui: &egui::Ui, stick: &str, state: Option<&SendState>) -> f32 {
    let target = state.map_or(SEND_W, |state| send_width(ui, state));
    ui.ctx().animate_value_with_time(ui.scope_id().with(("stick-send-width", stick)), target, 0.15)
}

impl Studio {

    fn stick_progress(&self, s: &Snap) -> SendState {
        if s.stop.requested() {
            return SendState::Stopping;
        }
        let label = if s.checking_receipt { tr("Checking…") } else { tr("Sending…") };
        let Some(queue) = &self.wlan.queue else {
            return SendState::Working(label);
        };
        let progress = if !s.checking_receipt && queue.files.len() > 1 {
            queue.progress.lock().unwrap().sending_label(queue.files.len())
        } else {
            label.to_owned()
        };
        SendState::Sending(Some(progress))
    }
}

const SEND_FONT: f32 = 12.5;
const SEND_ICON: f32 = 13.0;
const SEND_GAP: f32 = space::XS + 1.0;

/// Measure the whole label before handling hover so Stop has the same
/// target as Sending. Keep room on the left for the machine's details.
fn send_width(ui: &egui::Ui, state: &SendState) -> f32 {
    let label = match state {
        SendState::Working(label) => *label,
        SendState::Sending(Some(label)) => label.as_str(),
        SendState::Retry => tr("Try Again"),
        SendState::Check => tr("Check Again"),
        _ => return SEND_W,
    };
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(SEND_FONT),
        Color32::WHITE,
    );
    (text.size().x + SEND_ICON + SEND_GAP + 22.)
        .ceil()
        .clamp(if matches!(state, SendState::Sending(_)) { 114. } else { SEND_W }, 180.)
}

/// Position at a fraction of the pill's perimeter.
/// Each half starts on the straight and ends with a semicircle.
fn chase_point(rect: egui::Rect, phase: f32) -> Pos2 {
    let radius = rect.height() * 0.5;
    let straight = (rect.width() - rect.height()).max(0.);
    let side = if phase < 0.5 { 1. } else { -1. };
    let along = (phase * 2.).fract() * (straight + std::f32::consts::PI * radius);
    let normal = Vec2::angled((along - straight).max(0.) / radius - std::f32::consts::FRAC_PI_2);
    let offset = Vec2::new(along.min(straight) - straight * 0.5, 0.) + normal * radius;
    rect.center() + offset * side
}

/// One solid segment travels at constant speed around the neutral track.
fn chase_border(ui: &egui::Ui, rect: egui::Rect) {
    const WIDTH: f32 = 2.0;
    const LAP: f64 = 1.6;
    const SPAN: f32 = 0.28;
    let p = pal_ui(ui);
    let green = if p.dark { Color32::from_rgb(65, 220, 135) } else { crate::sew::GOOD };
    let gray = if p.dark { Color32::from_rgb(34, 34, 37) } else { p.control_border };
    let track = rect.shrink(WIDTH / 2.);
    ui.painter().rect_stroke(
        rect, rect.height() / 2., egui::Stroke::new(WIDTH, gray), egui::StrokeKind::Inside,
    );
    let head = if ui.style().animation_time > 0. {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
        (ui.input(|i| i.time) / LAP).fract() as f32
    } else {
        SPAN
    };
    let points = (0..=48)
        .map(|i| chase_point(track, (head + 1. - SPAN * (1. - i as f32 / 48.)).fract()))
        .collect();
    ui.painter().add(egui::Shape::line(points, egui::Stroke::new(WIDTH, green)));
}

/// The button's child UI already occupies its exact place in the row.
fn send_button(ui: &mut egui::Ui, state: &SendState) -> egui::Response {
    let p = pal_ui(ui);
    let live = !matches!(state, SendState::Off | SendState::Stopping | SendState::Confirmed | SendState::Working(_));
    let sense = if live {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), SEND_SIZE), sense);
    let stop = matches!(state, SendState::Sending(_)) && resp.hovered();
    let label = match state {
        SendState::Retry => tr("Try Again").to_owned(),
        SendState::Check => tr("Check Again").to_owned(),
        SendState::Sent => tr("Send Again").to_owned(),
        SendState::Confirmed => tr("Sent").to_owned(),
        SendState::Working(label) => (*label).to_owned(),
        SendState::Sending(Some(progress)) => format!("{progress} · {}", tr("Stop")),
        SendState::Sending(None) => tr("Stop").to_owned(),
        SendState::Stopping => tr("Stopping…").to_owned(),
        _ => tr("Send Design").to_owned(),
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, live, &label));
    let moving = matches!(state, SendState::Sending(_) | SendState::Working(_));
    let base = match state {
        SendState::Sending(_) | SendState::Working(_) if p.dark => Color32::from_rgb(43, 43, 46),
        SendState::Sending(_) | SendState::Working(_) => p.control,
        SendState::Sent | SendState::Confirmed => crate::sew::GOOD,
        // (Grey, not a dim accent: there's nowhere to send, or the design
        // can't go.)
        SendState::Off | SendState::Stopping => p.pressed,
        _ => p.accent,
    };
    let fill = if resp.hovered() && live {
        base.gamma_multiply(0.85)
    } else {
        base
    };
    ui.painter().rect_filled(r, SEND_SIZE / 2.0, fill);
    let ink = if moving {
        chase_border(ui, r);
        p.text
    } else if matches!(state, SendState::Off | SendState::Stopping) {
        p.secondary.gamma_multiply(0.7)
    } else if matches!(state, SendState::Sent | SendState::Confirmed) {
        Color32::WHITE
    } else {
        p.on_accent()
    };
    let word = match state {
        SendState::Retry => tr("Try Again"),
        SendState::Check => tr("Check Again"),
        SendState::Sent | SendState::Confirmed => tr("Sent"),
        SendState::Working(label) => *label,
        SendState::Sending(_) if stop => tr("Stop"),
        SendState::Sending(Some(progress)) => progress.as_str(),
        SendState::Sending(None) => tr("Sending"),
        SendState::Stopping => tr("Stopping…"),
        _ => tr("Send"),
    };
    let (icon, gap) = if matches!(state, SendState::Stopping) || (moving && !stop) {
        (0., 0.)
    } else {
        (SEND_ICON, SEND_GAP)
    };
    let room = r.width() - icon - gap - 12.;
    let layout = |text: &str| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.into(), egui::FontId::proportional(SEND_FONT), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        ui.painter().layout_job(job)
    };
    let mut galley = layout(word);
    // Keep the fraction visible even with a long translation. The
    // accessible name always includes the complete text and Stop.
    if galley.elided
        && !stop
        && let SendState::Sending(Some(progress)) = state
        && let Some((_, fraction)) = progress.rsplit_once(' ')
    {
        galley = layout(fraction);
    }
    let w = icon + gap + galley.size().x;
    let left = r.center().x - w / 2.0;
    let icon_r = egui::Rect::from_center_size(Pos2::new(left + icon / 2.0, r.center().y), Vec2::splat(icon));
    match state {
        SendState::Stopping => {}
        SendState::Sending(_) if stop => crate::icons::paint(ui.painter(), icon_r, Icon::Stop, ink),
        SendState::Sending(_) | SendState::Working(_) => {}
        SendState::Retry | SendState::Check => crate::icons::paint(ui.painter(), icon_r, Icon::Refresh, ink),
        SendState::Sent | SendState::Confirmed => crate::icons::paint(ui.painter(), icon_r, Icon::Check, Color32::WHITE),
        _ => crate::icons::paint(ui.painter(), icon_r, Icon::PaperPlane, ink),
    }
    ui.painter().galley(
        Pos2::new(left + icon + gap, r.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    resp.on_hover_cursor(if live {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
}

/// A swatch's size, and the "+5" after the last one's.
const DOT: f32 = 12.0;
const MORE_W: f32 = 24.0;

/// How many of `count` swatches to show in `width`: all of them if they
/// fit, else as many as leave room for the "+5" that says how many more
/// (never all but one: the count takes the place of two or more).
fn swatches_that_fit(width: f32, count: usize) -> usize {
    let step = DOT + space::XS;
    let fit = |w: f32| ((w + space::XS) / step).floor().max(0.0) as usize;
    if fit(width) >= count {
        return count;
    }
    fit(width - MORE_W - space::XS).min(count.saturating_sub(2))
}

/// "+5": how many more colors there are than swatches shown.
fn more_dot(ui: &mut egui::Ui, more: usize) -> egui::Response {
    let p = pal_ui(ui);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(MORE_W, DOT + 2.0), egui::Sense::hover());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{more} more colors"))
    });
    ui.painter().rect_filled(r, r.height() / 2.0, p.pressed);
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        format!("+{more}"),
        egui::FontId::proportional(9.5),
        p.secondary,
    );
    resp
}

/// A thread's color as a round swatch, ringed on hover.
fn thread_dot(ui: &mut egui::Ui, c: [u8; 3]) -> egui::Response {
    let p = pal_ui(ui);
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(DOT), egui::Sense::hover());
    let painter = ui.painter();
    painter.circle_filled(r.center(), 5.0, Color32::from_rgb(c[0], c[1], c[2]));
    painter.circle_stroke(
        r.center(),
        5.0,
        egui::Stroke::new(1.0, Color32::from_black_alpha(45)),
    );
    if resp.hovered() {
        painter.circle_stroke(r.center(), 6.5, egui::Stroke::new(1.5, p.accent));
    }
    resp
}

/// Where the machines are listed, with their controls (on the window's
/// grey band: see `wlan_window`; the rows' icons say each one's state).
fn dest_box(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = space::S;
        add(ui);
    });
}

/// The size of the corner icons (Refresh, Advanced Options).
const CORNER_ICON: f32 = 26.0;

/// The space between the window's sections.
const BOX_PAD: f32 = space::S + 4.0;

/// What the row's button says while the network's searched.
fn looking() -> &'static str {
    trc("machine", "Looking…")
}

/// How wide the row's button is: as wide as a machine's Send, or what the
/// longer of its two words takes, so it's the same for both.
fn look_width(ui: &egui::Ui) -> f32 {
    let wide = |text: &str, font: egui::FontId| {
        ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
    };
    let refresh = wide(tr("Refresh"), egui::TextStyle::Button.resolve(ui.style()))
        + 2.0 * ui.spacing().button_padding.x;
    let looking = wide(looking(), egui::FontId::proportional(SEND_FONT)) + 16.0;
    refresh.max(looking).ceil().clamp(SEND_W, 140.0)
}

/// The row in the machine list that isn't a machine (none found, or not
/// yet): at its right, where a machine's Send is, Refresh (true when
/// clicked), or that it's looking, as Send says it's sending. It's level
/// with the icon however many lines the row has, so it stays there as
/// they come and go.
fn slot(
    ui: &mut egui::Ui,
    right: f32,
    width: f32,
    searching: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> bool {
    let rect = slot_framed(ui, false, add).response.rect;
    let at = egui::Rect::from_center_size(
        Pos2::new(right - width / 2.0, rect.top() + MARK / 2.0),
        Vec2::new(width, SEND_SIZE),
    );
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("no-row-button")
            .max_rect(at)
            .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    if searching {
        send_button(&mut ui, &SendState::Working(looking()));
        return false;
    }
    ui.add(egui::Button::new(tr("Refresh")).truncate())
        .on_hover_text(tr("Look again for a machine"))
        .clicked()
}

/// The machine icon's size at a row's left, and the gap after it.
/// (The same column as the design's picture, and the same gap after
/// it, so the design's text and the machine's line up.)
const MARK: f32 = PREVIEW;
const ROW_GAP: f32 = space::M;
/// The machine icon drawn in that column.
const MARK_ICON: f32 = 20.0;

/// The two lines beside a picture or icon: the first, then the second,
/// each a fixed height and centred on the square beside them. The design,
/// a machine, Connecting and No machine found all use it, so their lines
/// sit alike whatever is on them (text, a link, swatches).
fn two_line_block(
    ui: &mut egui::Ui,
    first: impl FnOnce(&mut egui::Ui),
    second: impl FnOnce(&mut egui::Ui),
) {
    const LINE1: f32 = 18.0;
    const LINE2: f32 = 15.0;
    const GAP: f32 = 2.0;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        // (Level with the icon, should the second wrap onto more lines.)
        ui.add_space((MARK - (LINE1 + GAP + LINE2)) / 2.0);
        let w = ui.available_width();
        for (h, add) in [
            (LINE1, Box::new(first) as Box<dyn FnOnce(&mut egui::Ui)>),
            (LINE2, Box::new(second)),
        ] {
            ui.allocate_ui_with_layout(
                Vec2::new(w, h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_height(h);
                    add(ui);
                },
            );
        }
    });
}

/// How wide the machine's menu is (as the Document panel's Machine menu:
/// a brand opened doesn't widen it).
const NAME_MENU_W: f32 = 280.0;

/// The machine's name on the No machine found row, with an arrow after
/// it: a menu's button, in the row's own type (a framed one would stand
/// taller than the line). Shortened to leave the row's Refresh clear.
fn name_menu(ui: &mut egui::Ui, name: &str, button: f32) -> egui::Response {
    const ARROW: f32 = 10.0;
    const GAP: f32 = 4.0;
    let p = pal_ui(ui);
    let room = (ui.available_width() - button - ROW_GAP - GAP - ARROW).max(40.0);
    let galley = egui::WidgetText::from(RichText::new(name).size(13.0).strong()).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        room,
        egui::TextStyle::Body,
    );
    let size = Vec2::new(galley.size().x + GAP + ARROW, ui.available_height());
    let (r, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    // (Cut short to leave room for what's beside it: here in full.)
    if galley.elided {
        resp = resp.on_hover_text(name);
    }
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(r.expand2(Vec2::new(4.0, 1.0)), 4.0, p.pressed);
    } else if resp.hovered() {
        ui.painter().rect_filled(r.expand2(Vec2::new(4.0, 1.0)), 4.0, p.hover);
    }
    let strong = ui.visuals().strong_text_color();
    ui.painter().galley(
        Pos2::new(r.left(), r.center().y - galley.size().y / 2.0),
        galley,
        strong,
    );
    crate::icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            Pos2::new(r.right() - ARROW / 2.0, r.center().y + 0.5),
            Vec2::splat(ARROW),
        ),
        Icon::ChevronDown,
        p.secondary,
    );
    resp
}

/// The machine's tile, as the design's picture's: a square of the
/// window's color (on the grey panel) with the same rounded corners and
/// border. Returns where its icon goes,
/// in the middle.
fn mark_tile(ui: &mut egui::Ui) -> egui::Rect {
    let p = pal_ui(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::splat(MARK), egui::Sense::hover());
    ui.painter().rect_filled(r, 6.0, ui.visuals().window_fill);
    ui.painter().rect_stroke(
        r,
        6.0,
        egui::Stroke::new(1.0, p.separator),
        egui::StrokeKind::Inside,
    );
    egui::Rect::from_center_size(r.center(), Vec2::splat(MARK_ICON))
}

/// The machine struck through, for none found: in the window's row and
/// the status bar alike. The stroke is cut clear of the machine by a
/// wider one in `behind`, what it's drawn on.
fn paint_no_machine(painter: &egui::Painter, r: egui::Rect, ink: Color32, behind: Color32) {
    crate::icons::paint(painter, r, Icon::Machine, ink);
    let slash = [
        r.left_top() + Vec2::new(1.0, 1.0),
        r.right_bottom() - Vec2::new(1.0, 1.0),
    ];
    // (The same weight as the icon's own lines, at whatever size.)
    let w = crate::icons::line_width(r.width(), painter.pixels_per_point());
    painter.line_segment(slash, egui::Stroke::new(3.0 * w, behind));
    painter.line_segment(slash, egui::Stroke::new(w, ink));
}

/// One machine found: a row to pick (highlighted when picked, as a list's
/// selection is), with its name and what it sews and has room for. True
/// when clicked.
fn machine_row(
    ui: &mut egui::Ui,
    f: &Found,
    memory: Option<&Result<Memory, String>>,
    state: Row,
    right: f32,
) -> Click {
    if let Row::Missing { asking, unanswered, .. } = &state {
        let details = if *asking {
            tr("Connecting…")
        } else if *unanswered {
            tr("Didn't answer. Is it on and awake?")
        } else {
            tr("Not found on this network")
        };
        return dest_row(
            ui,
            &f.host,
            Icon::Machine,
            &f.info.label(),
            details,
            &f.host,
            state,
            right,
        );
    }
    let mut details = Vec::new();
    if let Some((w, h)) = f.info.field_mm {
        details.push(tr!(
            "sews {size}",
            size = crate::units::fmt_size(w * 10.0, h * 10.0)
        ));
    }
    match memory {
        Some(Ok(m)) if m.total > 0 => {
            details.push(tr!("{size} free", size = wlan::bytes(m.free)));
        }
        Some(Err(_)) => details.push(tr("memory not read").into()),
        _ => {}
    }
    dest_row(
        ui,
        &f.host,
        Icon::Machine,
        &f.info.label(),
        &details.join(" · "),
        &tr!(
            "{host} · firmware {firmware}",
            host = f.host,
            firmware = f.info.firmware
        ),
        state,
        right,
    )
}

/// A responder can be listed before the protocol confirms it is connected.
/// Only the asking window may select it or decide when sending is allowed.
pub(crate) fn candidate_row(ui: &mut egui::Ui, name: &str, address: &str, version: u16) -> bool {
    let tip = tr!("{host} · firmware {firmware}", host = address, firmware = version);
    let right = ui.max_rect().right();
    dest_row(ui, address, Icon::Machine, name, address, &tip, Row::Candidate, right)
        == Click::Connect
}

pub(crate) fn discovery_row(ui: &mut egui::Ui, searching: bool, retrying: bool) -> bool {
    let p = pal_ui(ui);
    let right = ui.max_rect().right();
    let rect = slot_framed(ui, false, |ui| {
        let r = mark_tile(ui);
        if searching {
            let t = ui.input(|i| i.time) as f32;
            crate::sew::paint_machine_trace(ui.painter(), r, p.separator, crate::sew::GOOD, t);
        } else {
            paint_no_machine(ui.painter(), r, p.secondary, ui.visuals().window_fill);
        }
        two_line_block(
            ui,
            |ui| {
                ui.set_max_width(ui.available_width() - SEND_W - ROW_GAP);
                let label = if searching { tr("Connecting…") } else { tr("Not found on this network") };
                ui.add(egui::Label::new(RichText::new(label).size(13.)).truncate());
            },
            |ui| {
                ui.set_max_width(ui.available_width() - SEND_W - ROW_GAP);
                let hint = if searching { tr("Looking on this network") }
                    else if retrying { tr("Still looking…") }
                    else { tr("Is it on, awake, and on this network?") };
                ui.add(egui::Label::new(RichText::new(hint).size(11.).color(p.secondary)).truncate());
            },
        );
    }).response.rect;
    let at = egui::Rect::from_center_size(
        Pos2::new(right - SEND_W / 2., rect.center().y),
        Vec2::new(SEND_W, SEND_SIZE),
    );
    ui.put(at, egui::Button::new(if searching { tr("Cancel") } else { tr("Refresh") })).clicked()
}

/// How a row in the list stands: one to pick, the one picked, or a
/// machine known from before that the last look didn't find.
#[derive(Clone, PartialEq)]
enum Row {
    /// Advertised over Wi-Fi. The user still has to verify the connection.
    Candidate,
    /// One that answered: its Send, and what that says when pointed at.
    Live(SendState, String),
    Missing { asking: bool, unanswered: bool },
}

/// What was clicked on a row.
#[derive(Clone, Copy, PartialEq)]
enum Click {
    None,
    Send,
    Stop,
    Connect,
}

/// A machine on its USB cable (a drive): a row to pick, as one on Wi-Fi.
fn drive_row(ui: &mut egui::Ui, d: &Drive, state: Row, right: f32) -> Click {
    let details = match d.free {
        Some(f) => tr!("USB cable · {size} free", size = wlan::bytes(f)),
        None => tr("USB cable").into(),
    };
    dest_row(
        ui,
        &d.path.display().to_string(),
        Icon::Machine,
        &d.name,
        &details,
        &d.path.display().to_string(),
        state,
        right,
    )
}

/// A row to pick in the list: its icon at the left (green, and Connected
/// beside its name on its baseline, when it's the one picked; grey
/// until), its name and what's known about it. True when clicked.
fn dest_row(
    ui: &mut egui::Ui,
    key: &str,
    icon: Icon,
    name: &str,
    details: &str,
    tip: &str,
    state: Row,
    right: f32,
) -> Click {
    let button_w = match &state {
        Row::Candidate => {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text = ui.painter().layout_no_wrap(tr("Test Connection").into(), font, Color32::WHITE);
            (text.size().x + 20.).clamp(SEND_W, (ui.available_width() * 0.55).max(SEND_W))
        }
        Row::Live(send, _) => send_width(ui, send),
        Row::Missing { .. } => SEND_W,
    };
    let chosen = matches!(state, Row::Live(..));
    let missing = matches!(state, Row::Missing { .. });
    let hovered = false;
    let inner = slot_framed(ui, hovered, |ui| {
        let p = pal_ui(ui);
        let r = mark_tile(ui);
        crate::icons::paint(
            ui.painter(),
            r,
            icon,
            if chosen {
                crate::sew::GOOD
            } else if missing {
                p.secondary.gamma_multiply(0.45)
            } else {
                p.secondary
            },
        );
        two_line_block(
            ui,
            |ui| {
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    name,
                    0.0,
                    text_format(
                        13.0,
                        if missing {
                            p.secondary
                        } else {
                            ui.visuals().strong_text_color()
                        },
                    ),
                );
                if chosen {
                    job.append(tr("Connected"), space::S, text_format(11.5, crate::sew::GOOD));
                }
                ui.set_max_width(ui.available_width() - button_w - ROW_GAP);
                ui.add(egui::Label::new(job).truncate());
            },
            |ui| {
                // (Shortened, whole on hover, when it's longer than the row
                // left of its button.)
                let p = pal_ui(ui);
                ui.set_max_width(ui.available_width() - button_w - ROW_GAP);
                ui.add(
                    egui::Label::new(RichText::new(details).size(11.0).color(p.secondary))
                        .truncate(),
                );
            },
        );
    });
    // Its button at the box's right edge, in a ui of its own (so the
    // row's column stays its width): Send for one that answered, Connect
    // (asking it again) for one that didn't.
    let rect = inner.response.rect;
    inner.response.on_hover_text(tip).widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, name)
    });
    let at = egui::Rect::from_center_size(
        Pos2::new(right - button_w / 2.0, rect.center().y),
        Vec2::new(button_w, SEND_SIZE),
    );
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("row-button", key))
            .max_rect(at)
            .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    match state {
        Row::Candidate => {
            if crate::sew::primary(&mut ui, tr("Test Connection")).clicked() {
                Click::Connect
            } else {
                Click::None
            }
        }
        Row::Live(send, said) => {
            if !send_button(&mut ui, &send).on_hover_text(said).clicked() {
                return Click::None;
            }
            match send {
                SendState::Sending(_) => Click::Stop,
                SendState::Ready | SendState::Sent | SendState::Retry | SendState::Check => Click::Send,
                SendState::Off | SendState::Stopping | SendState::Confirmed | SendState::Working(_) => Click::None,
            }
        }
        Row::Missing { asking: true, .. } => {
            ui.add(egui::Spinner::new());
            Click::None
        }
        Row::Missing { .. } => {
            let b = ui
                .add(egui::Button::new(tr("Connect")))
                .on_hover_text(tr!("Ask {host} again", host = tip));
            b.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Connect {name}", name = name))
            });
            if b.clicked() { Click::Connect } else { Click::None }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    pub(super) fn studio(machine: &str) -> (Harness<'static, Studio>, SimMachine) {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/badge.svg"));
        let mut h = Harness::builder()
            .with_size(egui::Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(Some(path), None),
            );
        let sim = SimMachine::new(SIM_HOST);
        h.state_mut().wlan.sim = Some(sim.clone());
        h.state_mut().choose_machine(Some(machine));
        h.run_steps(3);
        (h, sim)
    }

    /// Run frames until `f` holds of what's known.
    fn until(h: &mut Harness<'_, Studio>, what: &str, f: impl Fn(&Snap) -> bool) {
        for _ in 0..1500 {
            h.run_steps(1);
            if f(&h.state().wlan.snapshot()) {
                h.run_steps(2);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        let s = h.state().wlan.snapshot();
        panic!(
            "never got to: {what} (found {:?}, sent {:?})",
            s.found,
            s.sent.map(|x| x.result)
        );
    }

    #[test]
    fn long_selections_follow_the_current_file_until_scrolled_manually() {
        let (mut h, _) = studio("brother-5x7");
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
        let files: Vec<_> = crate::browse::list(&dir)
            .unwrap()
            .into_iter()
            .filter(|f| !f.folder)
            .take(8)
            .collect();
        assert_eq!(files.len(), 8);
        h.state_mut().open_file_send(files.clone());
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        let q = h.state().wlan.queue.as_ref().unwrap();
        let progress = q.progress.clone();
        let shared = h.state().wlan.shared.clone();
        let active = |at: usize| {
            shared.lock().unwrap().sending = Some(files[at].name.clone());
            let mut p = progress.lock().unwrap();
            p.done = vec![Ok("sent.pes".into()); at];
            p.active = vec![wlan::SendStage::Sending];
        };
        active(0);
        h.run_steps(4);
        let sending = h.get_by_label("Sending 1/8 · Stop");
        assert_eq!(sending.accesskit_node().role(), egui::accesskit::Role::Button);
        let start = sending.rect();
        assert!(h.query_by_label("Sending 1/8").is_none());
        assert!(h.query_by_label("Cancel").is_none());
        assert!(h.query_by_label_contains("Sent to Simulated Brother").is_none());
        let top = h.get_by_label(&files[0].name).rect().center();
        assert!(h.query_by_label(&files[7].name).is_none());
        active(5);
        h.run_steps(4);
        let sending = h.get_by_label("Sending 6/8 · Stop");
        assert_eq!(sending.rect(), start);
        let current = h.get_by_label(&files[5].name).rect().center();
        let stride = PREVIEW + BOX_PAD;
        assert!(
            (current.y - top.y - 2. * stride).abs() < 2.,
            "{top:?} {current:?}"
        );
        assert_eq!(h.state().wlan.queue.as_ref().unwrap().follow, Some(3));
        h.hover_at(current);
        h.run_steps(2);
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., 180.),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(30);
        assert_eq!(h.state().wlan.queue.as_ref().unwrap().follow, None);
        active(7);
        h.run_steps(6);
        assert!(h.query_by_label(&files[0].name).is_some());
        assert!(h.query_by_label(&files[7].name).is_none());
        let active = h.get_by_label("Sending 8/8 · Stop").rect();
        h.hover_at(active.center());
        h.run_steps(3);
        let stop = h.get_by_label("Sending 8/8 · Stop");
        assert_eq!(stop.rect(), active);
        stop.click();
        h.run_steps(3);
        assert!(shared.lock().unwrap().stop.requested());
        shared.lock().unwrap().sending = None;
        h.state_mut().close_file_send();
        h.state_mut().open_file_send(files);
        h.run_steps(4);
        assert_eq!(h.state().wlan.queue.as_ref().unwrap().follow, Some(0));
    }

    #[test]
    fn chase_tracks_the_pill_around_both_ends_and_across_the_seam() {
        for width in [76., 114., 180.] {
            let rect = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(width, SEND_SIZE));
            let radius = rect.height() * 0.5;
            let length = 2. * (width - 2. * radius) + std::f32::consts::TAU * radius;
            let mut prev = chase_point(rect, 0.);
            for i in 1..=500 {
                let point = chase_point(rect, (i as f32 / 500.).fract());
                let axis = Pos2::new(point.x.clamp(radius, width - radius), radius);
                assert!((point.distance(axis) - radius).abs() < 0.001);
                assert!((point.distance(prev) - length / 500.).abs() < 0.001);
                prev = point;
            }
        }
    }

    #[test]
    fn the_button_shows_the_whole_usb_group_and_total() {
        let (mut h, drive) = with_drive("brother-4x4", "button-group");
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
        let entry = crate::browse::list(&dir)
            .unwrap()
            .into_iter()
            .find(|f| !f.folder)
            .unwrap();
        h.state_mut().open_file_send(vec![entry; 100]);
        until(&mut h, "drive", |s| !s.drives.is_empty());
        let shared = h.state().wlan.shared.clone();
        shared.lock().unwrap().sending = Some("4 designs".into());
        let progress = h.state().wlan.queue.as_ref().unwrap().progress.clone();
        {
            let mut p = progress.lock().unwrap();
            p.done = vec![Ok("file.pes".into()); 96];
            p.active = vec![wlan::SendStage::Sending; 4];
        }
        h.run_steps(4);
        let button = h.get_by_label("Sending 97–100/100 · Stop");
        assert_eq!(button.accesskit_node().role(), egui::accesskit::Role::Button);
        assert!(button.rect().width() > SEND_W);
        assert!(h.get_by_label("NO NAME").rect().center().x < button.rect().left());
        let _ = std::fs::remove_dir_all(&drive);
        let _ = std::fs::remove_dir_all(drive.with_extension("stick"));
    }

    #[test]
    fn clicking_sending_stops_the_current_send_and_cannot_resend() {
        let (mut h, sim) = studio("brother-5x7");
        h.state_mut().toggle_wlan_window();
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        let shared = h.state().wlan.shared.clone();
        let stop = shared.lock().unwrap().begin_send("one.pes".into(), true).unwrap();
        h.run_steps(4);
        h.get_by_label("Stop").click();
        h.run_steps(4);
        assert!(stop.requested());
        assert!(h.query_by_label("Stop").is_none());
        assert!(sim.received().is_empty());
        let mut s = shared.lock().unwrap();
        assert!(s.begin_send("two.pes".into(), true).is_err());
        s.sending = None;
        assert!(!s.begin_send("two.pes".into(), true).unwrap().requested());
    }

    #[test]
    fn discovery_waits_between_attempts_and_stops_after_the_deadline() {
        let ctx = egui::Context::default();
        let now = Instant::now();
        assert!(!retry_due(&ctx, now, now));
        let last = now - LOOK_AGAIN_EVERY - Duration::from_secs(1);
        assert!(retry_due(&ctx, last, last));
        assert!(!retry_due(&ctx, now - KEEP_LOOKING - Duration::from_secs(1), last));
        let mut h = Harness::builder().with_size(Vec2::new(345., 160.)).build_ui(|ui| {
            candidate_row(ui, "Test receiver", "192.0.2.42", 1);
        });
        h.run_steps(3);
        assert!(h.query_by_label("Test Connection").is_some());
        assert!(h.query_by_label("Connected").is_none());
        assert!(h.query_by_label("Send Design").is_none());
    }

    #[test]
    fn send_title_buttons_share_a_centerline_and_spacing() {
        let (mut h, _) = studio("brother-5x7");
        h.state_mut().toggle_wlan_window();
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        h.run_steps(5);
        let a = h.get_by_label("Connections").rect().center();
        let b = h.get_by_label("Refresh").rect().center();
        let c = h.get_by_label("Close window").rect().center();
        assert!(
            (a.y - c.y).abs() <= 0.6 && (b.y - c.y).abs() <= 0.6,
            "{a:?} {b:?} {c:?}"
        );
        assert!(((b.x - a.x) - (c.x - b.x)).abs() <= 1., "{a:?} {b:?} {c:?}");
    }

    #[test]
    fn a_wifi_machine_is_found_and_sent_a_pes_with_where_to_find_it() {
        let (mut h, sim) = studio("brother-5x7");
        // Its Send is the Wi-Fi window's, not the Skitch's.
        assert!(h.query_by_label("Send to Skitch").is_none());
        h.get_by_label("Send to Machine").click();
        h.run_steps(2);
        assert!(h.state().wlan.open && !h.state().machine.open);
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        let s = h.state().wlan.snapshot();
        assert_eq!(s.found[0].host, SIM_HOST);
        assert_eq!(
            s.memory_of(SIM_HOST).unwrap().as_ref().unwrap().total,
            4_194_304
        );
        // The one machine found is the one to send to.
        assert_eq!(h.state().wlan.chosen.as_deref(), Some(SIM_HOST));
        h.get_by_label("Send Design").click();
        h.run_steps(1);
        until(&mut h, "sent", |s| s.sent.is_some());
        let s = h.state().wlan.snapshot();
        let sent = s.sent.unwrap();
        assert_eq!(sent.name, "badge.pes");
        assert_eq!(sent.result.unwrap().as_deref(), Some("32769.PES"));
        let got = sim.received();
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with(b"#PES"), "a PES file");
        assert!(
            h.query_by_label_contains("Sent to Simulated Brother")
                .is_some()
        );
        assert!(h.query_by_label_contains("32769.PES").is_some());
        // How to sew it is folded away until asked for.
        assert!(h.query_by_label_contains("Wi-Fi pocket ›").is_none());
        h.get_by_label("Instructions").click();
        h.run_steps(2);
        assert!(h.query_by_label_contains("Wi-Fi pocket ›").is_some());
        assert!(h.query_by_label("Send Again").is_some());
        // A design bigger than the machine sews isn't sent.
        sim.set_info(|i| i.field_mm = Some((20.0, 20.0)));
        let ctx = h.ctx.clone();
        h.state_mut().wlan.look_up(SIM_HOST.into(), &ctx);
        until(&mut h, "looked up", |s| {
            s.looking_up.is_none() && s.found[0].info.field_mm == Some((20.0, 20.0))
        });
        assert!(
            h.query_by_label_contains("Too big for this machine")
                .is_some()
        );
        assert!(h.state_mut().wlan_send_design().is_err());
        assert_eq!(sim.received().len(), 1);
    }

    /// Tie-ins and tie-offs reach past a design that only just fits: the
    /// file isn't sent, to a machine on Wi-Fi or a USB drive.
    #[test]
    fn ties_past_the_field_or_the_hoop_arent_sent() {
        use zigzag::formats::{Lock, LockStyle};
        let (mut h, sim) = studio("brother-4x4-wlan");
        let s = h.state_mut();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <path id="edge_manual" fill="none" stroke="red" stroke-width="0.3" d="M10 99.9 H20 V0 H30"/></svg>"#;
        let mut settings = s.ed.doc.settings.clone();
        s.ed.doc = zigzag::document::Document::from_svg(svg, "edge", None).unwrap();
        settings.hoop = (120.0, 120.0);
        settings.lock = Lock::new(LockStyle::Triangle, 0.4, 3);
        s.ed.doc.settings = settings;
        s.replan();
        let field = Some((100.0, 100.0));
        assert_eq!(s.too_big(None, field, false), None);
        let e = s.wlan_file(field, false).unwrap_err();
        assert!(e.starts_with("Too big for this machine"), "{e}");
        // With room in the field, and in the hoop, it's written.
        assert!(s.wlan_file(Some((110.0, 110.0)), false).is_ok());
        assert!(s.fitting_file("dst", None, false).is_ok());
        s.ed.doc.settings.hoop = (100.0, 100.0);
        assert_eq!(s.fitting_file("dst", None, false).unwrap_err(), "Too big for the hoop.");
        // Without ties, it fits both.
        s.ed.doc.settings.lock = Lock::new(LockStyle::None, 0.4, 3);
        assert!(s.wlan_file(field, false).is_ok());
        assert!(sim.received().is_empty());
    }

    #[test]
    fn ties_can_cross_a_round_edge_inside_the_bounding_box() {
        use zigzag::formats::{Lock, LockStyle};
        use zigzag::hoop::{Hoop, HoopShape};
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="-500 -500 1000 1000">
          <path id="test_manual" fill="none" stroke="red" d="M353 353L360 340L0 0L-360 -340L-353 -353"/></svg>"#;
        let mut s = Studio::with_file(None, None);
        s.ed.doc = zigzag::document::Document::from_svg(svg, "ties", None).unwrap();
        s.ed.doc.settings.set_hoop(Hoop::new(100.0, 100.0, HoopShape::Round), None);
        s.ed.doc.settings.lock = Lock::new(LockStyle::Triangle, 2.0, 3);
        s.replan();
        assert_eq!(s.too_big(None, None, false), None);
        assert_eq!(s.fitting_file("pes", None, false).unwrap_err(), "Too big for the hoop.");
        s.ed.doc.settings.lock = Lock::new(LockStyle::None, 2.0, 3);
        assert!(s.fitting_file("pes", None, false).is_ok());
    }

    /// A round badge fits a round hoop its box's corners don't: it's sent,
    /// and the checks, Fit to Hoop, Shrink to Fit and a bigger hoop agree.
    #[test]
    fn a_round_badge_goes_in_a_round_hoop() {
        use zigzag::hoop::{Hoop, HoopShape};
        let badge = |r: f64, s: &mut Studio| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="300mm" height="300mm" viewBox="0 0 300 300"><circle cx="150" cy="150" r="{r}" fill="#c00000"/></svg>"##);
            let settings = s.ed.doc.settings.clone();
            s.ed.doc = zigzag::document::Document::from_svg(&svg, "badge", None).unwrap();
            s.ed.doc.settings = settings;
            s.replan();
        };
        let mut s = Studio::with_file(None, None);
        s.choose_machine(Some("bernina-e-16"));
        s.ed.doc.settings.set_hoop(Hoop::new(90.0, 90.0, HoopShape::Round), None);
        badge(41.0, &mut s);
        assert!(s.ed.issues.iter().all(|i| i.shape.is_some()), "{:?}", s.ed.issues);
        assert!(s.fitting_file("exp", None, false).is_ok());
        // Too big for it: the next round one is big enough.
        badge(52.0, &mut s);
        assert_eq!(s.fitting_file("exp", None, false).unwrap_err(), "Too big for the hoop.");
        assert!(s.design_over_hoop());
        s.ws.fix_issues(&mut s.ed);
        assert_eq!(s.ed.doc.settings.hoop(), Hoop::new(120.0, 120.0, HoopShape::Round));
        assert!(!s.design_over_hoop());
        // Fit to Hoop fills the circle from inside and from outside it.
        for r in [10.0, 140.0] {
            badge(r, &mut s);
            let k = s.fit_to_hoop(false).unwrap();
            assert!((r * k - (60.0 - crate::layout::HOOP_MARGIN_MM)).abs() < 0.5, "{r} × {k}");
        }
        // A square in it stops at its corners.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300mm" height="300mm" viewBox="0 0 300 300"><rect x="140" y="140" width="20" height="20" fill="#c00000"/></svg>"##;
        let settings = s.ed.doc.settings.clone();
        s.ed.doc = zigzag::document::Document::from_svg(svg, "square", None).unwrap();
        s.ed.doc.settings = settings;
        let k = s.fit_to_hoop(false).unwrap();
        assert!((10.0 * k * 2f64.sqrt() - 58.0).abs() < 0.5, "{k}");
    }

    #[test]
    fn none_found_says_what_to_check_and_an_address_can_be_typed() {
        let (mut h, sim) = studio("brother-4x4-wlan");
        // (Searching a network the simulated machine isn't on.)
        h.state_mut().wlan.sim = Some(SimMachine::new("10.99.0.7").searching([10, 98, 0]));
        h.state_mut().wlan.chosen = None;
        h.state_mut().send_action();
        until(&mut h, "searched", |s| s.searched && s.drives_listed);
        assert!(h.state().wlan.snapshot().found.is_empty());
        assert!(h.query_by_label("0 of 254 found").is_some());
        // The machine it's looking for is named, and the name is the menu
        // to change it: the machines ZigZag connects to (Wi-Fi, a USB
        // cable, Bluetooth), not those that only take a file.
        assert!(h.query_by_label("No machine found").is_none());
        let name = h.state().machine_label().unwrap();
        h.get_by_label(&name).click();
        h.run_steps(3);
        assert!(h.query_by_label("Brother").is_some());
        assert!(h.query_by_label("Janome").is_none(), "nothing sent to there");
        assert!(h.query_by_label("Any machine").is_none());
        assert!(h.query_by_label("Machine Settings…").is_some());
        let other = zigzag::machine::profile::builtin()
            .iter()
            .find(|m| {
                crate::machines::window_link(m.link)
                    && Some(&m.id) != h.state().ed.doc.settings.machine.as_ref()
                    && h.state().ws.machines.brand_of(m) == "Brother"
            })
            .unwrap()
            .clone();
        if h.query_by_label(other.model()).is_none() {
            h.get_by_label("Brother").click();
            h.run_steps(3);
        }
        h.get_by_label(other.model()).click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.settings.machine.as_deref(), Some(other.id.as_str()));
        assert!(h.state().wlan.open, "still the window: it sends to this one too");
        assert!(h.query_by_label(&other.name).is_some(), "named on the row");
        // One on Bluetooth is listed too: choosing it opens its window in
        // this one's place.
        let skitch = zigzag::machine::profile::builtin()
            .iter()
            .find(|m| m.link == Some("skitch"))
            .unwrap()
            .clone();
        h.get_by_label(&other.name).click();
        h.run_steps(3);
        let brand = h.state().ws.machines.brand_of(&skitch);
        if h.query_by_label(skitch.model()).is_none() {
            h.get_by_label(crate::machines::brand_shown(&brand)).click();
            h.run_steps(3);
        }
        h.get_by_label(skitch.model()).scroll_to_me();
        h.run_steps(20);
        h.get_by_label(skitch.model()).click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.settings.machine.as_deref(), Some(skitch.id.as_str()));
        assert!(!h.state().wlan.open);
        assert!(h.state().machine.open, "the Skitch's window");
        h.state_mut().machine.open = false;
        h.state_mut().choose_machine(Some("brother-4x4-wlan"));
        h.state_mut().send_action();
        until(&mut h, "searched", |s| s.searched && s.drives_listed);
        assert!(
            h.query_by_label("Try Again").is_none(),
            "Refresh looks again"
        );
        assert!(h.query_by_label("Refresh").is_some());
        // What to check is folded under Instructions.
        assert!(h.query_by_label_contains("Wireless LAN Enable").is_none());
        // Where the Local Network switch is, once that link's been clicked.
        // Where the Local Network switch is: a page of its own, named in
        // the title bar, with Back to the window as it was.
        assert!(h.query_by_label_contains("ZigZag's switch").is_none());
        h.state_mut().wlan.page = Page::Permission;
        h.run_steps(2);
        assert!(h.query_by_label_contains("ZigZag's switch").is_some());
        assert!(h.query_by_label_contains(" of 254 found").is_none(), "its own page");
        h.get_by_label("Back").click();
        // (The click, the slide back, and the window in its place again.)
        h.run_steps(4);
        assert_eq!(h.state().wlan.page, Page::Main);
        assert!(h.query_by_label("0 of 254 found").is_some());
        // Typing an address is in Settings › Machines, under Connections.
        assert!(h.query_by_label("Add Machine").is_none());
        h.get_by_label("Connections").click();
        h.run_steps(4);
        // An address that answers is added and chosen; one that doesn't says so.
        h.state_mut().wlan.address = "10.99.0.8".into();
        h.get_by_label("Add Machine").click();
        h.run_steps(1);
        until(&mut h, "looked up", |s| s.lookup_problem.is_some());
        h.state_mut().wlan.address = "10.99.0.7".into();
        h.get_by_label("Add Machine").click();
        h.run_steps(1);
        until(&mut h, "found", |s| !s.found.is_empty());
        assert_eq!(h.state().wlan.chosen.as_deref(), Some("10.99.0.7"));
        let _ = sim;
    }

    #[test]
    fn only_a_machine_zigzag_sends_to_has_the_window_and_only_wifi_ones_search() {
        let (mut h, sim) = studio("brother-5x7");
        h.state_mut().send_action();
        h.run_steps(2);
        assert!(h.state().wlan.open);
        // One whose file isn't known, or the Skitch: the window closes, and
        // nothing sends.
        for other in ["viking-jade-35", "brother-skitch"] {
            h.state_mut().choose_machine(Some(other));
            h.run_steps(2);
            assert!(!h.state().wlan.open, "{other}");
            assert!(h.query_by_label("Send to Machine").is_none(), "{other}");
            assert!(h.state_mut().wlan_send_design().is_err(), "{other}");
        }
        // (The Skitch's Send is the Skitch's.)
        assert!(h.query_by_label("Send to Skitch").is_some());
        // One without Wi-Fi whose file is known: the window, for USB drives
        // only (no network, no Advanced Options).
        h.state_mut().choose_machine(Some("brother-4x4"));
        h.run_steps(2);
        h.state_mut().send_action();
        h.run_steps(2);
        assert!(h.state().wlan.open);
        assert!(!h.state().sends_wifi());
        assert!(h.query_by_label("Connections").is_none());
        // A machine with Wi-Fi again: both.
        h.state_mut().choose_machine(Some("brother-4x4-wlan"));
        h.run_steps(2);
        assert!(h.state().sends_wifi() && h.state().usb_format() == Some("pes"));
        assert!(h.query_by_label("Connections").is_some());
        assert!(sim.received().is_empty());
    }

    /// A machine that reads files from a USB stick, and a stick plugged in.
    fn with_drive(machine: &str, name: &str) -> (Harness<'static, Studio>, PathBuf) {
        let (mut h, _) = studio(machine);
        let dir = std::env::temp_dir().join(format!("zigzag-send-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let drives = SimDrives::new();
        drives.plug(&dir, "NO NAME", "Brother SE600");
        // (A stick plugged in too: Export's, not listed.)
        drives.plug(&dir.with_extension("stick"), "SANDISK", "SanDisk Cruzer");
        h.state_mut().wlan.sim_drives = Some(drives);
        (h, dir)
    }

    #[test]
    fn a_machine_on_its_usb_cable_is_sent_its_file_and_ejected() {
        let (mut h, dir) = with_drive("brother-4x4", "brother");
        h.get_by_label("Send to Machine").click();
        h.run_steps(2);
        until(&mut h, "drive listed", |s| !s.drives.is_empty());
        assert!(h.query_all_by_label_contains("NO NAME").next().is_some());
        assert_eq!(h.state().wlan.snapshot().drives.len(), 1, "not the stick");
        // The one drive is where it goes.
        h.get_by_label("Send Design").click();
        h.run_steps(1);
        until(&mut h, "sent", |s| s.sent.is_some());
        let sent = h.state().wlan.snapshot().sent.unwrap();
        assert_eq!(sent.result.unwrap().as_deref(), Some("badge.pes"));
        assert!(dir.join("badge.pes").exists(), "at the top of the drive");
        // Again: beside it, not over it.
        h.get_by_label("Send Again").click();
        h.run_steps(1);
        until(&mut h, "sent again", |s| {
            s.sent.is_some() && s.sending.is_none()
        });
        assert!(dir.join("badge-2.pes").exists());
        // Eject: it's safe to pull out, and gone from the list.
        h.get_by_label("Eject").click();
        h.run_steps(1);
        until(&mut h, "ejected", |s| s.ejected.is_some());
        assert!(h.state().wlan.snapshot().drives.is_empty());
        assert!(
            h.query_by_label_contains("you can unplug the cable")
                .is_some()
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(dir.with_extension("stick"));
    }

    #[test]
    fn busy_eject_disables_resend_and_rejects_the_agent() {
        let (mut h, dir) = with_drive("brother-4x4", "busy-eject");
        h.get_by_label("Send to Machine").click();
        until(&mut h, "listed", |s| !s.drives.is_empty());
        h.get_by_label("Send Design").click();
        until(&mut h, "sent", |s| s.sent.is_some());
        let shared = h.state().wlan.shared.clone();
        shared.lock().unwrap().ejecting = true;
        h.run_steps(2);
        assert!(h.query_by_label("Send Again").is_none());
        assert!(h.state_mut().wlan_send_design().unwrap_err().contains("Eject"));
        assert!(!dir.join("badge-2.pes").exists());
        shared.lock().unwrap().ejecting = false;
        h.run_steps(2);
        assert!(h.query_by_label("Send Again").is_some());
    }

    #[test]
    fn nv880e_uses_the_documented_frames_and_wifi_only() {
        let (h, _) = studio("brother-innov-is-nv880e");
        let p = h.state().machine().unwrap();
        assert_eq!(p.default_hoop, (160.,260.));
        assert!(p.has_hoop((150.,150.)) && p.has_hoop((100.,100.)));
        assert!(h.state().sends_wifi());
        assert_eq!(h.state().usb_format(), None);
        assert!(!p.tested);
    }

    #[test]
    fn no_machine_on_usb_says_to_plug_it_in() {
        let (mut h, _) = studio("brother-4x4");
        h.state_mut().wlan.sim_drives = Some(SimDrives::new());
        h.state_mut().send_action();
        until(&mut h, "listed", |s| s.drives_listed);
        h.run_steps(2);
        assert!(h.query_by_label("Not found").is_some());
        let instructions = h.get_by_label("Instructions").rect();
        let connect = h.get_by_label("Use ZigZag Connect").rect();
        assert!(instructions.right() < connect.left());
        assert!((instructions.center().y - connect.center().y).abs() < 1.);
        assert!(connect.right() < h.get_by_label("Refresh").rect().left());
        // What to check is a page of its own, under Instructions.
        h.get_by_label("Instructions").click();
        h.run_steps(3);
        assert_eq!(h.state().wlan.page, Page::Help);
        assert!(
            h.query_by_label_contains("plugged into this computer")
                .is_some()
        );
        h.get_by_label("Back").click();
        // (The click, the slide back, and the window in its place again.)
        h.run_steps(4);
        // (Nowhere to send: Refresh on its row, where Send would be.)
        assert!(h.query_by_label("Send Design").is_none());
        assert!(h.query_by_label("Refresh").is_some());
        assert!(h.state_mut().wlan_send_design().is_err());
    }

    /// The window's links stay where they are when the USB drives are
    /// listed (a click then would miss them), and nothing's said to be
    /// missing before.
    #[test]
    fn the_links_stay_put_when_the_usb_drives_are_listed() {
        let (mut h, _) = studio("brother-4x4");
        h.state_mut().wlan.sim_drives = Some(SimDrives::new());
        h.state_mut().send_action();
        until(&mut h, "listed", |s| s.drives_listed);
        let mut places = |listed: bool| {
            let shared = h.state().wlan.shared.clone();
            shared.lock().unwrap().drives_listed = listed;
            h.run_steps(3);
            assert_eq!(h.query_by_label("Not found").is_some(), listed);
            ["Instructions", "Use ZigZag Connect", "Refresh"].map(|l| h.get_by_label(l).rect())
        };
        let before = places(false);
        assert_eq!(before, places(true));
    }

    /// The same through a search of the network: as it starts, counts and
    /// ends with nothing found, and when Refresh looks again for a machine
    /// that was found once and is off. A machine with Wi-Fi isn't offered
    /// a stick at any point.
    #[test]
    fn the_links_stay_put_through_a_wifi_search() {
        let (mut h, _) = studio("brother-4x4-wlan");
        h.state_mut().send_action();
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        assert!(h.query_by_label("Use ZigZag Connect").is_none());
        let off = h.state().wlan.snapshot().found;
        for found in [Vec::new(), off] {
            let mut first = None;
            // (None: over.)
            for at in [Some((0, 0)), Some((16, 254)), Some((254, 254)), None] {
                {
                    let shared = h.state().wlan.shared.clone();
                    let mut s = shared.lock().unwrap();
                    s.searching = at;
                    s.searched = at.is_none() || !found.is_empty();
                    s.looked = if at.is_none() { 254 } else { 0 };
                    s.missing = found.iter().map(|f| f.host.clone()).collect();
                    s.found = found.clone();
                }
                h.run_steps(3);
                // (The button says which: looking, or to look again.)
                let (button, not) = if at.is_some() {
                    ("Looking…", "Refresh")
                } else {
                    ("Refresh", "Looking…")
                };
                assert!(h.query_by_label(not).is_none());
                let places = ["Instructions", button].map(|l| h.get_by_label(l).rect());
                assert_eq!(*first.get_or_insert(places), places, "{at:?}");
                assert!(h.query_by_label("Use ZigZag Connect").is_none());
                assert_eq!(h.query_by_label("0 of 254 found").is_some(), at.is_none());
                assert_eq!(
                    h.query_by_label("Looking on this network · 16 of 254 addresses").is_some(),
                    at == Some((16, 254))
                );
            }
        }
    }

    #[test]
    fn the_status_bar_follows_the_wifi_machine() {
        let (mut h, _sim) = studio("brother-5x7");
        // Its own chip, not the Skitch's; nothing looked for yet.
        assert!(h.query_by_label("Skitch status").is_none());
        h.get_by_label("Wi-Fi machine status").click();
        h.run_steps(1);
        assert!(h.state().wlan.open, "clicking it finds the machine");
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        assert_eq!(
            h.state().wlan.chosen.as_deref(),
            Some(SIM_HOST),
            "connected"
        );
        // File-based machines use the USB chip. Skitch has its own.
        h.state_mut().choose_machine(Some("melco-summit"));
        h.run_steps(2);
        assert!(h.query_by_label("USB machine status").is_some());
        assert!(h.query_by_label("Wi-Fi machine status").is_none());
        assert!(h.query_by_label("Skitch status").is_none());
        h.state_mut().choose_machine(Some("brother-skitch"));
        h.run_steps(2);
        assert!(h.query_by_label("Skitch status").is_some());
    }

    #[test]
    fn a_machine_still_joining_the_network_is_looked_for_again_for_a_while() {
        // (A machine just switched on can take minutes to join the network:
        // a BP1530L takes several.)
        let (mut h, sim) = studio("brother-4x4-wlan");
        // (Off: another machine, on a network the search doesn't cover.)
        let off = || SimMachine::new("10.99.0.7").searching([10, 98, 0]);
        let ago = |secs| Instant::now().checked_sub(Duration::from_secs(secs));
        h.state_mut().wlan.sim = Some(off());
        h.state_mut().wlan.chosen = None;
        h.state_mut().send_action();
        until(&mut h, "searched", |s| s.searched && s.searching.is_none());
        assert!(h.state().wlan.snapshot().found.is_empty());
        h.run_steps(2);
        assert!(h.query_by_label("0 of 254 found").is_some());
        // It joins: found by the next look, without Refresh.
        h.state_mut().wlan.sim = Some(sim);
        h.run_steps(3);
        assert!(h.state().wlan.snapshot().found.is_empty(), "not looked again at once");
        h.state_mut().wlan.shared.lock().unwrap().searched_at = ago(21);
        // (Quietly: No machine found stays until it answers.)
        for _ in 0..1500 {
            h.run_steps(1);
            let s = h.state().wlan.snapshot();
            assert!(s.searching.is_none(), "a look again isn't shown");
            assert!(h.query_by_label("Looking…").is_none(), "nor on the button");
            if !s.found.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        until(&mut h, "found once it joined", |s| !s.found.is_empty() && s.missing.is_empty());
        // Found, it isn't looked for again.
        h.state_mut().wlan.shared.lock().unwrap().searched_at = ago(21);
        h.run_steps(5);
        assert!(h.state().wlan.snapshot().searched_at.unwrap().elapsed() >= Duration::from_secs(20));
        // Gone again for longer than the window keeps looking: it stops.
        h.state_mut().wlan.sim = Some(off());
        h.state_mut().wlan.shared.lock().unwrap().searched = false;
        let ctx = h.ctx.clone();
        h.state_mut().wlan.search(&ctx);
        until(&mut h, "missed", |s| s.searched && s.searching.is_none() && !s.missing.is_empty());
        h.run_steps(2);
        // (Under No machine found, and under the machine known from before.)
        assert!(h.query_by_label("Not found on this network").is_some());
        h.state_mut().wlan.looking_since = ago(11 * 60);
        h.state_mut().wlan.shared.lock().unwrap().searched_at = ago(21);
        h.run_steps(5);
        assert!(
            h.state().wlan.snapshot().searched_at.unwrap().elapsed() >= Duration::from_secs(20),
            "stopped looking"
        );
        // Refresh during a quiet look shows that one, rather than doing
        // nothing.
        h.state_mut().wlan.shared.lock().unwrap().looking_again = true;
        h.state_mut().wlan.search(&ctx);
        assert!(h.state().wlan.snapshot().searching.is_some());
    }

    #[test]
    fn a_machine_that_goes_away_is_greyed_with_connect_until_removed() {
        let (mut h, _sim) = studio("brother-5x7");
        h.state_mut().send_action();
        until(&mut h, "found", |s| s.searched && !s.found.is_empty());
        h.run_steps(2);
        assert_eq!(h.state().wlan.saved.len(), 1, "the one in use is kept");
        // The machine is turned off: looking again doesn't find it.
        let look = |h: &mut Harness<'static, Studio>| {
            h.state_mut().wlan.shared.lock().unwrap().searched = false;
            let ctx = h.ctx.clone();
            h.state_mut().wlan.search(&ctx);
            until(h, "searched again", |s| s.searched && s.searching.is_none());
            h.run_steps(2);
        };
        h.state_mut().wlan.sim = Some(SimMachine::new("10.99.0.7").searching([10, 98, 0]));
        look(&mut h);
        // Still listed, not one to send to, with Connect to ask it again.
        let s = h.state().wlan.snapshot();
        assert_eq!(s.missing, [SIM_HOST.to_string()]);
        assert!(s.none_live() && s.memory.is_empty());
        assert!(h.state().wlan_dest(&s).is_none());
        assert!(h.query_by_label("0 of 254 found").is_some());
        h.get_by_label("Connect Simulated Brother").click();
        h.run_steps(2);
        until(&mut h, "asked", |s| s.looking_up.is_none());
        assert_eq!(
            h.state().wlan.snapshot().unanswered.as_deref(),
            Some(SIM_HOST),
            "still off"
        );
        // Turned on again: Connect finds it, and it's the one to send to.
        h.state_mut().wlan.sim = Some(SimMachine::new(SIM_HOST));
        h.run_steps(2);
        h.get_by_label("Connect Simulated Brother").click();
        h.run_steps(2);
        until(&mut h, "answered", |s| s.missing.is_empty());
        h.run_steps(2);
        let s = h.state().wlan.snapshot();
        assert_eq!(h.state().wlan_dest(&s), Some(Dest::Wifi(SIM_HOST.into())));
        // Removed (Settings › Machines, Connections): off the list, and a look that finds
        // it doesn't put it back.
        h.get_by_label("Connections").click();
        h.run_steps(4);
        assert!(h.state().settings_ui.open);
        h.get_by_label("Remove Simulated Brother").click();
        h.run_steps(2);
        assert!(h.state().wlan.snapshot().found.is_empty());
        assert!(h.state().wlan.saved.is_empty());
        look(&mut h);
        assert!(h.state().wlan.snapshot().found.is_empty());
        // Shown again when asked.
        h.get_by_label("Show the machine removed").click();
        h.run_steps(2);
        until(&mut h, "back", |s| s.searched && !s.found.is_empty());
    }

    #[test]
    fn connect_settings_are_available_without_a_usb_profile() {
        let (mut h, _) = studio("brother-skitch");
        assert!(!h.state().offers_connect());
        h.state_mut().open_settings(crate::settings::Section::Connect);
        h.run_steps(4);
        if !cfg!(feature = "connect-direct") {
            h.get_by_label("Sign in to pair a stick and see its status.");
        }
        h.get_by_label("Sign In…").click();
        h.run_steps(4);
        assert_eq!(h.state().settings_ui.section, crate::settings::Section::Account);
    }

    #[test]
    fn usb_chip_opens_the_guided_setup() {
        let (mut h, _) = studio("brother-4x4");
        h.state_mut().wlan.sim_drives = Some(SimDrives::new());
        h.get_by_label("USB machine status").click();
        // (The button moves once the drives are listed, which is on a
        // thread: not while it's being clicked.)
        until(&mut h, "listed", |s| s.drives_listed);
        h.run_steps(6);
        h.get_by_label("Use ZigZag Connect").click();
        h.run_steps(20);
        assert_eq!(h.state().wlan.page, Page::Connect);
        h.get_by_label("Send designs over Wi-Fi");
        assert!(h.query_by_label("Back").is_none());
        for label in ["Cancel", "Use ZigZag Connect", "Set up ZigZag Connect", "Setup help"] {
            h.get_by_label(label).click();
            h.run_steps(6);
        }
        h.get_by_label("Hide setup help");
        if connect::DIRECT {
            // A stick pairs with this computer with no account: setup
            // goes from Wi-Fi straight to its code.
            assert!(h.query_by_label("Continue to sign in").is_none());
            h.get_by_label("Continue to pairing").click();
            h.run_steps(6);
            h.get_by_label("Enter the pairing code");
            assert!(h.query_by_label("Sign in or create an account").is_none());
            let enabled = |h: &Harness<'_, Studio>, name: &str| {
                // (The button: the steps along the top name it too.)
                h.query_by_role_and_label(egui::accesskit::Role::Button, name).map(|n| !n.accesskit_node().is_disabled())
            };
            assert_eq!(enabled(&h, "Pair device"), Some(false));
            h.state_mut().wlan.connect.code = "1234 5678".into();
            h.run_steps(3);
            assert_eq!(enabled(&h, "Pair device"), Some(true), "its eight digits need no account");
            assert!(h.query_by_label("Continue to sign in").is_none());
            // Only the code that adds it to an account asks for one,
            // and what was typed is still there after.
            h.state_mut().wlan.connect.code = "ABC 234".into();
            h.run_steps(3);
            assert_eq!(enabled(&h, "Pair device"), None);
            h.get_by_label("Continue to sign in").click();
            h.run_steps(6);
            assert_eq!(h.state().wlan.connect.code, "ABC 234");
        } else {
            h.get_by_label("Continue to sign in").click();
            h.run_steps(6);
        }
        h.get_by_label("Sign in or create an account");
        h.get_by_label("Cancel").click();
        h.run_steps(6);
        h.get_by_label("Use ZigZag Connect").click();
        h.run_steps(6);
        h.get_by_label("Set up Wi-Fi");
    }

    #[test]
    fn a_machine_on_usb_has_a_status_chip() {
        let (h, _sim) = studio("brother-4x4");
        assert_eq!(h.state().direct_link(), Some("brother-usb"));
        assert!(h.query_by_label("USB machine status").is_some());
        assert!(h.query_by_label("Skitch status").is_none());
        assert!(h.query_by_label("Wi-Fi machine status").is_none());
    }

    #[test]
    fn agents_send_to_the_machine_however_it_is_reached() {
        let (mut h, sim) = studio("brother-5x7");
        let r = h
            .state_mut()
            .run_tool("send_to_machine", &serde_json::json!({}));
        assert!(r.is_error, "nothing found yet: it starts looking");
        assert!(h.state().wlan.open);
        until(&mut h, "found", |s| s.searched);
        let v = h
            .state_mut()
            .run_tool("machine_status", &serde_json::json!({}));
        assert!(!v.is_error);
        assert_eq!(h.state().wlan_json()["machines"][0]["host"], SIM_HOST);
        let r = h
            .state_mut()
            .run_tool("send_to_machine", &serde_json::json!({ "host": SIM_HOST }));
        assert!(!r.is_error);
        until(&mut h, "sent", |s| s.sent.is_some());
        assert_eq!(sim.received().len(), 1);
        assert_eq!(h.state().wlan_json()["last_send"]["ok"], true);
        // A Skitch document's send_to_machine is the Skitch's.
        h.state_mut().wlan.open = false;
        h.state_mut().choose_machine(Some("brother-skitch"));
        let r = h
            .state_mut()
            .run_tool("send_to_machine", &serde_json::json!({}));
        let said = match &r.content[0] {
            crate::mcp::Content::Text(t) => t.clone(),
            _ => String::new(),
        };
        assert!(
            r.is_error && said.contains("Skitch isn't connected"),
            "{said}"
        );
        assert!(h.state().machine.open);
    }

    #[test]
    fn swatches_show_each_color_once_and_count_those_that_dont_fit() {
        // All that fit are shown; too many, and the count takes the place
        // of at least two.
        assert_eq!(swatches_that_fit(100.0, 6), 6);
        assert_eq!(swatches_that_fit(100.0, 7), 4);
        assert_eq!(swatches_that_fit(100.0, 30), 4);
        assert_eq!(swatches_that_fit(0.0, 3), 0);
        // The badge: three colors, a swatch each, in the window.
        let (mut h, _sim) = studio("brother-5x7");
        h.state_mut().send_action();
        h.run_steps(3);
        let colors: std::collections::HashSet<[u8; 3]> = h
            .state()
            .ed.design
            .blocks
            .iter()
            .filter(|b| !b.runs.is_empty())
            .map(|b| b.color)
            .collect();
        let said = format!("{} color{}", colors.len(), if colors.len() == 1 { "" } else { "s" });
        assert!(h.query_all_by_label_contains(&said).next().is_some(), "{said}");
    }
}
