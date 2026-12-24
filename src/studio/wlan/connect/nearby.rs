//! Adding a stick on this network to the account with the eight digits it
//! shows, for a build with no encryption of its own (without
//! `connect-direct`: the app stores'). The digits unlock the stick the way
//! its own web page does; it asks ZigZag's server for a pairing code and
//! hands that back; and the code then goes to the server as if typed. So
//! the person has one code to enter, whichever ZigZag they have.
//!
//! The digits cross the network as they do from the stick's page: in the
//! clear, good for five minutes, and no use for pairing afterwards.
use super::*;
use super::setup::Screen;
use zigzag_ecp::net;

/// The app's own way out (the system's curl), for requests to a stick.
pub(super) struct Out;

impl net::Http for Out {
    fn send(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, max_time: Duration) -> Result<(u16, Vec<u8>), String> {
        let content = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map_or("application/octet-stream", |(_, v)| v);
        cloud::send(&cloud::Request {
            method: method.into(),
            url: url.into(),
            headers: headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("content-type")).map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: body.map(|b| (content.to_owned(), b.to_vec())),
            max_time,
        })
    }
}

/// The account's code for the stick showing `digits`, at the address `at`
/// if the person gave one.
#[cfg_attr(feature = "connect-direct", allow(dead_code))]
pub(super) fn account_code(digits: &str, at: Option<&str>) -> Result<String, Miss> {
    let (_, address) = find(at, &[])?;
    Ok(ask(&Out, &address, digits, Duration::from_secs(1))?)
}

/// Why there's no stick to pair with, in words for the person.
#[derive(Debug, PartialEq)]
pub(super) struct Miss {
    /// In a few words, over `why`.
    pub(super) title: Option<String>,
    pub(super) why: String,
    /// It wasn't found by looking: its address, on its screen, may do.
    pub(super) ask_address: bool,
    /// Nothing answered: a Mac may be keeping ZigZag from the network.
    pub(super) unreached: bool,
    /// The picture of the stick beside it.
    pub(super) screen: Screen,
}

impl From<String> for Miss {
    fn from(why: String) -> Self {
        Self { title: None, why, ask_address: false, unreached: false, screen: Screen::Code }
    }
}

/// The one stick with a code to pair with, and its address: the one at
/// `at`, or else of those on this network and the ones paired before
/// (`known`: each one's ID and the address it had).
pub(super) fn find(at: Option<&str>, known: &[(String, String)]) -> Result<(net::Info, String), Miss> {
    let announced = match at {
        Some(at) => vec![at.to_owned()],
        // (A test never asks the network.)
        None if cfg!(test) => Vec::new(),
        None => net::discover(Duration::from_millis(1500)),
    };
    let mut addresses = announced.clone();
    if at.is_none() {
        for (_, address) in known {
            if !addresses.contains(address) {
                addresses.push(address.clone());
            }
        }
    }
    let answered: Vec<(net::Info, String)> = std::thread::scope(|s| {
        let asked: Vec<_> = addresses.iter().map(|a| s.spawn(move || net::describe(&Out, a).ok().map(|i| (i, a.clone())))).collect();
        asked.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    });
    if answered.is_empty() && !announced.is_empty() && no_curl() {
        return Err(Miss {
            title: Some(tr("ZigZag needs curl to reach the stick").into()),
            why: tr("Install curl, then try again.").into(),
            ask_address: false,
            unreached: false,
            screen: Screen::Blocked,
        });
    }
    choose(at, &announced, answered, known)
}

/// Every request goes through the system's curl, which a Mac and Windows
/// always have, and some Linux desktops don't.
fn no_curl() -> bool {
    cfg!(target_os = "linux")
        && std::process::Command::new("curl").arg("--version").output().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Which of the sticks that `answered` to pair with, or what to say: a
/// stick that's there with no code is another matter than none at all.
fn choose(at: Option<&str>, announced: &[String], mut answered: Vec<(net::Info, String)>, known: &[(String, String)]) -> Result<(net::Info, String), Miss> {
    // (One can be found by its address and by its name.)
    let mut seen = std::collections::HashSet::new();
    answered.retain(|(i, _)| seen.insert(i.id.clone()));
    let (mut open, closed): (Vec<_>, Vec<_>) = answered.into_iter().partition(|(i, _)| i.pairing_open);
    if open.len() > 1 {
        return Err(several_open().into());
    }
    if let Some(one) = open.pop() {
        return Ok(one);
    }
    // Only sticks paired before: the new one may not have been found.
    let new: Vec<_> = closed.iter().filter(|(i, _)| !known.iter().any(|(id, _)| *id == i.id)).collect();
    let ask_address = at.is_none() && new.is_empty();
    let names = |of: &[&(net::Info, String)]| of.iter().map(|(i, _)| i.name.as_str()).collect::<Vec<_>>().join(", ");
    let ((title, why), screen) = if !new.is_empty() {
        (no_code(&names(&new)), Screen::NoCode)
    } else if announced.iter().any(|a| !closed.iter().any(|(_, c)| c == a)) {
        match at {
            Some(at) => ((tr!("No stick answered at {address}", address = at), tr("Check the address on the stick's screen.")), Screen::Missing),
            None => ((tr("Found a stick, but couldn't connect").into(), tr("A VPN or firewall may be in the way.")), Screen::Blocked),
        }
    } else if !closed.is_empty() {
        (no_code(&names(&closed.iter().collect::<Vec<_>>())), Screen::NoCode)
    } else {
        ((tr("No stick found yet").into(), tr("Is it on the same Wi-Fi? You can also enter the address on its screen.")), Screen::Missing)
    };
    Err(Miss { title: Some(title), why: why.into(), ask_address, unreached: screen != Screen::NoCode, screen })
}

/// (It ran out, or was used up on the stick's own page.)
fn no_code(name: &str) -> (String, &'static str) {
    (tr!("{name} needs a new code", name = name), tr("Hold BOOT for two seconds, then enter the new digits."))
}

/// A stick's address as typed or pasted: the numbers on its screen, or
/// its own name on the network, with or without `http://`.
pub(super) fn address(typed: &str) -> Option<String> {
    let t = typed.trim().to_ascii_lowercase();
    let t = t.strip_prefix("http://").unwrap_or(&t);
    let t = t.strip_suffix('/').unwrap_or(t);
    let named = t.strip_suffix(".local").is_some_and(|n| {
        !n.is_empty() && !n.starts_with('-') && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    (named || t.parse::<std::net::Ipv4Addr>().is_ok()).then(|| t.to_owned())
}

pub(super) fn several_open() -> String {
    tr("More than one stick is showing a code. Pair them one at a time.").into()
}

/// Has the stick at `address` fetch a code, and waits for it: a request to
/// the server from the stick, so a few seconds.
#[cfg_attr(feature = "connect-direct", allow(dead_code))]
fn ask(http: &dyn net::Http, address: &str, digits: &str, pause: Duration) -> Result<String, String> {
    let call = |method: &str, path: &str| {
        http.send(method, &format!("http://{address}{path}"), &[("X-ZigZag-Code", digits)], None, Duration::from_secs(10))
            .map_err(|_| String::from(tr("Couldn't reach the stick on this network.")))
    };
    match call("POST", "/api/cloud/link")?.0 {
        200 => {}
        401 => return Err(tr("That code isn't the one on the stick. Check it and try again.").into()),
        404 | 405 => return Err(tr("This stick needs newer firmware to pair with these digits. Enter the six characters it shows under “Add to ZigZag”.").into()),
        409 => return Err(tr("The stick can't be added now. It may be in an account already, updating, or have cloud access off.").into()),
        _ => return Err(bad_reply()),
    }
    for _ in 0..25 {
        let (status, body) = call("GET", "/api/status")?;
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if status == 401 {
            break;
        }
        // (Checked as if typed: it goes into a request to the server.)
        if let Some(code) = v["cloud"]["code"].as_str().and_then(pairing_code).filter(|c| c.len() == 6) {
            return Ok(code);
        }
        std::thread::sleep(pause);
    }
    Err(tr("The stick couldn't reach zigzag.diy. Check its Wi-Fi and try again.").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A stick that answers in turn, and what it was asked.
    struct Stick(RefCell<Vec<(u16, &'static str)>>, RefCell<Vec<String>>);
    impl net::Http for Stick {
        fn send(&self, method: &str, url: &str, headers: &[(&str, &str)], _: Option<&[u8]>, _: Duration) -> Result<(u16, Vec<u8>), String> {
            assert_eq!(headers, [("X-ZigZag-Code", "12345678")]);
            self.1.borrow_mut().push(format!("{method} {url}"));
            let mut next = self.0.borrow_mut();
            if next.is_empty() { return Err("gone".into()); }
            let (status, body) = next.remove(0);
            Ok((status, body.as_bytes().to_vec()))
        }
    }
    fn with(answers: &[(u16, &'static str)]) -> (Result<String, String>, Vec<String>) {
        let stick = Stick(RefCell::new(answers.to_vec()), RefCell::default());
        let r = ask(&stick, "10.0.0.2", "12345678", Duration::ZERO);
        (r, stick.1.into_inner())
    }

    fn stick(id: &str, address: &str, pairing_open: bool) -> (net::Info, String) {
        let info = net::Info { id: id.into(), name: format!("stick-{id}"), vendor: String::new(), model: String::new(), firmware: "0.2.23".into(), pairing_open };
        (info, address.into())
    }

    #[test]
    fn a_stick_with_no_code_is_not_a_stick_that_isnt_there() {
        let at = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let known = [("old".to_string(), "10.0.0.9".to_string())];
        // Found, with its code used up or run out.
        let miss = choose(None, &at(&["10.0.0.2"]), vec![stick("new", "10.0.0.2", false)], &known).unwrap_err();
        assert!(miss.title.as_deref() == Some("stick-new needs a new code") && !miss.ask_address && !miss.unreached && miss.screen == Screen::NoCode, "{miss:?}");
        // Nothing at all, and one that's announced but can't be reached.
        let none = choose(None, &[], vec![], &[]).unwrap_err();
        assert!(none.title.as_deref() == Some("No stick found yet") && none.ask_address && none.unreached && none.screen == Screen::Missing, "{none:?}");
        let silent = choose(None, &at(&["10.0.0.2"]), vec![], &[]).unwrap_err();
        assert!(silent.title.as_deref() == Some("Found a stick, but couldn't connect") && silent.ask_address && silent.screen == Screen::Blocked, "{silent:?}");
        // Only one paired before: the new one may have been missed.
        let old = choose(None, &at(&["10.0.0.9"]), vec![stick("old", "10.0.0.9", false)], &known).unwrap_err();
        assert!(old.title.as_deref() == Some("stick-old needs a new code") && old.ask_address && !old.unreached, "{old:?}");
        // At an address the person gave.
        let there = choose(Some("10.0.0.5"), &at(&["10.0.0.5"]), vec![], &known).unwrap_err();
        assert!(there.title.as_deref() == Some("No stick answered at 10.0.0.5") && there.unreached && there.screen == Screen::Missing, "{there:?}");
    }

    #[test]
    fn the_one_with_a_code_is_paired_with() {
        let found = vec![stick("old", "10.0.0.9", false), stick("new", "10.0.0.2", true), stick("new", "new.local", true)];
        assert_eq!(choose(None, &[], found, &[]).unwrap().1, "10.0.0.2", "one stick found two ways");
        let two = vec![stick("a", "10.0.0.2", true), stick("b", "10.0.0.3", true)];
        assert_eq!(choose(None, &[], two, &[]).unwrap_err(), several_open().into());
    }

    #[test]
    fn an_address_is_read_as_the_stick_shows_it() {
        for typed in ["192.168.1.23", " 192.168.1.23 ", "http://192.168.1.23/"] {
            assert_eq!(address(typed).as_deref(), Some("192.168.1.23"));
        }
        assert_eq!(address("ZigZag-Connect-ab12.local").as_deref(), Some("zigzag-connect-ab12.local"));
        for typed in ["", "192.168.1", "example.com", ".local", "a/b.local", "10.0.0.2:81", "10.0.0.2/x", "https://10.0.0.2"] {
            assert_eq!(address(typed), None, "{typed}");
        }
    }

    #[test]
    fn the_digits_bring_back_the_accounts_code() {
        let (code, asked) = with(&[
            (200, r#"{"ok":true}"#),
            (200, r#"{"cloud":{"state":"connecting"}}"#),
            (200, r#"{"cloud":{"state":"pairing","code":"K7M4QX"}}"#),
        ]);
        assert_eq!(code.as_deref(), Ok("K7M4QX"));
        assert_eq!(asked, ["POST http://10.0.0.2/api/cloud/link", "GET http://10.0.0.2/api/status", "GET http://10.0.0.2/api/status"]);
    }

    #[test]
    fn a_refusal_stops_there() {
        for status in [401, 404, 409, 500] {
            let (code, asked) = with(&[(status, "{}")]);
            assert!(code.is_err() && asked.len() == 1, "{status}");
        }
        // Unlocked, then locked again or gone; or a code that isn't one.
        assert!(with(&[(200, "{}"), (401, "{}")]).0.is_err());
        assert!(with(&[(200, "{}")]).0.is_err());
        assert!(with(&[(200, "{}"), (200, r#"{"cloud":{"code":"../../x"}}"#)]).0.is_err());
    }
}
