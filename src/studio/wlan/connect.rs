//! Settings and guided setup share the signed-in account and Connect API.
//! Only the explicit Send button can create a transfer.
#[cfg(feature = "connect-direct")]
mod direct;
/// A build for a store has none of it: every stick is reached through
/// the account, which its eight digits add it to (see `nearby`).
#[cfg(not(feature = "connect-direct"))]
mod direct {
    use super::*;
    pub(super) fn same(_: &str, _: &str, _: &str) {}
    pub(super) fn paired(_: Duration) -> Vec<(String, String, String, Option<String>)> {
        Vec::new()
    }
    pub(super) fn any() -> bool {
        false
    }
    pub(super) fn pair(_: &str, _: Option<&str>) -> Result<(String, String, String), nearby::Miss> {
        Err(bad_reply().into())
    }
    pub(super) fn api(_: &str) -> Option<Api> {
        None
    }
    pub(super) fn signed_out() {}
    pub(super) fn account(_: &str, _: &str, _: &str) {}
    pub(super) fn relayed(_: &str) -> bool {
        false
    }
    pub(super) fn link_of(_: &str) -> Link {
        Link::None
    }
    pub(super) fn unlink(_: &str) -> Result<(), String> {
        Err(bad_reply())
    }
    pub(super) fn relink(_: &str) -> Result<(), String> {
        Err(bad_reply())
    }
    pub(super) fn forget(_: &str) -> Result<(), String> {
        Err(bad_reply())
    }
    pub(super) fn refusals(_: &str) -> Vec<(String, String, String)> {
        Vec::new()
    }
    pub(super) fn dismiss_refusals(_: &str) {}
}

/// What the signed-in account has to do with a stick paired here.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[cfg_attr(not(feature = "connect-direct"), allow(dead_code))]
pub(super) enum Link {
    /// Nobody is signed in, there's no relay, or it isn't paired here.
    #[default]
    None,
    /// In the account, and whether it's connected there now.
    Linked(bool),
    /// On this network and about to be linked.
    Linking,
    Failed,
    /// Not in the account: taken out, or not found here since signing in.
    Apart,
}
/// Whether this build sends to sticks itself.
pub(super) const DIRECT: bool = cfg!(feature = "connect-direct");
mod files;
mod firmware;
mod list;
mod nearby;
mod setup;
use firmware::Install;
mod transfer;
use super::*;
use crate::settings;
use serde_json::{Value, json};
pub(super) use setup::Flow;
use std::sync::mpsc;
pub(super) use transfer::{Batch, Report, SendSession};
use zigzag::cloud::{self, Api};

pub(super) const NAME: &str = "ZigZag Connect";
const DEVICES: &str = "/v1/connect/devices";

#[derive(Clone, Default)]
struct Stick {
    id: String,
    name: String,
    firmware: Option<String>,
    online: bool,
    ota: firmware::Status,
    /// The name it announces itself by on a network.
    host: Option<String>,
    /// Local pairing ID when the row is also known by an account ID.
    local_id: Option<String>,
    /// Paired with this ZigZag and on this network: sent to directly.
    near: bool,
    /// In the account, whose server looks for its updates.
    account: bool,
    /// Paired with this ZigZag itself: what the account has to do with it.
    link: Link,
    /// Paired with this ZigZag itself (so it can be forgotten here).
    own: bool,
}

fn bad_reply() -> String {
    tr("Unexpected response from ZigZag Connect.").into()
}

impl Stick {
    /// Off, but linked to the account: a design sent now is sealed and
    /// waits for it at the account's relay.
    fn holds(&self) -> bool {
        self.own && !self.online && self.link == Link::Linked(false)
    }

    fn label(&self) -> String {
        if self
            .name
            .to_ascii_lowercase()
            .starts_with(&NAME.to_ascii_lowercase())
        {
            self.name.clone()
        } else {
            format!("{NAME} · {}", self.name)
        }
    }

    fn read(v: &Value) -> Result<Self, String> {
        let id = v["id"]
            .as_str()
            .filter(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            .ok_or_else(bad_reply)?;
        Ok(Self {
            id: id.into(),
            name: v["name"].as_str().ok_or_else(bad_reply)?.into(),
            firmware: v["firmware"].as_str().map(str::to_owned),
            online: v["online"].as_bool().ok_or_else(bad_reply)?,
            ota: firmware::Status::read(v),
            host: v["hostname"].as_str().map(str::to_owned),
            local_id: None,
            near: false,
            account: true,
            link: Link::None,
            own: false,
        })
    }
}

pub(super) struct Login {
    base: String,
    device: String,
}

fn get(api: &Api, path: &str) -> Result<Value, String> {
    api.call("GET", path, None, &[]).map_err(|e| e.say())
}

enum Reply {
    Nearby(Vec<Stick>),
    Devices(Vec<Stick>),
    Paired(Stick),
    /// No stick to pair with, and why.
    NotFound(nearby::Miss),
    Updating,
}

/// The eight digits a stick shows. Or six characters, which add a stick on
/// older firmware to the account.
fn pairing_code(input: &str) -> Option<String> {
    if let Some(digits) = zigzag_ecp::pairing_code(input) {
        return Some(digits);
    }
    let code = input.replace([' ', '-'], "").to_ascii_uppercase();
    (code.len() == 6
        && code
            .chars()
            .all(|c| "ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains(c)))
    .then_some(code)
}

fn file_path(stem: &str, ext: &str, beside: Option<&str>, files: &[Value]) -> Result<String, String> {
    let folder = if ext == "jef" { "EMB/Embf/" } else { "" };
    let base = usb::machine_name(stem);
    let existing = files
        .iter()
        .map(|f| {
            let path = f["path"].as_str().ok_or_else(bad_reply)?;
            Ok(path.trim_start_matches('/').to_ascii_lowercase())
        })
        .collect::<Result<std::collections::HashSet<_>, String>>()?;
    for n in 1..=existing.len() + 1 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let name = format!("{folder}{base}{suffix}");
        let taken = |e: &str| existing.contains(&format!("{name}.{e}").to_ascii_lowercase());
        if !taken(ext) && !beside.is_some_and(taken) {
            return Ok(format!("{name}.{ext}"));
        }
    }
    Err(bad_reply())
}

impl Login {
    /// For a computer with no account: only sticks on its own network.
    fn local() -> Self {
        Self { base: String::new(), device: String::new() }
    }

    /// What answers for the stick `id`: the stick itself when it's paired
    /// with this ZigZag and on this network, or else the account's server.
    fn api(&self, id: &str) -> Result<Api, String> {
        match direct::api(id) {
            Some(api) => Ok(api),
            None if self.device.is_empty() => Err(tr("Not connected").into()),
            None => cloud::account::session(&self.base, &self.device),
        }
    }

    fn local_sticks() -> Vec<Stick> {
        if !direct::any() { return Vec::new(); }
        direct::paired(Duration::from_millis(1200)).into_iter()
            .map(|(id, host, name, firmware)| {
                let near = firmware.is_some();
                Stick {
                    id, host: Some(host), name, firmware: firmware.filter(|f| !f.is_empty()),
                    online: near, near, own: true, ..Default::default()
                }
            }).collect()
    }

    /// Alias both IDs only when the account and local pairing agree about
    /// the announced host. The local ID survives sign-out and offline use.
    fn merge(mut sticks: Vec<Stick>, local: Vec<Stick>) -> Vec<Stick> {
        for stick in local {
            if let Some(s) = sticks.iter_mut().find(|s| s.account && s.host.is_some()
                && s.host == stick.host && s.local_id.is_none())
            {
                direct::same(&s.id, &stick.id, &s.name);
                s.local_id = Some(stick.id);
                s.near = stick.near;
                s.online |= stick.near || stick.online;
                s.link = stick.link;
                s.own = true;
            } else {
                sticks.push(stick);
            }
        }
        sticks
    }

    fn request(&self, email: &str, code: Option<String>, at: Option<&str>, nearby: &dyn Fn(Vec<Stick>)) -> Result<Reply, String> {
        if let Some(mut code) = code {
            if DIRECT && code.len() == 8 {
                let (id, name, firmware) = match direct::pair(&code, at) {
                    Ok(stick) => stick,
                    Err(miss) => return Ok(Reply::NotFound(miss)),
                };
                let firmware = Some(firmware).filter(|f| !f.is_empty());
                return Ok(Reply::Paired(Stick { id, name, firmware, online: true, near: true, own: true, ..Default::default() }));
            }
            if self.device.is_empty() {
                return Err(tr("Sign in to pair with this code, or use the eight digits the stick shows.").into());
            }
            let api = cloud::account::session(&self.base, &self.device)?;
            if code.len() == 8 {
                code = match nearby::account_code(&code, at) {
                    Ok(code) => code,
                    Err(miss) => return Ok(Reply::NotFound(miss)),
                };
            }
            let v = api.json("POST", "/v1/connect/link", &json!({"code": code})).map_err(|e| e.say())?;
            return Stick::read(&v["device"]).map(Reply::Paired);
        }
        let mut local = Self::local_sticks();
        if self.device.is_empty() {
            direct::signed_out();
            return Ok(Reply::Devices(local));
        }
        // Publish LAN results first. A slow or failed account session
        // cannot prevent sending to a stick on this network.
        if !local.is_empty() { nearby(local.clone()); }
        let api = cloud::account::session(&self.base, &self.device)?;
        let v = get(&api, DEVICES)?;
        let devices = v["devices"].as_array().ok_or_else(bad_reply)?;
        let sticks = devices.iter().map(Stick::read).collect::<Result<_, _>>()?;
        // A stick paired with this ZigZag is the account's too, with no
        // second code: it's linked here, and one that's somewhere else
        // answers through the account.
        if DIRECT && let Some(token) = api.session() {
            direct::account(&self.base, email, &token);
            for stick in &mut local {
                stick.online = stick.near || direct::relayed(&stick.id);
                stick.link = direct::link_of(&stick.id);
            }
        }
        Ok(Reply::Devices(Self::merge(sticks, local)))
    }
}

#[derive(Default)]
pub(super) struct Panel {
    email: String,
    sticks: Vec<Stick>,
    pub(super) code: String,
    /// The stick's address, asked for once looking hasn't found it.
    address: Option<String>,
    /// Its field is unfolded.
    address_open: bool,
    /// The last try to pair reached no stick (see `nearby::Miss`).
    unreached: bool,
    /// `error` only says what to try next in pairing: not said in red.
    advice: bool,
    /// Its heading, if it has one of its own.
    heading: Option<String>,
    /// What the picture of the stick shows with it.
    screen: setup::Screen,
    confirm: Option<Install>,
    adding: bool,
    listed: bool,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    pub(super) refresh: Option<Instant>,
    /// The request under way only asks for status: if it fails, ask again.
    asks_status: bool,
    pub(super) error: Option<String>,
    paired: Option<String>,
    /// The stick the person is being asked whether to forget.
    forgetting: Option<String>,
    /// Shown without an account.
    local: bool,
    // Server device IDs are unique. Profile IDs survive renames.
    machines: std::collections::BTreeMap<String, String>,
    pairing_machine: Option<String>,
    legacy_machine: Option<String>,
    connecting_until: Option<Instant>,
    files: std::collections::BTreeMap<String, files::Files>,
    history: std::collections::BTreeMap<String, transfer::History>,
    /// By stick: the designs left for it while it was off that it then
    /// refused, each with why, until dismissed.
    refused: std::collections::BTreeMap<String, Vec<(String, String)>>,
    /// The one of those just learned of, for the status line.
    pub(super) news: Option<String>,
}

impl Panel {
    fn assign(&mut self, id: &str, machine: &str) {
        let local = self.sticks.iter().find(|s| s.id == id).and_then(|s| s.local_id.clone());
        let ids = [Some(id), local.as_deref()];
        for key in ids.into_iter().flatten() {
            self.machines.insert(key.to_owned(), machine.to_owned());
        }
        store(|v| {
            for key in ids.into_iter().flatten() {
                v["connect"][key] = machine.into();
            }
        });
    }

    fn machine_for(&self, stick: &Stick) -> Option<&String> {
        stick.local_id.as_ref().and_then(|id| self.machines.get(id))
            .or_else(|| self.machines.get(&stick.id))
    }

    fn matches(&self, stick: &Stick, machine: &str) -> bool {
        self.machine_for(stick).is_some_and(|id| id == machine)
    }

    fn remember_assignments(&mut self) {
        // Migrate an existing account-only assignment to the local ID.
        // A choice made offline wins when the account comes back.
        for stick in &self.sticks {
            let Some(local) = &stick.local_id else { continue };
            let Some(machine) = self.machine_for(stick).cloned() else { continue };
            for id in [local, &stick.id] {
                if self.machines.get(id) != Some(&machine) {
                    self.machines.insert(id.clone(), machine.clone());
                    store(|v| v["connect"][id] = machine.clone().into());
                }
            }
        }
    }

    fn paired_machine(&self, id: &str) -> bool {
        self.sticks.iter().any(|d| self.matches(d, id))
    }

    /// Keep verified device IDs for the Document field between visits to
    /// Send and Settings. Never keep an unfinished code in the field.
    pub(super) fn dismiss(&mut self) {
        for files in self.files.values_mut() {
            files.dismiss();
        }
        for history in self.history.values_mut() {
            history.open = false;
        }
        self.code.clear();
        self.address = None;
        self.address_open = false;
        self.confirm = None;
        self.adding = false;
        if self.pairing_machine.is_none() {
            self.paired = None;
            self.connecting_until = None;
        }
    }

    fn updating(&self) -> bool {
        self.sticks.iter().any(|s| s.ota.active())
    }

    fn connecting(&self, stick: &Stick) -> bool {
        !stick.online
            && self.paired.as_ref() == Some(&stick.id)
            && self
                .connecting_until
                .is_some_and(|until| Instant::now() < until)
    }

    /// The address given for the stick, unless it's folded away.
    fn given(&self) -> Option<&str> {
        self.address.as_deref().filter(|a| self.address_open && !a.trim().is_empty())
    }

    /// It reads as one, or none is given.
    fn address_reads(&self) -> bool {
        self.given().is_none_or(|a| nearby::address(a).is_some())
    }

    fn start(&mut self, ctx: &egui::Context, login: Login, code: Option<String>) {
        let (asks_status, error) = (code.is_none(), self.error.take());
        let email = self.email.clone();
        let at = self.given().and_then(nearby::address);
        self.run(ctx, move |nearby| login.request(&email, code, at.as_deref(), nearby));
        self.asks_status = asks_status;
        if asks_status {
            // (What went wrong stays said until the stick answers.)
            self.error = error;
        }
    }

    fn run(
        &mut self,
        ctx: &egui::Context,
        request: impl FnOnce(&dyn Fn(Vec<Stick>)) -> Result<Reply, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.asks_status = false;
        self.error = None;
        self.unreached = false;
        self.advice = false;
        self.heading = None;
        self.screen = setup::Screen::Code;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let reply = request(&|local| {
                let _ = tx.send(Ok(Reply::Nearby(local)));
                ctx.request_repaint();
            });
            let _ = tx.send(reply);
            ctx.request_repaint();
        });
    }

    /// A design left for a stick that was off can be refused long after it
    /// was sent, with nobody waiting for the answer.
    fn look_for_refusals(&mut self) {
        for stick in &self.sticks {
            let now: Vec<(String, String)> = direct::refusals(&stick.id)
                .into_iter()
                .map(|(job, path, why)| (job, transfer::refusal(&why, &path)))
                .collect();
            let had = self.refused.insert(stick.id.clone(), now).unwrap_or_default();
            if let Some(new) = self.refused[&stick.id].iter().find(|r| !had.contains(r)) {
                self.news = Some(new.1.clone());
            }
        }
    }

    fn files_busy(&self, id: &str) -> bool {
        self.files.get(id).is_some_and(files::Files::busy)
    }

    fn update_local(&mut self, ctx: &egui::Context, login: Login, badges_only: bool) {
        // A badge has no periodic refresh. Once populated, only drain
        // outstanding work. Never reschedule a dormant status deadline.
        if badges_only && self.listed && self.pending.is_none() {
            for files in self.files.values_mut() {
                files.poll();
            }
            return;
        }
        self.poll(ctx);
        let due = self.refresh.map_or(self.error.is_none(), |t| t <= Instant::now());
        if self.pending.is_none() && due && !(badges_only && self.listed) {
            self.start(ctx, login, None);
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        for files in self.files.values_mut() {
            files.poll();
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(bad_reply()),
            };
            let result = match result {
                Ok(Reply::NotFound(miss)) => {
                    if miss.ask_address {
                        self.address.get_or_insert_default();
                    }
                    self.unreached = miss.unreached;
                    self.advice = true;
                    self.heading = miss.title;
                    self.screen = miss.screen;
                    Err(miss.why)
                }
                other => other,
            };
            if !matches!(result, Ok(Reply::Nearby(_))) {
                self.pending = None;
                self.refresh = Some(Instant::now() + Duration::from_secs(15));
            }
            match result {
                Ok(Reply::Nearby(local)) => {
                    // Keep merged rows under their account IDs during a refresh
                    // so file operations and transfer progress stay attached.
                    for stick in local {
                        if let Some(s) = self.sticks.iter_mut().find(|s| {
                            s.id == stick.id || s.local_id.as_ref() == Some(&stick.id)
                        }) {
                            s.near = stick.near;
                            s.online = stick.online || (s.account && s.online && self.error.is_none());
                        } else {
                            self.sticks.push(stick);
                        }
                    }
                    // The final result may already be queued in the same frame.
                    ctx.request_repaint();
                    return;
                }
                // (Made an error above.)
                Ok(Reply::NotFound(_)) => {}
                Ok(Reply::Updating) => {
                    self.refresh = Some(Instant::now() + Duration::from_secs(2));
                }
                Ok(Reply::Devices(sticks)) => {
                    // The first guided build remembered setup but had no
                    // assignments. Migrate only a single, unambiguous stick.
                    if let Some(machine) = self.legacy_machine.take()
                        && let [stick] = sticks.as_slice()
                        && self.machines.is_empty()
                    {
                        self.assign(&stick.id, &machine);
                    }
                    self.sticks = sticks;
                    self.look_for_refusals();
                    self.remember_assignments();
                    self.listed = true;
                    self.error = None;
                    if self
                        .sticks
                        .iter()
                        .any(|s| self.connecting(s) || s.ota.active())
                    {
                        self.refresh = Some(Instant::now() + Duration::from_secs(2));
                    } else {
                        self.connecting_until = None;
                    }
                }
                Ok(Reply::Paired(stick)) => {
                    self.sticks.retain(|s| s.id != stick.id);
                    self.legacy_machine = None;
                    if let Some(machine) = self.pairing_machine.take() {
                        self.assign(&stick.id, &machine);
                    }
                    self.connecting_until =
                        (!stick.online).then(|| Instant::now() + Duration::from_secs(20));
                    self.paired = Some(stick.id.clone());
                    self.sticks.insert(0, stick);
                    self.adding = false;
                    self.code.clear();
                    self.address = None;
                    self.address_open = false;
                    self.refresh = Some(Instant::now() + Duration::from_secs(2));
                }
                Err(e) => {
                    self.pairing_machine = None;
                    self.connecting_until = None;
                    if self.asks_status {
                        for stick in &mut self.sticks {
                            stick.online = stick.near;
                        }
                    }
                    self.error = Some(e);
                    // A lost POST response is ambiguous. Reconcile from the stick's
                    // queue, never repeat the command automatically.
                    // Asking for status again is safe, and finds the
                    // connection once it's back.
                    let wait = if self.updating() {
                        Some(5)
                    } else {
                        self.asks_status.then_some(15)
                    };
                    self.refresh = wait.map(|s| Instant::now() + Duration::from_secs(s));
                }
            }
        }
        if let Some(until) = self.connecting_until {
            if until <= Instant::now() {
                self.connecting_until = None;
            } else {
                ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
            }
        }
        if (self.code.is_empty() || self.updating())
            && let Some(when) = self.refresh
        {
            ctx.request_repaint_after(when.saturating_duration_since(Instant::now()));
        }
    }
}

fn settings_title(ui: &mut egui::Ui) {
    settings::group(ui, NAME, true);
    setup::landing_link(ui, tr("What is ZigZag Connect?"));
    ui.add_space(12.);
}

/// What may help when no stick was reached, on one line: the Mac's switch
/// that may be why, and the stick's address, whose field this folds away
/// and opens ([`address_field`]; it isn't used while it's away). Whether
/// it was opened just now.
fn ways(ui: &mut egui::Ui, panel: &mut Panel) -> bool {
    let permission = cfg!(target_os = "macos") && panel.error.is_some() && panel.unreached;
    if !permission && panel.address.is_none() {
        return false;
    }
    let mut opened = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.;
        if permission {
            let link = ui.scope(|ui| super::underlined_on(ui, tr("Local Network Permission"), 0.0));
            // (macOS has no address for the page itself.)
            link.response.on_hover_text(tr("System Settings opens at Privacy & Security. Open Local Network there."));
            if link.inner {
                super::open_local_network();
            }
        }
        if panel.address.is_none() {
            return;
        }
        // As the link beside it looks, with an arrow for its fold.
        let p = pal_ui(ui);
        let (text, arrow) = (tr("Manual Address"), 10.);
        let mut format = text_format(11.5, p.secondary);
        format.underline = egui::Stroke::new(1.0, p.secondary);
        let words = ui.painter().layout_job(egui::text::LayoutJob::single_section(text.to_owned(), format));
        let size = words.size() + Vec2::new(3. + arrow, 0.);
        let (r, fold) = ui.allocate_exact_size(size, egui::Sense::click());
        let open = panel.address_open;
        fold.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, text));
        let color = if fold.has_focus() { p.text } else { p.secondary };
        ui.painter().galley(r.left_top(), words, color);
        let at = egui::Rect::from_center_size(Pos2::new(r.right() - arrow / 2., r.center().y), Vec2::splat(arrow));
        crate::icons::paint(ui.painter(), at, if open { Icon::ChevronDown } else { Icon::ChevronRight }, color);
        if fold.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            panel.address_open = !open;
            opened = !open;
        }
    });
    opened
}

/// The stick's address, for while its fold is open.
fn address_field(ui: &mut egui::Ui, address: &mut String, margin: egui::Margin, enabled: bool, opened: bool) {
    let field = ui.add_enabled(
        enabled,
        egui::TextEdit::singleline(address)
            .id_salt("device-address")
            .hint_text("192.168.1.23")
            .char_limit(80)
            .margin(margin)
            .desired_width(177.0),
    );
    field.widget_info(|| {
        let mut info = egui::WidgetInfo::text_edit(enabled, "", address.as_str(), "192.168.1.23");
        info.label = Some(tr("Address").to_owned());
        info
    });
    if opened {
        field.request_focus();
    }
}

/// What went wrong, or what to try next, under a heading: `title` (and its
/// size) unless it has its own.
fn said(ui: &mut egui::Ui, panel: &Panel, title: Option<(&str, f32)>) {
    let Some(error) = &panel.error else { return };
    let p = pal_ui(ui);
    if let Some((title, size)) = title {
        ui.label(egui::RichText::new(panel.heading.as_deref().unwrap_or(title)).size(size).strong());
    }
    ui.colored_label(if panel.advice { p.text } else { p.error }, error);
}

fn pair_form(ui: &mut egui::Ui, panel: &mut Panel, busy: bool) -> Option<String> {
    if panel.error.is_some() && panel.advice {
        said(ui, panel, Some((tr("Pair a stick"), egui::TextStyle::Body.resolve(ui.style()).size)));
    } else {
        ui.strong(tr("Pair a stick"));
        ui.label(tr("With the screen facing you and the USB plug pointing down, hold BOOT, the button on the left, for two seconds and let go. Then enter the eight digits it shows."));
    }
    let opened = ways(ui, panel);
    ui.add_space(4.);
    if panel.address_open && let Some(address) = &mut panel.address {
        settings::row(ui, tr("Address"), |ui, _| {
            address_field(ui, address, egui::Margin::symmetric(4, 2), !busy, opened);
        });
    }
    settings::row(ui, tr("Code"), |ui, label| {
        ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut panel.code)
                .font(egui::TextStyle::Monospace)
                .desired_width(110.0),
        )
        .labelled_by(label);
        let code = pairing_code(&panel.code);
        if crate::dialog::primary(ui, tr("Pair"), !busy && code.is_some() && panel.address_reads()).clicked() {
            code
        } else {
            None
        }
    })
}

fn stick_image(ctx: &egui::Context) -> egui::TextureHandle {
    // Use the same poppy as the sample document on the stick's LCD.
    let poppy = include_str!("connect/Poppy.svg")
        .split_once('>')
        .unwrap()
        .1
        .split("</svg>")
        .next()
        .unwrap();
    let svg = include_str!("connect/connect-stick.svg").replace("<!--DESIGN-->", poppy);
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
    let sz = tree.size().to_int_size();
    let mut pix = resvg::tiny_skia::Pixmap::new(sz.width(), sz.height()).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pix.as_mut(),
    );
    let image = egui::ColorImage::from_rgba_premultiplied(
        [sz.width() as usize, sz.height() as usize],
        pix.data(),
    );
    ctx.load_texture("connect-stick", image, egui::TextureOptions::LINEAR)
}

impl Studio {
    /// Browse sends saved designs independently of the open document.
    /// Prefer its machine when supported, otherwise use a verified pairing
    /// (online first). Never redirect an open or active Skitch job.
    pub(crate) fn browse_send_machine(&self) -> Option<&str> {
        if self.sends_by_window() || self.offers_connect() {
            return self.send_profile().map(|p| p.id.as_str());
        }
        if self.machine.open || self.machine.sent.is_some() {
            return None;
        }
        let panel = &self.wlan.connect;
        panel
            .sticks
            .iter()
            .filter_map(|stick| {
                let profile = self.ws.machines.find(panel.machine_for(stick)?)?;
                (profile.link != Some("skitch") && profile.format.is_some_and(|ext| ext != "pen"))
                    .then_some((stick.online, profile.id.as_str()))
            })
            .min_by_key(|(online, _)| !*online)
            .map(|(_, id)| id)
    }

    pub(super) fn connect_format(&self) -> Option<&'static str> {
        self.send_profile()?.format.filter(|ext| *ext != "pen")
    }

    pub(crate) fn offers_connect(&self) -> bool {
        self.direct_link() != Some("skitch")
            && (self.connect_format().is_some()
                || matches!(self.direct_link(), Some("brother-usb" | "brother-wlan"))
                || self
                    .send_profile()
                    .is_some_and(|p| p.based_on.as_deref().unwrap_or(&p.id) == "necchi-nch01ax"))
    }

    /// With no account, the sticks paired on this network are still here.
    pub(super) fn connect_local(&mut self) -> Login {
        let panel = &mut self.wlan.connect;
        if !panel.email.is_empty() || !panel.local {
            *panel = Panel {
                local: true,
                machines: serde_json::from_value(stored()["connect"].clone()).unwrap_or_default(),
                ..Default::default()
            };
        }
        Login::local()
    }

    fn connect_login(&mut self) -> Option<Login> {
        let a = self.account.signed_in()?;
        if self.wlan.connect.email != a.email {
            let saved = stored();
            let legacy_machine = if !cfg!(test)
                && saved["connect"].is_null()
                && crate::dock::config_file("connect-introduction-seen").is_some_and(|p| p.exists())
                && self.offers_connect()
            {
                self.send_profile().map(|p| p.id.clone())
            } else {
                None
            };
            self.wlan.connect = Panel {
                email: a.email,
                machines: serde_json::from_value(saved["connect"].clone()).unwrap_or_default(),
                legacy_machine,
                ..Default::default()
            };
        }
        Some(Login {
            base: self.account.base.clone().or_else(crate::share::server)?,
            device: a.device,
        })
    }

    pub(crate) fn paired_machine(&self, id: &str) -> bool {
        self.wlan.connect.paired_machine(id)
    }

    pub(super) fn has_connect_stick(&self) -> bool {
        self.send_profile()
            .is_some_and(|p| self.paired_machine(&p.id))
    }

    pub(super) fn connect_target(
        &mut self,
        id: &str,
    ) -> Result<(Login, String, &'static str), String> {
        let login = match self.connect_login() {
            Some(login) => login,
            None if self.wlan.connect.sticks.iter().any(|s| s.near) => self.connect_local(),
            None => return Err(tr("Sign In").to_owned()),
        };
        let stick = self
            .wlan
            .connect
            .sticks
            .iter()
            .find(|s| {
                s.id == id
                    && (s.online || s.holds())
                    && !s.ota.active()
                    && !self.wlan.connect.files_busy(id)
                    && self
                        .send_profile()
                        .is_some_and(|p| self.wlan.connect.matches(s, &p.id))
            })
            .ok_or_else(|| tr("Not connected").to_owned())?;
        let ext = self
            .connect_format()
            .ok_or_else(|| tr("Machine Settings…").to_owned())?;
        Ok((login, stick.name.clone(), ext))
    }

    pub(crate) fn settings_connect(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let login = if self.account.signed_in().is_none() {
            if !DIRECT {
                self.wlan.connect = Default::default();
                ui.horizontal(settings_title);
                ui.label(tr("Sign in to pair a stick and see its status."));
                return;
            }
            self.connect_local()
        } else if let Some(login) = self.connect_login() {
            login
        } else {
            ui.horizontal(settings_title);
            ui.label(crate::share::no_server());
            return;
        };
        let selected = self
            .send_profile()
            .filter(|_| self.offers_connect())
            .map(|p| p.id.clone());
        let snap = self.wlan.snapshot();
        let transferring = snap.sending.is_some() || snap.ejecting;
        let panel = &mut self.wlan.connect;
        panel.poll(&ctx);
        let busy = panel.pending.is_some();
        let mut refresh = false;
        let has_sticks = !panel.sticks.is_empty();
        ui.horizontal(|ui| {
            settings_title(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_sticks {
                    let add = crate::theme::icon_control(
                        ui,
                        Icon::Plus,
                        tr("Pair a stick"),
                        panel.adding,
                        crate::theme::ROW_H,
                    )
                    .on_hover_text(tr("Pair a stick"));
                    if add.clicked() && panel.pairing_machine.is_none() {
                        panel.adding = !panel.adding;
                        panel.code.clear();
                        panel.address = None;
                        panel.address_open = false;
                    }
                }
                if busy {
                    ui.spinner();
                } else {
                    refresh = ui.button(tr("Refresh")).clicked();
                }
            });
        });
        let mut assignment = None;
        let mut install = None;
        let mut dismissed = None;
        // Asked of a stick paired here: out of the account, back in it,
        // or forgotten by this ZigZag.
        let mut asked: Option<(String, fn(&str) -> Result<(), String>)> = None;
        let mut forgetting = panel.forgetting.take();
        if !panel
            .sticks
            .iter()
            .any(|s| s.showing_update(&panel.confirm))
        {
            panel.confirm = None;
        }
        for stick in &panel.sticks {
            ui.separator();
            let connecting = panel.connecting(stick);
            let files_busy = panel.files_busy(&stick.id);
            ui.push_id(("firmware", &stick.id), |ui| {
                settings::row(ui, tr("Device"), |ui, _| {
                    ui.strong(&stick.name);
                    if panel.error.is_some() && !stick.near {
                        ui.weak("—");
                    } else if connecting {
                        ui.spinner().on_hover_text(tr("Connecting…"));
                    } else if stick.online {
                        let (dot, response) =
                            ui.allocate_exact_size(egui::vec2(10., 14.), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot.center(), 4., crate::sew::GOOD);
                        if stick.near {
                            ui.weak(tr("On this network"));
                        } else {
                            response.on_hover_text(tr("Online"));
                        }
                    }
                    // (Its own key is here: this ZigZag can let go of it.)
                    if stick.own && forgetting.as_deref() != Some(&stick.id) {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(!busy && !transferring && !files_busy, egui::Button::new(tr("Forget…"))).clicked() {
                                forgetting = Some(stick.id.clone());
                            }
                        });
                    }
                });
                if forgetting.as_deref() == Some(&stick.id) {
                    settings::row(ui, "", |ui, _| {
                        ui.label(tr("Forget this stick? Sending to it again takes pairing again."));
                        if ui.add_enabled(!busy, egui::Button::new(tr("Forget"))).clicked() {
                            asked = Some((stick.id.clone(), direct::forget));
                            forgetting = None;
                        }
                        if ui.button(tr("Cancel")).clicked() {
                            forgetting = None;
                        }
                    });
                }
                if let Some(refused) = panel.refused.get(&stick.id).filter(|r| !r.is_empty()) {
                    settings::row(ui, "", |ui, _| {
                        ui.vertical(|ui| {
                            for (_, why) in refused {
                                ui.colored_label(pal_ui(ui).error, why);
                            }
                            if ui.button(tr("Dismiss")).clicked() {
                                dismissed = Some(stick.id.clone());
                            }
                        });
                    });
                }
                // What the account has to do with it: linked by ZigZag
                // itself when it was paired, with no second code.
                if stick.link != Link::None {
                    settings::row(ui, tr("Account"), |ui, _| {
                        let (said, button, act): (&str, &str, fn(&str) -> Result<(), String>) = match stick.link {
                            Link::Linked(_) => (tr("Linked"), tr("Unlink"), direct::unlink),
                            Link::Linking => (tr("Linking…"), "", direct::relink),
                            Link::Failed => (tr("Couldn’t link the stick."), tr("Try Again"), direct::relink),
                            _ => (tr("Not linked"), tr("Link"), direct::relink),
                        };
                        ui.label(said).on_hover_text(match stick.link {
                            Link::Linked(_) => tr("Reachable through your account when it isn't on this network"),
                            _ => tr("Reachable on this network only"),
                        });
                        if !button.is_empty() && ui.add_enabled(!busy, egui::Button::new(button)).clicked() {
                            asked = Some((stick.id.clone(), act));
                        }
                    });
                }
                if let Some(request) = stick.firmware_row(
                    ui,
                    panel.error.as_deref(),
                    busy || transferring || files_busy,
                    &mut panel.confirm,
                ) {
                    install = Some(request);
                }
            });
            settings::row(ui, tr("Machine"), |ui, label| {
                let current = panel.machine_for(stick)
                    .and_then(|id| self.ws.machines.find(id));
                egui::ComboBox::from_id_salt(("connect-machine", &stick.id))
                    .selected_text(crate::machines::machine_value(
                        egui::RichText::new(current.map_or(tr("None chosen"), |m| m.name.as_str())),
                        current.is_some(),
                    ))
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .width(260.)
                    .show_ui(ui, |ui| {
                        for profile in self.ws.machines.yours().into_iter().filter(|p| {
                            p.link != Some("skitch") && p.format.is_some_and(|f| f != "pen")
                        }) {
                            if crate::machines::machine_choice(
                                ui,
                                &profile.name,
                                current.is_some_and(|m| m.id == profile.id),
                                panel.paired_machine(&profile.id),
                            )
                            .clicked()
                            {
                                assignment = Some((stick.id.clone(), profile.id.clone()));
                            }
                        }
                    })
                    .response
                    .labelled_by(label);
            });
            panel.files.entry(stick.id.clone()).or_default().show(
                ui,
                stick,
                &login,
                refresh,
                transferring,
            );
            panel
                .history
                .entry(stick.id.clone())
                .or_default()
                .show(ui, stick, &login, refresh);
        }
        if let Some((id, machine)) = assignment {
            panel.assign(&id, &machine);
        }
        // Offline sticks stay paired. Don't flash an empty form during the first lookup.
        let form = panel.adding || (!has_sticks && (panel.listed || panel.error.is_some()));
        // (What to try next in pairing is said in the form.)
        if panel.confirm.is_none() && !(form && panel.advice) {
            said(ui, panel, None);
        }
        let pair = if form {
            ui.separator();
            pair_form(ui, panel, busy)
        } else {
            None
        };
        let due = panel
            .refresh
            .map_or(panel.error.is_none(), |t| t <= Instant::now());
        panel.forgetting = forgetting;
        if let Some(id) = dismissed {
            direct::dismiss_refusals(&id);
            panel.refused.remove(&id);
        }
        if let Some((id, act)) = asked {
            // (Then the list again, as it now stands.)
            let email = panel.email.clone();
            panel.run(&ctx, move |nearby| {
                act(&id)?;
                login.request(&email, None, None, nearby)
            });
        } else if let Some(request) = install {
            if let Some(stick) = panel.sticks.iter_mut().find(|s| s.id == request.id) {
                stick.ota.begin();
                panel.run(&ctx, move |_| request.submit(login));
            }
        } else if !busy
            && (pair.is_some() || refresh || (due && (panel.code.is_empty() || panel.updating())))
        {
            if pair.is_some() {
                panel.pairing_machine = selected;
            }
            panel.start(&ctx, login, pair);
        }
    }

    fn send_to_stick(&mut self, ctx: egui::Context, id: String) -> Result<(), String> {
        if crate::teach::rehearse::stops_at("a design sent to a machine") || self.teach.acting() {
            return Err(tr("Cancel").into());
        }
        let (login, label, ext) = self.connect_target(&id)?;
        self.require_plan().map_err(|e| couldnt_write(true, &e))?;
        let mut batch = self.connect_batch(&self.wlan.snapshot(), &id);
        let bytes = if batch.checking() {
            Vec::new()
        } else {
            if let Some(e) = self.wlan_problem_shown(None) {
                return Err(e);
            }
            self.fitting_file(ext, None, true)?
        };
        let beside = if batch.checking() {
            Vec::new()
        } else {
            zigzag::formats::companions(&self.ed.design, ext)
        };
        let stem = self.file_stem();
        let name = format!("{}.{ext}", usb::machine_name(&stem));
        let shared = self.wlan.shared.clone();
        let stop = {
            let mut snap = shared.lock().unwrap();
            let stop = snap.begin_send(name.clone(), true)?;
            snap.sending_stick = Some(id.clone());
            snap.checking_receipt = batch.checking();
            stop
        };
        batch
            .entry(0)
            .bind(&id, ext, self.ed.doc.path.as_deref(), self.session.rec);
        std::thread::spawn(move || {
            let report = batch.entry(0);
            report.beside(beside);
            let result = report
                .send(&login, &id, &stem, ext, &bytes, &stop)
                .map(Some);
            let mut s = shared.lock().unwrap();
            s.sending = None;
            s.sending_stick = None;
            s.connect_batch = Some(Arc::new(batch));
            s.sent = Some(Sent {
                finished: Instant::now(),
                to: Dest::Stick(id),
                label,
                name,
                result,
            });
            ctx.request_repaint();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_stick_is_available_before_a_failed_account_lookup_finishes() {
        let ctx = egui::Context::default();
        let mut panel = Panel { asks_status: true, ..Default::default() };
        panel.assign("local", "machine");
        let (tx, rx) = mpsc::channel();
        panel.pending = Some(rx);
        let local = Stick { id: "local".into(), near: true, online: true, ..Default::default() };
        tx.send(Ok(Reply::Nearby(vec![local]))).unwrap();
        panel.poll(&ctx);
        assert!(panel.pending.is_some() && panel.paired_machine("machine"));
        assert!(panel.sticks[0].online);
        tx.send(Err("offline".into())).unwrap();
        panel.poll(&ctx);
        assert!(panel.pending.is_none() && panel.error.is_some());
        assert!(panel.sticks[0].near && panel.sticks[0].online);
        assert!(panel.paired_machine("machine"));
    }

    #[test]
    fn assignments_follow_a_stick_across_account_changes() {
        let host = Some("desk".to_string());
        let local = Stick { id: "local-test".into(), host: host.clone(), near: true, online: true, ..Default::default() };
        let remote = Stick { id: "remote-test".into(), host, account: true, ..Default::default() };
        for id in [&remote.id, &local.id] {
            let mut panel = Panel::default();
            panel.assign(id, "machine");
            panel.sticks = Login::merge(vec![remote.clone()], vec![local.clone()]);
            assert_eq!(panel.sticks.len(), 1);
            assert!(panel.paired_machine("machine"));
            panel.remember_assignments();
            assert!(panel.matches(&local, "machine"));
            panel.assign(&remote.id, "other");
            assert!(panel.matches(&local, "other"));
            panel.sticks = vec![local.clone()];
            panel.assign(&local.id, "offline-choice");
            panel.sticks = Login::merge(vec![remote.clone()], vec![local.clone()]);
            panel.remember_assignments();
            assert!(panel.paired_machine("offline-choice"));
            assert!(panel.matches(&remote, "offline-choice"));
        }
    }

    #[test]
    fn idle_local_badge_does_not_repaint_an_expired_deadline() {
        let mut panel = Panel {
            listed: true, local: true, refresh: Some(Instant::now() - Duration::from_secs(1)),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        for _ in 0..6 {
            ctx.run_ui(Default::default(), |_| panel.update_local(&ctx, Login::local(), true))
                .textures_delta.clear();
        }
        assert!(panel.pending.is_none());
        assert!(!ctx.has_requested_repaint());
    }

    #[test]
    fn a_stick_thats_off_takes_a_design_only_when_the_account_can_hold_it() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let (mut h, _) = super::super::tests::studio("brother-4x4");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account { email: "alex@example.com".into(), device: "unit".into() });
        s.account.base = Some("http://127.0.0.1:0".into());
        s.wlan.sim_drives = Some(SimDrives::new());
        s.wlan.open = true;
        let panel = &mut s.wlan.connect;
        panel.email = "alex@example.com".into();
        panel.refresh = Some(Instant::now() + Duration::from_secs(60));
        panel.assign("Desk", "brother-4x4");
        panel.sticks.push(Stick { id: "Desk".into(), name: "Desk".into(), own: true, link: Link::Linked(false), ..Default::default() });
        h.run_steps(5);
        let enabled = |h: &egui_kittest::Harness<'_, Studio>| !h.get_all_by_label("Send Design").last().unwrap().accesskit_node().is_disabled();
        h.get_by_label("A design sent now is saved to the stick when it's next online.");
        assert!(h.query_by_label("Online").is_none());
        assert!(enabled(&h));
        assert!(h.state().wlan.connect.sticks[0].holds());
        // EXP needs the live drive to check both the design and its colors.
        h.state_mut().choose_machine(Some("bernina-5-series"));
        h.state_mut().wlan.connect.assign("Desk", "bernina-5-series");
        h.run_steps(4);
        h.get_by_label(transfer::online_for_colors());
        assert!(!enabled(&h));
        h.state_mut().choose_machine(Some("brother-4x4"));
        h.state_mut().wlan.connect.assign("Desk", "brother-4x4");
        // Out of the account (or never in it), there's nowhere to leave one.
        h.state_mut().wlan.connect.sticks[0].link = Link::Apart;
        h.run_steps(3);
        // (A stick that's off says nothing of it: only one that's on is marked.)
        assert!(h.query_by_label("Offline").is_none());
        assert!(h.query_by_label("A design sent now is saved to the stick when it's next online.").is_none());
        assert!(!enabled(&h));
        // And one that's on is sent to as ever.
        let stick = &mut h.state_mut().wlan.connect.sticks[0];
        (stick.link, stick.online) = (Link::Linked(true), true);
        assert!(!stick.holds());
        h.run_steps(3);
        assert!(enabled(&h));
    }

    #[test]
    fn progress_belongs_to_the_active_stick_button() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let (mut h, _) = super::super::tests::studio("brother-4x4");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account {
            email: "alex@example.com".into(),
            device: "unit".into(),
        });
        s.account.base = Some("http://127.0.0.1:0".into());
        s.wlan.sim_drives = Some(SimDrives::new());
        s.wlan.open = true;
        let panel = &mut s.wlan.connect;
        panel.email = "alex@example.com".into();
        panel.refresh = Some(Instant::now() + Duration::from_secs(60));
        for id in ["Desk", "Studio"] {
            panel.assign(id, "brother-4x4");
            panel.sticks.push(Stick {
                id: id.into(),
                name: id.into(),
                firmware: None,
                online: true,
                ..Default::default()
            });
        }
        let shared = s.wlan.shared.clone();
        h.run_steps(5);
        let ready = h.get_all_by_label("Send Design").last().unwrap().rect();
        let stop = {
            let mut snap = shared.lock().unwrap();
            let stop = snap.begin_send("Badge.pes".into(), true).unwrap();
            snap.sending_stick = Some("Studio".into());
            stop
        };
        h.run_steps(5);
        let sending = h.get_by_label("Sending…");
        // As wide as what it says, grown leftward from where it was.
        let now = sending.rect();
        assert_eq!((now.right(), now.top(), now.bottom()), (ready.right(), ready.top(), ready.bottom()));
        assert!(now.width() > ready.width() + 10.);
        assert_eq!(
            sending.accesskit_node().role(),
            egui::accesskit::Role::Button
        );
        assert!(sending.rect().contains(egui::pos2(
            sending.rect().center().x,
            h.get_by_label("ZigZag Connect · Studio").rect().top(),
        )));
        assert!(h.get_by_label("ZigZag Connect · Desk").rect().bottom() < sending.rect().top());
        assert!(!stop.requested());
        shared.lock().unwrap().checking_receipt = true;
        h.run_steps(3);
        let checking = h.get_by_label("Checking…").rect();
        assert_eq!((checking.right(), checking.top(), checking.bottom()), (ready.right(), ready.top(), ready.bottom()));
        assert_eq!(
            h.get_by_label("Checking…").accesskit_node().role(),
            egui::accesskit::Role::Button
        );
        assert!(h.query_by_label("Sending…").is_none());

        let entry =
            crate::browse::list(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples"))
                .unwrap()
                .into_iter()
                .find(|e| !e.folder)
                .unwrap();
        h.state_mut().open_file_send(vec![entry; 3]);
        shared.lock().unwrap().checking_receipt = false;
        let progress = h.state().wlan.queue.as_ref().unwrap().progress.clone();
        h.run_steps(5);
        let batch = h.get_by_label("Sending 1/3 · Stop").rect();
        progress.lock().unwrap().done.push(Ok("first.pes".into()));
        h.run_steps(5);
        assert_eq!(h.get_by_label("Sending 2/3 · Stop").rect(), batch);
        h.get_by_label("Sending 2/3 · Stop").click();
        h.run_steps(4);
        assert!(stop.requested());
        h.get_by_label("Stopping…");
    }

    #[test]
    fn status_is_asked_for_again_after_a_failure() {
        let ctx = egui::Context::default();
        let mut panel = Panel::default();
        let answer = |panel: &mut Panel, asks_status, reply| {
            let (tx, rx) = mpsc::channel();
            panel.pending = Some(rx);
            panel.asks_status = asks_status;
            tx.send(reply).unwrap();
            panel.poll(&ctx);
        };
        answer(&mut panel, true, Err("offline".into()));
        assert!(panel.error.is_some() && panel.refresh.is_some());
        answer(&mut panel, true, Ok(Reply::Devices(Vec::new())));
        assert!(panel.error.is_none() && panel.refresh.is_some());
        // A refused pairing code stays said, and isn't tried again.
        answer(&mut panel, false, Err("code".into()));
        assert!(panel.error.is_some() && panel.refresh.is_none());
    }

    #[test]
    fn settings_explains_connect_before_sign_in() {
        use egui_kittest::kittest::Queryable;
        let (mut h, _) = super::super::tests::studio("brother-4x4");
        h.state_mut()
            .open_settings(crate::settings::Section::Connect);
        h.run_steps(5);
        let help = h.get_by_label("What is ZigZag Connect?").rect();
        let title = h
            .get_all_by_label(NAME)
            .map(|n| n.rect())
            .max_by_key(|r| r.right() as i32)
            .unwrap();
        assert!(title.right() < help.left());
        assert!((title.center().y - help.center().y).abs() < 1.);
        if !DIRECT {
            h.get_by_label("Sign in to pair a stick and see its status.");
        }
    }

    #[test]
    fn signed_in_setup_skips_email_and_settings_keeps_one_account() {
        use crate::settings::Section;
        use egui_kittest::kittest::Queryable;
        let (mut h, _) = super::super::tests::studio("brother-4x4");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account {
            email: "alex@example.com".into(),
            device: "unit".into(),
        });
        s.account.base = Some("http://127.0.0.1:0".into());
        s.wlan.sim_drives = Some(SimDrives::new());
        s.wlan.open = true;
        s.wlan.page = Page::Connect;
        s.wlan.shown_page = Page::Connect;
        s.wlan.connect.email = "alex@example.com".into();
        s.wlan.connect.refresh = Some(Instant::now() + Duration::from_secs(60));
        s.wlan.connect.assign("sample", "brother-4x4");
        s.wlan.connect.sticks.push(Stick {
            id: "sample".into(),
            name: "Workshop".into(),
            firmware: Some("0.2.7".into()),
            online: true,
            ..Default::default()
        });
        h.run_steps(5);
        h.get_by_label("Set up ZigZag Connect").click();
        h.run_steps(6);
        h.get_by_label("Continue to pairing").click();
        h.run_steps(6);
        h.get_by_label("Enter the pairing code");
        assert!(h.state().wlan.connect.code.is_empty());
        h.get_by_label("Cancel").click();
        h.run_steps(6);
        h.get_by_label("ZigZag Connect · Workshop");
        assert!(h.query_by_label("Not found").is_none());
        h.state_mut().choose_machine(Some("brother-5x7"));
        h.run_steps(5);
        assert!(h.query_by_label("ZigZag Connect · Workshop").is_none());
        assert!(h.query_by_label("Use ZigZag Connect").is_none(), "it has Wi-Fi");
        let saved = std::mem::take(&mut h.state_mut().wlan.connect.sticks);
        h.state_mut().wlan.connect.listed = true;
        h.state_mut().open_settings(Section::Connect);
        h.run_steps(4);
        h.get_by_label("Pair");
        h.state_mut().wlan.connect.sticks = saved;
        h.run_steps(5);
        assert!(h.query_by_label("Pair").is_none());
        let help = h.get_by_label("What is ZigZag Connect?").rect();
        let refresh = h
            .get_all_by_label("Refresh")
            .map(|n| n.rect())
            .find(|r| r.y_range().contains(help.center().y))
            .unwrap();
        assert!(help.right() + 12. < refresh.left());
        h.get_by_label("Pair a stick").click();
        h.run_steps(4);
        h.get_by_label("Pair");
        h.get_by_label("alex@example.com");
        assert!(h.query_by_label("Online").is_none());
        h.get_by_label("Firmware");
        assert!(h.query_all_by_label("Machine").count() >= 2);
        assert_eq!(
            h.get_by_label("Files").rect().right(),
            h.get_by_label("History").rect().right()
        );
        assert_eq!(
            h.get_by_label("Manage files…").rect().left(),
            h.get_by_label("View history…").rect().left()
        );
        h.state_mut().wlan.open = false;
        h.state_mut().wlan.connect.sticks[0].online = false;
        h.state_mut().wlan.connect.dismiss();
        h.run_steps(4);
        assert!(h.query_by_label("Pair").is_none());
        h.state_mut().open_settings(Section::Machines);
        h.run_steps(4);
        assert!(h.state().paired_machine("brother-4x4"));
        assert!(!h.state().paired_machine("brother-5x7"));
        h.state_mut().wlan.connect.assign("sample", "brother-5x7");
        h.run_steps(2);
        assert!(!h.state().paired_machine("brother-4x4"));
        assert!(h.state().paired_machine("brother-5x7"));
        h.state_mut().open_settings(Section::General);
        h.run_steps(3);
        assert!(h.state().paired_machine("brother-5x7"));
        h.get_by_label("alex@example.com").click();
        h.run_steps(2);
        assert_eq!(h.state().settings_ui.section, Section::Account);
        h.get_by_label("alex@example.com");
    }

    #[test]
    fn settings_says_what_the_account_has_of_a_stick_and_lets_go_of_it() {
        use crate::settings::Section;
        use egui_kittest::kittest::Queryable;
        let (mut h, _) = super::super::tests::studio("brother-4x4");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account { email: "alex@example.com".into(), device: "unit".into() });
        s.account.base = Some("http://127.0.0.1:0".into());
        s.wlan.connect.email = "alex@example.com".into();
        s.wlan.connect.refresh = Some(Instant::now() + Duration::from_secs(60));
        s.wlan.connect.listed = true;
        let stick = |id: &str, name: &str, link, own| Stick { id: id.into(), name: name.into(), online: true, near: own, link, own, ..Default::default() };
        s.wlan.connect.sticks = vec![
            stick("a", "Workshop", Link::Linked(true), true),
            stick("b", "Spare room", Link::Apart, true),
            // (Through the account's older inbox: nothing of this ZigZag's.)
            Stick { account: true, ..stick("c", "Studio", Link::None, false) },
        ];
        h.state_mut().open_settings(Section::Connect);
        h.run_steps(4);
        // Each stick paired here says where it stands, with the way out.
        // (Not the stick through the older inbox: it has no key here.)
        h.get_by_label("Linked");
        h.get_by_label("Unlink");
        h.get_by_label("Not linked");
        h.get_by_label("Link");
        assert_eq!(h.query_all_by_label("Forget…").count(), 2);
        // Forgetting asks first, and Cancel leaves it be.
        h.query_all_by_label("Forget…").next().unwrap().click();
        h.run_steps(3);
        h.get_by_label("Forget this stick? Sending to it again takes pairing again.");
        assert_eq!(h.query_all_by_label("Forget…").count(), 1);
        h.get_by_label("Cancel").click();
        h.run_steps(3);
        assert!(h.query_by_label("Forget").is_none());
        assert_eq!(h.query_all_by_label("Forget…").count(), 2);
        assert_eq!(h.state().wlan.connect.sticks.len(), 3);
    }

    #[test]
    fn pairing_waits_for_the_stick_and_keeps_the_selected_profile() {
        let ctx = egui::Context::default();
        let mut panel = Panel {
            pairing_machine: Some("brother-4x4".into()),
            ..Default::default()
        };
        let mut stick = Stick {
            id: "unit".into(),
            name: "ZigZag Connect 1ce8".into(),
            firmware: None,
            online: false,
            ..Default::default()
        };
        let receive = |panel: &mut Panel, reply| {
            let (tx, rx) = mpsc::channel();
            tx.send(Ok(reply)).unwrap();
            panel.pending = Some(rx);
            panel.poll(&ctx);
        };
        panel.adding = true;
        receive(&mut panel, Reply::Paired(stick.clone()));
        assert!(!panel.adding);
        assert_eq!(stick.label(), stick.name);
        assert!(panel.matches(&stick, "brother-4x4"));
        assert!(!panel.matches(&stick, "brother-5x7"));
        assert!(panel.connecting(&stick));
        receive(&mut panel, Reply::Devices(vec![stick.clone()]));
        assert!(panel.refresh.unwrap() <= Instant::now() + Duration::from_secs(2));
        stick.online = true;
        receive(&mut panel, Reply::Devices(vec![stick.clone()]));
        assert!(!panel.connecting(&stick));
        assert!(panel.matches(&stick, "brother-4x4"));
        stick.online = false;
        assert!(!panel.connecting(&stick));
        panel.assign(&stick.id, "brother-5x7");
        assert!(!panel.matches(&stick, "brother-4x4"));
        assert!(panel.matches(&stick, "brother-5x7"));
    }

    #[test]
    fn cloud_browse_uses_paired_machine_without_changing_skitch_document() {
        cloud_browse_send(false);
    }

    #[test]
    fn two_cloud_designs_share_one_gzip_transfer_on_batch_firmware() {
        cloud_browse_send(true);
    }

    fn cloud_browse_send(gzip: bool) {
        use egui_kittest::kittest::Queryable;
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let asset = json!({"kind":"design","format":"svg","name":"Flower","id":"a1","etag":"v1"});
        let mut second = asset.clone();
        second["id"] = json!("a2");
        let list = json!({"assets":[asset, second]});
        let (mut h, _) = super::super::tests::studio("brother-skitch");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account {
            email: "test@example.com".into(),
            device: "test".into(),
        });
        s.account.base = Some(base.clone());
        s.library.base = Some(base);
        s.library.open = true;
        s.library.tab = crate::browse::Tab::Cloud;
        s.library.items = Some(cloud::designs::parse_list(&list));
        s.wlan.sim_drives = Some(SimDrives::new());
        let panel = &mut s.wlan.connect;
        panel.email = "test@example.com".into();
        panel.refresh = Some(Instant::now() + Duration::from_secs(60));
        panel.listed = true;
        panel.assign("unit", "brother-4x4");
        panel.sticks.push(Stick {
            id: "unit".into(),
            name: "Desk".into(),
            online: true,
            ..Default::default()
        });
        h.run_steps(5);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run_steps(3);
        h.get_by_label("Send to Device…").click();
        h.run_steps(5);
        assert_eq!(h.state().send_profile().unwrap().id, "brother-4x4");
        assert_eq!(
            h.state().ed.doc.settings.machine.as_deref(),
            Some("brother-skitch")
        );

        let worker = std::thread::spawn(move || {
            let mut size = 0;
            let mut sessions = 0;
            let mut listings = 0;
            let mut downloads = 0;
            let mut uploads = 0;
            let mut confirmed = 0;
            let deadline = Instant::now() + Duration::from_secs(8);
            while confirmed < 2 {
                assert!(Instant::now() < deadline, "second design should be prefetched");
                let mut req = server
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap()
                    .unwrap();
                let reply = match (req.method().as_str(), req.url()) {
                    ("POST", "/v1/session") => {
                        sessions += 1;
                        json!({"token":"unit-test"})
                    }
                    ("GET", "/v1/assets") => list.clone(),
                    ("GET", "/v1/assets/a1" | "/v1/assets/a2") => {
                        downloads += 1;
                        req.respond(tiny_http::Response::from_string(include_str!(
                            "../../../examples/badge.svg"
                        )).with_header(tiny_http::Header::from_bytes(&b"ETag"[..], &b"\"v1\""[..]).unwrap()))
                        .unwrap();
                        continue;
                    }
                    ("GET", "/v1/connect/devices/unit/files") => {
                        listings += 1;
                        json!({"files":[], "guardedWrites":true, "gzipBatch":gzip})
                    }
                    ("PUT", "/v1/connect/devices/unit/batch") if gzip => {
                        assert_eq!(downloads, 2);
                        assert_eq!(uploads, 0);
                        let header = |name: &'static str| req.headers().iter()
                            .find(|h| h.field.equiv(name)).unwrap().value.as_str();
                        assert_eq!(header("Content-Type"), "application/gzip");
                        let mut files: Value = serde_json::from_str(header("X-ZigZag-Files")).unwrap();
                        let mut compressed = Vec::new();
                        std::io::Read::read_to_end(req.as_reader(), &mut compressed).unwrap();
                        let mut decoded = Vec::new();
                        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&compressed[..]), &mut decoded).unwrap();
                        assert_eq!(compressed[3], 0);
                        assert!(compressed.len() < decoded.len());
                        size = decoded.len()/2;
                        assert!(decoded.starts_with(b"#PES") && decoded[size..].starts_with(b"#PES"));
                        for (i, path) in ["Flower.pes", "Flower-2.pes"].iter().enumerate() {
                            assert_eq!(files[i], json!({"path":path,"if_sha256":"absent","size":size}));
                            files[i]["id"] = json!(format!("one.{i}"));
                        }
                        uploads += 1;
                        json!({"jobs":files})
                    }
                    ("GET", "/v1/connect/devices/unit") if gzip => {
                        confirmed = 2;
                        json!({"jobs":[
                            {"id":"one.0","path":"Flower.pes","size":size,"state":"done"},
                            {"id":"one.1","path":"Flower-2.pes","size":size,"state":"done"}
                        ]})
                    }
                    ("PUT", url) => {
                        assert!(!gzip);
                        assert_eq!(uploads, confirmed, "only one outstanding write");
                        let name = ["Flower.pes", "Flower-2.pes"][uploads];
                        assert_eq!(url, format!(
                            "/v1/connect/devices/unit/files?path={name}&if_sha256=absent&if_idle=1"
                        ));
                        let mut data = Vec::new();
                        std::io::Read::read_to_end(req.as_reader(), &mut data).unwrap();
                        assert!(data.starts_with(b"#PES"));
                        size = data.len();
                        uploads += 1;
                        json!({"job":{"id":uploads.to_string(),"state":"queued"}})
                    }
                    ("GET", "/v1/connect/devices/unit") => {
                        // Hold the first receipt until the second download starts.
                        let state = if downloads == 2 {
                            confirmed = uploads;
                            "done"
                        } else {
                            "queued"
                        };
                        let path = ["Flower.pes", "Flower-2.pes"][uploads - 1];
                        json!({"jobs":[
                            {"id":uploads.to_string(),"state":state,"path":path,"size":size}
                        ]})
                    }
                    route => panic!("Unexpected request {route:?}"),
                };
                req.respond(tiny_http::Response::from_string(reply.to_string()))
                    .unwrap();
            }
            assert_eq!(uploads, if gzip { 1 } else { 2 });
            assert_eq!(sessions, 2, "one Cloud session and one Connect session");
            assert_eq!(listings, 1);
            assert_eq!(downloads, 2);
        });
        h.get_by_label("Send Design").click();
        for _ in 0..400 {
            h.run_steps(1);
            if h.state().wlan.queue.as_ref().is_some_and(|q| q.all_sent()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        worker.join().unwrap();
        assert!(h.state().wlan.queue.as_ref().unwrap().all_sent());
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        assert!(!h.state().browse_send_open());
        assert_eq!(h.state().send_profile().unwrap().id, "brother-skitch");
        assert_eq!(
            h.state().ws.machines.current.as_deref(),
            Some("brother-skitch")
        );
    }

    #[test]
    fn a_stick_not_found_is_asked_for_by_its_address() {
        use egui_kittest::kittest::Queryable;
        let (mut h, _) = super::super::tests::studio("brother-4x4");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account { email: "alex@example.com".into(), device: "unit".into() });
        s.account.base = Some("http://127.0.0.1:0".into());
        s.wlan.sim_drives = Some(SimDrives::new());
        s.wlan.open = true;
        s.wlan.page = Page::Connect;
        s.wlan.shown_page = Page::Connect;
        s.wlan.connect.email = "alex@example.com".into();
        s.wlan.connect.refresh = Some(Instant::now() + Duration::from_secs(60));
        h.run_steps(5);
        h.get_by_label("Set up ZigZag Connect").click();
        h.run_steps(6);
        h.get_by_label("Continue to pairing").click();
        h.run_steps(6);
        assert!(h.query_by_label("Manual Address").is_none(), "only once it's needed");
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(Reply::NotFound(nearby::Miss { title: Some("Nowhere".into()), why: "Couldn't find it".into(), ask_address: true, unreached: true, screen: setup::Screen::Missing }))).unwrap();
        let s = h.state_mut();
        s.wlan.connect.code = "12345678".into();
        s.wlan.connect.pending = Some(rx);
        s.wlan.setup.pairing = true;
        h.run_steps(6);
        // In place of the instructions, with the code close under it.
        let below = h.get_by_label("Couldn't find it").rect().bottom();
        let fields = |h: &egui_kittest::Harness<'_, Studio>| h.get_all_by_role(egui::accesskit::Role::TextInput).map(|n| n.rect()).filter(|r| r.top() > below).collect::<Vec<_>>();
        h.get_by_label("Nowhere");
        assert!(h.query_by_label("Enter the pairing code").is_none());
        let code = fields(&h);
        assert_eq!(code.len(), 1, "{code:?}");
        // (Only a Mac has the permission, and the link to it.)
        assert_eq!(h.query_by_label("Local Network Permission").is_some(), cfg!(target_os = "macos"));
        // The address is folded away over the code, and opens in place.
        let fold = h.get_by_label("Manual Address").rect();
        assert!(fold.top() >= below && (0. ..20.).contains(&(code[0].top() - fold.bottom())), "{below} {fold:?} {code:?}");
        h.get_by_label("Manual Address").click();
        h.run_steps(4);
        let mut open = fields(&h);
        open.sort_by(|a, b| a.top().total_cmp(&b.top()));
        // On a line of its own, with room above and below it.
        assert!(open.len() == 2 && open[0].top() - fold.bottom() >= 8. && open[1].top() - open[0].bottom() >= 10., "{fold:?} {open:?}");
        assert_eq!((open[0].left(), open[0].width()), (open[1].left(), open[1].width()), "as wide as the code");
        if let Some(link) = h.query_by_label("Local Network Permission") {
            assert!((link.rect().center().y - fold.center().y).abs() < 3. && fold.left() > link.rect().right(), "on one line");
        }
        assert!(h.state().wlan.connect.address_open);
        assert_eq!(h.state().wlan.connect.code, "12345678", "the code is kept for the next try");
        // Every try that reaches nothing says so again, link and all; one
        // that found the stick has no use for it.
        for unreached in [true, false, true] {
            let (tx, rx) = mpsc::channel();
            tx.send(Ok(Reply::NotFound(nearby::Miss { title: None, why: "Still not".into(), ask_address: false, unreached, screen: setup::Screen::Code }))).unwrap();
            let s = h.state_mut();
            s.wlan.connect.pending = Some(rx);
            s.wlan.setup.pairing = true;
            h.run_steps(6);
            h.get_by_label("Still not");
            h.get_by_label("Enter the pairing code");
            assert_eq!(h.query_by_label("Local Network Permission").is_some(), unreached && cfg!(target_os = "macos"));
        }
        assert!(h.state().wlan.connect.advice, "not said in red");
        assert!(h.state().wlan.connect.address_reads(), "none given: look again");
        h.state_mut().wlan.connect.address = Some("192.168.1".into());
        assert!(!h.state().wlan.connect.address_reads());
        h.state_mut().wlan.connect.address = Some("192.168.1.23".into());
        assert!(h.state().wlan.connect.address_reads());
        assert_eq!(h.state().wlan.connect.given(), Some("192.168.1.23"));
        h.state_mut().wlan.connect.address_open = false;
        assert_eq!(h.state().wlan.connect.given(), None, "folded away, it isn't used");
        h.state_mut().wlan.connect.address_open = true;
        h.run_steps(4);
        // The longest of what it says leaves the address and buttons in view.
        let why = nearby::find(None, &[]).unwrap_err().why;
        h.state_mut().wlan.connect.error = Some(why.clone());
        h.run_steps(6);
        let (said, pair) = (h.get_by_label(&why).rect(), h.get_all_by_label("Pair device").map(|n| n.rect()).max_by(|a, b| a.top().total_cmp(&b.top())).unwrap());
        let screen = h.ctx.content_rect();
        assert!(screen.contains_rect(said) && screen.contains_rect(pair) && said.bottom() < pair.top(), "{said:?} {pair:?} {screen:?}");
        h.get_by_label("Cancel").click();
        h.run_steps(4);
        assert_eq!(h.state().wlan.connect.address, None);
    }

    #[test]
    fn code_and_drive_paths() {
        assert_eq!(pairing_code("abc-23d").as_deref(), Some("ABC23D"));
        assert_eq!(pairing_code("1234 5678").as_deref(), Some("12345678"));
        for invalid in ["", "ABCD", "1234567", "ABCDE0", "ABCDEFG"] {
            assert_eq!(pairing_code(invalid), None);
        }
        assert_eq!(file_path("Badge", "pes", None, &[]).unwrap(), "Badge.pes");
        assert_eq!(
            file_path("Badge", "jef", None, &[json!({"path":"/EMB/Embf/BADGE.JEF"})]).unwrap(),
            "EMB/Embf/Badge-2.jef"
        );
    }

    #[test]
    fn account_link_list_transfer_and_receipt() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!(
            "http://127.0.0.1:{}",
            server.server_addr().to_ip().unwrap().port()
        );
        let worker = std::thread::spawn(move || {
            let stick = json!({"id":"unit-1","name":"Desk","online":true,"firmware":"0.2.7"});
            let auth = json!({"token":"unit-test"});
            // (With sticks paired by this ZigZag itself, the account's relay
            // is asked which of them it has. This server has none.)
            let relay = DIRECT.then(|| ("GET", "/ecp/v1/sticks", json!({"error":"not_found"})));
            for (method, route, reply) in [
                ("POST", "/v1/session", auth.clone()),
                ("POST", "/v1/connect/link", json!({"device":stick})),
                ("POST", "/v1/session", auth.clone()),
                ("GET", "/v1/connect/devices", json!({"devices":[stick]})),
            ].into_iter().chain(relay).chain([
                ("POST", "/v1/session", auth),
                (
                    "GET",
                    "/v1/connect/devices/unit-1/files",
                    json!({"files":[]}),
                ),
                (
                    "POST",
                    "/v1/connect/devices/unit-1/files?path=Test.pes&if_idle=1",
                    json!({"job":{"id":"t","state":"queued"}}),
                ),
                (
                    "GET",
                    "/v1/connect/devices/unit-1",
                    json!({"jobs":[{"id":"t","state":"done","path":"Test.pes","size":4}]}),
                ),
            ]) {
                let mut req = server
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap()
                    .unwrap();
                assert_eq!(req.method().as_str(), method);
                assert_eq!(req.url(), route);
                if route != "/v1/session" {
                    assert!(req.headers().iter().any(|h| h.field.equiv("Authorization")
                        && h.value.as_str() == "Bearer unit-test"));
                }
                let mut body = Vec::new();
                req.as_reader().read_to_end(&mut body).unwrap();
                if route.ends_with("/link") {
                    assert_eq!(
                        serde_json::from_slice::<Value>(&body).unwrap(),
                        json!({"code":"ABC234"})
                    );
                }
                if route.contains("?path=") {
                    assert_eq!(body, b"file");
                }
                let status = if route.contains("?path=") { 202 } else if route.starts_with("/ecp/") { 404 } else { 200 };
                req.respond(
                    tiny_http::Response::from_string(reply.to_string()).with_status_code(status),
                )
                .unwrap();
            }
        });
        let login = Login {
            base,
            device: "unit".into(),
        };
        let Reply::Paired(paired) = login.request("test@example.com", Some("ABC234".into()), None, &|_| {}).unwrap() else {
            panic!()
        };
        assert_eq!(paired.name, "Desk");
        let Reply::Devices(sticks) = login.request("test@example.com", None, None, &|_| {}).unwrap() else {
            panic!()
        };
        assert_eq!(sticks[0].firmware.as_deref(), Some("0.2.7"));
        assert!(sticks[0].online);
        let mut report = transfer::Report::default();
        assert_eq!(
            report
                .send(
                    &login,
                    &paired.id,
                    "Test",
                    "pes",
                    b"file",
                    &SendStop::default()
                )
                .unwrap(),
            "Test.pes"
        );
        worker.join().unwrap();
    }

    fn run_cloud_queue(busy_first: bool) -> (usize, usize, usize, usize) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let assets: Vec<_>=(0..1000).map(|i| json!({"kind":"design","format":"svg","name":format!("F{i}"),"id":format!("a{i}"),"etag":"v1"})).collect();
        let list = json!({"assets":assets});
        let (mut h, _) = crate::wlan::tests::studio("brother-4x4");
        let s = h.state_mut();
        s.account.file().account = Some(crate::account::Account {
            email: "test@example.com".into(),
            device: "test".into(),
        });
        s.account.base = Some(base.clone());
        s.library.base = Some(base);
        s.wlan.sim_drives = Some(SimDrives::new());
        let panel = &mut s.wlan.connect;
        panel.email = "test@example.com".into();
        panel.refresh = Some(Instant::now() + Duration::from_secs(60));
        panel.listed = true;
        panel.assign("unit", "brother-4x4");
        panel.sticks.push(Stick {
            id: "unit".into(),
            name: "Desk".into(),
            online: true,
            ..Default::default()
        });
        s.open_cloud_send(
            cloud::designs::parse_list(&list)
                .into_iter()
                .take(8)
                .collect(),
        );
        let server = Arc::new(server);
        let stop = server.clone();
        let worker = std::thread::spawn(move || {
            let mut listing = 0;
            let mut batches = 0;
            let mut downloads = 0;
            let mut jobs = vec![];

            while let Some(mut req) = server.recv_timeout(Duration::from_secs(4)).unwrap() {
                let url = req.url().to_owned();
                let mut status = 200;
                let reply = match (req.method().as_str(), url.as_str()) {
                    ("POST", "/v1/session") => json!({"token":"test"}),
                    ("GET", "/v1/assets") => {
                        listing += 1;
                        list.clone()
                    }
                    ("GET", url) if url.starts_with("/v1/assets/") => {
                        downloads += 1;
                        if busy_first && batches >= 1 && url.ends_with("/a1") {
                            status = 404;
                            json!({"error":{"code":"not_found","message":"missing"}})
                        } else {
                            req.respond(
                                tiny_http::Response::from_string(include_str!(
                                    "../../../examples/badge.svg"
                                ))
                                .with_header(
                                    tiny_http::Header::from_bytes(&b"ETag"[..], &b"\"v1\""[..])
                                        .unwrap(),
                                ),
                            )
                            .unwrap();
                            continue;
                        }
                    }
                    ("GET", "/v1/connect/devices/unit/files") => {
                        json!({"files":[],"guardedWrites":true,"gzipBatch":true})
                    }
                    ("PUT", "/v1/connect/devices/unit/batch") => {
                        batches += 1;
                        let mut payload = Vec::new();
                        std::io::Read::read_to_end(req.as_reader(), &mut payload).unwrap();
                        if batches == 1 && busy_first {
                            status = 409;
                            json!({"error":{"code":"busy","message":"device busy"}})
                        } else {
                            let h = req
                                .headers()
                                .iter()
                                .find(|h| h.field.equiv("X-ZigZag-Files"))
                                .unwrap()
                                .value
                                .as_str();
                            jobs = serde_json::from_str::<Vec<Value>>(h).unwrap();
                            for (i, j) in jobs.iter_mut().enumerate() {
                                j["id"] = json!(format!("{batches}.{i}"));
                                j["state"] = json!("done");
                            }
                            json!({"jobs":jobs})
                        }
                    }
                    ("GET", "/v1/connect/devices/unit") => json!({"jobs":jobs}),
                    _ => panic!("Unexpected {}", url),
                };
                req.respond(
                    tiny_http::Response::from_string(reply.to_string()).with_status_code(status),
                )
                .unwrap();
            }
            (listing, downloads, batches)
        });
        let mut count = 0;
        for _ in 0..if busy_first { 2 } else { 1 } {
            s.start_queue(&egui::Context::default(), Dest::Stick("unit".into()))
                .unwrap();
            let start = Instant::now();
            while s.wlan.snapshot().sending.is_some() {
                assert!(start.elapsed() < Duration::from_secs(15));
                std::thread::sleep(Duration::from_millis(5));
            }
            let p = s.wlan.queue.as_ref().unwrap().progress.lock().unwrap();
            count = p.done.iter().filter(|r| r.is_ok()).count();
        }
        stop.unblock();
        let (listing, downloads, batches) = worker.join().unwrap();
        (listing, downloads, batches, count)
    }

    #[test]
    fn cloud_batch_reads_the_catalog_once() {
        let (lists, downloads, batches, confirmed) = run_cloud_queue(false);
        assert_eq!((downloads, batches, confirmed), (8, 1, 8));
        assert_eq!(lists, 1);
    }

    #[test]
    fn retry_busy_and_one_missing_asset() {
        let (lists, downloads, _, confirmed) = run_cloud_queue(true);
        assert_eq!((lists, downloads), (2, 16));
        assert_eq!(
            confirmed, 7,
            "one missing design should not keep the six later ones stopped indefinitely"
        );
    }

    #[test]
    fn paired_janome_file_menu() {
        let (mut h, _) = crate::wlan::tests::studio("janome-550e");
        let s = h.state_mut();
        let panel = &mut s.wlan.connect;
        panel.assign("unit", "janome-550e");
        panel.sticks.push(Stick {
            id: "unit".into(),
            name: "Desk".into(),
            online: true,
            ..Default::default()
        });
        assert!(s.offers_connect() && s.has_connect_stick());
        assert_eq!(s.connect_format(), Some("jef"));
        assert!(s.action_enabled(crate::commands::Action::SendToMachine));
        s.send_action();
        assert!(
            s.wlan.open,
            "a paired file-only profile cannot open the Send window via the File action"
        );
    }
}
