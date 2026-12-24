//! Straight to a stick on this network, sealed end to end: no account
//! and no server between. A stick paired here answers the same calls the
//! server does, so sending and the file list don't care which they have.
use super::*;
use super::nearby::{self, Miss, Out};
use std::collections::BTreeMap;
use zigzag_ecp::{self as ecp, Carrier, Refused, Session, net, store::Store};

/// A stick that answered on this network.
#[derive(Clone)]
pub(super) struct Near {
    pub(super) info: net::Info,
    address: String,
    /// This ZigZag holds its key.
    pub(super) paired: bool,
}

#[derive(Default)]
struct State {
    store: Option<Store>,
    near: BTreeMap<String, Near>,
    /// The server's name for a stick, to the stick's own.
    alias: BTreeMap<String, String>,
    /// The session open with each stick, when it was last used, and
    /// whether it was opened through the relay.
    kept: BTreeMap<String, (ecp::Kept, Instant, bool)>,
    account: Account,
}

/// What the signed-in account adds: its relay, which carries the same
/// sealed messages to a stick that isn't on this network. A stick paired
/// here is linked to the account by this ZigZag itself, so it is paired
/// once: there's no second code for the account.
#[derive(Default)]
struct Account {
    /// Stable across session renewal, distinct for each account and server.
    scope: String,
    /// The relay's address and the account's session with it.
    relay: Option<(String, String)>,
    /// The sticks the account has linked, and whether each is connected.
    linked: BTreeMap<String, bool>,
    /// A requested link (None) or the time of its last failed attempt.
    /// Explicit requests and retries belong only to this account.
    tried: BTreeMap<String, Option<Instant>>,
    /// Not to be asked again until then: the server has no relay to offer
    /// ([`AGAIN`]), or didn't answer as it should ([`SOON`]).
    wait: Option<Instant>,
}

/// How long before asking again for what didn't work.
const AGAIN: Duration = Duration::from_secs(600);

/// And after a refusal that's likely to pass (a server error, too many
/// requests, a session that's just run out).
const SOON: Duration = Duration::from_secs(30);

/// Whether the relay's refusal is that there's none for this account, and
/// not that something went wrong this time.
fn no_relay(e: &Refused) -> bool {
    matches!(e.code.as_str(), "not_found" | "404" | "account_needed" | "refused" | "403" | "upgrade_required")
}

/// How a stick is reached.
#[derive(Clone, PartialEq, Debug)]
enum Way {
    /// On this network, at this address.
    Near(String),
    /// Through the account's relay: its address and the session.
    Relay(String, String),
    /// Linked, but not connected to the relay now: a design is sealed
    /// and left there for it, and nothing else can be asked of it.
    Held(String, String),
}

thread_local! {
    /// The stick had let go of the session this request was made in.
    static LOST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static STATE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Mutex::default);

fn file() -> Option<PathBuf> {
    (!cfg!(test)).then(|| crate::dock::config_file("connect-key.json")).flatten()
}

impl State {
    /// This ZigZag's key and the sticks it's paired with. Made the first
    /// time it's needed; a file that can't be read is left alone.
    fn store(&mut self) -> Result<&mut Store, String> {
        if self.store.is_none() {
            let saved = file().filter(|p| p.exists());
            self.store = Some(match saved {
                Some(path) => std::fs::read_to_string(path).ok().and_then(|t| Store::from_json(&t)).ok_or_else(bad_reply)?,
                None => Store::new().map_err(|e| e.to_string())?,
            });
        }
        Ok(self.store.as_mut().unwrap())
    }

    /// The paired sticks' IDs, each with the address it had.
    fn known(&mut self) -> Vec<(String, String)> {
        self.store().map(|st| st.sticks.iter().filter_map(|p| Some((p.id.clone(), p.address.clone()?))).collect()).unwrap_or_default()
    }

    fn save(&mut self) -> Result<(), String> {
        let (Some(path), Some(store)) = (file(), &self.store) else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        crate::session::write_private(&path, &store.to_json()).map_err(|e| e.to_string())
    }
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The server's `id` for a stick is now known to be the stick `ecp`,
/// which the account calls `label`: it keeps that name without one too.
pub(super) fn same(id: &str, ecp: &str, label: &str) {
    let mut s = state();
    s.alias.insert(id.to_owned(), ecp.to_owned());
    if let Ok(store) = s.store()
        && let Some(p) = store.stick_mut(ecp)
        && p.label.as_deref() != Some(label)
    {
        p.label = Some(label.chars().take(64).collect());
        let _ = s.save();
    }
}

/// The sticks on this network now: those that announce themselves, and
/// the paired ones still at the address they had.
pub(super) fn look(wait: Duration) -> Vec<Near> {
    // (A test never asks the network.)
    let mut addresses = if cfg!(test) { Vec::new() } else { net::discover(wait) };
    let known = state().known();
    for (_, address) in &known {
        if !addresses.contains(address) {
            addresses.push(address.clone());
        }
    }
    let asked: Vec<_> = addresses
        .into_iter()
        .map(|address| std::thread::spawn(move || net::describe(&Out, &address).ok().map(|info| (info, address))))
        .collect();
    let found: Vec<(net::Info, String)> = asked.into_iter().filter_map(|t| t.join().ok().flatten()).collect();
    let mut s = state();
    let mut near = BTreeMap::new();
    let mut moved = false;
    for (info, address) in found {
        let paired = match s.store().ok().and_then(|st| st.stick_mut(&info.id)) {
            Some(p) => {
                if p.address.as_deref() != Some(&address) {
                    p.address = Some(address.clone());
                    moved = true;
                }
                true
            }
            None => false,
        };
        near.entry(info.id.clone()).or_insert(Near { info, address, paired });
    }
    if moved {
        let _ = s.save();
    }
    s.near = near.clone();
    near.into_values().collect()
}

/// This ZigZag's sticks, each by its own name and the one it announces,
/// and its firmware when it's on this network now.
pub(super) fn paired(wait: Duration) -> Vec<(String, String, String, Option<String>)> {
    let near = look(wait);
    let mut s = state();
    let Ok(store) = s.store() else {
        return Vec::new();
    };
    let firmware = |id: &str| near.iter().find(|n| n.info.id == id).map(|n| n.info.firmware.clone());
    store.sticks.iter().map(|p| (p.id.clone(), p.name.clone(), p.label.clone().unwrap_or_else(|| p.name.clone()), firmware(&p.id))).collect()
}

/// Nobody is signed in: only the sticks on this network.
pub(super) fn signed_out() {
    state().account = Account::default();
}

/// Whether the stick, away from this network, answers through the account.
pub(super) fn relayed(id: &str) -> bool {
    let s = state();
    let ecp = s.alias.get(id).map_or(id, String::as_str);
    s.account.relay.is_some() && s.account.linked.get(ecp) == Some(&true)
}

/// The sticks paired here that the account hasn't linked, of those on
/// this network now and not tried lately: `(id, key, address, name)`.
fn unlinked(s: &mut State, now: Instant) -> Vec<(String, [u8; 32], String, String)> {
    let State { account, near, store: Some(store), .. } = s else {
        return Vec::new();
    };
    near.values().filter_map(|n| {
        let id = &n.info.id;
        if !n.paired || account.linked.contains_key(id) {
            return None;
        }
        let p = store.stick(id)?;
        match account.tried.get(id) {
            Some(Some(t)) if now.duration_since(*t) < AGAIN => return None,
            None if !p.auto_link => return None,
            _ => {}
        }
        Some((id.clone(), p.key, n.address.clone(), p.label.clone().unwrap_or_else(|| p.name.clone())))
    }).collect()
}

/// Signed in, with `token` the account's session at `base`: learns which
/// sticks the account reaches through its relay. Only a fresh pairing or
/// a request for this account can initiate a link.
pub(super) fn account(base: &str, email: &str, token: &str) {
    let relay = net::Relay { http: &Out, base: format!("{}/ecp", base.trim_end_matches('/')), token: token.to_owned() };
    let scope = cloud::fonts::sha256_hex(format!("{}\n{}", relay.base, email.trim().to_lowercase()).as_bytes());
    {
        let mut s = state();
        if s.account.scope != scope {
            s.account = Account { scope: scope.clone(), ..Account::default() };
        }
        if s.account.wait.is_some_and(|t| Instant::now() < t) {
            return;
        }
    }
    let listed = match relay.sticks() {
        Ok(listed) => listed,
        // (Not reached just now: what was known stands.)
        Err(e) if e.code == "unreachable" => return,
        Err(e) => {
            let mut s = state();
            if s.account.scope == scope {
                // A server with no relay, or an account it won't serve:
                // nothing is reached through it. Anything else is this
                // one answer's trouble, and what was known stands.
                let none = no_relay(&e);
                s.account.wait = Some(Instant::now() + if none { AGAIN } else { SOON });
                if none {
                    s.account.relay = None;
                    s.account.linked.clear();
                }
            }
            return;
        }
    };
    let (wanted, waiting) = {
        let mut s = state();
        if s.account.scope != scope {
            return;
        }
        s.account.wait = None;
        s.account.relay = Some((relay.base.clone(), relay.token.clone()));
        s.account.linked = listed.into_iter().map(|(id, _, online)| (id, online)).collect();
        if s.store().is_err() {
            return;
        }
        let wanted = unlinked(&mut s, Instant::now());
        let State { account, store, .. } = &mut *s;
        let Account { linked, tried, .. } = account;
        tried.retain(|id, _| !linked.contains_key(id));
        let mut changed = false;
        let mut waiting = Vec::new();
        if let Some(store) = store {
            for p in &mut store.sticks {
                if linked.contains_key(&p.id) {
                    changed |= p.auto_link;
                    p.auto_link = false;
                    if !p.waiting.is_empty() {
                        waiting.push(p.id.clone());
                    }
                }
            }
        }
        if changed && s.save().is_err() {
            return;
        }
        (wanted, waiting)
    };
    for id in waiting {
        collect(&relay, &id, None);
    }
    for (id, theirs, address, name) in wanted {
        let key = {
            let mut s = state();
            if s.account.scope != scope {
                return;
            }
            let Ok(store) = s.store() else { return };
            let Some(p) = store.stick_mut(&id).filter(|p| p.key == theirs) else { continue };
            // Consume the one-time permission before handing over a link.
            // A restart, another login or removal on another computer must
            // never silently replace an existing link.
            p.auto_link = false;
            let key = store.key.clone();
            if s.save().is_err() {
                s.account.tried.insert(id, Some(Instant::now()));
                continue;
            }
            key
        };
        let linked = link(&relay, &key, &id, &theirs, &address, &name);
        let mut s = state();
        if s.account.scope != scope {
            return;
        }
        if linked.is_ok() {
            s.account.tried.remove(&id);
            s.account.linked.insert(id, false);
        } else {
            s.account.tried.insert(id, Some(Instant::now()));
        }
    }
}

/// Hands the stick a link to the account, inside a session on this
/// network: it then keeps a connection of its own to the relay.
fn link(relay: &net::Relay, key: &ecp::AppKey, id: &str, theirs: &[u8; 32], address: &str, name: &str) -> Result<(), Refused> {
    let (to, token) = relay.link_token(name)?;
    // (Only ever the relay the account is at.)
    if !same_relay(&to, &relay.base) {
        return Err(Refused::new("bad_reply"));
    }
    let carrier = net::Local { http: &Out, address: address.to_owned() };
    let mut session = Session::open(&carrier as &dyn Carrier, key, id, theirs)?;
    session.ask("cloud.link", json!({"relay": to, "token": token}), b"").map(|_| ())
}

/// What the signed-in account has to do with the stick.
pub(super) fn link_of(id: &str) -> Link {
    link_in(&mut state(), id)
}

fn link_in(s: &mut State, id: &str) -> Link {
    let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
    if s.account.relay.is_none() {
        return Link::None;
    }
    if let Some(&online) = s.account.linked.get(&ecp) {
        return Link::Linked(online);
    }
    let here = s.near.get(&ecp).is_some_and(|n| n.paired);
    let tried = s.account.tried.get(&ecp).copied();
    match s.store().ok().and_then(|st| st.stick(&ecp)) {
        Some(_) if matches!(tried, Some(Some(_))) => Link::Failed,
        Some(p) if here && (p.auto_link || tried.is_some()) => Link::Linking,
        Some(_) => Link::Apart,
        None => Link::None,
    }
}

/// Takes the stick out of the account: the relay forgets it (its link
/// stops working there, wherever the stick is), and the stick is told
/// too when it's on this network. It isn't linked again unasked.
pub(super) fn unlink(id: &str) -> Result<(), String> {
    let (ecp, relay, near, key, theirs) = {
        let mut s = state();
        let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
        let relay = s.account.relay.clone().ok_or_else(|| tr("Sign In").to_owned())?;
        let near = s.near.get(&ecp).filter(|n| n.paired).map(|n| n.address.clone());
        let store = s.store()?;
        let theirs = store.stick(&ecp).ok_or_else(bad_reply)?.key;
        (ecp, relay, near, store.key.clone(), theirs)
    };
    let relay = net::Relay { http: &Out, base: relay.0, token: relay.1 };
    match relay.call("DELETE", &format!("/v1/sticks/{ecp}"), None) {
        // (Not there: it's out of the account already.)
        Ok(_) => {}
        Err(e) if matches!(e.code.as_str(), "not_linked" | "not_found") => {}
        Err(e) => return Err(tr!("Couldn't reach zigzag.diy ({error}).", error = e.code)),
    }
    if let Some(address) = near {
        let carrier = net::Local { http: &Out, address };
        if let Ok(mut session) = Session::open(&carrier as &dyn Carrier, &key, &ecp, &theirs) {
            let _ = session.ask("cloud.unlink", json!({}), b"");
        }
    }
    let mut s = state();
    s.account.tried.remove(&ecp);
    s.account.linked.remove(&ecp);
    s.kept.remove(&ecp);
    if let Some(p) = s.store()?.stick_mut(&ecp) {
        p.auto_link = false;
    }
    s.save()
}

/// The stick may be linked to the account again, the next time it's
/// found on this network.
pub(super) fn relink(id: &str) -> Result<(), String> {
    let mut s = state();
    let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
    s.store()?.stick(&ecp).ok_or_else(bad_reply)?;
    s.account.tried.insert(ecp, None);
    Ok(())
}

/// This ZigZag lets go of the stick: its key here is thrown away, and the
/// stick is told to drop this ZigZag's when it can be reached. Sending to
/// it again takes pairing again. (The account's link is the account's:
/// see [`unlink`].)
pub(super) fn forget(id: &str) -> Result<(), String> {
    let (ecp, way, key, theirs) = {
        let mut s = state();
        let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
        let way = way(&s, &ecp);
        let store = s.store()?;
        let theirs = store.stick(&ecp).ok_or_else(bad_reply)?.key;
        (ecp, way, store.key.clone(), theirs)
    };
    if let Some(way) = way {
        let stick = Stick { key, id: ecp.clone(), theirs, way };
        stick.with_carrier(|carrier| {
            if let Ok(mut session) = Session::open(carrier, &stick.key, &stick.id, &stick.theirs) {
                let _ = session.ask("apps.remove", json!({"app": "self"}), b"");
            }
        });
    }
    let mut s = state();
    s.kept.remove(&ecp);
    s.alias.retain(|_, to| *to != ecp);
    if let Some(n) = s.near.get_mut(&ecp) {
        n.paired = false;
    }
    s.store()?.sticks.retain(|p| p.id != ecp);
    s.save()
}

fn same_relay(told: &str, base: &str) -> bool {
    // (A test's relay has no certificate, and a stick takes only https.)
    told == base || (cfg!(test) && told.strip_prefix("https://") == base.strip_prefix("http://"))
}

/// Whether this ZigZag is paired with any stick itself.
pub(super) fn any() -> bool {
    state().store().is_ok_and(|s| !s.sticks.is_empty())
}

fn said(e: Refused) -> String {
    match e.code.as_str() {
        "bad_code" => tr("That code isn't the one on the stick. Check it and try again.").into(),
        "pairing_closed" => tr("The stick isn't showing a code. With the screen facing you and the USB plug pointing down, hold BOOT, the button on the left, for two seconds and try again.").into(),
        "locked" | "rate_limited" => tr("Too many tries. Wait a minute, then try the code the stick shows now.").into(),
        "unreachable" => unreachable(),
        _ => e.to_string(),
    }
}

fn unreachable() -> String {
    tr("Couldn't reach the stick on this network.").into()
}

/// Pairs with the stick on this network that's showing a code, and
/// returns its own name and the one it announces. The code never leaves
/// this computer. `at` is its address, if the person gave one.
pub(super) fn pair(code: &str, at: Option<&str>) -> Result<(String, String, String), Miss> {
    let known = state().known();
    let (info, address) = nearby::find(at, &known)?;
    let stick = Near { info, address, paired: false };
    let key = state().store()?.key.clone();
    let carrier = net::Local { http: &Out, address: stick.address.clone() };
    let theirs = ecp::pair(&carrier, &key, &stick.info.id, code, "ZigZag").map_err(said)?;
    let mut s = state();
    s.store()?.paired(&stick.info.id, theirs, &stick.info.name, Some(stick.address.clone()));
    s.save()?;
    let paired = Near { paired: true, ..stick };
    s.near.insert(paired.info.id.clone(), paired.clone());
    Ok((paired.info.id, paired.info.name, paired.info.firmware))
}

/// How the stick is reached now: on this network first, and through the
/// account's relay when it's linked and connected there.
fn way(s: &State, ecp: &str) -> Option<Way> {
    if let Some(near) = s.near.get(ecp).filter(|n| n.paired) {
        return Some(Way::Near(near.address.clone()));
    }
    let (base, token) = s.account.relay.as_ref()?;
    match s.account.linked.get(ecp)? {
        true => Some(Way::Relay(base.clone(), token.clone())),
        false => Some(Way::Held(base.clone(), token.clone())),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Seals `bytes` as `path` for the stick and leaves it with the relay:
/// the relay's name for it. What opens its receipt is saved before it
/// goes, with a number the stick takes only once.
fn leave(relay: &net::Relay, ecp: &str, path: &str, bytes: &[u8]) -> Result<String, Refused> {
    let (key, theirs, number, scope) = {
        let mut s = state();
        let scope = s.account.scope.clone();
        let store = s.store().map_err(|_| Refused::new("failed"))?;
        let key = store.key.clone();
        let p = store.stick_mut(ecp).ok_or_else(|| Refused::new("refused"))?;
        let number = ecp::job_number(now_ms(), p.last_job);
        p.last_job = number;
        (key, p.key, number, scope)
    };
    let job = ecp::make_job(&key, ecp, &theirs, path, bytes, number)?;
    {
        let mut s = state();
        let p = s.store().ok().and_then(|st| st.stick_mut(ecp))
            .filter(|p| p.key == theirs).ok_or_else(|| Refused::new("refused"))?;
        if p.waiting.iter().any(|w| w.name.eq_ignore_ascii_case(path)) {
            return Err(Refused::new("exists"));
        }
        p.waiting.push(ecp::store::Waiting {
            id: String::new(), key: job.key, number, name: path.to_owned(),
            account: Some(scope), size: Some(bytes.len()),
        });
        if s.save().is_err() {
            if let Some(p) = s.store.as_mut().and_then(|st| st.stick_mut(ecp)) {
                p.waiting.pop();
            }
            return Err(Refused::new("failed"));
        }
    }
    // Only an explicit rejection rules out delivery. The relay assigns
    // the ID, so a lost reply cannot be reconciled by uploading again.
    let result = relay.leave(ecp, &job.bytes);
    let uncertain = || Refused::new("unconfirmed");
    let mut s = state();
    let p = s.store().ok().and_then(|st| st.stick_mut(ecp))
        .filter(|p| p.key == theirs).ok_or_else(uncertain)?;
    let at = p.waiting.iter().position(|w| w.number == number).ok_or_else(uncertain)?;
    match &result {
        Ok(id) if !id.is_empty() => p.waiting[at].id.clone_from(id),
        Err(e) if e.relay && matches!(e.code.as_str(),
            "unauthorized" | "account_needed" | "not_linked" | "not_found" |
            "too_large" | "rate_limited" | "upgrade_required" | "bad_request") => {
            p.waiting.remove(at);
        }
        _ => return Err(uncertain()),
    }
    s.save().map_err(|_| uncertain())?;
    result
}

/// Reads what became of the designs left for the stick: one it has taken
/// is done (or failed) by its own sealed word, never the relay's.
fn collect(relay: &net::Relay, ecp: &str, only: Option<&str>) {
    let waiting = {
        let mut s = state();
        let scope = s.account.scope.clone();
        s.store().ok().and_then(|st| st.stick(ecp)).map(|p| {
            p.waiting.iter().filter(|w| !w.id.is_empty()
                && only.is_none_or(|id| id == w.id)
                && w.account.as_ref().is_none_or(|a| *a == scope)).cloned().collect::<Vec<_>>()
        }).unwrap_or_default()
    };
    for w in waiting {
        let (held, receipt) = match relay.left(ecp, &w.id) {
            Ok(answer) => answer,
            Err(e) if e.relay && matches!(e.code.as_str(), "not_found" | "404") => {
                ("missing_receipt".to_owned(), None)
            }
            Err(_) => continue,
        };
        let outcome = match held.as_str() {
            "held" => continue,
            "done" => match receipt.as_deref().and_then(|r| ecp::open_receipt(&w.key, ecp, w.number, r)) {
                Some(v) if v["ok"] == true => Ok(v["path"].as_str().unwrap_or(&w.name).to_owned()),
                Some(v) => Err(v["error"].as_str().unwrap_or("failed").to_owned()),
                // (Not the stick's word: it can't be called sent.)
                None => Err("invalid_receipt".to_owned()),
            },
            other => Err(other.to_owned()),
        };
        let mut s = state();
        let Some(p) = s.store().ok().and_then(|st| st.stick_mut(ecp)) else { continue };
        let Some(at) = p.waiting.iter().position(|x| x.id == w.id && x.number == w.number) else {
            continue;
        };
        let before = p.clone();
        p.waiting.remove(at);
        // (A name it has, whoever put it there: the next isn't given it.)
        match &outcome {
            Ok(path) => p.has(path),
            Err(code) if code == "exists" => p.has(&w.name),
            Err(_) => {}
        }
        let mut job = match outcome {
            Ok(path) => json!({"id": w.id, "type": "send", "path": path, "state": "done"}),
            Err(code) if code == "missing_receipt" =>
                json!({"id": w.id, "type": "send", "path": w.name, "state": "unconfirmed"}),
            // (Nobody was waiting for the answer: said until it's dismissed.)
            Err(code) => json!({"id": w.id, "type": "send", "path": w.name, "state": "failed", "error": code, "unseen": true}),
        };
        if let Some(size) = w.size {
            job["size"] = json!(size);
        }
        p.sent(job);
        if s.save().is_err() {
            // (Not written down: read again the next time.)
            if let Some(p) = s.store.as_mut().and_then(|st| st.stick_mut(ecp)) {
                *p = before;
            }
            continue;
        }
        drop(s);
        if held != "missing_receipt" {
            let _ = relay.take_back(ecp, &w.id);
        }
    }
}

/// The stick's sends as the server would list them: those waiting for it
/// at the relay, then what it has confirmed.
fn jobs(s: &mut State, ecp: &str) -> Vec<Value> {
    let (waiting, done) = s.store().ok().and_then(|st| st.stick(ecp)).map(|p| (p.waiting.clone(), p.done.clone())).unwrap_or_default();
    let mut jobs: Vec<Value> = waiting
        .iter()
        .rev()
        .map(|w| {
            let status = if w.id.is_empty() { "unconfirmed" } else { "held" };
            let mut job = json!({"id": w.id, "type": "send", "path": w.name, "state": status});
            if let Some(size) = w.size {
                job["size"] = json!(size);
            }
            job
        })
        .collect();
    jobs.extend(done);
    jobs
}

/// The designs left for the stick while it was off that it then refused,
/// not yet dismissed: `(job, path, why)`.
pub(super) fn refusals(id: &str) -> Vec<(String, String, String)> {
    let mut s = state();
    let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
    let Some(p) = s.store().ok().and_then(|st| st.stick(&ecp)) else { return Vec::new() };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    p.done.iter().filter(|j| j["unseen"] == true).map(|j| (text(&j["id"]), text(&j["path"]), text(&j["error"]))).collect()
}

/// The person has read of those: they're the history's from now on.
pub(super) fn dismiss_refusals(id: &str) {
    let mut s = state();
    let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
    if let Some(p) = s.store().ok().and_then(|st| st.stick_mut(&ecp)) {
        for job in p.done.iter_mut().filter_map(Value::as_object_mut) {
            job.remove("unseen");
        }
        let _ = s.save();
    }
}

/// What the stick has on it, as it has just listed it.
fn note_names(ecp: &str, listing: &Value) {
    let Some(files) = listing["files"].as_array() else { return };
    let names: Vec<String> =
        files.iter().filter_map(|f| Some(f["path"].as_str()?.trim_start_matches('/').to_owned())).collect();
    let mut s = state();
    if let Some(p) = s.store().ok().and_then(|st| st.stick_mut(ecp)).filter(|p| p.names != names) {
        p.names = names;
        let _ = s.save();
    }
}

/// The stick called `id` (by the server, or by itself), when it's paired
/// here and can be reached: its calls then go to the stick itself, sealed,
/// straight to it on this network or else through the account's relay.
pub(super) fn api(id: &str) -> Option<Api> {
    let mut s = state();
    let ecp = s.alias.get(id).cloned().unwrap_or_else(|| id.to_owned());
    let way = way(&s, &ecp)?;
    let store = s.store().ok()?;
    let stick = Stick { key: store.key.clone(), id: ecp.clone(), theirs: store.stick(&ecp)?.key, way };
    Some(Api::through("http://stick", Arc::new(stick)))
}

/// One paired stick, answering what the server would for it.
struct Stick {
    key: ecp::AppKey,
    id: String,
    theirs: [u8; 32],
    way: Way,
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = |n: usize| b.get(n).and_then(|c| (*c as char).to_digit(16));
        if b[i] == b'%' && let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2)) {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A drive the machine or computer is reading is asked again every two
/// seconds, for a minute and a half: a computer can read a stick that's
/// just changed for most of a minute.
fn patience() -> impl FnMut() -> bool {
    let mut left = 45;
    move || {
        left -= 1;
        std::thread::sleep(Duration::from_secs(2));
        left > 0
    }
}

fn refuse(status: u16, code: &str, message: String) -> (u16, Vec<u8>) {
    (status, json!({"error": {"code": code, "message": message}}).to_string().into_bytes())
}

pub(super) fn file_listing(reply: &Value) -> Value {
    json!({"files": reply["files"]})
}

impl Stick {
    /// What carries this stick's messages, for as long as `f` runs.
    fn with_carrier<T>(&self, f: impl FnOnce(&dyn Carrier) -> T) -> T {
        match &self.way {
            Way::Near(address) => f(&net::Local { http: &Out, address: address.clone() }),
            Way::Relay(base, token) | Way::Held(base, token) => {
                let relay = net::Relay { http: &Out, base: base.clone(), token: token.clone() };
                f(&relay.to(&self.id))
            }
        }
    }

    /// What the stick said no with, as the server would put it. `sure`
    /// is whether nothing can have been written.
    fn refused(&self, e: Refused, sure: bool) -> (u16, Vec<u8>) {
        if e.code == "no_session" {
            LOST.set(true);
        }
        let message: String = match e.code.as_str() {
            "full" | "no_room" => tr("The stick is full. Free up space and try again.").into(),
            "too_large" => tr("Too big to be a machine file.").into(),
            "refused" => tr("The stick no longer knows this computer. Pair it again.").into(),
            "unreachable" => return refuse(if sure { 404 } else { 503 }, "offline", unreachable()),
            // The relay's own word, not the stick's: it isn't connected
            // there, or the account's session there is over.
            _ if e.relay => return refuse(if sure { 404 } else { 503 }, "offline", tr!("Couldn't reach zigzag.diy ({error}).", error = e.code)),
            _ if e.message.is_empty() => e.code.clone(),
            _ => e.message.clone(),
        };
        let status = match e.code.as_str() {
            "busy" | "exists" => 409,
            "digest_mismatch" | "not_found" => 412,
            _ if sure => 400,
            _ => 502,
        };
        refuse(status, &e.code, message)
    }

    fn answer(&self, req: &cloud::Request) -> (u16, Vec<u8>) {
        let path = req.url.strip_prefix("http://stick").unwrap_or(&req.url);
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let field = |name: &str| query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| decode(v)));
        let what = path.strip_prefix(DEVICES).and_then(|p| p.strip_prefix('/')).map(|p| p.split_once('/').map_or("", |(_, rest)| rest));
        if (req.method.as_str(), what) == ("GET", Some("")) {
            if let Way::Relay(base, token) | Way::Held(base, token) = &self.way {
                let relay = net::Relay { http: &Out, base: base.clone(), token: token.clone() };
                collect(&relay, &self.id, field("job").as_deref());
            }
            let jobs = jobs(&mut state(), &self.id);
            return (200, json!({"jobs": jobs}).to_string().into_bytes());
        }
        // A stick that's off is asked nothing: a design is left for it.
        if let Way::Held(base, token) = &self.way {
            let relay = net::Relay { http: &Out, base: base.clone(), token: token.clone() };
            return match (req.method.as_str(), what) {
                // (What's on it can't be read now, but what was when it was
                // last seen is remembered. It never writes over a name
                // that's taken: its receipt then says so.)
                ("GET", Some("files")) => {
                    // Reserve pending names across a batch, even across restarts.
                    let mut s = state();
                    let names = s.store().ok().and_then(|st| st.stick(&self.id))
                        .map(|p| p.waiting.iter().map(|w| &w.name).chain(&p.names).map(|n| json!({"path": n})).collect::<Vec<_>>())
                        .unwrap_or_default();
                    (200, json!({"files": [], "reserved": names, "held": true}).to_string().into_bytes())
                }
                ("PUT" | "POST", Some("files")) => {
                    let (Some(name), Some((_, bytes))) = (field("path"), &req.body) else {
                        return refuse(400, "bad_request", bad_reply());
                    };
                    if field("if_sha256").is_some_and(|d| d != "absent") {
                        return refuse(412, "digest_mismatch", files::changed());
                    }
                    match leave(&relay, &self.id, &name, bytes) {
                        Ok(id) => (202, json!({"job": {"id": id, "state": "held"}}).to_string().into_bytes()),
                        Err(e) if e.code == "unconfirmed" => self.refused(e, false),
                        Err(e) => self.refused(e, true),
                    }
                }
                _ => refuse(404, "offline", tr("Offline").into()),
            };
        }
        // A session is kept between requests: opening one is most of the
        // second a request used to take. One the stick has let go of says
        // so without doing anything, and the request is made again.
        let (local, relay, relayed);
        let carrier: &dyn Carrier = match &self.way {
            Way::Near(address) => {
                local = net::Local { http: &Out, address: address.clone() };
                &local
            }
            Way::Relay(base, token) | Way::Held(base, token) => {
                relay = net::Relay { http: &Out, base: base.clone(), token: token.clone() };
                relayed = relay.to(&self.id);
                &relayed
            }
        };
        // (A session is the stick's, whichever way it was opened: but one
        // opened the other way isn't carried on, so that what's sent on
        // this network never waits on the relay.)
        let far = !matches!(self.way, Way::Near(..));
        let kept = state().kept.remove(&self.id).filter(|(_, at, by)| at.elapsed() < Duration::from_secs(45) && *by == far);
        if let Some((kept, ..)) = kept {
            LOST.set(false);
            let mut session = Session::resume(carrier, kept);
            let reply = self.act(&mut session, req, what, &field);
            if !LOST.get() {
                state().kept.insert(self.id.clone(), (session.keep(), Instant::now(), far));
                return reply;
            }
        }
        let mut session = match Session::open(carrier, &self.key, &self.id, &self.theirs) {
            Ok(s) => s,
            Err(e) => return self.refused(e, true),
        };
        let reply = self.act(&mut session, req, what, &field);
        state().kept.insert(self.id.clone(), (session.keep(), Instant::now(), far));
        reply
    }

    fn act(&self, session: &mut Session, req: &cloud::Request, what: Option<&str>, field: &dyn Fn(&str) -> Option<String>) -> (u16, Vec<u8>) {
        match (req.method.as_str(), what) {
            ("GET", Some("files")) => {
                // Keep ordinary send/rename listings cheap. Manage Files
                // explicitly requests the contents it will confirm against.
                let result = if field("verify").as_deref() == Some("1") {
                    session.patiently("list", json!({"sha256": true}), b"", &mut patience())
                } else {
                    session.ask("list", json!({}), b"")
                };
                match result {
                    // ECP v1 only creates files. Even a verified listing
                    // must not advertise guarded replacement on a resend.
                    Ok(v) => {
                        note_names(&self.id, &v);
                        (200, file_listing(&v).to_string().into_bytes())
                    }
                    Err(e) => self.refused(e, true),
                }
            }
            ("PUT" | "POST", Some("files")) => {
                let (Some(name), Some((_, bytes))) = (field("path"), &req.body) else {
                    return refuse(400, "bad_request", bad_reply());
                };
                // Never emulate replacement by deleting the old design first.
                // The new upload can still fail or lose its connection.
                if field("if_sha256").is_some_and(|d| d != "absent") {
                    return refuse(412, "digest_mismatch", files::changed());
                }
                // (Written once the machine isn't reading: the stick holds
                // the bytes meanwhile.)
                let mut written = false;
                let result = session.put(&name, bytes, &mut patience(), &mut |n| written = n >= bytes.len());
                match result {
                    Ok(()) => {
                        let id = format!("direct-{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
                        let job = json!({"id": id, "type": "send", "path": name, "size": bytes.len(), "state": "done"});
                        let mut s = state();
                        if let Some(p) = s.store().ok().and_then(|st| st.stick_mut(&self.id)) {
                            p.has(&name);
                            p.sent(job);
                            let _ = s.save();
                        }
                        (200, json!({"job": {"id": id}}).to_string().into_bytes())
                    }
                    // Once every byte has gone, a lost answer may be a written file.
                    Err(e) => self.refused(e, !written),
                }
            }
            ("DELETE", Some("verified-delete")) => {
                let (Some(name), Some(digest)) = (field("path"), field("if_sha256")) else {
                    return refuse(400, "bad_request", bad_reply());
                };
                match session.patiently("delete", json!({"path": name, "sha256": digest}), b"", &mut patience()) {
                    Ok(_) => (200, json!({"ok": true}).to_string().into_bytes()),
                    Err(e) => self.refused(e, false),
                }
            }
            _ => refuse(404, "not_found", bad_reply()),
        }
    }
}

impl cloud::Transport for Stick {
    fn send(&self, req: &cloud::Request) -> Result<(u16, Vec<u8>), String> {
        Ok(self.answer(req))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod offline;

    #[test]
    fn a_path_in_an_address_reads_back() {
        assert_eq!(decode(&cloud::encode("EMB/Embf/Rosé 1.jef")), "EMB/Embf/Rosé 1.jef");
        assert_eq!(decode("100%"), "100%");
    }

    fn info(id: &str) -> net::Info {
        net::Info { id: id.into(), name: "Sewing room".into(), vendor: String::new(), model: String::new(), firmware: "0.2.18".into(), pairing_open: false }
    }

    /// A ZigZag of its own (not the one the other tests share), paired
    /// with these sticks.
    fn paired_with(ids: &[&str]) -> State {
        let mut s = State { store: Some(Store::new().unwrap()), ..State::default() };
        for id in ids {
            s.store.as_mut().unwrap().paired(id, [7; 32], "Sewing room", Some("10.0.0.9".into()));
        }
        s
    }

    #[test]
    fn a_stick_is_reached_here_first_and_through_the_account_when_away() {
        let mut s = paired_with(&["home", "away", "off", "stranger"]);
        s.near.insert("home".into(), Near { info: info("home"), address: "10.0.0.2".into(), paired: true });
        // (One that's here but not paired answers nothing of ours.)
        s.near.insert("stranger".into(), Near { info: info("stranger"), address: "10.0.0.3".into(), paired: false });
        // With nobody signed in, only what's on this network.
        assert_eq!(way(&s, "home"), Some(Way::Near("10.0.0.2".into())));
        assert_eq!(way(&s, "away"), None);
        assert_eq!(way(&s, "stranger"), None);
        // Signed in: a linked stick that's connected there answers from
        // anywhere, and one on this network is still spoken to directly.
        s.account.relay = Some(("https://relay.test/ecp".into(), "session".into()));
        s.account.linked = [("home".to_string(), true), ("away".to_string(), true), ("off".to_string(), false)].into();
        assert_eq!(way(&s, "home"), Some(Way::Near("10.0.0.2".into())));
        assert_eq!(way(&s, "away"), Some(Way::Relay("https://relay.test/ecp".into(), "session".into())));
        // (Linked, but not connected to the relay: a design waits for it.)
        assert_eq!(way(&s, "off"), Some(Way::Held("https://relay.test/ecp".into(), "session".into())));
        assert_eq!(way(&s, "nobody's"), None);
    }

    #[test]
    fn only_sticks_here_that_the_account_lacks_are_linked_and_not_over_and_over() {
        let mut s = paired_with(&["new", "linked", "elsewhere"]);
        for id in ["new", "linked"] {
            s.near.insert(id.into(), Near { info: info(id), address: format!("10.0.0.{}", id.len()), paired: true });
        }
        s.near.insert("stranger".into(), Near { info: info("stranger"), address: "10.0.0.8".into(), paired: false });
        s.account.linked.insert("linked".into(), false);
        let now = Instant::now();
        // The link is handed over on this network: a stick that's away,
        // one the account has, and one never paired with are left.
        let wanted = unlinked(&mut s, now);
        assert_eq!(wanted.iter().map(|w| (w.0.as_str(), w.2.as_str(), w.3.as_str())).collect::<Vec<_>>(), [("new", "10.0.0.3", "Sewing room")]);
        // One that wouldn't take it (older firmware) isn't asked each time
        // the list is read: again after ten minutes.
        s.account.tried.insert("new".into(), Some(now));
        assert!(unlinked(&mut s, now + Duration::from_secs(60)).is_empty());
        assert_eq!(unlinked(&mut s, now + AGAIN).len(), 1);
        // What Settings says of each: and one taken out of the account
        // is never linked again unasked.
        assert_eq!(link_in(&mut s, "new"), Link::None, "nobody signed in");
        s.account.relay = Some(("https://relay.test/ecp".into(), "session".into()));
        assert_eq!(link_in(&mut s, "linked"), Link::Linked(false));
        assert_eq!(link_in(&mut s, "new"), Link::Failed);
        assert_eq!(link_in(&mut s, "elsewhere"), Link::Apart);
        assert_eq!(link_in(&mut s, "stranger"), Link::None);
        s.account.tried.clear();
        s.store.as_mut().unwrap().stick_mut("new").unwrap().auto_link = false;
        assert_eq!(link_in(&mut s, "new"), Link::Apart);
        assert!(unlinked(&mut s, now + AGAIN).is_empty());
        assert!(same_relay("https://api.zigzag.diy/ecp", "https://api.zigzag.diy/ecp"));
        assert!(!same_relay("https://elsewhere.example/ecp", "https://api.zigzag.diy/ecp"));
    }

    /// Pairing once, against the stick's own code: `ECP_STICK` is the
    /// firmware's stand-in stick (zigzag-connect › tests/ecp_stick.c; its
    /// `tests/host.py` keeps one where `ECP_KEEP_STICK` says). Without it
    /// this does nothing. The server here is the stick's address on this
    /// network and the account's relay both: a relay passes the same
    /// requests on as they are. (Run on its own, with `--ignored`: it
    /// fills in the one set of sticks the tests beside it share.)
    #[test]
    #[ignore]
    fn paired_once_a_stick_is_the_accounts_and_answers_from_anywhere() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        use std::sync::atomic::{AtomicBool, Ordering};
        let Ok(program) = std::env::var("ECP_STICK") else {
            eprintln!("ECP_STICK isn't set: not run");
            return;
        };
        let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut id = String::new();
        out.read_line(&mut id).unwrap();
        let id = id.trim().to_owned();
        let io = Arc::new(Mutex::new((child.stdin.take().unwrap(), out)));
        let command = {
            let io = io.clone();
            move |line: &str| {
                let mut io = io.lock().unwrap();
                writeln!(io.0, "{line}").unwrap();
                io.0.flush().unwrap();
                let mut answer = String::new();
                io.1.read_line(&mut answer).unwrap();
                answer.trim_end_matches('\n').to_owned()
            }
        };
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let unhex = |s: &str| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<u8>>();

        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let address = format!("127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
        let base = format!("http://{address}");
        // What the account's server was asked: a link, and through the relay.
        let (issued, relayed_to) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        // Whether the stick is connected to the relay, and the sealed
        // designs the relay holds for it: each with the stick's `done`.
        let online = Arc::new(AtomicBool::new(true));
        type Held = BTreeMap<String, (Vec<u8>, Option<(u8, Vec<u8>)>)>;
        let held: Arc<Mutex<Held>> = Arc::default();
        let serving = {
            let (server, id, command, issued, relayed_to, address) = (server.clone(), id.clone(), command.clone(), issued.clone(), relayed_to.clone(), address.clone());
            let (online, held) = (online.clone(), held.clone());
            // As a relay hands a stick a job: an offer, the pieces it
            // asks for, and its `done` (a result byte, then the receipt).
            let deliver = {
                let command = command.clone();
                move |job: &[u8]| -> (u8, Vec<u8>) {
                    command("connected");
                    command("relay 12");
                    let mut frames = command(&format!("relay 030908070605040302{}", hex(&(job.len() as u32).to_be_bytes())));
                    loop {
                        let mut next = String::new();
                        for frame in frames.split_whitespace().map(unhex) {
                            match frame[0] {
                                4 => {
                                    let at = u32::from_be_bytes(frame[9..13].try_into().unwrap()) as usize;
                                    let n = u32::from_be_bytes(frame[13..17].try_into().unwrap()) as usize;
                                    let piece = &job[at.min(job.len())..(at + n).min(job.len())];
                                    next = command(&format!("relay 05{}{}", hex(&frame[1..13]), hex(piece)));
                                }
                                6 => return (frame[9], frame[10..].to_vec()),
                                other => panic!("the stick sent type {other}"),
                            }
                        }
                        assert!(!next.is_empty(), "the stick stopped asking: {frames:?}");
                        frames = next;
                    }
                }
            };
            std::thread::spawn(move || {
                for mut req in server.incoming_requests() {
                    let mut body = Vec::new();
                    req.as_reader().read_to_end(&mut body).unwrap();
                    let (method, url) = (req.method().as_str().to_owned(), req.url().to_owned());
                    let signed_in = req.headers().iter().any(|h| h.field.equiv("Authorization") && h.value.as_str() == "Bearer the-account");
                    let linked = issued.load(Ordering::SeqCst);
                    let through = format!("/ecp/v1/sticks/{id}/");
                    let to_stick = |path: &str| -> (u16, Vec<u8>) {
                        let answer = match path.strip_prefix("session/") {
                            Some(session) => command(&format!("msg {session} {}", hex(&body))),
                            None => command(&format!("{path} {}", std::str::from_utf8(&body).unwrap())),
                        };
                        let (status, rest) = answer.split_once(' ').unwrap_or((&answer, ""));
                        (status.parse().unwrap(), if path.starts_with("session/") { unhex(rest) } else { rest.as_bytes().to_vec() })
                    };
                    let (status, reply) = match (method.as_str(), url.as_str()) {
                        ("GET", "/.well-known/ecp") => (200, json!({"protocol": "ecp", "versions": [1], "id": id, "name": "Sewing room", "firmware": "0.2.18", "pairing": "open"}).to_string().into_bytes()),
                        ("POST", p) if p.starts_with("/v1/") => to_stick(&p[4..]),
                        (_, p) if p.starts_with("/ecp/") && !signed_in => (401, br#"{"error":"unauthorized"}"#.to_vec()),
                        ("GET", "/ecp/v1/sticks") => {
                            let sticks = if linked { json!([{"id": id, "name": "Sewing room", "online": online.load(Ordering::SeqCst)}]) } else { json!([]) };
                            (200, json!({"sticks": sticks}).to_string().into_bytes())
                        }
                        ("POST", "/ecp/v1/links") => {
                            issued.store(true, Ordering::SeqCst);
                            (200, json!({"relay": format!("https://{address}/ecp"), "token": "a-link-token-for-the-stick"}).to_string().into_bytes())
                        }
                        ("POST", p) if p == format!("{through}jobs") && linked => {
                            let mut held = held.lock().unwrap();
                            let name = format!("job-{}", held.len() + 1);
                            held.insert(name.clone(), (body.clone(), None));
                            (200, json!({"id": name}).to_string().into_bytes())
                        }
                        ("GET" | "DELETE", p) if p.starts_with(&format!("{through}jobs/")) && linked => {
                            let name = &p[through.len() + 5..];
                            let mut held = held.lock().unwrap();
                            if method == "DELETE" {
                                held.remove(name);
                                (200, b"{}".to_vec())
                            } else if let Some((job, done)) = held.get_mut(name) {
                                // (The stick takes it once it's connected.)
                                if done.is_none() && online.load(Ordering::SeqCst) {
                                    *done = Some(deliver(job));
                                }
                                use base64::Engine;
                                let reply = match done {
                                    None => json!({"state": "held"}),
                                    Some((0, receipt)) => json!({"state": "done", "receipt": base64::engine::general_purpose::STANDARD.encode(receipt)}),
                                    Some(_) => json!({"state": "rejected"}),
                                };
                                (200, reply.to_string().into_bytes())
                            } else {
                                (404, br#"{"error":"not_found"}"#.to_vec())
                            }
                        }
                        ("POST", p) if p.starts_with(&through) && linked && !online.load(Ordering::SeqCst) => (503, br#"{"error":"offline"}"#.to_vec()),
                        ("POST", p) if p.starts_with(&through) && linked => {
                            relayed_to.store(true, Ordering::SeqCst);
                            to_stick(&p[through.len()..])
                        }
                        ("DELETE", p) if p == through.trim_end_matches('/') && linked => {
                            issued.store(false, Ordering::SeqCst);
                            (200, b"{}".to_vec())
                        }
                        _ => (404, br#"{"error":"not_linked"}"#.to_vec()),
                    };
                    let _ = req.respond(tiny_http::Response::from_data(reply).with_status_code(status));
                }
            })
        };

        // Found on this network, showing its code: the eight digits, once.
        {
            let mut s = state();
            *s = State::default();
            s.store().unwrap().paired(&id, [0; 32], "Sewing room", Some(address.clone()));
        }
        command("code 11112222");
        let (paired, ..) = pair("11112222", None).unwrap();
        assert_eq!(paired, id);
        assert!(api(&id).is_some());
        assert!(!relayed(&id));

        // Signed in: this ZigZag links it to the account itself.
        account(&base, "test@example.com", "the-account");
        assert!(issued.load(Ordering::SeqCst), "a link was asked for");
        {
            let s = state();
            assert_eq!(s.account.linked.get(&id), Some(&false), "linked, and not yet connected there");
            let store = s.store.as_ref().unwrap();
            let carrier = net::Local { http: &Out, address: address.clone() };
            let mut session = Session::open(&carrier as &dyn Carrier, &store.key, &id, &store.stick(&id).unwrap().key).unwrap();
            let status = session.ask("status", json!({}), b"").unwrap();
            assert_eq!(status["cloud"]["relay"], format!("https://{address}/ecp"), "{status}");
            assert_ne!(status["cloud"]["state"], "off");
        }
        // And not again the next time the list is read.
        issued.store(false, Ordering::SeqCst);
        account(&base, "test@example.com", "the-account");
        assert!(!issued.load(Ordering::SeqCst));
        issued.store(true, Ordering::SeqCst);

        // Away from its network, it answers through the account: the same
        // sealed session, and a design sent lands on the stick.
        {
            let mut s = state();
            s.near.clear();
            s.kept.clear();
        }
        assert!(api(&id).is_none(), "until the account says it's connected");
        account(&base, "test@example.com", "the-account");
        assert!(relayed(&id));
        let far = api(&id).unwrap();
        let files = format!("{DEVICES}/{id}/files");
        let listed = |api: &Api| api.call("GET", &files, None, &[]).unwrap()["files"].as_array().unwrap().iter().any(|f| f["path"] == "Away.pes");
        assert!(!listed(&far));
        assert!(relayed_to.load(Ordering::SeqCst));
        let bytes: Vec<u8> = (0..150_000u32).map(|i| (i * 31 % 251) as u8).collect();
        let mut design = b"#PES0001".to_vec();
        design.extend(&bytes);
        far.call("PUT", &format!("{files}?path={}&if_sha256=absent&if_idle=1", cloud::encode("Away.pes")), Some(("application/octet-stream", &design)), &[]).unwrap();
        assert!(listed(&far));
        assert_eq!(unhex(&command("file Away.pes")), design);

        // The stick goes off. A design sent now is sealed and waits for
        // it with the account: the stick has nothing yet, and it's kept
        // through a restart of ZigZag.
        online.store(false, Ordering::SeqCst);
        account(&base, "test@example.com", "the-account");
        assert_eq!(link_of(&id), Link::Linked(false));
        let off = api(&id).expect("a design can be left for it");
        let device = format!("{DEVICES}/{id}");
        let mut later = b"#PES0001".to_vec();
        later.extend((0..90_000u32).map(|i| (i * 7 % 253) as u8));
        let left = off.call("PUT", &format!("{files}?path={}&if_sha256=absent&if_idle=1", cloud::encode("Later.pes")), Some(("application/octet-stream", &later)), &[]).unwrap();
        let job = left["job"]["id"].as_str().unwrap().to_owned();
        let waiting = off.call("GET", &device, None, &[]).unwrap();
        assert_eq!(waiting["jobs"][0], json!({"id": job, "type": "send", "path": "Later.pes", "size": later.len(), "state": "held"}));
        assert_eq!(command("file Later.pes"), "none");
        // (What the relay holds says nothing of the design.)
        assert!(!held.lock().unwrap()[&job].0.windows(9).any(|w| w == b"Later.pes"));
        assert!(off.call("GET", &format!("{files}?verify=1"), None, &[]).is_ok(), "nothing can be read of it, and nothing is claimed");
        assert_eq!(state().store.as_ref().unwrap().stick(&id).unwrap().waiting.len(), 1);
        let kept = Store::from_json(&state().store.as_ref().unwrap().to_json()).unwrap();
        assert_eq!(kept.stick(&id).unwrap().waiting[0].name, "Later.pes");
        // Back on, it takes the design: done by its own sealed receipt,
        // and the relay keeps nothing of it.
        online.store(true, Ordering::SeqCst);
        account(&base, "test@example.com", "the-account");
        let done = api(&id).unwrap().call("GET", &device, None, &[]).unwrap();
        assert_eq!(done["jobs"][0], json!({"id": job, "type": "send", "path": "Later.pes", "size": later.len(), "state": "done"}));
        assert_eq!(unhex(&command("file Later.pes")), later);
        assert!(state().store.as_ref().unwrap().stick(&id).unwrap().waiting.is_empty());
        assert!(held.lock().unwrap().is_empty());

        // Taken out of the account: the relay forgets it, the stick is
        // told when it's here, and it isn't linked again unasked.
        assert_eq!(link_of(&id), Link::Linked(true));
        look(Duration::ZERO);
        unlink(&id).unwrap();
        assert!(!issued.load(Ordering::SeqCst), "the relay was told");
        assert_eq!(link_of(&id), Link::Apart);
        {
            let s = state();
            let store = s.store.as_ref().unwrap();
            let carrier = net::Local { http: &Out, address: address.clone() };
            let mut session = Session::open(&carrier as &dyn Carrier, &store.key, &id, &store.stick(&id).unwrap().key).unwrap();
            assert_eq!(session.ask("status", json!({}), b"").unwrap()["cloud"]["state"], "off");
        }
        account(&base, "test@example.com", "the-account");
        assert!(!issued.load(Ordering::SeqCst), "and not linked again by itself");
        // Asked for, it's linked the next time the list is read.
        relink(&id).unwrap();
        assert_eq!(link_of(&id), Link::Linking);
        account(&base, "test@example.com", "the-account");
        assert!(issued.load(Ordering::SeqCst));
        assert_eq!(link_of(&id), Link::Linked(false));

        // Signed out, it's this network's again and nothing more.
        signed_out();
        assert!(api(&id).is_some(), "it's on this network");
        assert!(!relayed(&id));
        assert_eq!(link_of(&id), Link::None);

        // Forgotten: the stick drops this ZigZag's key too, and it takes
        // pairing to send to it again.
        let (ours, theirs) = {
            let s = state();
            let store = s.store.as_ref().unwrap();
            (store.key.clone(), store.stick(&id).unwrap().key)
        };
        forget(&id).unwrap();
        assert!(api(&id).is_none());
        assert!(!any());
        let carrier = net::Local { http: &Out, address: address.clone() };
        assert_eq!(Session::open(&carrier as &dyn Carrier, &ours, &id, &theirs).err().map(|e| e.code).as_deref(), Some("refused"));

        server.unblock();
        serving.join().unwrap();
        let _ = child.kill();
    }

    /// Against a real stick: `ECP_STORE` is a pairing file, `ECP_ADDRESS`
    /// where the stick is.
    #[test]
    #[ignore]
    fn a_paired_stick_answers_as_the_server_would() {
        let store = Store::from_json(&std::fs::read_to_string(std::env::var("ECP_STORE").unwrap()).unwrap()).unwrap();
        let address = std::env::var("ECP_ADDRESS").unwrap();
        let info = net::describe(&Out, &address).unwrap();
        {
            let mut s = state();
            s.near.insert(info.id.clone(), Near { info: info.clone(), address, paired: true });
            s.store = Some(store);
        }
        same("server-name", &info.id, "Sewing room");
        let login = Login::local();
        let api = login.api("server-name").unwrap();
        let bytes = vec![7u8; 200_000];
        let digest = zigzag::cloud::fonts::sha256_hex(&bytes);
        let files = "/v1/connect/devices/server-name/files";
        let listed = |api: &Api| api.call("GET", files, None, &[]).unwrap()["files"].as_array().unwrap().iter().any(|f| f["path"] == "Direct test.pes");

        let t = Instant::now();
        assert!(!listed(&api));
        let first = t.elapsed();
        let t = Instant::now();
        for _ in 0..5 {
            listed(&api);
        }
        eprintln!("first list {first:?}, then {:?} each", t.elapsed() / 5);
        let put = format!("{files}?path={}&if_sha256=absent&if_idle=1", cloud::encode("Direct test.pes"));
        let t = Instant::now();
        let sent = api.call("PUT", &put, Some(("application/octet-stream", &bytes)), &[]).unwrap();
        eprintln!("sending {} bytes took {:?}", bytes.len(), t.elapsed());
        let jobs = api.call("GET", "/v1/connect/devices/server-name", None, &[]).unwrap();
        assert_eq!(jobs["jobs"][0]["id"], sent["job"]["id"]);
        assert_eq!(jobs["jobs"][0]["state"], "done");
        assert!(listed(&api));
        // An old receipt cannot make a direct resend remove the existing design.
        let replace = put.replace("absent", &digest);
        let refused = api.call("PUT", &replace, Some(("application/octet-stream", b"edited")), &[]).unwrap_err();
        assert_eq!(refused.status, 412);
        assert!(listed(&api));
        let verified = api.call("GET", &format!("{files}?verify=1"), None, &[]).unwrap();
        assert!(verified["files"].as_array().unwrap().iter()
            .any(|f| f["path"] == "Direct test.pes" && f["sha256"] == digest));
        // The name is taken now, and only its own contents take it away.
        let again = api.call("PUT", &put, Some(("application/octet-stream", &bytes)), &[]).unwrap_err();
        assert_eq!((again.status, again.code.as_str()), (409, "exists"));
        let gone = |digest: &str| api.call("DELETE", &format!("/v1/connect/devices/server-name/verified-delete?path={}&if_sha256={digest}", cloud::encode("Direct test.pes")), None, &[]);
        assert_eq!(gone(&"0".repeat(64)).unwrap_err().status, 412);
        assert_eq!(gone(&digest).unwrap()["ok"], true);
        assert!(!listed(&api));
    }
}
