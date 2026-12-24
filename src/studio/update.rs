//! Updates: ZigZag looks at its latest release on GitHub, says when
//! there's a newer one, and on macOS, installed Windows copies and
//! writable Linux copies installs it and opens it again.
//!
//! Nothing about how a release is made changes: it reads the release as
//! `packaging/macos/publish-release.sh` publishes it (the tag `vX.Y.Z`, the
//! notes, `ZigZag-X.Y.Z.dmg` and `SHA256SUMS.txt`). There's no feed to
//! keep and no key to look after.
//!
//! On macOS, what makes an update safe to install is the same thing that makes the
//! app safe to open: Apple's code signature. The download has to match the
//! release's checksum (that it arrived whole), and the app inside has to be
//! signed, intact, by the same Developer ID team as the copy that's
//! running (that it's ZigZag's). A copy that isn't signed that way (one
//! built from source) can't tell, so it says there's an update and where
//! to get it, and leaves the installing to you.
//!
//! The new app is put beside the old one and the two change places in
//! one step, so there's never half an app: if anything fails before that,
//! the old one is untouched, and if the change itself fails it's put
//! back. Then the old one waits for itself to quit and opens the new.
//!
//! A release can be genuine and still not work, so three more things
//! stand between a bad one and a Mac with no ZigZag on it:
//!
//! * Before the two change places the new copy is run once, without a
//!   window (`--self-check`), and has to say it's well; and it has to be
//!   for this version of macOS.
//! * The old app isn't thrown away. It's kept beside the new one
//!   (`.ZigZag-previous`, see [`KEPT_DIR`]) for a fortnight, and Check for
//!   Updates offers to go back to it.
//! * If the new app quits in its first two minutes without ever having
//!   drawn its window, the old one is put back and opened, says so, and
//!   doesn't offer that release again unasked.
//!
//! The work is done by the system's own tools (`curl`, `hdiutil`,
//! `codesign`, `ditto`), which is why there's nothing to add to the build:
//! they use the Mac's certificates and proxy settings as a browser would.
//!
//! Windows uses the signed Inno Setup installer, with a copy of Studio
//! outside the install folder to wait for exit, update and watch startup.
//! Linux extracts `ZigZag-X.Y.Z-x86_64-linux.tar.gz` after checking
//! `SHA256SUMS-linux.txt` and `--self-check`, keeping the previous copy in
//! `.ZigZag-previous` for rollback. Portable Windows and read-only Linux
//! copies (such as Flatpak or system packages) still open the release page.

#[cfg(windows)]
pub(crate) mod windows;

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use zigzag::{i18n::tr, tr};

/// Where the latest release is described (GitHub's API), and where a
/// person downloads it.
const LATEST: &str = "https://api.github.com/repos/simpsoka/zigzag/releases/latest";
pub const DOWNLOAD_PAGE: &str = "https://github.com/simpsoka/zigzag/releases/latest";
/// Every release, with what was new in each.
const RELEASES_PAGE: &str = "https://github.com/simpsoka/zigzag/releases";

pub type Version = [u32; 3];

/// `0.1.3`, or the tag `v0.1.3`. Nothing else: a release that isn't a
/// plain version (a beta) isn't one to update to.
pub fn parse_version(s: &str) -> Option<Version> {
    let mut parts = s.trim().trim_start_matches('v').split('.');
    let mut v = [0u32; 3];
    for slot in &mut v {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(v)
}

/// The version that's running.
pub fn this_version() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or([0, 0, 0])
}

/// Whether this copy is a newer version than `seen`, the one that last
/// opened here (not when none has, or when that one can't be read).
pub fn newer_than(seen: &str) -> bool {
    parse_version(seen).is_some_and(|seen| seen < this_version())
}

pub fn version_name(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

/// A file of a release.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// What's new, as the release says it (Markdown).
    pub notes: String,
    /// Its page on GitHub.
    pub page: String,
    /// The download for this kind of computer, if the release has one
    /// (the Windows one is added a few minutes after the Mac one).
    pub asset: Option<Asset>,
    /// Its checksums file.
    pub sums: Option<String>,
}

/// The release in GitHub's answer, with the download for `os`
/// (`std::env::consts::OS`). `None` for a draft, a prerelease or a tag
/// that isn't a version.
pub fn release_from_json(v: &Value, os: &str) -> Option<Release> {
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let version = parse_version(v["tag_name"].as_str()?)?;
    let name = version_name(version);
    let (want, sums) = match os {
        "macos" => (format!("ZigZag-{name}.dmg"), "SHA256SUMS.txt"),
        "windows" => (
            format!("ZigZag-{name}-x86_64-windows-setup.exe"),
            "SHA256SUMS-windows.txt",
        ),
        "linux" => (
            format!("ZigZag-{name}-x86_64-linux.tar.gz"),
            "SHA256SUMS-linux.txt",
        ),
        _ => (String::new(), ""),
    };
    let assets = v["assets"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let find = |name: &str| {
        assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name))
            .and_then(|a| {
                let url = a["browser_download_url"].as_str()?;
                allowed_download_url(url).then(|| Asset {
                    name: name.to_string(),
                    url: url.to_string(),
                    size: a["size"].as_u64().unwrap_or(0),
                })
            })
    };
    Some(Release {
        version,
        notes: v["body"].as_str().unwrap_or("").trim().to_string(),
        page: v["html_url"].as_str().unwrap_or(DOWNLOAD_PAGE).to_string(),
        asset: find(&want),
        sums: find(sums).map(|a| a.url),
    })
}

/// The checksum a `shasum`-style list gives for the file called `name`.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        (file == name && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| sum.to_ascii_lowercase())
    })
}

/// Where the updater is.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Nothing known yet.
    Idle,
    Checking,
    /// This is the newest there is.
    UpToDate,
    Available(Release),
    Downloading {
        release: Release,
        got: u64,
    },
    Installing(Release),
    /// It's downloaded and checked, beside this copy in `stage`: the two
    /// change places when ZigZag is asked to relaunch.
    Ready {
        release: Release,
        stage: PathBuf,
    },
    /// The version before this one is being put back.
    GoingBack(Version),
    /// The new app is in place: quit, and it opens.
    Relaunch(Version),
    /// The same, but the unsaved changes couldn't be written down for it to
    /// open with: ZigZag stays open for them to be saved, and the new one
    /// opens whenever this one is quit. (On Windows it isn't in place until
    /// this one has quit: that's a failed update.)
    #[cfg_attr(windows, allow(dead_code))]
    Unkept(Version),
    /// The new app is in place, but what reopens ZigZag couldn't be
    /// started: it's for the person to quit and open it again.
    Swapped(Version),
    /// The update to this version didn't open, and this copy was put back
    /// in its place (said once, when it opens).
    PutBack(Version),
    /// It couldn't be done. With a release, downloading it by hand is
    /// still the way.
    Failed {
        release: Option<Release>,
        why: String,
    },
}

/// Why an update can't be installed from here, when it's nothing going
/// wrong: said with the release, and the download offered instead.
fn by_hand(why: &str) -> String {
    tr!("{why} Download it from GitHub instead.", why = why)
}

/// What a cancelled install comes back with: never shown (it goes back to
/// the offer), so it stays as it is in every language.
const CANCELLED: &str = "Cancelled.";

fn run(cmd: &mut Command) -> Result<String, String> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            tr!(
                "couldn't run {program}: {error}",
                program = format!("{:?}", cmd.get_program()),
                error = e
            )
        })?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if out.status.success() {
        Ok(text(&out.stdout))
    } else {
        Err(match text(&out.stderr) {
            e if e.is_empty() => tr!("{program} failed", program = format!("{:?}", cmd.get_program())),
            e => e,
        })
    }
}

fn curl() -> Command {
    let mut c = Command::new(crate::teach::rehearse::program("curl"));
    crate::no_console(&mut c);
    c.args(["--disable", "--fail", "--silent", "--show-error", "--location"])
        .args(["--connect-timeout", "20"])
        // A download that stops arriving ends (under 1 KB/s for a minute),
        // rather than leaving the update "downloading" until the app quits.
        .args(["--speed-limit", "1024", "--speed-time", "60"])
        // Never redirected off https (the feed and its downloads are
        // https; plain http is only a feed on this computer, for trying).
        .args(["--proto", "=https,http", "--proto-redir", "=https"])
        .args([
            "--user-agent",
            concat!("ZigZag/", env!("CARGO_PKG_VERSION")),
        ]);
    c
}

/// Only https, or a local loopback test server (`http://127.0.0.1[:port]/...`).
fn allowed_download_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    url.strip_prefix("http://127.0.0.1").is_some_and(|rest| {
        rest.starts_with('/')
            || rest.strip_prefix(':').is_some_and(|p| {
                let port = p.split('/').next().unwrap_or("");
                !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
            })
    })
}

/// The latest release, asked of `feed`.
fn fetch(feed: &str) -> Result<Release, String> {
    let text = if !allowed_download_url(feed) {
        Err("invalid URL".to_string())
    } else {
        run(curl()
            .args(["--max-time", "30"])
            .args(["--header", "Accept: application/vnd.github+json"])
            .arg("--")
            .arg(feed))
    }
    .map_err(|e| tr!("Couldn't reach GitHub to look for updates ({error}).", error = e))?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| tr("GitHub's answer about the latest release couldn't be read.").to_string())?;
    release_from_json(&v, std::env::consts::OS)
        .ok_or_else(|| tr("The latest release on GitHub isn't one ZigZag can update to.").to_string())
}

/// The `.app` this is running from.
pub fn running_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension().is_some_and(|e| e == "app") && exe.parent()?.ends_with("Contents/MacOS"))
        .then(|| app.to_path_buf())
}

/// The extracted Linux release directory this is running from, when
/// `zigzag-studio` sits alongside its bundled `fonts/` folder.
pub fn running_linux_dir() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let dir = exe.parent()?;
    (dir.join("zigzag-studio").is_file() && dir.join("fonts").is_dir())
        .then(|| dir.to_path_buf())
}

/// Whether this Linux copy sits in a user-writable extracted directory
/// (not Flatpak, `/usr`, `/app`, or `/snap`) and can replace itself.
fn linux_install_writable() -> bool {
    static WRITABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WRITABLE.get_or_init(|| {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return false;
        }
        if Path::new("/.flatpak-info").exists() {
            return false;
        }
        let Some(dir) = running_linux_dir() else {
            return false;
        };
        if dir.starts_with("/usr") || dir.starts_with("/app") || dir.starts_with("/snap") {
            return false;
        }
        let probe = dir.join(format!(".zigzag-write-probe-{}", std::process::id()));
        if std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .is_ok()
        {
            let _ = std::fs::remove_file(&probe);
            true
        } else {
            false
        }
    })
}

fn linux_exe(install_dir: &Path) -> PathBuf {
    install_dir.join("zigzag-studio")
}

/// Root path whose parent holds `.ZigZag-previous` and `.ZigZag-update-*`
/// on macOS (`.../ZigZag.app`) and Linux (`.../zigzag/zigzag-studio`).
fn state_root() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        running_app()
    } else if cfg!(target_os = "linux") {
        running_linux_dir().map(|d| linux_exe(&d))
    } else {
        None
    }
}

/// The Developer ID team an app is signed by, if it's signed by one.
fn team_of(app: &Path) -> Option<String> {
    let out = Command::new("codesign")
        .args(["--display", "--verbose=2"])
        .arg(app)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "not set")
        .map(str::to_string)
}

fn plist(app: &Path, key: &str) -> Option<String> {
    run(Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Print :{key}")])
        .arg(app.join("Contents/Info.plist")))
    .ok()
}

/// The argument a copy of ZigZag is run with to ask whether it runs.
pub const SELF_CHECK: &str = "--self-check";
/// What it prints when it does.
const SELF_CHECK_OK: &str = "zigzag-self-check ok";

/// `--self-check`: start, do a little real work (read a drawing and plan
/// its stitches) and say so, without a window, the settings folder or a
/// ZigZag that's already running coming into it. The exit code: 0 when
/// it's well.
pub fn self_check() -> i32 {
    const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect x="5" y="5" width="30" height="30" fill="#c0392b"/></svg>"##;
    let planned = std::panic::catch_unwind(|| {
        zigzag::document::Document::from_svg(DRAWING, "self-check", None)
            .map(|doc| doc.plan().stitch_count())
    });
    match planned {
        Ok(Ok(n)) if n > 0 => {
            println!("{SELF_CHECK_OK} {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Ok(Ok(_)) => {
            eprintln!("self-check: a square planned to no stitches");
            1
        }
        Ok(Err(e)) => {
            eprintln!("self-check: {e:#}");
            1
        }
        Err(_) => 1,
    }
}

/// How long a copy gets to answer `--self-check` (the first run of a new
/// program can wait on the system looking it over).
const SELF_CHECK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Run `exe` with `--self-check`, and hear that it's well.
/// (`cancelled` is asked while it's waited for: the copy is stopped.)
fn run_self_check(exe: &Path, cancelled: &dyn Fn() -> bool) -> Result<String, String> {
    let not = |why: &str| {
        tr!(
            "The update didn't pass its own check on this computer, so it wasn't installed ({error}). Nothing was changed.",
            error = why
        )
    };
    let mut child = Command::new(exe)
        .arg(SELF_CHECK)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| not(&e.to_string()))?;
    let began = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if cancelled() => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CANCELLED.into());
            }
            Ok(None) if began.elapsed() < SELF_CHECK_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(not("it didn't answer"));
            }
            Err(e) => return Err(not(&e.to_string())),
        }
    };
    let mut said = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = std::io::Read::read_to_string(&mut out, &mut said);
    }
    if status.success() && said.contains(SELF_CHECK_OK) {
        Ok(said)
    } else {
        Err(not(&format!("{status}")))
    }
}

/// Run the copy at `app` with `--self-check`, and hear that it's well.
fn runs(app: &Path, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    let exe = plist(app, "CFBundleExecutable").ok_or_else(|| {
        tr!(
            "The update didn't pass its own check on this Mac, so it wasn't installed ({error}). Nothing was changed.",
            error = "no program in it"
        )
    })?;
    run_self_check(&app.join("Contents/MacOS").join(exe), cancelled).map(|_| ())
}

/// `14.6.1` as numbers, to compare.
fn numbers(version: &str) -> Option<Vec<u32>> {
    version.trim().split('.').map(|p| p.parse().ok()).collect()
}

/// Whether macOS `have` is at least the `need` an app asks for. (When
/// either can't be read, yes: the self-check has the last word.)
pub fn os_is_enough(need: &str, have: &str) -> bool {
    match (numbers(need), numbers(have)) {
        (Some(mut need), Some(mut have)) => {
            // (13.0 is 13.0.0: the shorter one is filled out with zeros,
            // or it would count as the older.)
            let parts = need.len().max(have.len());
            need.resize(parts, 0);
            have.resize(parts, 0);
            have >= need
        }
        _ => true,
    }
}

/// That the app at `app` is for a macOS no newer than this one.
fn fits_this_mac(app: &Path) -> Result<(), String> {
    let (Some(need), Ok(have)) = (
        plist(app, "LSMinimumSystemVersion"),
        run(Command::new("sw_vers").arg("-productVersion")),
    ) else {
        return Ok(());
    };
    if os_is_enough(&need, &have) {
        Ok(())
    } else {
        Err(tr!(
            "This release needs macOS {need} or later, and this Mac has {have}, so it wasn't installed. Nothing was changed.",
            need = need.trim(),
            have = have.trim()
        ))
    }
}

/// That the app at `app` is signed, intact, by `team` (the team the copy
/// that's running is signed by). `unsigned`: with no team of our own,
/// anything intact will do.
fn genuine(app: &Path, team: &Option<String>, unsigned: bool) -> Result<(), String> {
    let mut verify = Command::new("codesign");
    verify.args(["--verify", "--deep", "--strict"]);
    // Signed with a Developer ID that Apple issued to our team: without
    // this, a signature made with a home-made certificate that names the
    // team would pass (the team is only read from what the signature says).
    if let Some(r) = team.as_deref().and_then(developer_id_requirement) {
        verify.arg(format!("-R={r}"));
    }
    run(verify.arg(app)).map_err(|e| {
        tr!("The update's signature isn't valid, so it wasn't installed ({error}).", error = e)
    })?;
    match (team, team_of(app)) {
        (Some(ours), Some(theirs)) if *ours == theirs => Ok(()),
        (None, _) if unsigned => Ok(()),
        _ => Err(
            tr("The update isn't signed by ZigZag's developer, so it wasn't installed.")
                .to_string(),
        ),
    }
}

/// What `codesign` is to hold a signature to for `team`: a Developer ID
/// certificate for it, under Apple's own root. None for a team that isn't
/// written as Apple writes them (it goes into the requirement as text).
fn developer_id_requirement(team: &str) -> Option<String> {
    (team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())).then(|| {
        format!(
            "anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
             and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
             and certificate leaf[subject.OU] = \"{team}\""
        )
    })
}

/// Where the version before this one is kept: a folder beside the app
/// (so putting it back is one step, with the permissions installing
/// needed), hidden. In it:
///
/// * [`KEPT_APP`]: the old app. Not called `.app`, so nothing takes it
///   for a second ZigZag to open files with.
/// * [`PENDING`]: the version just installed, until it has drawn its
///   window once (see [`Updater::settle`]).
/// * [`PUT_BACK`]: a version that didn't open, when the old one was put
///   back for it and hasn't said so yet.
/// * [`SKIP`]: a version not to offer unasked (it didn't open here, or it
///   was gone back from).
/// * [`KEPT_AT`]: when the old app was kept, which is what its fortnight
///   is counted from.
/// * [`KEPT_VERSION`]: the version of the kept copy (for Linux, which has
///   no Info.plist).
pub const KEPT_DIR: &str = ".ZigZag-previous";
const KEPT_APP: &str = "ZigZag.kept";
const KEPT_VERSION: &str = "kept-version";
const PENDING: &str = "pending";
const PUT_BACK: &str = "put-back";
const SKIP: &str = "skip";
/// When the old app was kept (seconds since 1970). The app's own folder
/// can't say: moved, it keeps the date it was installed.
const KEPT_AT: &str = "kept-at";
/// A version whose download, begun unasked, failed here, and when
/// (`0.1.16 1764460800`): not begun unasked again for a day.
const FAILED: &str = "failed";
/// How long a failed version isn't tried again unasked.
const RETRY_AFTER: u64 = 24 * 60 * 60;
/// A new app that quits sooner than this without having drawn its window
/// didn't open: the old one goes back. (Seconds.)
const OPENS_WITHIN: u32 = 120;
/// How long the old app is kept.
const KEEP_FOR: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 60 * 60);

fn kept_dir(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(KEPT_DIR))
}

/// Keep `old` (the app just replaced) as the one to go back to, in place
/// of any kept before, and note that `version` is yet to open. False when
/// it couldn't be kept (it's left where it is, to be cleared away).
fn keep_previous(app: &Path, old: &Path, version: &str) -> bool {
    let Some(keep) = kept_dir(app) else {
        return false;
    };
    let _ = std::fs::remove_dir_all(&keep);
    let kept = std::fs::create_dir(&keep).is_ok()
        && std::fs::write(keep.join(PENDING), version).is_ok()
        && std::fs::write(keep.join(KEPT_AT), since_1970(std::time::SystemTime::now()).to_string())
            .is_ok()
        && std::fs::write(keep.join(KEPT_VERSION), env!("CARGO_PKG_VERSION")).is_ok()
        && std::fs::rename(old, keep.join(KEPT_APP)).is_ok();
    if !kept {
        let _ = std::fs::remove_dir_all(&keep);
    }
    kept
}

fn since_1970(at: std::time::SystemTime) -> u64 {
    at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether the app kept in `keep` has been kept [`KEEP_FOR`] by `now`:
/// from when it was kept (its note), not the date on its folder, which is
/// from when it was installed. (No note that reads: it stays.)
fn kept_long_enough(keep: &Path, now: std::time::SystemTime) -> bool {
    std::fs::read_to_string(keep.join(KEPT_AT))
        .ok()
        .and_then(|at| at.trim().parse::<u64>().ok())
        .is_some_and(|at| since_1970(now).saturating_sub(at) >= KEEP_FOR.as_secs())
}

/// Note that `version`'s download, begun unasked, failed (at `now`).
fn note_failed(app: &Path, version: Version, now: std::time::SystemTime) {
    if let Some(keep) = kept_dir(app) {
        let _ = std::fs::create_dir_all(&keep);
        let _ = std::fs::write(
            keep.join(FAILED),
            format!("{} {}", version_name(version), since_1970(now)),
        );
    }
}

/// The version noted as failed beside `app` within the last day.
fn failed_lately(app: &Path, now: std::time::SystemTime) -> Option<Version> {
    let note = std::fs::read_to_string(kept_dir(app)?.join(FAILED)).ok()?;
    let mut parts = note.split_whitespace();
    let version = parse_version(parts.next()?)?;
    let at: u64 = parts.next()?.parse().ok()?;
    (since_1970(now).saturating_sub(at) < RETRY_AFTER).then_some(version)
}

/// The version kept beside `app` to go back to, if there is one.
pub fn previous(app: &Path) -> Option<Version> {
    let keep = kept_dir(app)?;
    let kept = keep.join(KEPT_APP);
    if !kept.is_dir() {
        return None;
    }
    if app.extension().is_some_and(|e| e == "app") {
        parse_version(&plist(&kept, "CFBundleShortVersionString")?)
    } else {
        noted(app, KEPT_VERSION)
    }
}

/// A version named by one of the kept folder's notes.
fn noted(app: &Path, note: &str) -> Option<Version> {
    parse_version(&std::fs::read_to_string(kept_dir(app)?.join(note)).ok()?)
}

/// Put the kept version back in the place of `app` (the copy running),
/// and note this one as not to be offered unasked. Returns what's left of
/// this copy, to be deleted once it has quit.
pub fn go_back(app: &Path, unsigned: bool) -> Result<PathBuf, String> {
    let keep = kept_dir(app).ok_or(tr("ZigZag couldn't tell where it's installed."))?;
    let kept = keep.join(KEPT_APP);
    let gone = || by_hand(tr("The version before this one isn't kept on this Mac any more."));
    if !kept.is_dir() {
        return Err(gone());
    }
    // It's checked as an update is: it has been lying in a folder.
    let team = team_of(app);
    if (team.is_none() && !unsigned)
        || genuine(&kept, &team, unsigned).is_err()
        || plist(&kept, "CFBundleIdentifier") != plist(app, "CFBundleIdentifier")
    {
        return Err(by_hand(tr(
            "The version kept on this Mac couldn't be checked, so it wasn't put back.",
        )));
    }
    let left = keep.join("ZigZag.left");
    let _ = std::fs::remove_dir_all(&left);
    std::fs::rename(app, &left).map_err(|e| {
        by_hand(&tr!(
            "ZigZag couldn't move itself aside ({error}), so it can't replace itself.",
            error = e
        ))
    })?;
    if let Err(e) = std::fs::rename(&kept, app) {
        let back = std::fs::rename(&left, app);
        return Err(match back {
            Ok(()) => tr!("Couldn't put the earlier version in place ({error}). Nothing was changed.", error = e),
            Err(_) => tr!(
                "Couldn't put the earlier version in place ({error}), and this ZigZag is now at {old}. Move it back to {app}.",
                error = e,
                old = left.display(),
                app = app.display()
            ),
        });
    }
    let _ = std::fs::remove_file(keep.join(PENDING));
    let _ = std::fs::remove_file(keep.join(KEPT_AT));
    let _ = std::fs::write(keep.join(SKIP), env!("CARGO_PKG_VERSION"));
    Ok(left)
}

/// A folder that's emptied (and an image mounted there let go of) when
/// it's done with, however that comes about.
struct Scratch {
    dir: PathBuf,
    mounted: Option<PathBuf>,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(m) = &self.mounted {
            let _ = Command::new("hdiutil")
                .args(["detach", "-force", "-quiet"])
                .arg(m)
                .stdin(Stdio::null())
                .output();
        }
        // If both installing the new app and restoring the old one failed,
        // this is the only copy left. Keep it at the recovery path reported
        // to the user, while still detaching the downloaded image above.
        if !has_old_backup(&self.dir) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Download `release`, check it, and put it in the place of `app`:
/// [`prepare_mac`], then [`swap_mac`] at once.
///
/// Returns the staging folder, to be deleted once this copy has quit. The
/// old app is kept beside the new one (see [`KEPT_DIR`]).
#[cfg_attr(not(test), allow(dead_code))]
pub fn install_mac(
    release: &Release,
    app: &Path,
    unsigned: bool,
    got: &dyn Fn(u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let stage = prepare_mac(release, app, unsigned, got, cancelled)?;
    swap_mac(&stage, app, unsigned)?;
    Ok(stage)
}

/// In a staging folder, the note that the app in it is downloaded and
/// checked, ready to change places with the one that's running: the
/// version it is.
const READY: &str = "ready";

/// The update that's ready beside `app`, if one is: downloaded and checked
/// by a copy that then quit without changing places with it. The newest,
/// when it's newer than this copy.
pub fn staged(app: &Path) -> Option<(Version, PathBuf)> {
    ready_stages(app)
        .into_iter()
        .filter(|(v, _)| *v > this_version())
        .max_by_key(|(v, _)| *v)
}

fn has_old_backup(dir: &Path) -> bool {
    dir.join("ZigZag-old.app").exists() || dir.join("ZigZag-old").exists()
}

/// Every staging folder beside `app` that holds an update ready to go in.
/// (Not one with anything else in it: a download under way, or the old
/// app after a change of places that went wrong.)
fn ready_stages(app: &Path) -> Vec<(Version, PathBuf)> {
    let Some(home) = app.parent() else {
        return Vec::new();
    };
    let is_mac = app.extension().is_some_and(|e| e == "app");
    std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".ZigZag-update-"))
        .filter_map(|e| {
            let dir = e.path();
            let version = parse_version(&std::fs::read_to_string(dir.join(READY)).ok()?)?;
            let staged_ok = if is_mac {
                dir.join("ZigZag.app").is_dir()
            } else {
                dir.join("ZigZag/zigzag-studio").is_file()
            };
            (staged_ok && !has_old_backup(&dir)).then_some((version, dir))
        })
        .collect()
}

/// The staging folders beside `app` left by a download that was cut short
/// (ZigZag quit, or stopped, part-way): not ready, and not holding the old
/// app after a change of places that went wrong, which is kept for the
/// person to recover.
fn unfinished_stages(app: &Path) -> Vec<PathBuf> {
    let Some(home) = app.parent() else {
        return Vec::new();
    };
    std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".ZigZag-update-"))
        .map(|e| e.path())
        .filter(|dir| dir.is_dir() && !dir.join(READY).exists() && !has_old_backup(dir))
        .collect()
}

/// Delete staging folder `dir`, letting go first of a disk image that may
/// still be open in it.
fn clear_stage(dir: &Path) {
    let image = dir.join("image");
    if cfg!(target_os = "macos") && image.is_dir() {
        let _ = Command::new("hdiutil")
            .args(["detach", "-force", "-quiet"])
            .arg(&image)
            .stdin(Stdio::null())
            .output();
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// What a download's progress is told once all of it has arrived,
/// whatever size the release said it would be: what's left is checking.
pub(crate) const DOWNLOADED: u64 = u64::MAX;

/// Download the platform package with progress and read its checksum.
/// The caller also verifies the package signature and expected version.
fn download(
    asset: &Asset,
    sums: &str,
    dest: &Path,
    got: &dyn Fn(u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<String, String> {
    let mut child = curl()
        .args(["--retry", "2", "--output"])
        .arg(dest)
        .arg("--")
        .arg(&asset.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tr!("Couldn't start the download ({error}).", error = e))?;
    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CANCELLED.into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                got(std::fs::metadata(dest).map_or(0, |m| m.len()));
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(e) => return Err(tr!("The download stopped ({error}).", error = e)),
        }
    };
    if !status.success() {
        let mut why = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut why);
        }
        return Err(tr!(
            "The download didn't finish ({error}).",
            error = why.trim().trim_start_matches("curl: ")
        ));
    }
    // (All of it. How far along it is was only said while curl was still
    // running, so a download that ended between two looks, as a quick one
    // does, left the button at "Downloading 0%" through the checking.)
    got(DOWNLOADED);
    let listed = listed_checksum(asset, sums)?;
    if cancelled() {
        return Err(CANCELLED.into());
    }
    Ok(listed)
}

fn listed_checksum(asset: &Asset, sums: &str) -> Result<String, String> {
    run(curl().args(["--max-time", "30"]).arg("--").arg(sums))
        .ok()
        .and_then(|text| sum_for(&text, &asset.name))
        .ok_or_else(|| tr("The release's checksums couldn't be read, so the download can't be checked.").into())
}

/// Download `release` and check it, as far as a copy of it beside `app`
/// that's ready to change places with it (see [`swap_mac`]): `app` itself
/// isn't touched. `unsigned`: take an update that isn't signed by a
/// Developer ID team (only ever for a copy of ZigZag that isn't either: a
/// build from source, to try the updater). `got` hears how much has
/// arrived, and [`DOWNLOADED`] once it's all there; `cancelled` is asked
/// whether to give up.
///
/// Returns the staging folder, with the new app in it.
pub fn prepare_mac(
    release: &Release,
    app: &Path,
    unsigned: bool,
    got: &dyn Fn(u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let name = version_name(release.version);
    let (Some(asset), Some(sums)) = (&release.asset, &release.sums) else {
        return Err(by_hand(tr(
            "This release doesn't have a download ZigZag can install by itself.",
        )));
    };
    let shown = app.to_string_lossy();
    if shown.contains("/AppTranslocation/") || shown.starts_with("/Volumes/") {
        return Err(tr(
            "ZigZag is running from where it was downloaded, not from Applications, so it can't replace itself. Move it to Applications first, or download it from GitHub instead.",
        )
        .to_string());
    }
    let home = app
        .parent()
        .ok_or(tr("ZigZag couldn't tell where it's installed."))?;
    // What this copy is signed by decides what an update must be.
    let team = team_of(app);
    if team.is_none() && !unsigned {
        return Err(by_hand(tr(
            "This copy of ZigZag wasn't signed by its developer (it was built from source), so it can't check that an update is the real thing.",
        )));
    }
    // Beside the app, so the two can change places in one step (and
    // finding out now whether there's permission to). Never overwrite
    // an earlier stage: it may hold the old app after a failed rollback.
    // (Its name is this run's alone: a process id comes round again, and
    // a folder left by a download that was cut short would be in the way.)
    let stage = home.join(format!(
        ".ZigZag-update-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    ));
    std::fs::create_dir(&stage).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            return by_hand(&tr!(
                "Files from an earlier update are still at {folder}. Keep them until ZigZag has been recovered.",
                folder = stage.display()
            ));
        }
        by_hand(&tr!(
            "ZigZag can't write to {folder} ({error}), so it can't replace itself.",
            folder = home.display(),
            error = e
        ))
    })?;
    let mut scratch = Scratch {
        dir: stage.clone(),
        mounted: None,
    };

    // 1. The download, and that it arrived whole.
    let dmg = stage.join(&asset.name);
    let listed = download(asset, sums, &dmg, got, cancelled)?;
    let sum = run(Command::new("shasum").args(["-a", "256"]).arg(&dmg))
        .ok()
        .and_then(|out| out.split_whitespace().next().map(str::to_ascii_lowercase))
        .ok_or(tr("The download couldn't be checked."))?;
    if sum != listed {
        return Err(tr("The download doesn't match the release's checksum. Nothing was changed; try again later.").into());
    }
    if cancelled() {
        return Err(CANCELLED.into());
    }

    // 2. Open the disk image, and check the app in it is ZigZag's: signed,
    // intact, by the team this copy is signed by, and the version said.
    let mount = stage.join("image");
    std::fs::create_dir(&mount).map_err(|e| tr!("Couldn't open the download ({error}).", error = e))?;
    run(Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-quiet"])
        .arg("-mountpoint")
        .arg(&mount)
        .arg(&dmg))
    .map_err(|e| tr!("Couldn't open the download ({error}).", error = e))?;
    scratch.mounted = Some(mount.clone());
    let fresh = mount.join("ZigZag.app");
    genuine(&fresh, &team, unsigned)?;
    if plist(&fresh, "CFBundleShortVersionString").as_deref() != Some(name.as_str())
        || plist(&fresh, "CFBundleIdentifier") != plist(app, "CFBundleIdentifier")
    {
        return Err(tr!(
            "The download isn't ZigZag {version}, so it wasn't installed.",
            version = name
        ));
    }

    // 3. A copy of it beside the app that's running, checked again (a
    // copy can go wrong too).
    let new = stage.join("ZigZag.app");
    run(Command::new("ditto").arg(&fresh).arg(&new))
        .map_err(|e| tr!("Couldn't copy the update into place ({error}).", error = e))?;
    genuine(&new, &team, unsigned)?;
    // 3½. And that it's one that works here: for this macOS, and able to
    // start and plan a stitch (a release can be signed and still broken).
    fits_this_mac(&new)?;
    runs(&new, cancelled)?;
    if cancelled() {
        return Err(CANCELLED.into());
    }

    // (The image is let go of here; the folder, with the new app in it,
    // stays until the two have changed places.)
    if let Some(m) = scratch.mounted.take() {
        let _ = Command::new("hdiutil")
            .args(["detach", "-force", "-quiet"])
            .arg(&m)
            .stdin(Stdio::null())
            .output();
    }
    let _ = std::fs::remove_dir(&mount);
    let _ = std::fs::remove_file(&dmg);
    std::fs::write(stage.join(READY), &name)
        .map_err(|e| tr!("Couldn't copy the update into place ({error}).", error = e))?;
    std::mem::forget(scratch);
    Ok(stage)
}

/// The app that [`prepare_mac`] left in `stage` and `app` change places.
/// The new one is checked again first (it has been lying in a folder,
/// perhaps since the last time ZigZag was open). The old app is kept
/// beside the new one (see [`KEPT_DIR`]); `stage` is to be deleted once
/// this copy has quit.
pub fn swap_mac(stage: &Path, app: &Path, unsigned: bool) -> Result<(), String> {
    let new = stage.join("ZigZag.app");
    let name = std::fs::read_to_string(stage.join(READY))
        .ok()
        .filter(|_| new.is_dir())
        .ok_or_else(|| by_hand(tr("The update that was ready isn't there any more.")))?;
    let name = name.trim().to_string();
    let team = team_of(app);
    if team.is_none() && !unsigned {
        return Err(by_hand(tr(
            "This copy of ZigZag wasn't signed by its developer (it was built from source), so it can't check that an update is the real thing.",
        )));
    }
    genuine(&new, &team, unsigned)?;
    if plist(&new, "CFBundleShortVersionString").as_deref() != Some(name.as_str())
        || plist(&new, "CFBundleIdentifier") != plist(app, "CFBundleIdentifier")
    {
        return Err(tr!(
            "The download isn't ZigZag {version}, so it wasn't installed.",
            version = name
        ));
    }
    // 4. The two change places. From here the old app is kept (in the
    // staging folder) until the new one is in: if that fails, it goes
    // back.
    let old = stage.join("ZigZag-old.app");
    std::fs::rename(app, &old).map_err(|e| {
        by_hand(&tr!(
            "ZigZag couldn't move itself aside ({error}), so it can't replace itself.",
            error = e
        ))
    })?;
    if let Err(e) = std::fs::rename(&new, app) {
        let back = std::fs::rename(&old, app);
        return Err(match back {
            Ok(()) => tr!("Couldn't put the update in place ({error}). Nothing was changed.", error = e),
            Err(_) => tr!(
                "Couldn't put the update in place ({error}), and the old ZigZag is now at {old}. Move it back to {app}.",
                error = e,
                old = old.display(),
                app = app.display()
            ),
        });
    }
    let _ = std::fs::remove_file(stage.join(READY));
    // 5. The old app is kept to go back to (and put back by itself if
    // the new one doesn't open: see `relaunch_after_quit`). If it can't be
    // kept it stays in the staging folder, and goes with it.
    keep_previous(app, &old, &name);
    Ok(())
}

/// Once the process `pid` (this copy) has quit: clear away what's left
/// of it, and open the app at `app` (with `opener`: `open`).
///
/// When that app is a version yet to open (the kept folder's `pending`
/// note), it's opened and waited for (`opener -W`). If it has quit within
/// [`OPENS_WITHIN`] seconds and the note is still there, it never drew its
/// window: the app kept beside it goes back in its place, the note becomes
/// the one the old app reads to say so, and the old app is opened.
fn relaunch_after_quit(pid: u32, app: &Path, leftovers: &Path, opener: &str) -> Result<(), String> {
    relaunch_traced(pid, app, leftovers, opener, None)
}

/// Linux counterpart to [`prepare_mac`]: downloads the release `.tar.gz`,
/// verifies its SHA-256 against `SHA256SUMS-linux.txt`, extracts it into a
/// staging folder inside `install_dir`, and runs `zigzag-studio --self-check`.
pub fn prepare_linux(
    release: &Release,
    install_dir: &Path,
    got: &dyn Fn(u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let name = version_name(release.version);
    let (Some(asset), Some(sums)) = (&release.asset, &release.sums) else {
        return Err(by_hand(tr(
            "This release doesn't have a download ZigZag can install by itself.",
        )));
    };
    let stage = install_dir.join(format!(
        ".ZigZag-update-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    ));
    std::fs::create_dir(&stage).map_err(|e| {
        by_hand(&tr!(
            "ZigZag can't write to {folder} ({error}), so it can't replace itself.",
            folder = install_dir.display(),
            error = e
        ))
    })?;
    let scratch = Scratch {
        dir: stage.clone(),
        mounted: None,
    };

    let tarball = stage.join(&asset.name);
    let listed = download(asset, sums, &tarball, got, cancelled)?;
    let sum = run(Command::new("sha256sum").arg(&tarball))
        .ok()
        .and_then(|out| out.split_whitespace().next().map(str::to_ascii_lowercase))
        .ok_or(tr("The download couldn't be checked."))?;
    if sum != listed {
        return Err(tr(
            "The download doesn't match the release's checksum. Nothing was changed; try again later.",
        )
        .into());
    }
    if cancelled() {
        return Err(CANCELLED.into());
    }

    let extracted = stage.join("extracted");
    std::fs::create_dir(&extracted)
        .map_err(|e| tr!("Couldn't open the download ({error}).", error = e))?;
    run(Command::new("tar")
        .args(["-xzf"])
        .arg(&tarball)
        .arg("-C")
        .arg(&extracted))
    .map_err(|e| tr!("Couldn't open the download ({error}).", error = e))?;

    let expected = extracted.join(format!("ZigZag-{name}-x86_64-linux"));
    let unpacked = if expected.is_dir() {
        expected
    } else {
        std::fs::read_dir(&extracted)
            .ok()
            .and_then(|mut it| {
                it.find_map(|e| e.ok().map(|e| e.path()).filter(|p| p.is_dir()))
            })
            .ok_or_else(|| tr("Couldn't find ZigZag inside the download."))?
    };
    let new_dir = stage.join("ZigZag");
    std::fs::rename(&unpacked, &new_dir)
        .map_err(|e| tr!("Couldn't copy the update into place ({error}).", error = e))?;
    let _ = std::fs::remove_dir_all(&extracted);
    let _ = std::fs::remove_file(&tarball);

    let new_exe = new_dir.join("zigzag-studio");
    if !new_exe.is_file() {
        return Err(tr("The download doesn't contain zigzag-studio.").into());
    }
    let said = run_self_check(&new_exe, cancelled)?;
    let expected_line = format!("{SELF_CHECK_OK} {name}");
    if !said.lines().any(|l| l.trim() == expected_line) {
        return Err(tr!(
            "The download isn't ZigZag {version}, so it wasn't installed.",
            version = name
        ));
    }
    if cancelled() {
        return Err(CANCELLED.into());
    }

    std::fs::write(stage.join(READY), &name)
        .map_err(|e| tr!("Couldn't copy the update into place ({error}).", error = e))?;
    std::mem::forget(scratch);
    Ok(stage)
}

/// Relative file names, one per line. A directory such as fonts/ can
/// hold the person's own files too and is never moved as a unit.
const SHIPPED: &str = "shipped";
const PACKAGE_FILES: &str = ".ZigZag-files";

fn shipped_names(dir: &Path) -> Result<Vec<PathBuf>, String> {
    fn walk(dir: &Path, at: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(dir.join(at))? {
            let e = e?;
            let name = at.join(e.file_name());
            if e.file_type()?.is_dir() {
                walk(dir, &name, out)?;
            } else if e.file_type()?.is_file()
                && name.to_str().is_some_and(|s| !s.contains(['\n', '\r']))
            {
                out.push(name);
            } else {
                return Err(std::io::Error::other(format!("Unexpected release entry {}", name.display())));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, Path::new(""), &mut files)
        .map_err(|e| tr!("Couldn't read {folder} ({error}).", folder = dir.display(), error = e))?;
    files.sort();
    Ok(files)
}

fn file_list(files: &[PathBuf]) -> String {
    files.iter().map(|n| format!("{}\n", n.display())).collect()
}

fn noted_shipped(install_dir: &Path) -> Vec<PathBuf> {
    kept_dir(&linux_exe(install_dir))
        .and_then(|keep| std::fs::read_to_string(keep.join(SHIPPED)).ok())
        .or_else(|| std::fs::read_to_string(install_dir.join(PACKAGE_FILES)).ok())
        .map(|t| t.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect())
        .unwrap_or_default()
}

/// Never descend through a linked parent in the install tree, or move a
/// directory that happens to have the name of a shipped file.
fn release_path(root: &Path, name: &Path, create: bool) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};
    let mut path = root.to_owned();
    let mut parts = name.components().peekable();
    while let Some(part) = parts.next() {
        let std::path::Component::Normal(n) = part else {
            return Err(Error::other("Invalid release path"));
        };
        path.push(n);
        if parts.peek().is_some() {
            match path.symlink_metadata() {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(Error::other(format!("Not a directory: {}", path.display()))),
                Err(e) if e.kind() == ErrorKind::NotFound && create => std::fs::create_dir(&path)?,
                Err(e) => return Err(e),
            }
        }
    }
    Ok(path)
}

/// Move only regular files and never overwrite a different file on the
/// way in. Roll back the whole move if any file was blocked.
fn move_named(from: &Path, to: &Path, names: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut moved: Vec<PathBuf> = Vec::new();
    for name in names {
        let one = || -> std::io::Result<()> {
            let src = release_path(from, name, false)?;
            if !src.symlink_metadata()?.is_file() {
                return Err(std::io::Error::other(format!("Not a regular file: {}", src.display())));
            }
            let dst = release_path(to, name, true)?;
            match dst.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
                Ok(_) => return Err(std::io::Error::other(format!("Already exists: {}", dst.display()))),
            }
            std::fs::rename(src, dst)
        };
        match one() {
            Ok(()) => moved.push(name.clone()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !from.join(name).exists() => continue,
            Err(e) => {
                for m in moved.iter().rev() {
                    let _ = std::fs::rename(to.join(m), from.join(m));
                }
                return Err(format!("{e}"));
            }
        }
    }
    Ok(moved)
}

/// A failed move can leave empty parent directories. Clean those up
/// without ever removing a file that couldn't be put back.
fn remove_empty_tree(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty_tree(&e.path());
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

fn aside_failed(e: impl std::fmt::Display) -> String {
    by_hand(&tr!(
        "ZigZag couldn't move itself aside ({error}), so it can't replace itself.",
        error = e
    ))
}

/// Linux counterpart to [`swap_mac`]: moves ZigZag's own files out of
/// `install_dir` to `.ZigZag-previous/ZigZag.kept` and the staged release's
/// into it, keeping the install path and any symlinks to it intact.
/// Anything else in the folder stays where it is.
pub fn swap_linux(stage: &Path, install_dir: &Path) -> Result<(), String> {
    let new_dir = stage.join("ZigZag");
    let name = std::fs::read_to_string(stage.join(READY))
        .ok()
        .filter(|_| new_dir.join("zigzag-studio").is_file())
        .ok_or_else(|| by_hand(tr("The update that was ready isn't there any more.")))?;
    let name = name.trim().to_string();
    let shipped = shipped_names(&new_dir)?;
    // On a first update the extracted package lists its files. Older
    // packages without a list can only be matched by exact file name.
    let mut leaving = noted_shipped(install_dir);
    if leaving.is_empty() {
        leaving.clone_from(&shipped);
    }

    let old_dir = stage.join("ZigZag-old");
    std::fs::create_dir(&old_dir).map_err(aside_failed)?;
    let aside = match move_named(install_dir, &old_dir, &leaving) {
        Ok(moved) => moved,
        Err(e) => {
            // (Nothing was moved: the empty folder doesn't stay to hold this
            // update back, which can be tried again.)
            remove_empty_tree(&old_dir);
            return Err(aside_failed(e));
        }
    };
    if let Err(e) = move_named(&new_dir, install_dir, &shipped) {
        return Err(match move_named(&old_dir, install_dir, &aside) {
            Ok(_) => {
                remove_empty_tree(&old_dir);
                tr!(
                    "Couldn't put the update in place ({error}). Nothing was changed.",
                    error = e
                )
            }
            Err(_) => tr!(
                "Couldn't put the update in place ({error}), and the old ZigZag is now at {old}. Move it back to {app}.",
                error = e,
                old = old_dir.display(),
                app = install_dir.display()
            ),
        });
    }
    let _ = std::fs::remove_file(stage.join(READY));
    if keep_previous(&linux_exe(install_dir), &old_dir, &name)
        && let Some(keep) = kept_dir(&linux_exe(install_dir))
    {
        let _ = std::fs::write(keep.join(SHIPPED), file_list(&shipped));
    }
    Ok(())
}

/// Linux counterpart to [`go_back`]: ZigZag's own files now in `install_dir`
/// go to `.ZigZag-previous/ZigZag.left` and the kept ones come back. Anything
/// else in the folder (a design saved since the update) stays where it is.
pub fn go_back_linux(install_dir: &Path) -> Result<PathBuf, String> {
    let keep = kept_dir(&linux_exe(install_dir))
        .ok_or(tr("ZigZag couldn't tell where it's installed."))?;
    let kept = keep.join(KEPT_APP);
    let current = noted_shipped(install_dir);
    if !kept.join("zigzag-studio").is_file() || current.is_empty() {
        return Err(by_hand(tr(
            "The version before this one isn't kept on this computer any more.",
        )));
    }
    let restoring = shipped_names(&kept)?;
    let left = keep.join("ZigZag.left");
    let _ = std::fs::remove_dir_all(&left);
    std::fs::create_dir_all(&left).map_err(aside_failed)?;
    let aside = match move_named(install_dir, &left, &current) {
        Ok(moved) => moved,
        Err(e) => {
            remove_empty_tree(&left);
            return Err(aside_failed(e));
        }
    };
    if let Err(e) = move_named(&kept, install_dir, &restoring) {
        return Err(match move_named(&left, install_dir, &aside) {
            Ok(_) => {
                remove_empty_tree(&left);
                tr!(
                    "Couldn't put the earlier version in place ({error}). Nothing was changed.",
                    error = e
                )
            }
            Err(_) => tr!(
                "Couldn't put the earlier version in place ({error}), and this ZigZag is now at {old}. Move it back to {app}.",
                error = e,
                old = left.display(),
                app = install_dir.display()
            ),
        });
    }
    let _ = std::fs::remove_dir_all(&kept);
    let _ = std::fs::remove_file(keep.join(PENDING));
    let _ = std::fs::remove_file(keep.join(KEPT_AT));
    let _ = std::fs::remove_file(keep.join(KEPT_VERSION));
    let _ = std::fs::remove_file(keep.join(SHIPPED));
    let _ = std::fs::write(keep.join(SKIP), env!("CARGO_PKG_VERSION"));
    Ok(left)
}

/// What the relaunched copy is told when it's the one just installed, as the
/// version: so it can say, if it hands over to a ZigZag that's open already,
/// that it did open (see [`handed_over`]).
const WATCH_STARTUP: &str = "ZIGZAG_WATCH_STARTUP";

/// The copy just installed found ZigZag open already and handed over to it
/// (see `instance`), then exits at once: say it opened, as a first window
/// would, or the script waiting on it takes this clean exit for a start that
/// failed and puts the old version back over a good update.
#[cfg(target_os = "linux")]
pub(crate) fn handed_over() {
    if std::env::var(WATCH_STARTUP).ok().as_deref() == Some(env!("CARGO_PKG_VERSION"))
        && let Some(keep) = running_linux_dir().and_then(|d| kept_dir(&linux_exe(&d)))
    {
        let _ = std::fs::remove_file(keep.join(PENDING));
    }
}

/// Linux counterpart to [`relaunch_after_quit`]: waits for `pid` to exit,
/// cleans `leftovers`, launches `install_dir/zigzag-studio`, and if it exits
/// within [`OPENS_WITHIN`] seconds with `.ZigZag-previous/pending` still
/// present, restores `.ZigZag-previous/ZigZag.kept` and relaunches it.
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn relaunch_after_quit_linux(
    pid: u32,
    install_dir: &Path,
    leftovers: &Path,
) -> Result<(), String> {
    relaunch_linux_traced(pid, install_dir, leftovers, None)
}

#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn relaunch_linux_traced(
    pid: u32,
    install_dir: &Path,
    leftovers: &Path,
    trace: Option<&Path>,
) -> Result<(), String> {
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
rm -rf "$3"
exe="$2/zigzag-studio"
keep="$4"
if [ ! -e "$keep/pending" ]; then
    nohup "$exe" >/dev/null 2>&1 &
    exit 0
fi
began=$(date +%s)
ZIGZAG_WATCH_STARTUP=$(cat "$keep/pending") "$exe" >/dev/null 2>&1
[ -e "$keep/pending" ] || exit 0
[ $(( $(date +%s) - began )) -lt "$5" ] || exit 0
[ -d "$keep/ZigZag.kept" ] && [ -f "$keep/shipped" ] || exit 0
# Move only files listed by each release. Keep the directory trees in
# place, including files the user keeps there.
failed="$keep/ZigZag.failed"
old="$keep/ZigZag.kept"
mkdir "$failed" || exit 1
move_files() {
    while IFS= read -r n; do
        case "/$n/" in *"/../"*|*"//"*|*"/./"*) return 1 ;; esac
        [ -e "$1/$n" ] || continue
        [ -f "$1/$n" ] && [ ! -L "$1/$n" ] || return 1
        [ ! -e "$2/$n" ] && [ ! -L "$2/$n" ] || return 1
        parent="$n"
        while [ "${parent%/*}" != "$parent" ]; do
            parent=${parent%/*}
            [ ! -L "$1/$parent" ] && [ ! -L "$2/$parent" ] || return 1
        done
        case "$n" in */*) mkdir -p "$2/${n%/*}" || return 1 ;; esac
        mv "$1/$n" "$2/$n" || return 1
        if [ -n "$4" ]; then printf '%s\n' "$n" >> "$4" || return 1; fi
    done < "$3"
}
if ! move_files "$2" "$failed" "$keep/shipped" ||
   ! move_files "$old" "$2" "$keep/restoring" "$failed/.restored"; then
    if [ -f "$failed/.restored" ]; then move_files "$2" "$old" "$failed/.restored"; fi
    move_files "$failed" "$2" "$keep/shipped"
    exit 1
fi
rm -f "$keep/restoring"
mv "$keep/pending" "$keep/put-back"
rm -rf "$keep/ZigZag.failed" "$keep/ZigZag.kept" "$keep/shipped"
nohup "$exe" >/dev/null 2>&1 &"#;
    let keep = kept_dir(&linux_exe(install_dir)).unwrap_or_default();
    if keep.join(PENDING).exists() && keep.join(KEPT_APP).is_dir() {
        let restoring = shipped_names(&keep.join(KEPT_APP))?;
        std::fs::write(keep.join("restoring"), file_list(&restoring)).map_err(aside_failed)?;
    }
    let said = trace
        .and_then(|t| std::fs::File::create(t).ok())
        .map_or_else(Stdio::null, Stdio::from);
    let mut cmd = Command::new("/bin/sh");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.args(if trace.is_some() { &["-x", "-c"][..] } else { &["-c"][..] })
        .args([script, "zigzag-update"])
        .arg(pid.to_string())
        .arg(install_dir)
        .arg(leftovers)
        .arg(keep)
        .arg(OPENS_WITHIN.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(said)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            tr!(
                "The update is installed, but ZigZag couldn't reopen itself ({error}). Quit and open it again.",
                error = e
            )
        })
}

/// [`relaunch_after_quit`], with each step it takes written to `trace`
/// (for the tests to say what went wrong).
fn relaunch_traced(
    pid: u32,
    app: &Path,
    leftovers: &Path,
    opener: &str,
    trace: Option<&Path>,
) -> Result<(), String> {
    // (Paths go in as arguments, not into the script: no quoting to get
    // wrong. $5: the kept folder; $6: the seconds.)
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
rm -rf "$3"
if [ ! -e "$5/pending" ]; then "$4" "$2"; exit; fi
began=$(date +%s)
"$4" -W "$2"
[ -e "$5/pending" ] || exit 0
[ $(( $(date +%s) - began )) -lt "$6" ] || exit 0
[ -d "$5/ZigZag.kept" ] || exit 0
mv "$2" "$5/ZigZag.failed" || exit 0
if mv "$5/ZigZag.kept" "$2"; then
    mv "$5/pending" "$5/put-back"
    rm -rf "$5/ZigZag.failed"
    "$4" "$2"
else
    mv "$5/ZigZag.failed" "$2"
fi"#;
    let keep = kept_dir(app).unwrap_or_default();
    let said = trace
        .and_then(|t| std::fs::File::create(t).ok())
        .map_or_else(Stdio::null, Stdio::from);
    Command::new("/bin/sh")
        .args(if trace.is_some() { &["-x", "-c"][..] } else { &["-c"][..] })
        .args([script, "zigzag-update"])
        .arg(pid.to_string())
        .arg(app)
        .arg(leftovers)
        .arg(opener)
        .arg(keep)
        .arg(OPENS_WITHIN.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(said)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            tr!("The update is installed, but ZigZag couldn't reopen itself ({error}). Quit and open it again.", error = e)
        })
}

/// The updater: what it knows, and the thread doing its work.
pub struct Updater {
    status: Arc<Mutex<Status>>,
    cancel: Arc<AtomicBool>,
    /// The update window is showing.
    pub open: bool,
    /// When it last looked.
    pub checked: Option<std::time::Instant>,
    /// How many frames have been drawn, as far as [`Updater::settle`]
    /// counts them.
    frames: u8,
    /// The version kept to go back to (read off the frame: see
    /// [`Updater::previous`]).
    previous: Arc<Mutex<Option<Version>>>,
    /// A version not offered unasked: it didn't open here, it was gone
    /// back from, or the person said to skip it.
    skip: Option<Version>,
    /// This copy is another version than opened here last: said in the
    /// toolbar until it's read or sent away.
    pub updated: bool,
    /// Help › What's New in ZigZag is showing.
    pub whats_new: bool,
    /// The toolbar button's menu is to be open (the scripted screenshots).
    pub show_menu: bool,
    /// The download under way began by itself: nothing is shown of it
    /// until it's ready (or, if it fails, at all: see `auto_failed`).
    quiet: Arc<AtomicBool>,
    /// A version whose download, begun by itself, failed, or was
    /// cancelled: not begun again by itself (it's offered, to be asked
    /// for).
    auto_failed: Arc<Mutex<Option<Version>>>,
    /// Counts what the person does that a step still under way on a
    /// thread mustn't undo (a relaunch, a skip, a new download): a thread
    /// says what came of its work only if this is as it was when it began.
    epoch: Arc<std::sync::atomic::AtomicU64>,
}

/// What's downloaded and checked for [`Updater::prepare`]: the staging
/// folder, or why not. (Its own, so the tests can stand in for it.)
type Fetching = Box<
    dyn FnOnce(&Release, &dyn Fn(u64), &dyn Fn() -> bool) -> Result<PathBuf, String> + Send,
>;

impl Default for Updater {
    fn default() -> Self {
        Updater {
            status: Arc::new(Mutex::new(Status::Idle)),
            cancel: Arc::new(AtomicBool::new(false)),
            open: false,
            checked: None,
            frames: 0,
            previous: Arc::new(Mutex::new(None)),
            skip: None,
            updated: false,
            whats_new: false,
            show_menu: false,
            quiet: Arc::new(AtomicBool::new(false)),
            auto_failed: Arc::new(Mutex::new(None)),
            epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }
}

/// Open a release's page in the browser. Its address comes from the feed:
/// only ever a web page, never a file to run or an option to the command.
fn open_page(url: &str) {
    if url.starts_with("https://") {
        crate::sew::open_url(url);
    }
}

/// Where to ask: GitHub, unless `ZIGZAG_UPDATE_FEED` names somewhere else
/// (for trying the updater against a release that isn't out). A copy built
/// from source asks nowhere: ZigZag's releases would replace it, a fork
/// included, with ZigZag.
fn feed() -> Option<String> {
    if !crate::platform::UPDATES {
        return None;
    }
    std::env::var("ZIGZAG_UPDATE_FEED")
        .ok()
        .or_else(|| crate::about::ONLINE.then(|| LATEST.to_string()))
}

fn can_install() -> bool {
    #[cfg(windows)]
    return windows::installed().is_some();
    #[cfg(target_os = "macos")]
    return crate::platform::UPDATES;
    #[cfg(target_os = "linux")]
    return crate::platform::UPDATES && linux_install_writable();
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

// The Mac release goes live before the Windows build finishes. During
// that interval the normal Windows Update button must not open GitHub.
fn waiting_for_windows(r: &Release, installed_windows: bool) -> bool {
    installed_windows && (r.asset.is_none() || r.sums.is_none())
}

fn windows_check_interval(status: &Status) -> std::time::Duration {
    match status {
        Status::Available(r) if waiting_for_windows(r, true) => std::time::Duration::from_secs(300),
        // A transient outage during publication shouldn't cost a whole day.
        Status::Failed { release: None, .. } => std::time::Duration::from_secs(1800),
        _ => EVERY,
    }
}

fn can_fetch(r: &Release) -> bool {
    can_install() && r.asset.is_some() && !waiting_for_windows(r, cfg!(windows))
}

impl Updater {
    pub fn status(&self) -> Status {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or(Status::Idle)
    }

    fn set(status: &Arc<Mutex<Status>>, to: Status, ctx: &eframe::egui::Context) {
        if let Ok(mut s) = status.lock() {
            *s = to;
        }
        ctx.request_repaint();
    }

    /// From here, what a thread still at work has to say is out of date.
    fn supersede(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// A thread's word on how its work went: taken only if nothing has
    /// superseded it since it began (at `at`). Whether it was.
    fn set_at(
        status: &Arc<Mutex<Status>>,
        epoch: &std::sync::atomic::AtomicU64,
        at: u64,
        to: Status,
        ctx: &eframe::egui::Context,
    ) -> bool {
        let Ok(mut s) = status.lock() else {
            return false;
        };
        if epoch.load(Ordering::SeqCst) != at {
            return false;
        }
        *s = to;
        drop(s);
        ctx.request_repaint();
        true
    }

    /// The newer release, when one's known of.
    pub fn available(&self) -> Option<Release> {
        match self.status() {
            Status::Available(r)
            | Status::Downloading { release: r, .. }
            | Status::Installing(r)
            | Status::Ready { release: r, .. } => Some(r),
            Status::Failed {
                release: Some(r), ..
            } => Some(r),
            _ => None,
        }
    }

    /// Look for a newer release, unless one's being looked for or
    /// installed. `asked`: the person asked (the answer is shown either
    /// way); otherwise only a newer release is.
    pub fn check(&mut self, ctx: &eframe::egui::Context, asked: bool) {
        let Some(feed) = feed() else {
            self.checked = Some(std::time::Instant::now());
            if asked {
                self.open = true;
                let why = tr("This copy of ZigZag was built from source, so it doesn't look for updates. Build it again from newer source, or download ZigZag's own release.").to_string();
                Self::set(&self.status, Status::Failed { release: None, why }, ctx);
            }
            return;
        };
        self.check_with(ctx, asked, cfg!(windows).then_some(listed_checksum), move || fetch(&feed));
    }

    /// [`Updater::check`], with the release feed and, on Windows, the
    /// published checksum to compare with a staged installer's marker.
    fn check_with(
        &mut self,
        ctx: &eframe::egui::Context,
        asked: bool,
        windows_checksum: Option<fn(&Asset, &str) -> Result<String, String>>,
        latest: impl FnOnce() -> Result<Release, String> + Send + 'static,
    ) {
        if matches!(
            self.status(),
            Status::Checking
                | Status::Downloading { .. }
                | Status::Installing(_)
                | Status::GoingBack(_)
                | Status::Relaunch(_)
                | Status::Unkept(_)
                | Status::Swapped(_)
        ) {
            self.open |= asked;
            return;
        }
        // (That an update didn't open is being said: looking again, unasked,
        // waits until it has been read.)
        if !asked
            && (matches!(self.status(), Status::PutBack(_))
                || self.open && matches!(self.status(), Status::Failed { .. }))
        {
            return;
        }
        self.open |= asked;
        self.checked = Some(std::time::Instant::now());
        let (status, ctx) = (self.status.clone(), ctx.clone());
        // (One that didn't open here is for whoever asks.)
        let skip = self.skip.filter(|_| !asked);
        // One's ready to go in: it stays so while a newer one is looked
        // for, and after, unless there is (then that one is the offer).
        let ready = match self.status() {
            Status::Ready { release, stage } => Some((release, stage)),
            _ => None,
        };
        if ready.is_none() {
            Self::set(&status, Status::Checking, &ctx);
        }
        // (What it finds is said only if the person hasn't relaunched into
        // the ready one, or skipped it, while it was asking.)
        // Two checks can overlap while Ready. Only the latest may
        // reinstate a stage after the other saw a replacement.
        let (epoch, at) = (self.epoch.clone(), self.supersede());
        std::thread::spawn(move || {
            let mut withdrawn = None;
            let to = match (latest(), ready) {
                (Ok(r), Some((had, stage))) => {
                    if r.version > had.version && Some(r.version) != skip {
                        Status::Available(r)
                    } else if r.version == had.version {
                        // A Windows installer can be rebuilt under the same tag
                        // and URL. Only keep offering Relaunch for the published
                        // bytes. Preparation rechecks or replaces the cached file.
                        match (windows_checksum, &r.asset, &r.sums) {
                            (Some(check), Some(asset), Some(sums)) => {
                                let current = std::fs::read_to_string(stage.join(READY))
                                    .is_ok_and(|sum| check(asset, sums).is_ok_and(|listed| listed == sum));
                                if current {
                                    Status::Ready { release: r, stage }
                                } else {
                                    Status::Available(r)
                                }
                            }
                            (Some(_), _, _) => {
                                withdrawn = Some(stage);
                                Status::Available(r)
                            }
                            (None, _, _) => Status::Ready { release: r, stage },
                        }
                    } else if r.version < had.version {
                        // The one that's ready isn't the latest any more:
                        // the release was taken back. It isn't offered,
                        // and what was downloaded of it goes.
                        withdrawn = Some(stage);
                        if asked { Status::UpToDate } else { Status::Idle }
                    } else {
                        return;
                    }
                }
                (Err(_), Some(_)) => return,
                (Ok(r), None) if r.version > this_version() && Some(r.version) != skip => {
                    Status::Available(r)
                }
                (Ok(_), None) => Status::UpToDate,
                (Err(why), None) => Status::Failed { release: None, why },
            };
            if Self::set_at(&status, &epoch, at, to, &ctx)
                && let Some(stage) = withdrawn
            {
                clear_stage(&stage);
            }
        });
    }

    /// Whether the download under way began by itself (nothing's shown of
    /// it until it's ready).
    pub fn quiet(&self) -> bool {
        self.quiet.load(Ordering::Relaxed)
            && matches!(self.status(), Status::Downloading { .. } | Status::Installing(_))
    }

    /// The release to download unasked: the one on offer, when it can be
    /// installed here and its download hasn't failed once already.
    fn to_fetch_unasked(&self) -> Option<Release> {
        let Status::Available(r) = self.status() else {
            return None;
        };
        let failed = self.auto_failed.lock().ok().and_then(|f| *f);
        (can_fetch(&r)
            && r.sums.is_some()
            && failed != Some(r.version)
            && self.skip != Some(r.version))
        .then_some(r)
    }

    /// Download the release on offer and check it, without being asked:
    /// nothing is shown until it's ready to go in.
    pub fn fetch_unasked(&mut self, ctx: &eframe::egui::Context) {
        if self.to_fetch_unasked().is_some() {
            self.prepare(ctx, true, false);
        }
    }

    /// Download the release on offer and check it, ready to change places
    /// with this copy (asked for: how it's going is shown).
    pub fn fetch(&mut self, ctx: &eframe::egui::Context) {
        self.prepare(ctx, false, false);
    }

    /// Not this version: it isn't offered again unasked (Check for Updates
    /// still has it), and what was downloaded of it goes.
    pub fn skip_version(&mut self, version: Version) {
        // (A download of it under way is stopped, and what it would have
        // said, that it's on offer again or ready, isn't heard.)
        self.cancel();
        self.supersede();
        self.skip = Some(version);
        if let Status::Ready { stage, .. } = self.status() {
            std::thread::spawn(move || {
                let _ = std::fs::remove_dir_all(stage);
            });
        }
        #[cfg(windows)]
        windows::skip(version);
        if let Some(keep) = state_root().and_then(|app| kept_dir(&app)) {
            let _ = std::fs::create_dir_all(&keep);
            let _ = std::fs::write(keep.join(SKIP), version_name(version));
        }
        self.show(Status::Idle);
        self.open = false;
    }

    /// The update that's ready and this copy change places, and ZigZag is
    /// told to quit (the new one opens).
    pub fn relaunch(&mut self, ctx: &eframe::egui::Context) {
        let Status::Ready { release, stage } = self.status() else {
            return;
        };
        let (status, ctx) = (self.status.clone(), ctx.clone());
        // (A look for a newer release that's still asking doesn't get to
        // say this one's ready again once the two have changed places.)
        let at = self.supersede();
        let epoch = self.epoch.clone();
        Self::set(&status, Status::Installing(release.clone()), &ctx);
        self.quiet.store(false, Ordering::Relaxed);
        std::thread::spawn(move || {
            let version = release.version;
            let to = match Self::swap_and_relaunch(&stage, &release) {
                Ok(true) => Status::Relaunch(version),
                Ok(false) => Status::Swapped(version),
                Err(why) => Status::Failed {
                    release: Some(release),
                    why,
                },
            };
            Self::set_at(&status, &epoch, at, to, &ctx);
        });
    }

    /// The app in `stage` in this copy's place, to be opened once this
    /// copy has quit. False when the two changed places but what opens
    /// the new one couldn't be started: the update is in, and it's for the
    /// person to quit and open ZigZag again (it isn't a failed update, and
    /// nothing is left waiting to put the old one back).
    fn swap_and_relaunch(stage: &Path, release: &Release) -> Result<bool, String> {
        #[cfg(windows)]
        return windows::relaunch(stage, release);
        #[cfg(target_os = "macos")]
        {
            let _ = release;
            Self::swap_and_relaunch_mac(stage)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = release;
            Self::swap_and_relaunch_linux(stage)
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = (stage, release);
            Err(by_hand(tr(
                "This release doesn't have a download ZigZag can install by itself.",
            )))
        }
    }

    #[cfg(target_os = "macos")]
    fn swap_and_relaunch_mac(stage: &Path) -> Result<bool, String> {
        let app = running_app().ok_or_else(|| {
            by_hand(tr("ZigZag isn't running as an app here, so it can't replace itself."))
        })?;
        let unsigned = std::env::var_os("ZIGZAG_UPDATE_UNSIGNED").is_some();
        swap_mac(stage, &app, unsigned)?;
        Ok(relaunch_after_quit(std::process::id(), &app, stage, "open").is_ok())
    }

    #[cfg(target_os = "linux")]
    fn swap_and_relaunch_linux(stage: &Path) -> Result<bool, String> {
        let dir = running_linux_dir().ok_or_else(|| {
            by_hand(tr("ZigZag isn't running from an extracted folder here, so it can't replace itself."))
        })?;
        swap_linux(stage, &dir)?;
        Ok(relaunch_after_quit_linux(std::process::id(), &dir, stage).is_ok())
    }

    /// Install the release that's available, and say when to quit: the
    /// one that's ready, or else downloaded and checked first.
    pub fn install(&mut self, ctx: &eframe::egui::Context) {
        if matches!(self.status(), Status::Ready { .. }) {
            self.relaunch(ctx);
        } else {
            self.prepare(ctx, false, true);
        }
    }

    /// Download the release that's available and check it, as far as
    /// ready to change places with this copy. `quiet`: unasked, so nothing
    /// is shown of it until it's ready, and a failure only stops it being
    /// tried unasked again. `then_relaunch`: go on to change places and
    /// say when to quit.
    fn prepare(&mut self, ctx: &eframe::egui::Context, quiet: bool, then_relaunch: bool) {
        self.prepare_with(
            ctx,
            quiet,
            then_relaunch,
            #[cfg(windows)]
            Box::new(windows::prepare),
            #[cfg(target_os = "macos")]
            Box::new(|release, got, cancelled| {
                let app = running_app().ok_or_else(|| {
                    by_hand(tr("ZigZag isn't running as an app here, so it can't replace itself."))
                })?;
                let unsigned = std::env::var_os("ZIGZAG_UPDATE_UNSIGNED").is_some();
                // (An update left ready by an earlier download isn't this
                // one: it goes.)
                for (_, old) in ready_stages(&app) {
                    clear_stage(&old);
                }
                prepare_mac(release, &app, unsigned, got, cancelled)
            }),
            #[cfg(target_os = "linux")]
            Box::new(|release, got, cancelled| {
                let dir = running_linux_dir().ok_or_else(|| {
                    by_hand(tr("ZigZag isn't running from an extracted folder here, so it can't replace itself."))
                })?;
                for (_, old) in ready_stages(&linux_exe(&dir)) {
                    clear_stage(&old);
                }
                prepare_linux(release, &dir, got, cancelled)
            }),
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            Box::new(|_, _, _| {
                Err(by_hand(tr(
                    "This release doesn't have a download ZigZag can install by itself.",
                )))
            }),
        );
    }

    /// [`Updater::prepare`], with what downloads and checks.
    fn prepare_with(
        &mut self,
        ctx: &eframe::egui::Context,
        quiet: bool,
        then_relaunch: bool,
        fetching: Fetching,
    ) {
        let Some(release) = self.available() else {
            return;
        };
        if matches!(
            self.status(),
            Status::Downloading { .. }
                | Status::Installing(_)
                | Status::Ready { .. }
                | Status::Relaunch(_)
                | Status::Unkept(_)
                | Status::Swapped(_)
        ) {
            // (Under way already, unasked: from here it's asked for.)
            if !quiet {
                self.quiet.store(false, Ordering::Relaxed);
            }
            return;
        }
        self.quiet.store(quiet, Ordering::Relaxed);
        let (was_quiet, auto_failed) = (self.quiet.clone(), self.auto_failed.clone());
        self.cancel.store(false, Ordering::Relaxed);
        let (status, cancel, ctx) = (self.status.clone(), self.cancel.clone(), ctx.clone());
        let at = self.supersede();
        let epoch = self.epoch.clone();
        Self::set(
            &status,
            Status::Downloading {
                release: release.clone(),
                got: 0,
            },
            &ctx,
        );
        std::thread::spawn(move || {
            let failed = |why: String| Status::Failed {
                release: Some(release.clone()),
                why,
            };
            let total = release.asset.as_ref().map_or(0, |a| a.size);
            let progress = |got: u64| {
                // (All of it here: what's left is checking and putting it
                // in place.)
                let to = if got == DOWNLOADED || (total > 0 && got >= total) {
                    Status::Installing(release.clone())
                } else {
                    Status::Downloading {
                        release: release.clone(),
                        got,
                    }
                };
                Self::set_at(&status, &epoch, at, to, &ctx);
            };
            // (Stopped by Cancel, or by something that superseded it: a
            // skip of this version.)
            let stop = || cancel.load(Ordering::Relaxed) || epoch.load(Ordering::SeqCst) != at;
            let fetched = fetching(&release, &progress, &stop);
            // Superseded while it worked: nothing to say, and what it
            // downloaded isn't wanted.
            if epoch.load(Ordering::SeqCst) != at {
                if let Ok(stage) = &fetched {
                    clear_stage(stage);
                }
                return;
            }
            let to = match fetched {
                Err(why) => failed(why),
                Ok(stage) if then_relaunch => match Self::swap_and_relaunch(&stage, &release) {
                    Ok(true) => Status::Relaunch(release.version),
                    Ok(false) => Status::Swapped(release.version),
                    Err(why) => failed(why),
                },
                Ok(stage) => Status::Ready {
                    release: release.clone(),
                    stage,
                },
            };
            // Cancelled: back to the offer, nothing to say, and not begun
            // again unasked (it was stopped on purpose). So is one that
            // began by itself and failed: it's there to be asked for, and
            // isn't begun unasked again for a day (noted beside the app,
            // or every launch would download it and fail the same way).
            let to = match to {
                Status::Failed {
                    release: Some(r),
                    why,
                } if why == CANCELLED => {
                    if let Ok(mut f) = auto_failed.lock() {
                        *f = Some(r.version);
                    }
                    Status::Available(r)
                }
                Status::Failed {
                    release: Some(r), ..
                } if was_quiet.load(Ordering::Relaxed) => {
                    if let Ok(mut f) = auto_failed.lock() {
                        *f = Some(r.version);
                    }
                    #[cfg(windows)]
                    windows::failed(r.version);
                    if let Some(app) = state_root() {
                        note_failed(&app, r.version, std::time::SystemTime::now());
                    }
                    Status::Available(r)
                }
                to => to,
            };
            Self::set_at(&status, &epoch, at, to, &ctx);
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Called every frame. Once the window has been drawn (a second frame
    /// begun), this copy opened: the note that it was yet to is cleared,
    /// which is what keeps the copy that installed it from putting the old
    /// one back. And what the kept folder says is read: the version to go
    /// back to, one not to offer, and whether this copy was put back
    /// because an update didn't open (said once). The kept app goes after
    /// [`KEEP_FOR`].
    ///
    /// True once that's done (looking for an update waits for it: what
    /// isn't to be offered has to be known first).
    pub fn settle(&mut self) -> bool {
        if self.frames >= 2 {
            return true;
        }
        self.frames += 1;
        if self.frames == 2 {
            #[cfg(windows)]
            windows::settle(self);
            if let Some(app) = state_root() {
                self.settle_at(&app);
            }
        }
        self.frames >= 2
    }

    /// An update downloaded and checked the last time ZigZag was open,
    /// and still beside it: ready again, without the download. (One
    /// that's been overtaken, by this copy or by a newer one beside it,
    /// is cleared away.)
    fn find_ready(&mut self, app: &Path) {
        let ready = staged(app).filter(|(v, _)| Some(*v) != self.skip);
        // (And what a download that was cut short left: ZigZag quit
        // part-way through one, perhaps one it had begun by itself. None
        // is under way yet: this is before the first look for a release.)
        let stale: Vec<PathBuf> = ready_stages(app)
            .into_iter()
            .map(|(_, dir)| dir)
            .filter(|dir| ready.as_ref().is_none_or(|(_, keep)| keep != dir))
            .chain(unfinished_stages(app))
            .collect();
        if !stale.is_empty() {
            std::thread::spawn(move || {
                for dir in stale {
                    clear_stage(&dir);
                }
            });
        }
        if let Some((version, stage)) = ready
            && self.status() == Status::Idle
        {
            self.show(Status::Ready {
                release: Release {
                    version,
                    notes: String::new(),
                    page: DOWNLOAD_PAGE.into(),
                    asset: None,
                    sums: None,
                },
                stage,
            });
        }
    }

    fn settle_at(&mut self, app: &Path) {
        let Some(keep) = kept_dir(app).filter(|k| k.is_dir()) else {
            self.find_ready(app);
            return;
        };
        let _ = std::fs::remove_file(keep.join(PENDING));
        if let Some(failed) = noted(app, PUT_BACK) {
            // (Said now; from here it's only one not to offer.)
            let _ = std::fs::rename(keep.join(PUT_BACK), keep.join(SKIP));
            self.show(Status::PutBack(failed));
            self.open = true;
        }
        self.skip = noted(app, SKIP).filter(|v| *v > this_version());
        if let (Some(v), Ok(mut f)) = (
            failed_lately(app, std::time::SystemTime::now()),
            self.auto_failed.lock(),
        ) {
            *f = Some(v);
        }
        self.find_ready(app);
        // (Off the frame: an app is thousands of files to delete, and
        // reading its version starts a program.)
        let (app, found) = (app.to_path_buf(), self.previous.clone());
        std::thread::spawn(move || {
            if kept_long_enough(&keep, std::time::SystemTime::now()) {
                let _ = std::fs::remove_dir_all(keep.join(KEPT_APP));
                let _ = std::fs::remove_file(keep.join(KEPT_AT));
                let _ = std::fs::remove_file(keep.join(KEPT_VERSION));
                let _ = std::fs::remove_file(keep.join(SHIPPED));
            } else if let Ok(mut p) = found.lock() {
                *p = previous(&app);
            }
        });
    }

    /// The version kept to go back to, once it's been read.
    pub fn previous(&self) -> Option<Version> {
        self.previous.lock().ok().and_then(|p| *p)
    }

    /// Put the version before this one back, and say when to quit.
    pub fn go_back(&mut self, ctx: &eframe::egui::Context) {
        let Some(to) = self.previous() else {
            return;
        };
        if matches!(
            self.status(),
            Status::Downloading { .. }
                | Status::Installing(_)
                | Status::GoingBack(_)
                | Status::Relaunch(_)
                | Status::Unkept(_)
                | Status::Swapped(_)
        ) {
            return;
        }
        let (status, ctx) = (self.status.clone(), ctx.clone());
        self.supersede();
        Self::set(&status, Status::GoingBack(to), &ctx);
        std::thread::spawn(move || {
            let failed = |why: String| Status::Failed { release: None, why };
            let to = if cfg!(target_os = "linux") {
                match running_linux_dir() {
                    None => failed(by_hand(tr(
                        "ZigZag isn't running from an extracted folder here, so it can't replace itself.",
                    ))),
                    Some(dir) => match go_back_linux(&dir) {
                        Err(why) => failed(why),
                        Ok(left) => match relaunch_after_quit_linux(std::process::id(), &dir, &left) {
                            Ok(()) => Status::Relaunch(to),
                            Err(_) => Status::Swapped(to),
                        },
                    },
                }
            } else {
                let unsigned = std::env::var_os("ZIGZAG_UPDATE_UNSIGNED").is_some();
                match running_app() {
                    None => failed(by_hand(tr(
                        "ZigZag isn't running as an app here, so it can't replace itself.",
                    ))),
                    // (Back in place but not reopening by itself: said as that,
                    // not as a failure with the two already changed over.)
                    Some(app) => match go_back(&app, unsigned) {
                        Err(why) => failed(why),
                        Ok(left) => {
                            match relaunch_after_quit(std::process::id(), &app, &left, "open") {
                                Ok(()) => Status::Relaunch(to),
                                Err(_) => Status::Swapped(to),
                            }
                        }
                    },
                }
            };
            Self::set(&status, to, &ctx);
        });
    }

    /// Say a version is kept to go back to (the scripted screenshots).
    pub fn show_previous(&mut self, version: Version) {
        if let Ok(mut p) = self.previous.lock() {
            *p = Some(version);
        }
    }

    /// Put a status in by hand (the scripted screenshots, and what the
    /// updater finds as ZigZag opens).
    pub fn show(&mut self, status: Status) {
        self.supersede();
        if let Ok(mut s) = self.status.lock() {
            *s = status;
        }
    }
}

/// Release notes, read enough to show: headings, bullets (with the lines
/// that continue them) and paragraphs. The release's own title is left
/// out (the window says which release it is).
#[derive(Debug, PartialEq)]
pub enum Note {
    Heading(String),
    Bullet(String),
    Text(String),
}

/// What changed in `version`, from the changelog this copy was built
/// with: its section, without the links to the release's own pages.
pub fn changelog_for(version: &str) -> String {
    release_notes(include_str!("../../CHANGELOG.md"), version)
}

fn release_notes(changelog: &str, version: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in changelog.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            if inside {
                break;
            }
            inside = h.split_whitespace().next() == Some(version);
        } else if inside && !line.starts_with("[Full release notes]") && !line.starts_with("· [") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

/// `s` with each Markdown link as its words alone: `[#51](https://…)` is
/// `#51`. (The notes are read here, not followed.)
fn unlinked(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|mid| {
            let end = after[mid + 2..].find(')')?;
            (!after[..mid].contains('[')).then_some((mid, mid + 2 + end))
        });
        match link {
            Some((mid, end)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..mid]);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn read_notes(markdown: &str) -> Vec<Note> {
    let plain = |s: &str| unlinked(s).replace("**", "").replace('`', "");
    let mut out: Vec<Note> = Vec::new();
    let mut open = false;
    for line in markdown.lines() {
        let t = line.trim();
        if t.is_empty() {
            open = false;
        } else if let Some(h) = t.strip_prefix('#') {
            // (`# ZigZag 0.1.4`: the title.)
            if h.starts_with('#') {
                out.push(Note::Heading(plain(h.trim_start_matches('#').trim())));
            }
            open = false;
        } else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            out.push(Note::Bullet(plain(b)));
            open = true;
        } else {
            match out.last_mut() {
                Some(Note::Bullet(s) | Note::Text(s)) if open => {
                    s.push(' ');
                    s.push_str(&plain(t));
                }
                _ => {
                    out.push(Note::Text(plain(t)));
                    open = true;
                }
            }
        }
    }
    out
}

/// How much of a download has arrived: `12.3 of 25.0 MB`.
fn megabytes(got: u64, of: u64) -> String {
    let mb = |b: u64| b as f64 / 1_000_000.0;
    if of > 0 {
        tr!(
            "{got} of {total} MB",
            got = format!("{:.1}", mb(got.min(of))),
            total = format!("{:.1}", mb(of))
        )
    } else {
        format!("{:.1} MB", mb(got))
    }
}

/// How often it looks, with ZigZag left open.
const EVERY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

impl crate::app::Studio {
    /// Look for an update because it's time to (at launch, and once a
    /// day after), if the settings say to.
    pub(crate) fn update_tick(&mut self, ctx: &eframe::egui::Context) {
        // (Whatever the settings say: this is what tells the copy that
        // installed this one that it opened.)
        if cfg!(any(target_os = "macos", target_os = "linux", windows)) && !self.updater.settle() {
            return;
        }
        if !self.updates_on || !self.prefs.auto_update {
            return;
        }
        let period = if cfg!(windows) && can_install() {
            self.updater.status.lock().map_or(EVERY, |s| windows_check_interval(&s))
        } else {
            EVERY
        };
        match self.updater.checked.map(|t| period.saturating_sub(t.elapsed())) {
            Some(left) if !left.is_zero() => {
                if period < EVERY {
                    ctx.request_repaint_after(left);
                }
            }
            _ => self.updater.check(ctx, false),
        }
        // (And one that's found is downloaded and checked, to be ready
        // when it's wanted: nothing changes places until ZigZag is asked
        // to relaunch.)
        if self.prefs.auto_download && !self.updater.open {
            self.updater.fetch_unasked(ctx);
        }
    }

    /// The toolbar's Update button: there when an update wants something
    /// of the person. Left to itself (an update found is downloaded and
    /// checked without a word) that's once, when it's ready: Relaunch to
    /// Update. Asked for a step at a time (downloads by themselves turned
    /// off, or one that failed), it says each step where it is: Update to
    /// 0.1.15, Downloading 38%, Checking…, Relaunch to Update.
    ///
    /// Two parts: what to do next, and a menu (what's new, the download
    /// by hand, going back, skipping it).
    pub(crate) fn update_button(&mut self, ui: &mut eframe::egui::Ui) {
        use crate::icons::Icon;
        use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Vec2};
        let status = self.updater.status();
        if self.updater.quiet() {
            return;
        }
        let p = crate::theme::pal_ui(ui);
        let can_install = can_install();
        // What it says, in which color, and whether pressing it does
        // anything.
        let quiet_fill = p.control;
        let (release, icon, label, fill, ink, hint, live, part) = match &status {
            Status::Available(r) if waiting_for_windows(r, cfg!(windows) && can_install) => return,
            Status::Available(r) => (
                r.clone(),
                Icon::Download,
                tr!("Update to {version}", version = version_name(r.version)),
                p.accent,
                p.on_accent(),
                if can_fetch(r) {
                    tr("Downloads it and checks it's ZigZag's. Nothing changes until you relaunch.")
                } else {
                    tr("Opens the release on GitHub in your browser")
                },
                true,
                None,
            ),
            Status::Downloading { release, got } => {
                let of = release.asset.as_ref().map_or(0, |a| a.size);
                let part = if of > 0 {
                    (*got as f32 / of as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (
                    release.clone(),
                    Icon::Download,
                    tr!("Downloading {percent}%", percent = (part * 100.0).round() as u32),
                    quiet_fill,
                    p.text,
                    tr("Downloading the update. ZigZag stays as it is until you relaunch."),
                    false,
                    Some(part),
                )
            }
            Status::Installing(r) => (
                r.clone(),
                Icon::Refresh,
                tr("Checking…").to_string(),
                quiet_fill,
                p.text,
                if cfg!(windows) || cfg!(target_os = "linux") {
                    tr("Checking the update…")
                } else {
                    tr("Checking the update is ZigZag's and runs on this Mac")
                },
                false,
                None,
            ),
            Status::Ready { release, .. } => (
                release.clone(),
                Icon::Rocket,
                tr("Relaunch to Update").to_string(),
                p.accent,
                p.on_accent(),
                tr("Puts the update in place and reopens ZigZag. Your open documents come back."),
                true,
                None,
            ),
            Status::Swapped(v) | Status::Unkept(v) => (
                Release {
                    version: *v,
                    notes: String::new(),
                    page: DOWNLOAD_PAGE.into(),
                    asset: None,
                    sums: None,
                },
                Icon::Rocket,
                tr("Quit to Finish Updating").to_string(),
                p.accent,
                p.on_accent(),
                tr("The update is in place: quit ZigZag and open it again"),
                true,
                None,
            ),
            Status::Failed {
                release: Some(r), ..
            } => (
                r.clone(),
                Icon::Warning,
                tr("Update Failed").to_string(),
                p.error,
                crate::theme::on_color(p.error),
                tr("Says what went wrong, and tries again"),
                true,
                None,
            ),
            _ => {
                self.updated_note(ui);
                return;
            }
        };
        let name = version_name(release.version);
        const H: f32 = 22.0;
        const R: u8 = 11;
        let font = egui::FontId::proportional(12.0);
        let galley = ui.painter().layout_no_wrap(label.clone(), font, ink);
        let main_w = 10.0 + 14.0 + 5.0 + galley.size().x + 9.0;
        // (The toolbar is laid out from the right: the menu's part first.)
        ui.spacing_mut().item_spacing.x = 1.0;
        let (menu_r, menu) = ui.allocate_exact_size(Vec2::new(22.0, H), Sense::click());
        let (main_r, main) = ui.allocate_exact_size(
            Vec2::new(main_w, H),
            if live { Sense::click() } else { Sense::hover() },
        );
        ui.spacing_mut().item_spacing.x = 8.0;
        let over = |r: &egui::Response, c: Color32| {
            if r.hovered() && r.sense.senses_click() {
                c.gamma_multiply(0.85)
            } else {
                c
            }
        };
        let painter = ui.painter();
        painter.rect_filled(
            main_r,
            CornerRadius { nw: R, sw: R, ne: 0, se: 0 },
            over(&main, fill),
        );
        painter.rect_filled(
            menu_r,
            CornerRadius { nw: 0, sw: 0, ne: R, se: R },
            over(&menu, fill),
        );
        // (How much has arrived, along its foot.)
        if let Some(part) = part {
            let mut done = main_r;
            done.min.y = done.max.y - 2.0;
            done.max.x = done.min.x + done.width() * part;
            painter
                .with_clip_rect(done)
                .rect_filled(main_r, CornerRadius { nw: R, sw: R, ne: 0, se: 0 }, p.accent);
        }
        crate::icons::paint(
            painter,
            Rect::from_center_size(Pos2::new(main_r.left() + 17.0, main_r.center().y), Vec2::splat(13.0)),
            icon,
            ink,
        );
        painter.galley(
            Pos2::new(main_r.left() + 29.0, main_r.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        crate::icons::paint(
            painter,
            Rect::from_center_size(menu_r.center() - Vec2::new(1.0, 0.0), Vec2::splat(11.0)),
            Icon::ChevronDown,
            ink,
        );
        main.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, live, &label));
        menu.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Update menu")));
        let main = main.on_hover_text(hint);
        let menu = menu.on_hover_text(tr!(
            "ZigZag {version} (you have {current}): what's new, and more",
            version = name,
            current = env!("CARGO_PKG_VERSION")
        ));
        let ctx = ui.ctx().clone();
        if main.clicked() {
            match &status {
                Status::Available(r) if can_fetch(r) => self.updater.fetch(&ctx),
                Status::Available(r) => open_page(&r.page),
                Status::Ready { .. } => self.updater.relaunch(&ctx),
                _ => self.updater.open = true,
            }
        }
        let previous = self.updater.previous().filter(|_| can_install);
        let downloading = matches!(status, Status::Downloading { .. });
        if self.updater.show_menu {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&menu));
        }
        egui::Popup::menu(&menu).show(|ui| {
            // Its own rows: an icon and a name, close set (the menus
            // elsewhere keep a column for the mark beside a choice), the
            // ones seldom wanted dimmer.
            const ROW_W: f32 = 210.0;
            ui.spacing_mut().item_spacing.y = 0.0;
            let row = |ui: &mut egui::Ui, icon: Icon, label: &str, dim: bool| {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(ROW_W, 26.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, label));
                let over = resp.hovered();
                if over {
                    ui.painter().rect_filled(r, 4.0, p.accent);
                }
                let ink = if over {
                    p.on_accent()
                } else if dim {
                    p.secondary
                } else {
                    p.text
                };
                crate::icons::paint(
                    ui.painter(),
                    Rect::from_center_size(Pos2::new(r.left() + 15.0, r.center().y), Vec2::splat(14.0)),
                    icon,
                    ink,
                );
                ui.painter().text(
                    Pos2::new(r.left() + 31.0, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(13.0),
                    ink,
                );
                resp.clicked()
            };
            let rule = |ui: &mut egui::Ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ROW_W, 9.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(1.0, p.separator));
            };
            if row(ui, Icon::Gift, &tr!("What's New in {version}…", version = name), false) {
                self.updater.open = true;
            }
            rule(ui);
            if row(ui, Icon::Download, tr("Manual Download"), false) {
                open_page(&release.page);
            }
            rule(ui);
            if downloading && row(ui, Icon::Close, tr("Cancel Download"), false) {
                self.updater.cancel();
            }
            if let Some(v) = previous
                && row(
                    ui,
                    Icon::ChevronsLeft,
                    &tr!("Go Back to {version}", version = version_name(v)),
                    true,
                )
            {
                self.updater.go_back(&ctx);
            }
            if row(ui, Icon::ChevronsRight, tr("Skip This Version"), true) {
                self.updater.skip_version(release.version);
            }
        });
        ui.add_space(crate::theme::space::XS);
    }

    /// Where the Update button goes, the first time another version opens
    /// here: that it's been updated, with what's new a press away (and a
    /// cross to send it away).
    fn updated_note(&mut self, ui: &mut eframe::egui::Ui) {
        use crate::icons::Icon;
        use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Vec2};
        if !self.updater.updated {
            return;
        }
        let p = crate::theme::pal_ui(ui);
        const H: f32 = 22.0;
        const R: u8 = 11;
        let label = tr!("Updated to {version}", version = env!("CARGO_PKG_VERSION"));
        let galley =
            ui.painter()
                .layout_no_wrap(label.clone(), egui::FontId::proportional(12.0), p.text);
        let main_w = 10.0 + 14.0 + 5.0 + galley.size().x + 9.0;
        // (Laid out from the right: the cross first.)
        ui.spacing_mut().item_spacing.x = 1.0;
        let (close_r, close) = ui.allocate_exact_size(Vec2::new(22.0, H), Sense::click());
        let (main_r, main) = ui.allocate_exact_size(Vec2::new(main_w, H), Sense::click());
        ui.spacing_mut().item_spacing.x = 8.0;
        let fill = |r: &egui::Response| if r.hovered() { p.hover } else { p.control };
        let painter = ui.painter();
        painter.rect_filled(main_r, CornerRadius { nw: R, sw: R, ne: 0, se: 0 }, fill(&main));
        painter.rect_filled(close_r, CornerRadius { nw: 0, sw: 0, ne: R, se: R }, fill(&close));
        crate::icons::paint(
            painter,
            Rect::from_center_size(Pos2::new(main_r.left() + 17.0, main_r.center().y), Vec2::splat(13.0)),
            Icon::Check,
            p.text,
        );
        painter.galley(
            Pos2::new(main_r.left() + 29.0, main_r.center().y - galley.size().y / 2.0),
            galley,
            p.text,
        );
        crate::icons::paint(
            painter,
            Rect::from_center_size(close_r.center() - Vec2::new(1.0, 0.0), Vec2::splat(9.0)),
            Icon::Close,
            p.secondary,
        );
        main.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Dismiss")));
        if main.on_hover_text(tr("See what's new in this version")).clicked() {
            self.updater.whats_new = true;
            self.updater.updated = false;
        }
        if close.clicked() {
            self.updater.updated = false;
        }
        ui.add_space(crate::theme::space::XS);
    }

    /// Help › What's New in ZigZag: this version's changes, from the
    /// changelog it was built with.
    fn whats_new_window(&mut self, ctx: &eframe::egui::Context) {
        use crate::dialog;
        use eframe::egui;
        if !self.updater.whats_new {
            return;
        }
        let here = env!("CARGO_PKG_VERSION");
        let (mut close, mut all) = (false, false);
        let modal = dialog::show(ctx, egui::Id::unique("whats-new"), dialog::Place::Center, |ui| {
            ui.set_width(NOTES_W);
            dialog::heading(ui, &tr!("What's new in ZigZag {version}", version = here));
            let changes = changelog_for(here);
            if changes.is_empty() {
                dialog::body(ui, tr("This version's changes are in the release notes."));
            } else {
                notes(ui, &changes);
            }
            dialog::buttons(ui, |ui| {
                close = dialog::primary(ui, tr("OK"), true).clicked();
                all = dialog::secondary(ui, tr("All Release Notes"))
                    .on_hover_text(tr("Opens ZigZag's releases on GitHub in your browser"))
                    .clicked();
            });
        });
        if all {
            crate::sew::open_url(RELEASES_PAGE);
        }
        if close || all || modal.should_close() {
            self.updater.whats_new = false;
        }
    }

    /// The update window: what there is, how it's going, what went wrong.
    pub(crate) fn update_window(&mut self, ctx: &eframe::egui::Context) {
        use crate::dialog;
        use eframe::egui;
        if !crate::platform::UPDATES {
            self.whats_new_window(ctx);
            return;
        }
        let status = self.updater.status();
        // Installed: quit, and the new one opens (every tab comes back,
        // as after any quit).
        if let Status::Relaunch(_version) = status {
            #[cfg(windows)]
            let kept = windows::before_quit(|| self.save_for_update());
            // (Once: closing can take a few frames.)
            #[cfg(not(windows))]
            let kept = if self.tabs.quit == crate::tabs::Quit::Go || self.save_for_update() {
                Ok(())
            } else {
                Err(Status::Unkept(_version))
            };
            if let Err(failure) = kept {
                self.updater.show(failure);
                self.updater.open = true;
                ctx.request_repaint();
                return;
            }
            // (Without asking about unsaved changes: they come back.)
            self.tabs.quit = crate::tabs::Quit::Go;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.whats_new_window(ctx);
        // A check nobody asked for says nothing unless it finds one, and
        // then only in the toolbar.
        if !self.updater.open {
            return;
        }
        let here = env!("CARGO_PKG_VERSION");
        let can_install = can_install();
        let (mut close, mut install, mut download, mut cancel, mut again, mut skip) =
            (false, false, false, false, false, false);
        let (mut back, mut quit) = (false, None);
        // Go Back to 0.1.14, while it's kept.
        let previous = self.updater.previous().filter(|_| can_install);
        let go_back = |ui: &mut egui::Ui| {
            previous.is_some_and(|v| {
                dialog::apart(ui, |ui| {
                    dialog::secondary(ui, &tr!("Go Back to {version}", version = version_name(v)))
                        .on_hover_text(tr("Puts the version you had before back in place of this one and opens it. Your open documents come back."))
                        .clicked()
                })
            })
        };
        let modal = dialog::show(
            ctx,
            egui::Id::unique("update"),
            dialog::Place::Center,
            |ui| {
                ui.set_width(NOTES_W);
                match &status {
                    Status::Idle | Status::Checking => {
                        dialog::heading(ui, tr("Looking for updates…"));
                        ui.horizontal(|ui| {
                            ui.spinner();
                            dialog::body(ui, tr("Asking GitHub for ZigZag's latest release."));
                        });
                        dialog::buttons(ui, |ui| {
                            close = dialog::secondary(ui, tr("Cancel")).clicked();
                        });
                    }
                    Status::UpToDate => {
                        dialog::heading(ui, tr("ZigZag is up to date"));
                        dialog::body(ui, &tr!("{version} is the newest version.", version = here));
                        dialog::buttons(ui, |ui| {
                            close = dialog::primary(ui, tr("OK"), true).clicked();
                            back = go_back(ui);
                        });
                    }
                    Status::GoingBack(v) => {
                        dialog::heading(
                            ui,
                            &tr!("Going back to ZigZag {version}…", version = version_name(*v)),
                        );
                        ui.horizontal(|ui| {
                            ui.spinner();
                            dialog::body(ui, tr("Checking it and putting it in place. ZigZag will reopen."));
                        });
                    }
                    Status::PutBack(v) => {
                        dialog::heading(
                            ui,
                            &tr!("ZigZag {version} didn't open", version = version_name(*v)),
                        );
                        dialog::body(
                            ui,
                            &tr!(
                                "So ZigZag {version} was put back, and nothing of yours was changed. The update won't be offered again by itself; ZigZag › Check for Updates still has it.",
                                version = here
                            ),
                        );
                        dialog::buttons(ui, |ui| {
                            close = dialog::primary(ui, tr("OK"), true).clicked();
                        });
                    }
                    Status::Available(r) => {
                        dialog::heading(
                            ui,
                            &tr!("ZigZag {version} is available", version = version_name(r.version)),
                        );
                        dialog::body(ui, &tr!("You have {version}.", version = here));
                        notes(ui, &r.notes);
                        let waiting = waiting_for_windows(r, cfg!(windows) && can_install);
                        if waiting {
                            dialog::body(ui, tr("The Windows download isn't ready yet. Try again in a few minutes."));
                        }
                        dialog::buttons(ui, |ui| {
                            if waiting {
                                again = dialog::primary(ui, tr("Try Again"), true).clicked();
                            } else if can_fetch(r) {
                                install = dialog::primary(ui, tr("Install and Relaunch"), true)
                                    .on_hover_text(if cfg!(target_os = "linux") {
                                        tr("Downloads it, checks it, puts it in place of this one and opens it. Your open documents come back.")
                                    } else {
                                        tr("Downloads it, checks it's signed by ZigZag's developer, puts it in place of this one and opens it. Your open documents come back.")
                                    })
                                    .clicked();
                            } else {
                                download = dialog::primary(ui, tr("Download"), true)
                                    .on_hover_text(tr("Opens the release on GitHub in your browser"))
                                    .clicked();
                            }
                            close = dialog::secondary(ui, tr("Later")).clicked();
                            if !waiting && can_fetch(r) {
                                download = dialog::secondary(ui, tr("Manual Download"))
                                    .on_hover_text(tr("Opens the release on GitHub in your browser"))
                                    .clicked();
                            }
                            skip = dialog::apart(ui, |ui| {
                                dialog::secondary(ui, tr("Skip This Version")).clicked()
                            });
                        });
                    }
                    Status::Ready { release: r, .. } => {
                        dialog::heading(
                            ui,
                            &tr!("ZigZag {version} is ready", version = version_name(r.version)),
                        );
                        dialog::body(
                            ui,
                            &tr!("You have {version}. The update is downloaded and checked.", version = here),
                        );
                        notes(ui, &r.notes);
                        dialog::buttons(ui, |ui| {
                            install = dialog::primary(ui, tr("Relaunch to Update"), true)
                                .on_hover_text(tr("Puts the update in place and reopens ZigZag. Your open documents come back."))
                                .clicked();
                            close = dialog::secondary(ui, tr("Later")).clicked();
                            download = dialog::secondary(ui, tr("Manual Download"))
                                .on_hover_text(tr("Opens the release on GitHub in your browser"))
                                .clicked();
                            skip = dialog::apart(ui, |ui| {
                                dialog::secondary(ui, tr("Skip This Version")).clicked()
                            });
                        });
                    }
                    Status::Downloading { release, got } => {
                        dialog::heading(
                            ui,
                            &tr!("Downloading ZigZag {version}…", version = version_name(release.version)),
                        );
                        if !release.notes.is_empty() {
                            notes(ui, &release.notes);
                            ui.add_space(crate::theme::space::S);
                        }
                        let of = release.asset.as_ref().map_or(0, |a| a.size);
                        let bar_w = ui.available_width().max(NOTES_W);
                        ui.add(
                            egui::ProgressBar::new(if of > 0 {
                                (*got as f32 / of as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            })
                            .desired_height(6.0)
                            .desired_width(bar_w),
                        );
                        dialog::body(ui, &megabytes(*got, of));
                        dialog::buttons(ui, |ui| {
                            cancel = dialog::secondary(ui, tr("Cancel")).clicked();
                        });
                    }
                    Status::Installing(r) => {
                        dialog::heading(
                            ui,
                            &tr!("Installing ZigZag {version}…", version = version_name(r.version)),
                        );
                        if !r.notes.is_empty() {
                            notes(ui, &r.notes);
                            ui.add_space(crate::theme::space::S);
                        }
                        ui.horizontal(|ui| {
                            ui.spinner();
                            dialog::body(
                                ui,
                                tr("Checking it and putting it in place. ZigZag will reopen."),
                            );
                        });
                    }
                    Status::Relaunch(_) => {
                        dialog::heading(ui, tr("Reopening ZigZag…"));
                    }
                    Status::Swapped(v) | Status::Unkept(v) => {
                        dialog::heading(
                            ui,
                            &tr!("ZigZag {version} is in place", version = version_name(*v)),
                        );
                        dialog::body(
                            ui,
                            match status {
                                Status::Unkept(_) => tr("ZigZag couldn't keep your unsaved changes. Save your documents and try again."),
                                _ => tr("ZigZag couldn't reopen itself. Quit it and open it again to finish: your open documents come back."),
                            },
                        );
                        dialog::buttons(ui, |ui| {
                            quit = dialog::primary(ui, tr("Quit ZigZag"), true).clicked().then_some(*v);
                            close = dialog::secondary(ui, tr("Later")).clicked();
                        });
                    }
                    Status::Failed {
                        release: Some(r),
                        why,
                    } => {
                        dialog::heading(
                            ui,
                            &tr!("ZigZag {version} wasn't installed", version = version_name(r.version)),
                        );
                        dialog::body(ui, why);
                        dialog::buttons(ui, |ui| {
                            // (Close before the one set apart, which
                            // takes the rest of the row: see `apart`.)
                            if cfg!(windows) && can_install {
                                again = dialog::primary(ui, tr("Try Again"), true).clicked();
                                close = dialog::secondary(ui, tr("Close")).clicked();
                                download = dialog::apart(ui, |ui| {
                                    dialog::secondary(ui, tr("Download"))
                                        .on_hover_text(tr("Opens the release on GitHub in your browser"))
                                        .clicked()
                                });
                            } else {
                                download = dialog::primary(ui, tr("Download"), true)
                                    .on_hover_text(tr("Opens the release on GitHub in your browser"))
                                    .clicked();
                                close = dialog::secondary(ui, tr("Close")).clicked();
                                if can_fetch(r) {
                                    again = dialog::apart(ui, |ui| {
                                        dialog::secondary(ui, tr("Try Again")).clicked()
                                    });
                                }
                            }
                        });
                    }
                    Status::Failed { release: None, why } => {
                        dialog::heading(ui, tr("Couldn't look for updates"));
                        dialog::body(ui, why);
                        dialog::buttons(ui, |ui| {
                            close = dialog::primary(ui, tr("OK"), true).clicked();
                            again = dialog::secondary(ui, tr("Try Again")).clicked();
                            back = go_back(ui);
                        });
                    }
                }
            },
        );
        if install || (again && self.updater.available().as_ref().is_some_and(can_fetch)) {
            self.updater.install(ctx);
        } else if again {
            self.updater.check(ctx, true);
        }
        if back {
            self.updater.go_back(ctx);
        }
        if let Some(version) = quit {
            // (Quit as a relaunch does: the tabs come back when it's opened.)
            self.updater.show(Status::Relaunch(version));
            ctx.request_repaint();
        }
        if download {
            let page = self
                .updater
                .available()
                .map_or(DOWNLOAD_PAGE.to_string(), |r| r.page);
            open_page(&page);
            self.updater.open = false;
        }
        if cancel {
            self.updater.cancel();
        }
        if skip && let Some(r) = self.updater.available() {
            self.updater.skip_version(r.version);
        }
        // (Closing the window while it downloads leaves it downloading:
        // the toolbar says so, and opens the window again.)
        if close || modal.should_close() {
            self.updater.open = false;
            // (Read: from here it's an update like any other.)
            if matches!(status, Status::PutBack(_)) {
                self.updater.show(Status::Idle);
            }
        }
    }
}

/// How wide the update window's text runs.
const NOTES_W: f32 = 440.0;

/// What's new, in a box that scrolls.
fn notes(ui: &mut eframe::egui::Ui, markdown: &str) {
    use eframe::egui;
    let read = read_notes(markdown);
    if read.is_empty() {
        return;
    }
    let p = crate::theme::pal_ui(ui);
    ui.add_space(crate::theme::space::S);
    egui::Frame::new()
        .fill(if p.dark { p.dock } else { p.header })
        .corner_radius(8)
        .inner_margin(egui::Margin::same(crate::theme::space::M as i8))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("update-notes")
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = crate::theme::space::XS + 2.0;
                    for (k, n) in read.iter().enumerate() {
                        match n {
                            Note::Heading(h) => {
                                if k > 0 {
                                    ui.add_space(crate::theme::space::S);
                                }
                                ui.label(
                                    egui::RichText::new(h)
                                        .font(crate::theme::semibold(13.0))
                                        .color(p.text),
                                );
                            }
                            Note::Bullet(b) => {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = crate::theme::space::S;
                                    ui.label(egui::RichText::new("•").color(p.secondary));
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(b).size(12.5).color(p.text),
                                        )
                                        .wrap(),
                                    );
                                });
                            }
                            Note::Text(t) => {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(t).size(12.5).color(p.secondary),
                                    )
                                    .wrap(),
                                );
                            }
                        }
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Only ZigZag's own releases talk to zigzag.diy or ask GitHub for
    /// ZigZag's releases; a copy built from source asks nothing of either,
    /// and nor do tests, even of an official build.
    #[test]
    fn only_official_builds_have_a_server_and_an_update_feed() {
        if std::env::var_os("ZIGZAG_SERVER").is_some()
            || std::env::var_os("ZIGZAG_UPDATE_FEED").is_some()
        {
            return;
        }
        assert!(!crate::about::ONLINE);
        assert_eq!(feed(), None);
        assert_eq!(crate::share::server(), None);
    }

    #[test]
    fn cleanup_keeps_the_old_app_when_rollback_cannot_restore_it() {
        let dir = std::env::temp_dir().join(format!(
            "zigzag-update-recovery-test-{}",
            std::process::id()
        ));
        let old = dir.join("ZigZag-old.app");
        std::fs::create_dir_all(old.join("Contents")).unwrap();
        let original = old.join("Contents/Info.plist");
        std::fs::write(&original, b"original app").unwrap();

        drop(Scratch {
            dir: dir.clone(),
            mounted: None,
        });
        assert_eq!(std::fs::read(&original).unwrap(), b"original app");

        // Once the app has been restored, ordinary scratch cleanup works.
        std::fs::remove_dir_all(&old).unwrap();
        drop(Scratch {
            dir: dir.clone(),
            mounted: None,
        });
        assert!(!dir.exists());
    }

    #[test]
    fn versions_are_three_numbers_and_compare_as_numbers() {
        assert_eq!(parse_version("0.1.3"), Some([0, 1, 3]));
        assert_eq!(parse_version("v0.1.3"), Some([0, 1, 3]));
        assert_eq!(parse_version(" v12.0.40\n"), Some([12, 0, 40]));
        for odd in [
            "",
            "v",
            "0.1",
            "0.1.3.4",
            "0.1.x",
            "0.1.3-beta",
            "0..3",
            "1.-2.3",
        ] {
            assert_eq!(parse_version(odd), None, "{odd}");
        }
        // (Not as text: 0.10.0 is after 0.9.0.)
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert!(parse_version("1.0.0") > parse_version("0.99.99"));
        assert_eq!(version_name([0, 1, 3]), "0.1.3");
        assert!(this_version() > [0, 0, 0]);
    }

    /// GitHub's answer for a release as `publish-release.sh` and the
    /// Windows workflow leave it.
    fn github(tag: &str) -> Value {
        let v = tag.trim_start_matches('v');
        let at = |name: String| {
            json!({
                "name": name,
                "size": 25_000_000,
                "browser_download_url": format!("https://github.com/simpsoka/zigzag/releases/download/{tag}/{name}"),
            })
        };
        json!({
            "tag_name": tag,
            "name": format!("ZigZag {v}"),
            "draft": false,
            "prerelease": false,
            "html_url": format!("https://github.com/simpsoka/zigzag/releases/tag/{tag}"),
            "body": "# ZigZag\n\nWhat's new.\n",
            "assets": [
                at("SHA256SUMS-windows.txt".into()),
                at("SHA256SUMS.txt".into()),
                at(format!("ZigZag-{v}-x86_64-windows.zip")),
                at(format!("ZigZag-{v}-x86_64-windows-setup.exe")),
                at(format!("ZigZag-{v}.dmg")),
                at("ZigZag.dmg".into()),
            ],
        })
    }

    #[test]
    fn installed_windows_waits_for_both_assets_in_either_upload_order() {
        let mut data = github("v99.1.0");
        let assets = data["assets"].as_array_mut().unwrap();
        let sums = assets.remove(0);
        let exe = assets.remove(2);
        for (first, second) in [(&sums, &exe), (&exe, &sums)] {
            let mut feed = data.clone();
            for (next, waiting) in [(None, true), (Some(first), true), (Some(second), false)] {
                if let Some(asset) = next {
                    feed["assets"].as_array_mut().unwrap().push(asset.clone());
                }
                let r = release_from_json(&feed, "windows").unwrap();
                assert_eq!(waiting_for_windows(&r, true), waiting);
                assert!(!waiting_for_windows(&r, false), "portable copies use the page");
                assert_eq!(windows_check_interval(&Status::Available(r)) < EVERY, waiting);
            }
        }
    }

    #[test]
    fn a_release_is_read_as_it_is_published() {
        let r = release_from_json(&github("v0.1.4"), "macos").unwrap();
        assert_eq!(r.version, [0, 1, 4]);
        assert_eq!(r.notes, "# ZigZag\n\nWhat's new.");
        assert_eq!(
            r.page,
            "https://github.com/simpsoka/zigzag/releases/tag/v0.1.4"
        );
        let a = r.asset.unwrap();
        assert_eq!((a.name.as_str(), a.size), ("ZigZag-0.1.4.dmg", 25_000_000));
        assert_eq!(
            a.url,
            "https://github.com/simpsoka/zigzag/releases/download/v0.1.4/ZigZag-0.1.4.dmg"
        );
        assert!(r.sums.unwrap().ends_with("/SHA256SUMS.txt"));
        // Windows has its own download and checksums; Linux has neither,
        // and is still told there's a release.
        let w = release_from_json(&github("v0.1.4"), "windows").unwrap();
        assert_eq!(w.asset.unwrap().name, "ZigZag-0.1.4-x86_64-windows-setup.exe");
        let mut zip_only = github("v0.1.4");
        zip_only["assets"].as_array_mut().unwrap().retain(|a| {
            !a["name"].as_str().unwrap().ends_with("-setup.exe")
        });
        assert!(release_from_json(&zip_only, "windows").unwrap().asset.is_none());
        assert!(w.sums.unwrap().ends_with("/SHA256SUMS-windows.txt"));
        let l = release_from_json(&github("v0.1.4"), "linux").unwrap();
        assert_eq!((l.asset, l.sums), (None, None));
        // The Mac release is out before the Windows build is attached: a
        // release, with nothing to install yet.
        let mut early = github("v0.1.4");
        early["assets"]
            .as_array_mut()
            .unwrap()
            .retain(|a| !a["name"].as_str().unwrap().contains("windows"));
        let w = release_from_json(&early, "windows").unwrap();
        assert_eq!((w.asset, w.sums), (None, None));
        // Not ones to update to: a draft, a prerelease, a tag that isn't
        // a version.
        for (key, tag) in [
            ("draft", "v0.1.4"),
            ("prerelease", "v0.1.4"),
            ("", "nightly"),
        ] {
            let mut v = github(tag);
            if !key.is_empty() {
                v[key] = json!(true);
            }
            assert_eq!(release_from_json(&v, "macos"), None, "{key} {tag}");
        }
    }

    #[test]
    fn a_checksum_is_found_by_the_files_name() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  ZigZag-0.1.4.dmg\n{b}  ZigZag.dmg\n");
        assert_eq!(sum_for(&sums, "ZigZag-0.1.4.dmg"), Some(a.clone()));
        assert_eq!(sum_for(&sums, "ZigZag.dmg"), Some(b.to_lowercase()));
        // (PowerShell's list for Windows, and the binary-mode star.)
        assert_eq!(
            sum_for(
                &format!("{a}  ZigZag-0.1.4-x86_64-windows.zip\r\n"),
                "ZigZag-0.1.4-x86_64-windows.zip"
            ),
            Some(a.clone())
        );
        assert_eq!(
            sum_for(&format!("{a} *ZigZag.dmg"), "ZigZag.dmg"),
            Some(a.clone())
        );
        // Not there, or not a checksum.
        assert_eq!(sum_for(&sums, "ZigZag-0.1.5.dmg"), None);
        assert_eq!(sum_for("abc  ZigZag.dmg", "ZigZag.dmg"), None);
        assert_eq!(sum_for("", "ZigZag.dmg"), None);
    }

    #[test]
    fn release_notes_are_read_as_headings_bullets_and_paragraphs() {
        let md = "# ZigZag 0.1.4\n\nFaster, and **two** fixes.\nMore on that.\n\n## Machines\n\n- The `Document` panel has a Machine menu. Choose yours\n  and its hoops lead the Hoop menu.\n- Another.\n\nA closing line.\n";
        assert_eq!(
            read_notes(md),
            [
                Note::Text("Faster, and two fixes. More on that.".into()),
                Note::Heading("Machines".into()),
                Note::Bullet(
                    "The Document panel has a Machine menu. Choose yours and its hoops lead the Hoop menu."
                        .into()
                ),
                Note::Bullet("Another.".into()),
                Note::Text("A closing line.".into()),
            ]
        );
        assert_eq!(read_notes(""), []);
        assert_eq!(megabytes(12_300_000, 25_000_000), "12.3 of 25.0 MB");
        assert_eq!(megabytes(1_500_000, 0), "1.5 MB");
    }

    #[cfg(unix)]
    #[test]
    fn the_old_copy_waits_for_itself_to_quit_then_clears_up_and_opens_the_new() {
        let dir = std::env::temp_dir().join(format!("zigzag-relaunch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let leftovers = dir.join("old");
        std::fs::create_dir_all(leftovers.join("ZigZag-old.app")).unwrap();
        // "Opening" the new app here is touching a file where it would be.
        let app = dir.join("it's opened.txt");
        // Something standing in for this copy, still running.
        let mut running = Command::new("sleep").arg("30").spawn().unwrap();
        relaunch_after_quit(running.id(), &app, &leftovers, "touch").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert!(leftovers.exists() && !app.exists(), "it waits");
        running.kill().unwrap();
        running.wait().unwrap();
        let done = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            app.exists()
        });
        assert!(done, "then opens the new one");
        assert!(!leftovers.exists(), "with the old one cleared away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// GitHub's real answer, read by the real code (asks the network).
    #[test]
    #[ignore = "asks GitHub"]
    fn reads_the_latest_release_on_github() {
        let r = fetch(LATEST).unwrap();
        assert!(r.version >= [0, 1, 2]);
        assert!(
            r.page
                .starts_with("https://github.com/simpsoka/zigzag/releases/")
        );
        assert!(!r.notes.is_empty());
        if cfg!(target_os = "macos") {
            let a = r.asset.unwrap();
            assert_eq!(a.name, format!("ZigZag-{}.dmg", version_name(r.version)));
            assert!(a.size > 1_000_000 && a.url.starts_with("https://github.com/"));
            // (And its checksums are where they're looked for.)
            let sums = run(curl().args(["--max-time", "30"]).arg(r.sums.unwrap())).unwrap();
            assert!(sum_for(&sums, &a.name).is_some(), "{sums}");
        }
    }

    /// The whole of an install, against a release made on this Mac (see
    /// `packaging/macos/test-update.sh`, which makes one and runs this):
    /// `ZIGZAG_TEST_APP` is the app to update, `ZIGZAG_TEST_FEED` the
    /// file describing the release.
    #[test]
    #[ignore = "needs a release made by packaging/macos/test-update.sh"]
    fn installs_a_release_made_here() {
        let app = PathBuf::from(std::env::var("ZIGZAG_TEST_APP").unwrap());
        let feed = std::env::var("ZIGZAG_TEST_FEED").unwrap();
        let release = fetch(&feed).unwrap();
        assert!(release.version > this_version());
        let name = version_name(release.version);
        let version = |app: &Path| plist(app, "CFBundleShortVersionString").unwrap();
        let before = version(&app);
        assert_ne!(before, name);

        // Not signed by a developer, and not told to take it anyway: left
        // alone.
        let why = install_mac(&release, &app, false, &|_| {}, &|| false).unwrap_err();
        assert!(why.contains("wasn't signed by its developer"), "{why}");
        assert_eq!(version(&app), before);

        // Cancelled as the download begins: left alone, nothing beside it.
        let why = install_mac(&release, &app, true, &|_| {}, &|| true).unwrap_err();
        assert_eq!(why, "Cancelled.");
        assert_eq!(version(&app), before);
        let beside = |app: &Path| {
            std::fs::read_dir(app.parent().unwrap())
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(".ZigZag-update"))
                .count()
        };
        assert_eq!(beside(&app), 0);

        // A download that doesn't match the checksum: left alone.
        if let Ok(bad) = std::env::var("ZIGZAG_TEST_BAD_FEED") {
            let tampered = fetch(&bad).unwrap();
            let why = install_mac(&tampered, &app, true, &|_| {}, &|| false).unwrap_err();
            assert!(
                why.contains("doesn't match the release's checksum"),
                "{why}"
            );
            assert_eq!(version(&app), before);
            assert_eq!(beside(&app), 0);
        }

        // The real thing, a step at a time. Downloaded (hearing how much)
        // and checked: ready beside the app, which is as it was.
        let most = std::cell::Cell::new(0u64);
        let leftovers = prepare_mac(
            &release,
            &app,
            true,
            &|n| most.set(most.get().max(n)),
            &|| false,
        )
        .unwrap();
        assert_eq!(version(&app), before);
        assert_eq!(version(&leftovers.join("ZigZag.app")), name);
        assert_eq!(most.get(), DOWNLOADED, "it says when all of it has arrived");
        assert!(kept_dir(&app).is_none_or(|k| !k.exists()), "nothing's kept yet");
        // It's found again as ZigZag opens (it stays ready if ZigZag
        // quits before it's asked to relaunch), and an updater starting
        // up says so.
        assert_eq!(staged(&app), Some((release.version, leftovers.clone())));
        let mut opening = Updater::default();
        opening.settle_at(&app);
        assert!(
            matches!(opening.status(), Status::Ready { release: r, stage } if r.version == release.version && stage == leftovers)
        );
        // Not signed by a developer, and not told to take it anyway: it
        // doesn't go in.
        let why = swap_mac(&leftovers, &app, false).unwrap_err();
        assert!(why.contains("wasn't signed by its developer"), "{why}");
        assert_eq!(version(&app), before);
        // One that's been meddled with since it was checked doesn't
        // either: it's checked again as it goes in.
        let meddled = leftovers.join("ZigZag.app/Contents/Info.plist");
        let whole = std::fs::read(&meddled).unwrap();
        run(Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", "Set :CFBundleShortVersionString 98.0.0"])
            .arg(&meddled))
        .unwrap();
        let why = swap_mac(&leftovers, &app, true).unwrap_err();
        assert!(why.contains("signature isn't valid") || why.contains("isn't ZigZag"), "{why}");
        assert_eq!(version(&app), before);
        std::fs::write(&meddled, whole).unwrap();
        // Then the two change places, with the old one kept aside.
        swap_mac(&leftovers, &app, true).unwrap();
        assert_eq!(version(&app), name);
        assert_eq!(staged(&app), None);
        // The old one is kept to go back to, and the new one noted as yet
        // to open.
        let keep = kept_dir(&app).unwrap();
        assert_eq!(previous(&app), parse_version(&before));
        assert_eq!(noted(&app, PENDING), Some(release.version));
        // (Kept from now, whenever it was installed.)
        assert!(!kept_long_enough(&keep, std::time::SystemTime::now()));
        assert!(kept_long_enough(&keep, std::time::SystemTime::now() + KEEP_FOR));
        assert!(!leftovers.join("ZigZag-old.app").exists());
        run(Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&app))
        .unwrap();
        assert!(app.join("Contents/MacOS/zigzag-studio").exists());
        // (Nothing still mounted from it.)
        assert!(!leftovers.join("image/ZigZag.app").exists());
        std::fs::remove_dir_all(&leftovers).unwrap();
        assert_eq!(beside(&app), 0);

        // And back: the kept one in place again, checked as an update is,
        // with the one gone back from noted as not to be offered unasked.
        let left = go_back(&app, true).unwrap();
        assert_eq!(version(&app), before);
        assert_eq!(version(&left), name);
        run(Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&app))
        .unwrap();
        assert!(!keep.join(KEPT_APP).exists() && !keep.join(PENDING).exists());
        assert!(keep.join(SKIP).exists());
        assert_eq!(previous(&app), None);
        // (Nothing kept now: nothing to go back to.)
        std::fs::remove_dir_all(&left).unwrap();
        let why = go_back(&app, true).unwrap_err();
        assert!(why.contains("isn't kept"), "{why}");
        assert_eq!(version(&app), before);
    }

    /// The put-back with real apps and the real `open` (see
    /// `packaging/macos/test-put-back.sh`, which makes them and runs
    /// this): `ZIGZAG_TEST_APP` is an "update" that quits as it starts,
    /// with a working ZigZag kept beside it; `ZIGZAG_TEST_OPENER` is `open`
    /// with a scratch home folder.
    #[test]
    #[ignore = "needs the apps made by packaging/macos/test-put-back.sh"]
    fn puts_the_old_app_back_for_real() {
        let app = PathBuf::from(std::env::var("ZIGZAG_TEST_APP").unwrap());
        let opener = std::env::var("ZIGZAG_TEST_OPENER").unwrap();
        let keep = kept_dir(&app).unwrap();
        let version = |app: &Path| plist(app, "CFBundleShortVersionString").unwrap();
        let (failing, kept) = (version(&app), version(&keep.join(KEPT_APP)));
        assert_ne!(failing, kept);
        let trace = keep.join("trace");
        let traced = || std::fs::read_to_string(&trace).unwrap_or_default();
        let within = |seconds: u32, what: &dyn Fn() -> bool| {
            (0..seconds * 5).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                what()
            })
        };
        // (Something standing in for the copy that installed it, quitting.)
        let mut running = Command::new("sleep").arg("1").spawn().unwrap();
        relaunch_traced(running.id(), &app, &keep.join("no-stage"), &opener, Some(&trace)).unwrap();
        running.wait().unwrap();
        // The update is opened, quits, and the kept app is in its place.
        assert!(
            within(60, &|| keep.join(PUT_BACK).exists() || keep.join(SKIP).exists()),
            "the old one goes back: {}",
            traced()
        );
        assert_eq!(version(&app), kept, "{}", traced());
        assert!(!keep.join(KEPT_APP).exists(), "{}", traced());
        // (The one that failed is cleared away after the note is written:
        // an app is thousands of files, so not at the same instant.)
        assert!(
            within(30, &|| !keep.join("ZigZag.failed").exists()),
            "the one that failed is cleared away: {}",
            traced()
        );
        // And the old app, opened, reads the note and says so (from then
        // on it's one not to offer).
        assert!(within(60, &|| keep.join(SKIP).exists()), "the old app says so: {}", traced());
        assert_eq!(noted(&app, SKIP), parse_version(&failing));
        assert!(!keep.join(PUT_BACK).exists() && !keep.join(PENDING).exists());
    }

    #[test]
    fn a_copy_asked_whether_it_runs_plans_a_stitch_and_says_so() {
        assert_eq!(self_check(), 0);
    }

    #[test]
    fn the_toolbar_button_says_each_step_and_has_its_menu() {
        use crate::app::Studio;
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(eframe::egui::Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(3);
        assert!(h.query_by_label("Update menu").is_none());
        let release = Release {
            version: [99, 0, 0],
            notes: "- A stitch in time ([#9](https://example.com/9)).".into(),
            page: String::new(),
            asset: Some(Asset {
                name: "ZigZag-99.0.0.dmg".into(),
                url: String::new(),
                size: 1000,
            }),
            sums: Some(String::new()),
        };
        // Offered (downloads by themselves turned off, or one that failed).
        h.state_mut().updater.show(Status::Available(release.clone()));
        h.run_steps(3);
        assert!(h.query_by_label("Update to 99.0.0").is_some());
        // Downloading, asked for: how far along.
        h.state_mut().updater.show(Status::Downloading {
            release: release.clone(),
            got: 400,
        });
        h.run_steps(3);
        assert!(h.query_by_label("Downloading 40%").is_some());
        // The same begun by itself: not a word.
        h.state().updater.quiet.store(true, Ordering::Relaxed);
        h.run_steps(3);
        assert!(h.query_by_label("Downloading 40%").is_none());
        assert!(h.query_by_label("Update menu").is_none());
        // Ready: the one thing asked.
        h.state_mut().updater.show(Status::Ready {
            release: release.clone(),
            stage: PathBuf::from("/nowhere"),
        });
        h.run_steps(3);
        assert!(h.query_by_label("Relaunch to Update").is_some());
        // Its menu: what's new opens the window, with the notes read.
        h.get_by_label("Update menu").click();
        h.run_steps(4);
        for row in ["Manual Download", "Skip This Version"] {
            assert!(h.query_by_label(row).is_some(), "{row}");
        }
        assert!(h.query_by_label("Cancel Download").is_none());
        h.get_by_label("What's New in 99.0.0…").click();
        h.run_steps(4);
        assert!(h.state().updater.open);
        assert!(h.query_by_label("ZigZag 99.0.0 is ready").is_some());
        assert!(h.query_by_label("A stitch in time (#9).").is_some());
        h.get_by_label("Later").click();
        h.run_steps(4);
        assert!(!h.state().updater.open);
        assert!(matches!(h.state().updater.status(), Status::Ready { .. }), "still ready");
        // Skipped: gone, and not offered unasked.
        h.get_by_label("Update menu").click();
        h.run_steps(4);
        h.get_by_label("Skip This Version").click();
        h.run_steps(4);
        assert_eq!(h.state().updater.status(), Status::Idle);
        assert_eq!(h.state().updater.skip, Some([99, 0, 0]));
        assert!(h.query_by_label("Update menu").is_none());
        // One that failed when it was asked for says so.
        h.state_mut().updater.show(Status::Failed {
            release: Some(release),
            why: "The download didn't finish.".into(),
        });
        h.run_steps(3);
        // In place, with nothing to reopen ZigZag: it says to quit.
        h.state_mut().updater.show(Status::Swapped([99, 0, 0]));
        h.run_steps(3);
        assert!(h.query_by_label("Quit to Finish Updating").is_some());
        h.state_mut().updater.show(Status::Failed {
            release: Some(release_99()),
            why: "The download didn't finish.".into(),
        });
        h.run_steps(3);
        h.get_by_label("Update Failed").click();
        h.run_steps(4);
        assert!(h.query_by_label("The download didn't finish.").is_some());
    }

    #[test]
    fn the_first_time_a_new_version_opens_it_says_so_with_whats_new() {
        use crate::app::Studio;
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(eframe::egui::Vec2::new(1400.0, 1000.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        // (This version's notes may name a key, ⌘Y say, which the app's
        // own font draws and the tests' doesn't.)
        h.ctx.set_missing_glyph_policy(eframe::egui::epaint::text::MissingGlyphPolicy::Tofu);
        h.run_steps(3);
        let here = env!("CARGO_PKG_VERSION");
        let note = format!("Updated to {here}");
        assert!(h.query_by_label(&note).is_none());
        h.state_mut().updater.updated = true;
        h.run_steps(3);
        // Sent away with its cross…
        h.get_by_label("Dismiss").click();
        h.run_steps(3);
        assert!(h.query_by_label(&note).is_none());
        // …or pressed: what's new in this version, and it's gone.
        h.state_mut().updater.updated = true;
        h.run_steps(3);
        h.get_by_label(&*note).click();
        h.run_steps(4);
        assert!(h.query_by_label(&format!("What's new in ZigZag {here}")).is_some());
        h.get_by_label("OK").click();
        h.run_steps(4);
        assert!(!h.state().updater.whats_new && !h.state().updater.updated);
        assert!(h.query_by_label(&note).is_none());
        // The same window from Help › What's New in ZigZag.
        h.state_mut().run_action(crate::commands::Action::WhatsNew);
        h.run_steps(4);
        assert!(h.query_by_label(&format!("What's new in ZigZag {here}")).is_some());
    }

    #[test]
    fn notes_are_read_with_their_links_as_words() {
        assert_eq!(unlinked("by stop ([#51](https://example.com/51))."), "by stop (#51).");
        assert_eq!(unlinked("[a](b) and [c](d)"), "a and c");
        // (Not a link: left as it is.)
        assert_eq!(unlinked("a [b] c (d)"), "a [b] c (d)");
        assert_eq!(unlinked("[open"), "[open");
        assert_eq!(
            read_notes("- Thanks ([#51](https://example.com))."),
            [Note::Bullet("Thanks (#51).".into())]
        );
    }

    #[test]
    fn release_boundaries_preserve_subheadings() {
        let log = "## 2 — today\n### Fill\n- New\n### Trace\n- Faster\n## 1\n- Old";
        assert_eq!(release_notes(log, "2"), "### Fill\n- New\n### Trace\n- Faster");
        assert_eq!(release_notes(log, "1"), "- Old");
    }

    #[test]
    fn this_versions_changes_come_from_the_changelog() {
        let changes = changelog_for(env!("CARGO_PKG_VERSION"));
        assert!(!changes.is_empty(), "the changelog has this version");
        assert!(!changes.lines().any(|line| line.starts_with("## ")), "{changes}");
        assert!(!changes.contains("Full release notes"), "{changes}");
        assert!(!read_notes(&changes).is_empty());
        assert_eq!(changelog_for("0.0.0"), "");
    }

    /// A pretend app with an update ready beside it.
    fn ready_scene(name: &str, version: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("zigzag-{name}-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join("ZigZag.app");
        let stage = dir.join(".ZigZag-update-1");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(stage.join("ZigZag.app")).unwrap();
        std::fs::write(stage.join(READY), version).unwrap();
        (dir, app, stage)
    }

    #[test]
    fn an_update_left_ready_is_ready_again_when_zigzag_opens() {
        let (dir, app, stage) = ready_scene("ready", "99.0.0");
        // (A download that never finished, and the old app after a change
        // of places that went wrong: neither is an update that's ready.)
        let unfinished = dir.join(".ZigZag-update-2");
        std::fs::create_dir_all(unfinished.join("ZigZag.app")).unwrap();
        let rescued = dir.join(".ZigZag-update-3");
        std::fs::create_dir_all(rescued.join("ZigZag.app")).unwrap();
        std::fs::create_dir_all(rescued.join("ZigZag-old.app")).unwrap();
        std::fs::write(rescued.join(READY), "99.5.0").unwrap();
        assert_eq!(staged(&app), Some(([99, 0, 0], stage.clone())));
        let mut u = Updater::default();
        u.settle_at(&app);
        assert!(
            matches!(u.status(), Status::Ready { release, stage: s } if release.version == [99, 0, 0] && s == stage)
        );
        assert_eq!(u.available().map(|r| r.version), Some([99, 0, 0]));
        // What a download cut short left is cleared away; the old app after
        // a change of places that went wrong is kept for the person.
        assert!(wait_for(|| !unfinished.exists()), "the unfinished one goes");
        assert!(rescued.exists(), "the old app is left alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_thats_been_overtaken_or_skipped_is_cleared_away() {
        // This version, ready: it's what's running already.
        let (dir, app, stage) = ready_scene("overtaken", env!("CARGO_PKG_VERSION"));
        assert_eq!(staged(&app), None);
        let mut u = Updater::default();
        u.settle_at(&app);
        assert_eq!(u.status(), Status::Idle);
        assert!(wait_for(|| !stage.exists()));
        let _ = std::fs::remove_dir_all(&dir);
        // One the person said to skip.
        let (dir, app, stage) = ready_scene("skipped", "99.0.0");
        let keep = kept_dir(&app).unwrap();
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(keep.join(SKIP), "99.0.0").unwrap();
        let mut u = Updater::default();
        u.settle_at(&app);
        assert_eq!((u.status(), u.skip), (Status::Idle, Some([99, 0, 0])));
        assert!(wait_for(|| !stage.exists()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn release_99() -> Release {
        Release {
            version: [99, 0, 0],
            notes: String::new(),
            page: String::new(),
            asset: Some(Asset {
                name: "ZigZag-99.0.0.dmg".into(),
                url: "file:///nowhere".into(),
                size: 1000,
            }),
            sums: Some("file:///nowhere".into()),
        }
    }

    /// A stand-in for the download: it goes on until `done` is set (or,
    /// if it `heeds` being stopped, until it's stopped), then gives `out`.
    fn slow(
        done: Arc<AtomicBool>,
        heeds: bool,
        out: Result<PathBuf, String>,
    ) -> Fetching {
        Box::new(move |_, got, stop| {
            got(400);
            while !done.load(Ordering::SeqCst) {
                if heeds && stop() {
                    return Err(CANCELLED.into());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            out
        })
    }

    fn a_stage(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zigzag-{name}-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ZigZag.app")).unwrap();
        dir
    }

    #[test]
    fn a_download_thats_all_there_is_being_checked_whatever_size_was_said() {
        let ctx = eframe::egui::Context::default();
        // (The release said 1000 bytes; and one that says none at all.)
        for size in [1000, 0] {
            let mut release = release_99();
            release.asset.as_mut().unwrap().size = size;
            let mut u = Updater::default();
            u.show(Status::Available(release));
            let (arrived, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let (a, d) = (arrived.clone(), done.clone());
            u.prepare_with(
                &ctx,
                false,
                false,
                Box::new(move |_, got, _| {
                    // Part of it, as last looked; then curl is done.
                    got(400);
                    while !a.load(Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    got(DOWNLOADED);
                    while !d.load(Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err("never".into())
                }),
            );
            assert!(wait_for(|| matches!(u.status(), Status::Downloading { got: 400, .. })));
            arrived.store(true, Ordering::SeqCst);
            assert!(
                wait_for(|| matches!(u.status(), Status::Installing(_))),
                "size {size}: {:?}",
                u.status()
            );
            done.store(true, Ordering::SeqCst);
            assert!(wait_for(|| matches!(u.status(), Status::Failed { .. })));
        }
    }

    #[test]
    fn a_cancelled_download_is_on_offer_and_isnt_begun_again_unasked() {
        let ctx = eframe::egui::Context::default();
        let mut u = Updater::default();
        u.show(Status::Available(release_99()));
        let done = Arc::new(AtomicBool::new(false));
        u.prepare_with(&ctx, false, false, slow(done, true, Err("never".into())));
        assert!(wait_for(|| matches!(u.status(), Status::Downloading { got: 400, .. })));
        u.cancel();
        assert!(wait_for(|| matches!(u.status(), Status::Available(_))));
        // (Stopped on purpose: only asking starts it again.)
        assert!(u.to_fetch_unasked().is_none());
        u.fetch_unasked(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(matches!(u.status(), Status::Available(_)), "{:?}", u.status());
    }

    #[test]
    fn a_version_skipped_while_it_downloads_stays_skipped() {
        let ctx = eframe::egui::Context::default();
        // Whether the download stops when told to, or runs on to the end
        // and has something ready: either way it's not heard from.
        for heeds in [true, false] {
            let mut u = Updater::default();
            u.show(Status::Available(release_99()));
            let (done, stage) = (Arc::new(AtomicBool::new(false)), a_stage("skipped"));
            u.prepare_with(&ctx, false, false, slow(done.clone(), heeds, Ok(stage.clone())));
            assert!(wait_for(|| matches!(u.status(), Status::Downloading { .. })));
            u.skip_version([99, 0, 0]);
            assert_eq!(u.status(), Status::Idle);
            done.store(true, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(200));
            assert_eq!(u.status(), Status::Idle, "heeds {heeds}");
            assert_eq!(u.skip, Some([99, 0, 0]));
            if !heeds {
                assert!(wait_for(|| !stage.exists()), "what it downloaded goes");
            }
            // Nor is it fetched unasked if it's offered again.
            u.show(Status::Available(release_99()));
            assert!(u.to_fetch_unasked().is_none());
            let _ = std::fs::remove_dir_all(&stage);
        }
    }

    #[test]
    fn a_late_answer_from_the_feed_doesnt_undo_a_relaunch_or_a_skip() {
        let ctx = eframe::egui::Context::default();
        let asking = |done: Arc<AtomicBool>| {
            move || {
                while !done.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Ok(release_99())
            }
        };
        let ready = || Status::Ready {
            release: release_99(),
            stage: std::env::temp_dir().join(format!("zigzag-skip-{}", std::process::id())),
        };
        // Relaunched into the ready one while the feed was being asked.
        let mut u = Updater::default();
        u.show(ready());
        let done = Arc::new(AtomicBool::new(false));
        u.check_with(&ctx, false, None, asking(done.clone()));
        assert!(matches!(u.status(), Status::Ready { .. }), "ready meanwhile");
        u.show(Status::Relaunch([99, 0, 0]));
        done.store(true, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(u.status(), Status::Relaunch([99, 0, 0]));
        // Skipped while the feed was being asked.
        let mut u = Updater::default();
        u.show(ready());
        let done = Arc::new(AtomicBool::new(false));
        u.check_with(&ctx, false, None, asking(done.clone()));
        u.skip_version([99, 0, 0]);
        done.store(true, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(u.status(), Status::Idle);
        // Left alone, the answer is taken: ready still, with its notes.
        let mut u = Updater::default();
        u.show(ready());
        let done = Arc::new(AtomicBool::new(true));
        u.check_with(&ctx, false, None, asking(done));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(matches!(u.status(), Status::Ready { .. }));
    }

    #[test]
    fn a_ready_windows_installer_must_still_match_the_published_checksum() {
        let stage = a_stage("rebuilt-setup");
        std::fs::write(stage.join(READY), "a".repeat(64)).unwrap();
        let ctx = eframe::egui::Context::default();
        let mut u = Updater::default();
        let was = Status::Ready { release: release_99(), stage: stage.clone() };
        let latest = || Ok(Release { notes: "New notes".into(), ..release_99() });
        u.show(was.clone());
        u.check_with(&ctx, false, Some(|_, _| Ok("a".repeat(64))), latest);
        assert!(wait_for(|| matches!(u.status(), Status::Ready { release, .. } if release.notes == "New notes")));
        u.check_with(&ctx, false, Some(|_, _| Ok("b".repeat(64))), latest);
        assert!(wait_for(|| matches!(u.status(), Status::Available(_))));
        u.show(was);
        u.check_with(&ctx, true, Some(|_, _| Err("offline".into())), latest);
        assert!(wait_for(|| matches!(u.status(), Status::Available(_))));
        clear_stage(&stage);
    }

    #[test]
    fn withdrawing_only_the_installer_also_revokes_a_ready_update() {
        let mut u = Updater::default();
        let stage = a_stage("withdrawn-setup");
        u.show(Status::Ready { release: release_99(), stage: stage.clone() });
        u.check_with(&eframe::egui::Context::default(), false, Some(listed_checksum), || {
            Ok(Release { asset: None, ..release_99() })
        });
        assert!(wait_for(|| matches!(u.status(), Status::Available(_)) && !stage.exists()));
    }

    #[test]
    fn a_release_taken_back_isnt_left_ready_to_install() {
        let ctx = eframe::egui::Context::default();
        for asked in [false, true] {
            let stage = a_stage("withdrawn");
            let mut u = Updater::default();
            u.show(Status::Ready {
                release: Release {
                    version: [99, 1, 0],
                    ..release_99()
                },
                stage: stage.clone(),
            });
            // The feed's latest is the one before it now.
            u.check_with(&ctx, asked, None, || Ok(release_99()));
            let want = if asked { Status::UpToDate } else { Status::Idle };
            assert!(wait_for(|| u.status() == want), "{:?}", u.status());
            assert!(wait_for(|| !stage.exists()), "what was downloaded of it goes");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_download_that_failed_unasked_waits_a_day_before_its_tried_again() {
        let (dir, app, _) = kept_scene("failed-note", "true");
        let now = std::time::SystemTime::now();
        let hour = std::time::Duration::from_secs(60 * 60);
        assert_eq!(failed_lately(&app, now), None);
        note_failed(&app, [99, 0, 0], now);
        assert_eq!(failed_lately(&app, now + hour), Some([99, 0, 0]));
        assert_eq!(failed_lately(&app, now + hour * 25), None);
        // ZigZag opening reads it: the version is on offer, not fetched.
        let mut u = Updater::default();
        u.settle_at(&app);
        u.show(Status::Available(release_99()));
        assert!(u.to_fetch_unasked().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_newer_version_says_its_been_updated() {
        assert!(newer_than("0.0.1"));
        assert!(!newer_than(env!("CARGO_PKG_VERSION")));
        assert!(!newer_than("99.0.0"), "gone back to this one from a later");
        assert!(!newer_than(""), "none opened here before");
    }

    #[test]
    fn a_download_begun_unasked_says_nothing_and_isnt_begun_twice() {
        let release = Release {
            version: [99, 0, 0],
            notes: String::new(),
            page: String::new(),
            asset: Some(Asset {
                name: "ZigZag-99.0.0.dmg".into(),
                url: "file:///nowhere".into(),
                size: 1,
            }),
            sums: Some("file:///nowhere".into()),
        };
        let ctx = eframe::egui::Context::default();
        let mut u = Updater::default();
        u.show(Status::Available(release.clone()));
        assert_eq!(u.to_fetch_unasked().is_some(), cfg!(target_os = "macos"));
        // It fails (this isn't an app, there's nothing to download): back
        // to the offer without a word, and not begun by itself again.
        u.fetch_unasked(&ctx);
        assert!(wait_for(|| matches!(u.status(), Status::Available(_))));
        if cfg!(target_os = "macos") {
            assert!(wait_for(|| u.to_fetch_unasked().is_none()));
        }
        assert!(!u.quiet());
        // Asked for, the same failure is said.
        u.fetch(&ctx);
        assert!(wait_for(|| matches!(u.status(), Status::Failed { release: Some(_), .. })));
        // One with no download ZigZag can install isn't begun unasked.
        let mut u = Updater::default();
        u.show(Status::Available(Release { asset: None, ..release }));
        assert!(u.to_fetch_unasked().is_none());
    }

    #[test]
    fn the_old_app_is_kept_a_fortnight_from_when_it_was_kept() {
        let keep = std::env::temp_dir().join(format!("zigzag-kept-at-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&keep);
        std::fs::create_dir_all(keep.join(KEPT_APP)).unwrap();
        let now = std::time::SystemTime::now();
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        // Kept a day ago: it stays, however old the app's own folder is
        // (moved, it has the date it was installed).
        std::fs::write(keep.join(KEPT_AT), since_1970(now - day).to_string()).unwrap();
        assert!(!kept_long_enough(&keep, now));
        assert!(!kept_long_enough(&keep, now + day * 12));
        assert!(kept_long_enough(&keep, now + day * 13));
        // No note of when: it stays.
        std::fs::remove_file(keep.join(KEPT_AT)).unwrap();
        assert!(!kept_long_enough(&keep, now + day * 365));
        let _ = std::fs::remove_dir_all(&keep);
    }

    #[test]
    fn an_app_for_a_newer_macos_is_not_for_this_one() {
        assert!(os_is_enough("11.0", "14.6.1"));
        assert!(os_is_enough("14.6", "14.6"));
        assert!(os_is_enough("14.6", "14.6.1"));
        // (However many parts each is written with.)
        assert!(os_is_enough("13.0.0", "13.0") && os_is_enough("13", "13.0.0"));
        assert!(!os_is_enough("13.0.1", "13.0"));
        assert!(!os_is_enough("15.0", "14.6.1"));
        assert!(!os_is_enough("14.6.2", "14.6.1"));
        // (Not as text: 10.15 is before 11.)
        assert!(os_is_enough("10.15", "11.0"));
        // Unreadable: left to the self-check.
        assert!(os_is_enough("", "14.0") && os_is_enough("14.0", "macOS"));
    }

    /// A pretend installed app with the one before it kept beside it, and
    /// an `open` that writes down what it's asked (and, asked to wait,
    /// does `on_wait` first: what the app did while it was open).
    #[cfg(unix)]
    fn kept_scene(name: &str, on_wait: &str) -> (PathBuf, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("zigzag-{name}-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join("ZigZag.app");
        let keep = dir.join(KEPT_DIR);
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("which"), "new").unwrap();
        std::fs::create_dir_all(keep.join(KEPT_APP)).unwrap();
        std::fs::write(keep.join(KEPT_APP).join("which"), "old").unwrap();
        std::fs::write(keep.join(PENDING), "9.9.9").unwrap();
        let opener = dir.join("open.sh");
        std::fs::write(
            &opener,
            format!(
                "#!/bin/sh\necho \"$@\" >> '{log}'\nif [ \"$1\" = -W ]; then {on_wait}; fi\n",
                log = dir.join("opened").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
        // (Another test starting a program at this moment can hold the
        // script open a little longer, and a script that's open for writing
        // can't be run.)
        std::thread::sleep(std::time::Duration::from_millis(300));
        (dir, app, opener)
    }

    fn wait_for(what: impl Fn() -> bool) -> bool {
        (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            what()
        })
    }

    #[cfg(unix)]
    #[test]
    fn an_update_that_quits_without_opening_has_the_old_app_put_back() {
        // (It "quits" at once, never having said it opened.)
        let (dir, app, opener) = kept_scene("put-back", "true");
        let keep = dir.join(KEPT_DIR);
        let mut running = Command::new("sleep").arg("30").spawn().unwrap();
        let leftovers = dir.join("stage");
        std::fs::create_dir_all(&leftovers).unwrap();
        let trace = dir.join("trace");
        let traced = || std::fs::read_to_string(&trace).unwrap_or_default();
        relaunch_traced(running.id(), &app, &leftovers, opener.to_str().unwrap(), Some(&trace))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!dir.join("opened").exists(), "it waits");
        running.kill().unwrap();
        running.wait().unwrap();
        assert!(wait_for(|| keep.join(PUT_BACK).exists()), "the old one goes back: {}", traced());
        assert!(
            wait_for(|| {
                std::fs::read_to_string(dir.join("opened")).is_ok_and(|o| o.lines().count() == 2)
            }),
            "{}",
            traced()
        );
        assert_eq!(std::fs::read_to_string(app.join("which")).unwrap(), "old");
        assert!(!keep.join(PENDING).exists() && !keep.join(KEPT_APP).exists());
        assert!(!keep.join("ZigZag.failed").exists() && !leftovers.exists());
        // The new one was opened and waited for, then the old one opened.
        let opened = std::fs::read_to_string(dir.join("opened")).unwrap();
        let opened: Vec<&str> = opened.lines().collect();
        assert_eq!(opened[0], format!("-W {}", app.display()));
        assert_eq!(opened[1], app.display().to_string());

        // The old app, opening, says so once, and from then on doesn't
        // offer that version unasked.
        let mut u = Updater::default();
        u.settle_at(&app);
        assert_eq!(u.status(), Status::PutBack([9, 9, 9]));
        assert!(u.open);
        // (Looking for updates unasked doesn't take the notice away.)
        u.check(&eframe::egui::Context::default(), false);
        assert_eq!(u.status(), Status::PutBack([9, 9, 9]));
        assert_eq!(u.skip, Some([9, 9, 9]));
        assert!(keep.join(SKIP).exists() && !keep.join(PUT_BACK).exists());
        let mut again = Updater::default();
        again.settle_at(&app);
        assert_eq!(again.status(), Status::Idle);
        assert_eq!(again.skip, Some([9, 9, 9]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_update_that_opened_is_left_alone_when_its_quit() {
        // (While it was open it drew its window: the note is cleared, as
        // `settle` does.)
        let (dir, app, opener) = kept_scene("opened", "rm \"$(dirname \"$2\")/.ZigZag-previous/pending\"");
        let keep = dir.join(KEPT_DIR);
        let mut running = Command::new("true").spawn().unwrap();
        running.wait().unwrap();
        let trace = dir.join("trace");
        relaunch_traced(running.id(), &app, &dir.join("stage"), opener.to_str().unwrap(), Some(&trace))
            .unwrap();
        assert!(
            wait_for(|| dir.join("opened").exists() && !keep.join(PENDING).exists()),
            "{}",
            std::fs::read_to_string(&trace).unwrap_or_default()
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(std::fs::read_to_string(app.join("which")).unwrap(), "new");
        assert!(keep.join(KEPT_APP).exists() && !keep.join(PUT_BACK).exists());

        // Opening, it clears the note itself, and the old one stays to go
        // back to until it's a fortnight old.
        std::fs::write(keep.join(PENDING), "9.9.9").unwrap();
        let mut u = Updater::default();
        u.settle_at(&app);
        assert!(!keep.join(PENDING).exists());
        assert_eq!((u.status(), u.skip, u.open), (Status::Idle, None, false));
        assert!(keep.join(KEPT_APP).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_that_cant_be_installed_here_says_to_download_it() {
        // No download in the release for this computer.
        let mut r = release_from_json(&github("v9.9.9"), "linux").unwrap();
        let no = |r: &Release, app: &Path, unsigned: bool| {
            install_mac(r, app, unsigned, &|_| {}, &|| false).unwrap_err()
        };
        let why = no(&r, Path::new("/Applications/ZigZag.app"), false);
        assert!(why.contains("Download it from GitHub"), "{why}");
        // Running from the disk image, or from where Gatekeeper put it.
        r = release_from_json(&github("v9.9.9"), "macos").unwrap();
        for at in [
            "/Volumes/ZigZag 0.1.3/ZigZag.app",
            "/private/var/folders/x/AppTranslocation/ABC/d/ZigZag.app",
        ] {
            let why = no(&r, Path::new(at), false);
            assert!(why.contains("Move it to Applications"), "{why}");
        }
        // A copy that isn't signed by its developer (as built from
        // source: this test's own folder stands in for one).
        let dir = std::env::temp_dir().join(format!("zigzag-update-test-{}", std::process::id()));
        let app = dir.join("ZigZag.app");
        std::fs::create_dir_all(&app).unwrap();
        let why = no(&r, &app, false);
        assert!(why.contains("wasn't signed by its developer"), "{why}");
        assert!(app.exists(), "and it's left alone");
        assert!(
            std::fs::read_dir(&dir).unwrap().count() == 1,
            "with nothing left beside it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn linux_release_selects_tarball_and_sums() {
        let v = json!({
            "tag_name": "v0.1.27",
            "draft": false,
            "prerelease": false,
            "body": "Notes",
            "html_url": "https://github.com/simpsoka/zigzag/releases/tag/v0.1.27",
            "assets": [
                {
                    "name": "ZigZag-0.1.27-x86_64-linux.tar.gz",
                    "browser_download_url": "https://github.com/simpsoka/zigzag/releases/download/v0.1.27/ZigZag-0.1.27-x86_64-linux.tar.gz",
                    "size": 12345
                },
                {
                    "name": "SHA256SUMS-linux.txt",
                    "browser_download_url": "https://github.com/simpsoka/zigzag/releases/download/v0.1.27/SHA256SUMS-linux.txt",
                    "size": 100
                }
            ]
        });
        let r = release_from_json(&v, "linux").unwrap();
        assert_eq!(r.version, [0, 1, 27]);
        assert_eq!(
            r.asset.as_ref().map(|a| a.name.as_str()),
            Some("ZigZag-0.1.27-x86_64-linux.tar.gz")
        );
        assert_eq!(
            r.sums.as_deref(),
            Some("https://github.com/simpsoka/zigzag/releases/download/v0.1.27/SHA256SUMS-linux.txt")
        );
    }

    #[test]
    fn linux_update_refuses_a_new_file_that_collides_with_a_personal_one() {
        let dir = std::env::temp_dir().join(format!("zigzag-linux-collision-{}", std::process::id()));
        let stage = dir.join(".ZigZag-update-1-1");
        for root in [&dir, &stage.join("ZigZag")] {
            std::fs::create_dir_all(root.join("fonts")).unwrap();
            std::fs::write(root.join("zigzag-studio"), "binary").unwrap();
            std::fs::write(root.join("fonts/regular.ttf"), "font").unwrap();
        }
        std::fs::write(dir.join(PACKAGE_FILES), ".ZigZag-files\nfonts/regular.ttf\nzigzag-studio\n").unwrap();
        std::fs::write(dir.join("fonts/bold.ttf"), "personal").unwrap();
        std::fs::write(stage.join("ZigZag/fonts/bold.ttf"), "incoming").unwrap();
        std::fs::write(stage.join(READY), "9.9.9").unwrap();
        assert!(swap_linux(&stage, &dir).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("fonts/bold.ttf")).unwrap(), "personal");
        assert_eq!(std::fs::read_to_string(dir.join("fonts/regular.ttf")).unwrap(), "font");
        assert!(dir.join("zigzag-studio").is_file());
        assert!(!stage.join("ZigZag-old").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn linux_swap_and_go_back_move_only_zigzags_own_files() {
        let root = std::env::temp_dir().join(format!("zigzag-linux-swap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let install = root.join("zigzag");
        let stage = install.join(".ZigZag-update-1-1");
        std::fs::create_dir_all(install.join("fonts")).unwrap();
        std::fs::write(install.join("zigzag-studio"), "old-bin").unwrap();
        std::fs::write(install.join("fonts/a.ttf"), "old-font").unwrap();
        std::fs::write(install.join("fonts/personal.ttf"), "mine").unwrap();
        std::fs::create_dir_all(install.join("share/icons")).unwrap();
        std::fs::write(install.join("share/icons/my-icon"), "mine").unwrap();
        std::fs::write(install.join("share/icons/app"), "old").unwrap();
        std::fs::write(install.join(PACKAGE_FILES), ".ZigZag-files\nzigzag-studio\nfonts/a.ttf\nshare/icons/app\n").unwrap();
        // Not ZigZag's: a design saved in the install folder, and a folder of them.
        std::fs::write(install.join("my-design.svg"), "mine").unwrap();
        std::fs::create_dir_all(install.join("designs")).unwrap();
        std::fs::write(install.join("designs/bee.svg"), "bee").unwrap();

        std::fs::create_dir_all(stage.join("ZigZag/fonts")).unwrap();
        std::fs::write(stage.join("ZigZag/zigzag-studio"), "new-bin").unwrap();
        std::fs::write(stage.join("ZigZag/fonts/a.ttf"), "new-font").unwrap();
        std::fs::create_dir_all(stage.join("ZigZag/share/icons")).unwrap();
        std::fs::write(stage.join("ZigZag/share/icons/app"), "new").unwrap();
        std::fs::write(stage.join(READY), "9.9.9").unwrap();

        swap_linux(&stage, &install).unwrap();
        assert_eq!(std::fs::read_to_string(install.join("zigzag-studio")).unwrap(), "new-bin");
        assert_eq!(std::fs::read_to_string(install.join("fonts/a.ttf")).unwrap(), "new-font");
        assert_eq!(std::fs::read_to_string(install.join("fonts/personal.ttf")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(install.join("share/icons/my-icon")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(install.join("share/icons/app")).unwrap(), "new");
        std::fs::write(install.join("fonts/another.ttf"), "added").unwrap();
        assert!(previous(&linux_exe(&install)).is_some());
        assert!(install.join(KEPT_DIR).join(PENDING).exists());
        // What isn't ZigZag's stays where it is, and isn't kept as the old version.
        assert_eq!(std::fs::read_to_string(install.join("my-design.svg")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(install.join("designs/bee.svg")).unwrap(), "bee");
        let kept = install.join(KEPT_DIR).join(KEPT_APP);
        assert!(kept.join("zigzag-studio").exists() && kept.join("fonts").exists());
        assert!(!kept.join("my-design.svg").exists() && !kept.join("designs").exists());
        assert!(!stage.join("ZigZag-old").exists());

        // Saved since the update.
        std::fs::write(install.join("saved-since.svg"), "later").unwrap();
        let left = go_back_linux(&install).unwrap();
        assert_eq!(std::fs::read_to_string(install.join("fonts/another.ttf")).unwrap(), "added");
        assert_eq!(std::fs::read_to_string(install.join("fonts/personal.ttf")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(install.join("share/icons/my-icon")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(install.join("share/icons/app")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(install.join("zigzag-studio")).unwrap(), "old-bin");
        assert_eq!(std::fs::read_to_string(install.join("fonts/a.ttf")).unwrap(), "old-font");
        assert!(left.join("zigzag-studio").exists());
        assert!(!left.join("my-design.svg").exists() && !left.join("saved-since.svg").exists());
        for kept_in_place in ["my-design.svg", "saved-since.svg", "designs/bee.svg"] {
            assert!(install.join(kept_in_place).exists(), "{kept_in_place}");
        }
        assert!(install.join(KEPT_DIR).join(SKIP).exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A swap that can't move ZigZag's files aside leaves no `ZigZag-old`
    /// behind: the update stays ready to try again, and is cleared when it's
    /// overtaken.
    #[cfg(unix)]
    #[test]
    fn a_failed_swap_on_linux_leaves_the_update_ready_to_try_again() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("zigzag-linux-failed-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let install = root.join("zigzag");
        let stage = install.join(".ZigZag-update-1-1");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("zigzag-studio"), "old-bin").unwrap();
        std::fs::create_dir_all(stage.join("ZigZag")).unwrap();
        std::fs::write(stage.join("ZigZag/zigzag-studio"), "new-bin").unwrap();
        std::fs::write(stage.join(READY), "9.9.9").unwrap();

        // (Nothing can be moved out of a folder that can't be written to.)
        std::fs::set_permissions(&install, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = swap_linux(&stage, &install);
        std::fs::set_permissions(&install, std::fs::Permissions::from_mode(0o755)).unwrap();
        if result.is_ok() {
            // (Allowed to anyway, as root: nothing to see.)
            let _ = std::fs::remove_dir_all(&root);
            return;
        }
        assert_eq!(std::fs::read_to_string(install.join("zigzag-studio")).unwrap(), "old-bin");
        assert!(!stage.join("ZigZag-old").exists(), "an empty ZigZag-old held the update back");
        assert_eq!(ready_stages(&linux_exe(&install)).len(), 1, "still ready");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn an_update_that_quits_without_opening_on_linux_restores_the_old_copy() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!(
            "zigzag-linux-put-back-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let install = root.join("zigzag");
        let keep = install.join(KEPT_DIR);
        std::fs::create_dir_all(install.join("fonts")).unwrap();
        std::fs::create_dir_all(keep.join(KEPT_APP).join("fonts")).unwrap();
        // Broken new binary: exits right away without clearing `pending`.
        let new_bin = install.join("zigzag-studio");
        std::fs::write(&new_bin, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&new_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(install.join("fonts/a.ttf"), "new-font").unwrap();
        // Kept previous copy: writes a marker file when reopened.
        let old_bin = keep.join(KEPT_APP).join("zigzag-studio");
        std::fs::write(
            &old_bin,
            format!("#!/bin/sh\necho reopened > '{}'\n", root.join("reopened").display()),
        )
        .unwrap();
        std::fs::set_permissions(&old_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(keep.join(KEPT_APP).join("fonts/a.ttf"), "old-font").unwrap();
        std::fs::write(keep.join(PENDING), "9.9.9").unwrap();
        std::fs::write(keep.join(SHIPPED), "zigzag-studio\nfonts/a.ttf\n").unwrap();
        std::fs::write(install.join("fonts/user.ttf"), "mine").unwrap();
        // Not ZigZag's: it stays through the rollback.
        std::fs::write(install.join("my-design.svg"), "mine").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));

        let mut running = Command::new("sleep").arg("30").spawn().unwrap();
        let leftovers = install.join(".ZigZag-update-1-1");
        std::fs::create_dir_all(&leftovers).unwrap();
        let trace = root.join("trace");
        relaunch_linux_traced(running.id(), &install, &leftovers, Some(&trace)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!root.join("reopened").exists(), "waits for old pid");
        running.kill().unwrap();
        running.wait().unwrap();

        assert!(
            wait_for(|| keep.join(PUT_BACK).exists() && root.join("reopened").exists()),
            "linux rollback trace: {}",
            std::fs::read_to_string(&trace).unwrap_or_default()
        );
        assert_eq!(std::fs::read_to_string(install.join("fonts/a.ttf")).unwrap(), "old-font");
        assert_eq!(std::fs::read_to_string(install.join("my-design.svg")).unwrap(), "mine");
        assert!(!keep.join(PENDING).exists() && !keep.join(KEPT_APP).exists());
        assert_eq!(std::fs::read_to_string(install.join("fonts/user.ttf")).unwrap(), "mine");
        assert!(!leftovers.exists());

        let mut u = Updater::default();
        u.settle_at(&linux_exe(&install));
        assert_eq!(u.status(), Status::PutBack([9, 9, 9]));
        assert!(u.open);
        assert_eq!(u.skip, Some([9, 9, 9]));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The new copy handing over to a ZigZag that's open already exits at
    /// once: told it's the one just installed (`ZIGZAG_WATCH_STARTUP`), it says
    /// it opened, and the good update isn't put back.
    #[cfg(unix)]
    #[test]
    fn an_update_that_hands_over_to_an_open_zigzag_isnt_rolled_back() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!(
            "zigzag-linux-handover-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let install = root.join("zigzag");
        let keep = install.join(KEPT_DIR);
        std::fs::create_dir_all(keep.join(KEPT_APP)).unwrap();
        std::fs::write(keep.join(KEPT_APP).join("zigzag-studio"), "old").unwrap();
        let new_bin = install.join("zigzag-studio");
        std::fs::write(
            &new_bin,
            format!(
                "#!/bin/sh\n[ \"$ZIGZAG_WATCH_STARTUP\" = 9.9.9 ] && rm -f '{}'\nexit 0\n",
                keep.join(PENDING).display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&new_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(keep.join(PENDING), "9.9.9").unwrap();
        std::fs::write(keep.join(SHIPPED), "zigzag-studio\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));

        let mut running = Command::new("true").spawn().unwrap();
        running.wait().unwrap();
        let leftovers = install.join(".ZigZag-update-1-1");
        std::fs::create_dir_all(&leftovers).unwrap();
        relaunch_linux_traced(running.id(), &install, &leftovers, None).unwrap();
        assert!(wait_for(|| !leftovers.exists()));
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert_eq!(
            std::fs::read_to_string(&new_bin).unwrap().lines().next(),
            Some("#!/bin/sh"),
            "the new copy is still in place"
        );
        assert!(!keep.join(PUT_BACK).exists());
        assert!(keep.join(KEPT_APP).exists(), "the old one is kept to go back to");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_update_dialogs_buttons_keep_apart() {
        use crate::app::Studio;
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        use zigzag::i18n;

        static FONTS: std::sync::OnceLock<
            std::sync::Arc<egui_system_font_provider::SystemFontProvider>,
        > = std::sync::OnceLock::new();
        let release = Release {
            version: [99, 0, 0],
            notes: "- New feature.".into(),
            page: DOWNLOAD_PAGE.into(),
            asset: Some(Asset {
                name: "ZigZag.tar.gz".into(),
                url: String::new(),
                size: 1000,
            }),
            sums: Some(String::new()),
        };
        let mut tight = Vec::new();
        for code in std::iter::once(None).chain(i18n::LANGUAGES.iter().map(|l| Some(l.code))) {
            i18n::set_thread_language(None);
            let mut s = Studio::with_file(None, None);
            s.updater.show(Status::Ready {
                release: release.clone(),
                stage: PathBuf::from("/nowhere"),
            });
            s.updater.open = true;
            let mut h = Harness::builder()
                .with_size(eframe::egui::Vec2::new(1400.0, 900.0))
                .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
            i18n::set_thread_language(code);
            crate::theme::install_look(&h.ctx);
            h.ctx.add_font_provider(
                FONTS
                    .get_or_init(|| {
                        std::sync::Arc::new(egui_system_font_provider::SystemFontProvider::new())
                    })
                    .clone(),
            );
            h.ctx
                .set_missing_glyph_policy(eframe::egui::epaint::text::MissingGlyphPolicy::Tofu);
            h.run_steps(4);
            let labels = [
                "Skip This Version",
                "Manual Download",
                "Later",
                "Relaunch to Update",
            ];
            let at = labels.map(|n| {
                h.query_all_by_label(tr(n))
                    .last()
                    .unwrap_or_else(|| panic!("missing {:?} in {code:?}", tr(n)))
                    .rect()
            });
            for i in [0, 1, 2] {
                let gap = at[i + 1].left() - at[i].right();
                if gap < 7.5 {
                    tight.push(format!(
                        "{code:?}: {gap:.1} from {:?} to {:?}",
                        tr(labels[i]),
                        tr(labels[i + 1])
                    ));
                }
            }
        }
        i18n::set_thread_language(None);
        assert!(tight.is_empty(), "{tight:#?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn prepare_linux_verifies_checksum_and_self_check_version() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!(
            "zigzag-prepare-linux-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let install = root.join("install");
        std::fs::create_dir_all(&install).unwrap();

        let make_tar = |reported_ver: &str, archive_ver: &str| -> (Vec<u8>, String) {
            let pkg_root = root.join(format!("pkg-{reported_ver}-{archive_ver}"));
            let pkg = pkg_root.join(format!("ZigZag-{archive_ver}-x86_64-linux"));
            std::fs::create_dir_all(&pkg).unwrap();
            let bin = pkg.join("zigzag-studio");
            std::fs::write(
                &bin,
                format!("#!/bin/sh\nif [ \"$1\" = --self-check ]; then echo 'zigzag-self-check ok {reported_ver}'; exit 0; fi\nexit 1\n"),
            )
            .unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            let tar_file = root.join(format!("ZigZag-{archive_ver}-x86_64-linux.tar.gz"));
            assert!(
                Command::new("tar")
                    .args(["-czf"])
                    .arg(&tar_file)
                    .arg("-C")
                    .arg(&pkg_root)
                    .arg(format!("ZigZag-{archive_ver}-x86_64-linux"))
                    .status()
                    .unwrap()
                    .success()
            );
            let sum = run(Command::new("sha256sum").arg(&tar_file))
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .to_string();
            (std::fs::read(&tar_file).unwrap(), sum)
        };

        // 1. Mismatched binary version (0.1.27 inside a 9.9.9 tarball) is rejected.
        let (bad_bytes, bad_sum) = make_tar("0.1.27", "9.9.9");
        // 2. Matching binary version (9.9.9 inside a 9.9.9 tarball) succeeds.
        let (ok_bytes, ok_sum) = make_tar("9.9.9", "9.9.9");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req = [0u8; 1024];
                let n = stream.read(&mut req).unwrap_or(0);
                let line = String::from_utf8_lossy(&req[..n]);
                let path = line.split_whitespace().nth(1).unwrap_or("");
                let body: Vec<u8> = match path {
                    "/bad.tar.gz" => bad_bytes.clone(),
                    "/bad.sums" => format!("{bad_sum}  ZigZag-9.9.9-x86_64-linux.tar.gz\n").into_bytes(),
                    "/ok.tar.gz" => ok_bytes.clone(),
                    "/ok.sums" => format!("{ok_sum}  ZigZag-9.9.9-x86_64-linux.tar.gz\n").into_bytes(),
                    _ => Vec::new(),
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
        });

        let bad_rel = Release {
            version: [9, 9, 9],
            notes: String::new(),
            page: DOWNLOAD_PAGE.into(),
            asset: Some(Asset {
                name: "ZigZag-9.9.9-x86_64-linux.tar.gz".into(),
                url: format!("http://127.0.0.1:{port}/bad.tar.gz"),
                size: 100,
            }),
            sums: Some(format!("http://127.0.0.1:{port}/bad.sums")),
        };
        let err = prepare_linux(&bad_rel, &install, &|_| {}, &|| false).unwrap_err();
        assert!(err.contains("9.9.9"), "expected version mismatch error, got: {err}");

        let ok_rel = Release {
            asset: Some(Asset {
                name: "ZigZag-9.9.9-x86_64-linux.tar.gz".into(),
                url: format!("http://127.0.0.1:{port}/ok.tar.gz"),
                size: 100,
            }),
            sums: Some(format!("http://127.0.0.1:{port}/ok.sums")),
            ..bad_rel
        };
        let stage = prepare_linux(&ok_rel, &install, &|_| {}, &|| false).unwrap();
        assert_eq!(std::fs::read_to_string(stage.join(READY)).unwrap(), "9.9.9");
        assert!(stage.join("ZigZag/zigzag-studio").is_file());

        let _ = server.join();
        let _ = std::fs::remove_dir_all(&root);
    }
}
