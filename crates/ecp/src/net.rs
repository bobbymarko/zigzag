//! How the sealed bytes travel: straight to a stick on this network, or
//! through a relay to one anywhere. And finding the sticks on this network.

use std::time::Duration;

use serde_json::Value;

use crate::{Carrier, Refused, Reply};

/// What makes HTTP requests: each app has its own way (the system's curl
/// on a computer). The answer's status and body, or why there was none.
pub trait Http {
    fn send(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, max_time: Duration) -> Result<(u16, Vec<u8>), String>;
}

/// A request to a stick may wait on its drive: it answers a save once the
/// file is written and read back, over a minute for its largest. The relay
/// gives a stick 110 seconds, and says `timeout` itself after that.
const PATIENCE: Duration = Duration::from_secs(120);

fn unreachable(why: String) -> Refused {
    Refused { code: "unreachable".into(), message: why, relay: false }
}

/// What a stick says about itself to anyone who asks (`/.well-known/ecp`).
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub model: String,
    pub firmware: String,
    /// A code is showing on it, so it can be paired with now.
    pub pairing_open: bool,
}

/// Asks the stick at `address` (an IP address, or a name) who it is.
/// Nothing it says here is proof: pairing is.
pub fn describe(http: &dyn Http, address: &str) -> Result<Info, Refused> {
    let (status, body) = http.send("GET", &format!("http://{address}/.well-known/ecp"), &[], None, Duration::from_secs(8)).map_err(unreachable)?;
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let text = |k: &str| v[k].as_str().unwrap_or_default().chars().take(64).collect::<String>();
    let id = text("id");
    let speaks = v["versions"].as_array().is_some_and(|a| a.iter().any(|n| n.as_u64() == Some(1)));
    if status != 200 || v["protocol"] != "ecp" || !speaks || id.len() != 26 || !id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7')) {
        return Err(Refused::new("not_a_stick"));
    }
    Ok(Info { id, name: text("name"), vendor: text("vendor"), model: text("model"), firmware: text("firmware"), pairing_open: v["pairing"] == "open" })
}

/// A stick on this network, by address.
pub struct Local<'a> {
    pub http: &'a dyn Http,
    pub address: String,
}

impl Carrier for Local<'_> {
    fn post(&self, path: &str, body: &[u8]) -> Result<Reply, Refused> {
        let ctype = if path.starts_with("/v1/session/") { "application/octet-stream" } else { "application/json" };
        let (status, body) = self
            .http
            .send("POST", &format!("http://{}{path}", self.address), &[("Content-Type", ctype)], Some(body), PATIENCE)
            .map_err(unreachable)?;
        Ok(Reply { status, body })
    }
}

/// A relay, for the account signed in with `token`.
pub struct Relay<'a> {
    pub http: &'a dyn Http,
    /// Its base address (`https://api.zigzag.diy/ecp`).
    pub base: String,
    pub token: String,
}

/// The relay's own words for why it, not the stick, is answering.
const RELAY_CODES: [&str; 9] = ["unauthorized", "account_needed", "not_linked", "offline", "timeout", "too_large", "rate_limited", "not_found", "upgrade_required"];

impl Relay<'_> {
    fn send(&self, method: &str, path: &str, body: Option<&[u8]>, ctype: &str) -> Result<(u16, Vec<u8>), Refused> {
        let auth = format!("Bearer {}", self.token);
        self.http
            .send(method, &format!("{}{path}", self.base), &[("Authorization", &auth), ("Content-Type", ctype)], body, PATIENCE)
            .map_err(unreachable)
    }

    /// One of the relay's own routes: its JSON, or its refusal.
    pub fn call(&self, method: &str, path: &str, body: Option<&[u8]>) -> Result<Value, Refused> {
        let ctype = if path.ends_with("/jobs") { "application/octet-stream" } else { "application/json" };
        let (status, reply) = self.send(method, path, body, ctype)?;
        let v: Value = serde_json::from_slice(&reply).unwrap_or(Value::Null);
        if status == 200 {
            return Ok(v);
        }
        Err(Refused { code: v["error"].as_str().map(str::to_owned).unwrap_or_else(|| status.to_string()), message: String::new(), relay: true })
    }

    /// A link token to hand a stick in `cloud.link`: `(relay, token)`.
    pub fn link_token(&self, name: &str) -> Result<(String, String), Refused> {
        let v = self.call("POST", "/v1/links", Some(serde_json::json!({"name": name}).to_string().as_bytes()))?;
        match (v["relay"].as_str(), v["token"].as_str()) {
            (Some(r), Some(t)) => Ok((r.into(), t.into())),
            _ => Err(Refused::new("bad_reply")),
        }
    }

    /// The account's linked sticks: `(id, name, online)`.
    pub fn sticks(&self) -> Result<Vec<(String, String, bool)>, Refused> {
        let v = self.call("GET", "/v1/sticks", None)?;
        let list = v["sticks"].as_array().ok_or_else(|| Refused::new("bad_reply"))?;
        Ok(list
            .iter()
            .filter_map(|s| Some((s["id"].as_str()?.to_owned(), s["name"].as_str()?.to_owned(), s["online"].as_bool()?)))
            .collect())
    }

    /// Leaves a sealed design ([`crate::make_job`]) for a stick: the relay's name for it.
    pub fn leave(&self, stick: &str, job: &[u8]) -> Result<String, Refused> {
        let v = self.call("POST", &format!("/v1/sticks/{stick}/jobs"), Some(job))?;
        v["id"].as_str().map(str::to_owned).ok_or_else(|| Refused::new("bad_reply"))
    }

    /// What became of a design left for a stick: its state (`held`, `done`,
    /// `rejected`, `expired`), and the stick's sealed receipt once it's done.
    pub fn left(&self, stick: &str, job: &str) -> Result<(String, Option<Vec<u8>>), Refused> {
        use base64::Engine;
        let v = self.call("GET", &format!("/v1/sticks/{stick}/jobs/{job}"), None)?;
        let receipt = v["receipt"].as_str().and_then(|r| base64::engine::general_purpose::STANDARD.decode(r).ok());
        Ok((v["state"].as_str().ok_or_else(|| Refused::new("bad_reply"))?.to_owned(), receipt))
    }

    pub fn take_back(&self, stick: &str, job: &str) -> Result<(), Refused> {
        self.call("DELETE", &format!("/v1/sticks/{stick}/jobs/{job}"), None).map(|_| ())
    }

    /// The way to one linked stick.
    pub fn to<'a>(&'a self, stick: &str) -> Relayed<'a> {
        Relayed { relay: self, stick: stick.to_owned() }
    }
}

/// A linked stick, through a relay.
pub struct Relayed<'a> {
    relay: &'a Relay<'a>,
    stick: String,
}

impl Carrier for Relayed<'_> {
    fn post(&self, path: &str, body: &[u8]) -> Result<Reply, Refused> {
        let sealed = path.starts_with("/v1/session/");
        let path = format!("/v1/sticks/{}{}", self.stick, &path[3..]);
        let (status, body) = self.relay.send("POST", &path, Some(body), if sealed { "application/octet-stream" } else { "application/json" })?;
        // The relay's own answer is never the stick's. (It also says so in
        // an `ECP-From` header, which not every way of making requests shows.)
        if status != 200 {
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            if let Some(code) = v["error"].as_str().filter(|c| RELAY_CODES.contains(c)) {
                return Err(Refused { code: code.into(), message: String::new(), relay: true });
            }
        }
        Ok(Reply { status, body })
    }

    fn limit(&self) -> Option<usize> {
        Some(128 * 1024)
    }
}

/// The addresses of the sticks found on this network within `wait`
/// (`_embroidery._tcp`, over mDNS). [`describe`] each to learn which it is.
#[cfg(not(target_arch = "wasm32"))]
pub fn discover(wait: Duration) -> Vec<String> {
    let mut found: Vec<String> = ask_the_network(wait).iter().map(|a| a.to_string()).collect();
    #[cfg(target_os = "macos")]
    for address in bonjour::browse(wait) {
        if !found.contains(&address) {
            found.push(address);
        }
    }
    found
}

/// A Mac asks through the system's own Bonjour, which it lets any app
/// use: a question of our own on the network isn't always let out.
#[cfg(target_os = "macos")]
mod bonjour {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// What `dns-sd` prints in `wait`: it never stops by itself.
    fn listen(args: &[&str], wait: Duration) -> String {
        let Ok(mut child) = Command::new("/usr/bin/dns-sd").args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
            return String::new();
        };
        std::thread::sleep(wait);
        let _ = child.kill();
        child.wait_with_output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    }

    /// The instance names in a browse: the last column of each "Add" line.
    pub(super) fn instances(out: &str) -> Vec<String> {
        let mut names = Vec::new();
        for line in out.lines() {
            let Some(at) = line.find("_embroidery._tcp.") else { continue };
            let name = line[at + "_embroidery._tcp.".len()..].trim();
            if line.split_whitespace().nth(1) == Some("Add") && !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        }
        names
    }

    /// The host in a lookup: "… can be reached at host.local.:80 (interface 14)".
    pub(super) fn host(out: &str) -> Option<String> {
        let rest = out.split(" can be reached at ").nth(1)?;
        let (host, port) = rest.split_whitespace().next()?.rsplit_once(':')?;
        let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
        (port == "80" && !host.is_empty() && host.chars().all(ok)).then(|| host.to_owned())
    }

    /// The address in a query: the column after the host's name.
    pub(super) fn address(out: &str, host: &str) -> Option<String> {
        out.lines().find_map(|l| {
            let mut words = l.split_whitespace().skip_while(|w| *w != host);
            words.nth(1)?.parse::<std::net::Ipv4Addr>().ok().map(|a| a.to_string())
        })
    }

    pub(super) fn browse(wait: Duration) -> Vec<String> {
        let short = Duration::from_millis(800);
        instances(&listen(&["-B", "_embroidery._tcp", "local."], wait))
            .iter()
            .filter_map(|name| {
                let host = host(&listen(&["-L", name, "_embroidery._tcp", "local."], short))?;
                // (An address, so later requests don't each wait on the name.)
                Some(address(&listen(&["-G", "v4", &host], short), &host).unwrap_or_else(|| host.trim_end_matches('.').to_owned()))
            })
            .collect()
    }
}

/// Our own question, straight onto the network.
#[cfg(not(target_arch = "wasm32"))]
fn ask_the_network(wait: Duration) -> Vec<std::net::Ipv4Addr> {
    use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
    use std::time::Instant;

    // One question: who offers the service? Asked from our own port, so
    // each stick answers us directly.
    let mut query = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in ["_embroidery", "_tcp", "local"] {
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.extend_from_slice(&[0, 0, 12, 0, 1]);
    let group = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
    // Asked on every network this computer is on: left to itself, the
    // question can leave by a VPN and never reach the room.
    let sockets: Vec<UdpSocket> = local_addresses()
        .into_iter()
        .filter_map(|a| UdpSocket::bind((a, 0)).ok())
        .inspect(|s| {
            let _ = s.set_multicast_ttl_v4(1);
            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
        })
        .collect();
    #[cfg(target_os = "linux")]
    let shared = shared_port();
    let mut found: Vec<Ipv4Addr> = Vec::new();
    let (start, mut asked) = (Instant::now(), 0);
    let mut buf = [0u8; 4096];
    while !sockets.is_empty() && start.elapsed() < wait {
        // Asked again each second: a query or an answer can be lost.
        if asked == 0 || start.elapsed() >= Duration::from_secs(asked) {
            for s in &sockets {
                let _ = s.send_to(&query, group);
            }
            #[cfg(target_os = "linux")]
            for s in &shared {
                let _ = s.send_to(&query, group);
            }
            asked += 1;
        }
        #[cfg(target_os = "linux")]
        let sockets = sockets.iter().chain(&shared);
        #[cfg(not(target_os = "linux"))]
        let sockets = sockets.iter();
        for s in sockets {
            let Ok((n, std::net::SocketAddr::V4(from))) = s.recv_from(&mut buf) else { continue };
            if answers(&buf[..n]) && !found.contains(from.ip()) {
                found.push(*from.ip());
            }
        }
    }
    found
}

/// The same question from mDNS's own port, one socket for each network. A
/// stick answers our own port directly, and a Linux firewall (ufw,
/// firewalld) drops that: it doesn't take it for the answer to a question
/// that went to a group. Asked from this port, it answers the group, which
/// they let in. The port is shared with Avahi, or whatever else has it.
#[cfg(target_os = "linux")]
fn shared_port() -> Vec<std::net::UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::net::{Ipv4Addr, SocketAddrV4};
    let open = |mine: &Ipv4Addr| -> std::io::Result<std::net::UdpSocket> {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_reuse_address(true)?;
        s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 5353).into())?;
        s.join_multicast_v4(&Ipv4Addr::new(224, 0, 0, 251), mine)?;
        s.set_multicast_if_v4(mine)?;
        // (As mDNS asks of what's sent from its port.)
        s.set_multicast_ttl_v4(255)?;
        s.set_read_timeout(Some(Duration::from_millis(100)))?;
        Ok(s.into())
    };
    local_addresses().iter().filter_map(|a| open(a).ok()).collect()
}

/// This computer's own addresses on the networks it can reach: the one
/// it would use for each kind of private network, and for the internet.
#[cfg(not(target_arch = "wasm32"))]
fn local_addresses() -> Vec<std::net::Ipv4Addr> {
    use std::net::{IpAddr, Ipv4Addr, UdpSocket};
    let mut mine: Vec<Ipv4Addr> = Vec::new();
    // (Nothing is sent: connecting a UDP socket only picks the route.)
    for probe in ["192.168.0.1", "10.0.0.1", "172.16.0.1", "169.254.1.1", "224.0.0.251", "1.1.1.1"] {
        let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { continue };
        if s.connect((probe, 9)).is_err() {
            continue;
        }
        if let Ok(IpAddr::V4(a)) = s.local_addr().map(|a| a.ip())
            && !a.is_loopback()
            && !a.is_unspecified()
            && !mine.contains(&a)
        {
            mine.push(a);
        }
    }
    mine
}

/// Whether an mDNS message is an answer that names our service.
#[cfg(not(target_arch = "wasm32"))]
fn answers(m: &[u8]) -> bool {
    let wanted = b"\x0b_embroidery\x04_tcp";
    m.len() > 12 && m[2] & 0x80 != 0 && u16::from_be_bytes([m[6], m[7]]) > 0 && m.windows(wanted.len()).any(|w| w.eq_ignore_ascii_case(wanted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake(RefCell<Vec<(String, String)>>, u16, &'static str);
    impl Http for Fake {
        fn send(&self, method: &str, url: &str, _: &[(&str, &str)], _: Option<&[u8]>, _: Duration) -> Result<(u16, Vec<u8>), String> {
            self.0.borrow_mut().push((method.into(), url.into()));
            Ok((self.1, self.2.as_bytes().to_vec()))
        }
    }

    #[test]
    fn a_stick_must_say_it_speaks_version_1() {
        let good = r#"{"protocol":"ecp","versions":[1],"id":"mfrggzdfmztwq2lknnwg23tpoa","name":"zigzag-connect-ab12","pairing":"open"}"#;
        let info = describe(&Fake(RefCell::new(vec![]), 200, good), "10.0.0.2").unwrap();
        assert_eq!((info.id.as_str(), info.name.as_str(), info.pairing_open), ("mfrggzdfmztwq2lknnwg23tpoa", "zigzag-connect-ab12", true));
        for bad in [r#"{"protocol":"ecp","versions":[2],"id":"mfrggzdfmztwq2lknnwg23tpoa"}"#, r#"{"protocol":"ecp","versions":[1],"id":"../x"}"#, "<html>"] {
            assert_eq!(describe(&Fake(RefCell::new(vec![]), 200, bad), "10.0.0.2").unwrap_err().code, "not_a_stick");
        }
    }

    #[test]
    fn the_relays_answers_are_never_the_sticks() {
        let http = Fake(RefCell::new(vec![]), 503, r#"{"error":"offline"}"#);
        let relay = Relay { http: &http, base: "https://relay.test/ecp".into(), token: "t".into() };
        let e = relay.to("abc").post("/v1/session", b"{}").err().unwrap();
        assert_eq!((e.code.as_str(), e.relay), ("offline", true));
        assert_eq!(http.0.borrow()[0], ("POST".to_string(), "https://relay.test/ecp/v1/sticks/abc/session".to_string()));
        // The stick's own refusal comes through as its answer.
        let http = Fake(RefCell::new(vec![]), 403, r#"{"error":"bad_code"}"#);
        let relay = Relay { http: &http, base: "https://relay.test/ecp".into(), token: "t".into() };
        assert_eq!(relay.to("abc").post("/v1/pair", b"{}").unwrap().status, 403);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn bonjour_output_is_read_by_its_columns() {
        let browse = "Timestamp     A/R    Flags  if Domain               Service Type         Instance Name\n17:57:40.000  Add        2  14 local.               _embroidery._tcp.    Sewing room stick\n17:57:41.000  Rmv        0  14 local.               _embroidery._tcp.    Gone\n";
        assert_eq!(bonjour::instances(browse), ["Sewing room stick"]);
        let lookup = "17:59:40.394  x._embroidery._tcp.local. can be reached at zigzag-connect-ab12.local.:80 (interface 14)\n id=abc v=1\n";
        assert_eq!(bonjour::host(lookup).as_deref(), Some("zigzag-connect-ab12.local."));
        assert_eq!(bonjour::host("x can be reached at evil$(x).local.:80 (interface 1)"), None);
        assert_eq!(bonjour::host("x can be reached at printer.local.:631 (interface 1)"), None);
        let query = "17:59:41.410  Add  40000002      14  zigzag-connect-ab12.local.             192.168.1.25                                120\n";
        assert_eq!(bonjour::address(query, "zigzag-connect-ab12.local.").as_deref(), Some("192.168.1.25"));
        assert_eq!(bonjour::address("nothing", "zigzag-connect-ab12.local."), None);
    }

    #[test]
    fn only_answers_about_the_service_count() {
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        m.extend_from_slice(b"\x0b_embroidery\x04_tcp\x05local\x00");
        assert!(answers(&m));
        m[2] = 0; // a question, such as our own
        assert!(!answers(&m));
        assert!(!answers(b"\0\0\x84\0\0\0\0\x01\0\0\0\0\x05_http\x04_tcp"));
    }
}
