//! Background notifications when an agent finishes a turn.
//!
//! Only fires when ZigZag's window is not focused (or is minimized), and
//! never plays a sound. On macOS, bundled `.app` builds use
//! `UNUserNotificationCenter` (alert-only authorization, so banner style and
//! Focus follow macOS System Settings); unbundled `cargo run` builds fall back
//! to `osascript` because `UNUserNotificationCenter` aborts without a bundle
//! identifier.

use crate::agent::{Asked, Entry};
use eframe::egui;
use zigzag::{i18n::tr, tr};

/// How ZigZag lets you know when the Agent panel finishes while ZigZag is in
/// the background (Settings › Agent › Agent Panel, and the Agent panel's menu).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentNotify {
    #[default]
    Off,
    Icon,
    Banner,
}

impl AgentNotify {
    pub const ALL: [AgentNotify; 3] = [AgentNotify::Off, AgentNotify::Icon, AgentNotify::Banner];

    pub fn id(self) -> &'static str {
        match self {
            AgentNotify::Off => "off",
            AgentNotify::Icon => "icon",
            AgentNotify::Banner => "banner",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentNotify::Off => tr("Off"),
            AgentNotify::Icon => tr("App Icon"),
            AgentNotify::Banner => tr("Banner"),
        }
    }
}

/// How an agent turn ended: from the transcript lines it produced, or
/// (`OutOfTime`) from its own flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Choices,
    Error,
    OutOfTime,
}

/// Content for a system notification banner. Never includes user prompt text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// What to deliver to the OS for a finished turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    IconOnly,
    Banner(Notice),
}

/// Classify the most recent turn in `log`.
pub fn outcome_from_log(log: &[Entry]) -> Outcome {
    // (A turn sent as notes or images alone has no `You` line.)
    let sent = |e: &Entry| matches!(e, Entry::You(_) | Entry::Notes(_) | Entry::Images(_));
    let turn = match log.iter().rposition(sent) {
        Some(i) => &log[i + 1..],
        None => log,
    };
    let last_meaningful = turn.iter().rev().find(|e| !matches!(e, Entry::Info(_)));
    if matches!(last_meaningful, Some(Entry::Error(_))) {
        return Outcome::Error;
    }
    if turn.iter().any(|e| {
        matches!(
            e,
            Entry::Choices { applied: None, .. }
                | Entry::TeachOrDo {
                    asked: Asked::Open,
                    ..
                }
        )
    }) {
        return Outcome::Choices;
    }
    Outcome::Done
}

/// Decide whether and how to notify the user about a finished agent turn.
pub fn agent_notice(
    mode: AgentNotify,
    focused: bool,
    stopped: bool,
    still_running: bool,
    agent_name: &str,
    doc_name: &str,
    outcome: Outcome,
) -> Option<Delivery> {
    if mode == AgentNotify::Off || focused || stopped || still_running {
        return None;
    }
    match mode {
        AgentNotify::Off => None,
        AgentNotify::Icon => Some(Delivery::IconOnly),
        AgentNotify::Banner => {
            let doc = doc_name.trim();
            let named = !doc.is_empty() && !doc.eq_ignore_ascii_case("untitled");
            let (title, body) = match outcome {
                Outcome::Done => (
                    tr!("{agent} finished", agent = agent_name),
                    if named {
                        tr!("Ready in {doc}", doc = doc)
                    } else {
                        tr("Ready in ZigZag").into()
                    },
                ),
                Outcome::Choices => (
                    tr!("{agent} has a question", agent = agent_name),
                    if named {
                        tr!("Waiting for your choice in {doc}", doc = doc)
                    } else {
                        tr("Waiting for your choice in ZigZag").into()
                    },
                ),
                Outcome::Error => (
                    tr!("{agent} stopped with an error", agent = agent_name),
                    if named {
                        tr!("Check the Agent panel in {doc}", doc = doc)
                    } else {
                        tr("Check the Agent panel in ZigZag").into()
                    },
                ),
                Outcome::OutOfTime => (
                    tr!("{agent} ran out of time", agent = agent_name),
                    if named {
                        tr!("Check the Agent panel in {doc}", doc = doc)
                    } else {
                        tr("Check the Agent panel in ZigZag").into()
                    },
                ),
            };
            Some(Delivery::Banner(Notice { title, body }))
        }
    }
}

/// Ask the OS for alert-only banner permission when the user opts into
/// `Banner` (so any system permission prompt appears while ZigZag is in front).
pub fn prepare_banners() {
    #[cfg(all(target_os = "macos", not(test)))]
    if crate::platform::PROGRAMS {
        macos::request_authorization();
    }
}

/// Deliver a background notification to the OS.
pub fn send(ctx: &egui::Context, delivery: Delivery) {
    #[cfg(test)]
    {
        let _ = (ctx, delivery);
        return;
    }
    #[cfg(not(test))]
    match delivery {
        Delivery::IconOnly => request_app_icon(ctx),
        Delivery::Banner(notice) => {
            if crate::platform::PROGRAMS {
                send_banner(ctx, notice);
            }
        }
    }
}

#[cfg(not(test))]
fn request_app_icon(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
        egui::UserAttentionType::Informational,
    ));
    ctx.request_repaint();
}

#[cfg(all(target_os = "macos", not(test)))]
fn send_banner(ctx: &egui::Context, notice: Notice) {
    macos::send_banner(ctx, notice);
}

#[cfg(all(target_os = "windows", not(test)))]
fn send_banner(ctx: &egui::Context, notice: Notice) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Matches `AppUserModelID: "ZigZag"` on the Start menu shortcut in
    // `packaging/windows/installer.iss`. Unzipped, there's no shortcut, and
    // Windows drops a toast from an app it doesn't know without saying so:
    // ZigZag's name and icon are registered under the same id first.
    let script = concat!(
        "$ErrorActionPreference = 'Stop'; ",
        "$k = 'HKCU:\\Software\\Classes\\AppUserModelId\\ZigZag'; ",
        "if (-not (Test-Path $k)) { New-Item $k -Force | Out-Null }; ",
        "Set-ItemProperty $k DisplayName 'ZigZag'; ",
        "if ($env:ZIGZAG_NOTIFY_ICON) { Set-ItemProperty $k IconUri $env:ZIGZAG_NOTIFY_ICON }; ",
        "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; ",
        "[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null; ",
        "$t = [System.Security.SecurityElement]::Escape($env:ZIGZAG_NOTIFY_TITLE); ",
        "$b = [System.Security.SecurityElement]::Escape($env:ZIGZAG_NOTIFY_BODY); ",
        "$xml = New-Object Windows.Data.Xml.Dom.XmlDocument; ",
        "$xml.LoadXml(\"<toast><visual><binding template='ToastGeneric'><text>$t</text><text>$b</text></binding></visual><audio silent='true'/></toast>\"); ",
        "$toast = New-Object Windows.UI.Notifications.ToastNotification $xml; ",
        "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('ZigZag').Show($toast)"
    );
    let bg_ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("zigzag-notify".into())
        .spawn(move || {
            let icon = banner_icon().unwrap_or_default();
            let ok = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    script,
                ])
                .env("ZIGZAG_NOTIFY_TITLE", &notice.title)
                .env("ZIGZAG_NOTIFY_BODY", &notice.body)
                .env("ZIGZAG_NOTIFY_ICON", icon)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                request_app_icon(&bg_ctx);
            }
        });
    if spawned.is_err() {
        request_app_icon(ctx);
    }
}

/// ZigZag's icon as a file, which is how Windows wants it for a banner: kept
/// beside the settings.
#[cfg(all(target_os = "windows", not(test)))]
fn banner_icon() -> Option<std::path::PathBuf> {
    let file = crate::dock::config_file("notify-icon.png")?;
    let png = include_bytes!("AppIcon-128.png");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() == png.len() as u64) {
        return Some(file);
    }
    std::fs::create_dir_all(file.parent()?).ok()?;
    std::fs::write(&file, png).ok()?;
    Some(file)
}

#[cfg(all(unix, not(target_os = "macos"), not(test)))]
fn send_banner(ctx: &egui::Context, notice: Notice) {
    use std::process::{Command, Stdio};
    let bg_ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("zigzag-notify".into())
        .spawn(move || {
            // (The icon is the one `link::register_scheme` keeps in the icon theme.)
            let notify = |silent: &[&str]| {
                Command::new("notify-send")
                    .args(["--app-name=ZigZag", "--icon=zigzag-studio"])
                    .args(silent)
                    .args(["--", &notice.title, &notice.body])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            };
            // Before libnotify 0.8 (Ubuntu 22.04) notify-send refuses
            // boolean hints, and shows nothing: then without it.
            let ok = notify(&["--hint=boolean:suppress-sound:true"]) || notify(&[]);
            if !ok {
                request_app_icon(&bg_ctx);
            }
        });
    if spawned.is_err() {
        request_app_icon(ctx);
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod macos {
    use super::{Notice, request_app_icon};
    use block2::RcBlock;
    use eframe::egui;
    use objc2::{
        class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{AnyClass, AnyObject, Bool},
    };
    use objc2_foundation::NSString;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};

    #[link(name = "UserNotifications", kind = "framework")]
    unsafe extern "C" {}

    // UNAuthorizationOptionAlert (banner/alert only — no sound or badge).
    const UN_AUTHORIZATION_OPTION_ALERT: usize = 1 << 2;
    // UNNotificationSettingEnabled (alerts/banners actually enabled in System Settings).
    const UN_NOTIFICATION_SETTING_ENABLED: isize = 2;

    static SEQ: AtomicU64 = AtomicU64::new(1);

    /// `UNUserNotificationCenter.currentNotificationCenter` throws an
    /// Objective-C exception and aborts when called from an unbundled binary
    /// (such as `cargo run`), so gate it on having a bundle identifier.
    fn has_app_bundle() -> bool {
        autoreleasepool(|_| unsafe {
            let bundle: Option<Retained<AnyObject>> = msg_send![class!(NSBundle), mainBundle];
            let Some(bundle) = bundle else {
                return false;
            };
            let id: Option<Retained<NSString>> = msg_send![&*bundle, bundleIdentifier];
            id.is_some_and(|s| {
                let len: usize = msg_send![&*s, length];
                len > 0
            })
        })
    }

    pub(super) fn request_authorization() {
        if !has_app_bundle() {
            return;
        }
        autoreleasepool(|_| unsafe {
            let Some(center_cls) = AnyClass::get(c"UNUserNotificationCenter") else {
                return;
            };
            let center: Option<Retained<AnyObject>> =
                msg_send![center_cls, currentNotificationCenter];
            let Some(center) = center else {
                return;
            };
            let block = RcBlock::new(|_granted: Bool, _error: *mut AnyObject| {});
            let _: () = msg_send![
                &*center,
                requestAuthorizationWithOptions: UN_AUTHORIZATION_OPTION_ALERT,
                completionHandler: &*block
            ];
        });
    }

    pub(super) fn send_banner(ctx: &egui::Context, notice: Notice) {
        if has_app_bundle() {
            send_user_notification(ctx, notice);
        } else {
            send_osascript(ctx, notice);
        }
    }

    fn send_user_notification(ctx: &egui::Context, notice: Notice) {
        autoreleasepool(|_| unsafe {
            let Some(center_cls) = AnyClass::get(c"UNUserNotificationCenter") else {
                request_app_icon(ctx);
                return;
            };
            let center: Option<Retained<AnyObject>> =
                msg_send![center_cls, currentNotificationCenter];
            let Some(center) = center else {
                request_app_icon(ctx);
                return;
            };
            let bg_ctx = ctx.clone();
            let block = RcBlock::new(move |granted: Bool, _error: *mut AnyObject| {
                if !granted.as_bool() {
                    request_app_icon(&bg_ctx);
                    return;
                }
                check_alert_setting_and_post(&bg_ctx, notice.clone());
            });
            let _: () = msg_send![
                &*center,
                requestAuthorizationWithOptions: UN_AUTHORIZATION_OPTION_ALERT,
                completionHandler: &*block
            ];
        });
    }

    fn check_alert_setting_and_post(ctx: &egui::Context, notice: Notice) {
        autoreleasepool(|_| unsafe {
            let Some(center_cls) = AnyClass::get(c"UNUserNotificationCenter") else {
                request_app_icon(ctx);
                return;
            };
            let center: Option<Retained<AnyObject>> =
                msg_send![center_cls, currentNotificationCenter];
            let Some(center) = center else {
                request_app_icon(ctx);
                return;
            };
            let bg_ctx = ctx.clone();
            let settings_block = RcBlock::new(move |settings: *mut AnyObject| {
                if settings.is_null() {
                    request_app_icon(&bg_ctx);
                    return;
                }
                let alert_setting: isize = msg_send![settings, alertSetting];
                if alert_setting != UN_NOTIFICATION_SETTING_ENABLED {
                    request_app_icon(&bg_ctx);
                    return;
                }
                post_notification(&bg_ctx, &notice);
            });
            let _: () = msg_send![
                &*center,
                getNotificationSettingsWithCompletionHandler: &*settings_block
            ];
        });
    }

    fn post_notification(ctx: &egui::Context, notice: &Notice) {
        autoreleasepool(|_| unsafe {
            let (Some(center_cls), Some(content_cls), Some(request_cls)) = (
                AnyClass::get(c"UNUserNotificationCenter"),
                AnyClass::get(c"UNMutableNotificationContent"),
                AnyClass::get(c"UNNotificationRequest"),
            ) else {
                request_app_icon(ctx);
                return;
            };
            let center: Option<Retained<AnyObject>> =
                msg_send![center_cls, currentNotificationCenter];
            let Some(center) = center else {
                request_app_icon(ctx);
                return;
            };
            let content: Retained<AnyObject> = msg_send![content_cls, new];
            let ns_title = NSString::from_str(&notice.title);
            let ns_body = NSString::from_str(&notice.body);
            let _: () = msg_send![&*content, setTitle: &*ns_title];
            let _: () = msg_send![&*content, setBody: &*ns_body];
            // Leave `sound` unset (nil) so banners stay silent.
            let id = format!(
                "zigzag-agent-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            );
            let ns_id = NSString::from_str(&id);
            let null_trigger: *const AnyObject = std::ptr::null();
            let request: Option<Retained<AnyObject>> = msg_send![
                request_cls,
                requestWithIdentifier: &*ns_id,
                content: &*content,
                trigger: null_trigger
            ];
            let Some(request) = request else {
                request_app_icon(ctx);
                return;
            };
            let err_ctx = ctx.clone();
            let add_block = RcBlock::new(move |error: *mut AnyObject| {
                if !error.is_null() {
                    request_app_icon(&err_ctx);
                }
            });
            let _: () = msg_send![
                &*center,
                addNotificationRequest: &*request,
                withCompletionHandler: &*add_block
            ];
        });
    }

    fn send_osascript(ctx: &egui::Context, notice: Notice) {
        let bg_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("zigzag-notify".into())
            .spawn(move || {
                // Pass text via argv so arbitrary document names never break
                // AppleScript quoting, and omit `sound name` to stay silent.
                let ok = Command::new("osascript")
                    .args([
                        "-e",
                        "on run argv",
                        "-e",
                        "display notification (item 1 of argv) with title (item 2 of argv)",
                        "-e",
                        "end run",
                        "--",
                        &notice.body,
                        &notice.title,
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !ok {
                    request_app_icon(&bg_ctx);
                }
            });
        if spawned.is_err() {
            request_app_icon(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_notify_round_trips_ids_and_defaults_to_off() {
        assert_eq!(AgentNotify::default(), AgentNotify::Off);
        for mode in AgentNotify::ALL {
            assert_eq!(AgentNotify::from_id(mode.id()), Some(mode));
        }
        assert_eq!(AgentNotify::from_id("loud"), None);
    }

    #[test]
    fn outcome_distinguishes_done_choices_teach_or_do_and_error() {
        assert_eq!(
            outcome_from_log(&[Entry::You("hi".into()), Entry::Done("ok".into())]),
            Outcome::Done
        );
        assert_eq!(
            outcome_from_log(&[
                Entry::You("hi".into()),
                Entry::Error("boom".into()),
                Entry::You("again".into()),
                Entry::Done("ok".into()),
            ]),
            Outcome::Done,
            "an error from an earlier turn does not taint the current turn"
        );
        assert_eq!(
            outcome_from_log(&[Entry::You("hi".into()), Entry::Error("boom".into())]),
            Outcome::Error
        );
        assert_eq!(
            outcome_from_log(&[
                Entry::You("hi".into()),
                Entry::Error("session not found".into()),
                Entry::Info("Claude Code can't pick up the earlier session.".into()),
            ]),
            Outcome::Error,
            "an informational follow-up line after an error still counts as an error"
        );
        for sent in [Entry::Notes(vec!["here".into()]), Entry::Images(vec!["a.png".into()])] {
            assert_eq!(
                outcome_from_log(&[
                    Entry::You("ideas?".into()),
                    Entry::TeachOrDo {
                        task: "a border".into(),
                        asked: Asked::Open,
                    },
                    sent,
                    Entry::Done("ok".into()),
                ]),
                Outcome::Done,
                "a question left open by an earlier turn isn't this one's"
            );
        }
        assert_eq!(
            outcome_from_log(&[
                Entry::You("hi".into()),
                Entry::Choices {
                    title: "Pick".into(),
                    question: "Which?".into(),
                    choices: vec![],
                    applied: None,
                },
                Entry::Done("ok".into()),
            ]),
            Outcome::Choices
        );
        assert_eq!(
            outcome_from_log(&[
                Entry::You("hi".into()),
                Entry::Choices {
                    title: "Pick".into(),
                    question: "Which?".into(),
                    choices: vec![],
                    applied: Some(vec!["A".into()]),
                },
                Entry::Done("ok".into()),
            ]),
            Outcome::Done,
            "already-applied choices are not waiting on the user"
        );
        assert_eq!(
            outcome_from_log(&[
                Entry::You("hi".into()),
                Entry::TeachOrDo {
                    task: "make a star".into(),
                    asked: Asked::Open,
                },
            ]),
            Outcome::Choices
        );
    }

    #[test]
    fn agent_notice_respects_mode_focus_stop_and_queued_turns() {
        assert_eq!(
            agent_notice(
                AgentNotify::Off,
                false,
                false,
                false,
                "Claude Code",
                "Star",
                Outcome::Done
            ),
            None
        );
        assert_eq!(
            agent_notice(
                AgentNotify::Banner,
                true,
                false,
                false,
                "Claude Code",
                "Star",
                Outcome::Done
            ),
            None,
            "never notify while the window is focused"
        );
        assert_eq!(
            agent_notice(
                AgentNotify::Banner,
                false,
                true,
                false,
                "Claude Code",
                "Star",
                Outcome::Error
            ),
            None,
            "never notify when the user clicked Stop"
        );
        assert_eq!(
            agent_notice(
                AgentNotify::Banner,
                false,
                false,
                true,
                "Claude Code",
                "Star",
                Outcome::Done
            ),
            None,
            "never notify when a queued follow-up already started"
        );
        assert_eq!(
            agent_notice(
                AgentNotify::Icon,
                false,
                false,
                false,
                "Claude Code",
                "Star",
                Outcome::Done
            ),
            Some(Delivery::IconOnly)
        );
    }

    #[test]
    fn banner_copy_covers_all_outcomes_and_untitled_fallback() {
        let done = agent_notice(
            AgentNotify::Banner,
            false,
            false,
            false,
            "Claude Code",
            "Star Patch",
            Outcome::Done,
        );
        assert_eq!(
            done,
            Some(Delivery::Banner(Notice {
                title: "Claude Code finished".into(),
                body: "Ready in Star Patch".into(),
            }))
        );

        let untitled = agent_notice(
            AgentNotify::Banner,
            false,
            false,
            false,
            "Codex",
            "",
            Outcome::Done,
        );
        assert_eq!(
            untitled,
            Some(Delivery::Banner(Notice {
                title: "Codex finished".into(),
                body: "Ready in ZigZag".into(),
            }))
        );

        let choices = agent_notice(
            AgentNotify::Banner,
            false,
            false,
            false,
            "Antigravity",
            "Logo",
            Outcome::Choices,
        );
        assert_eq!(
            choices,
            Some(Delivery::Banner(Notice {
                title: "Antigravity has a question".into(),
                body: "Waiting for your choice in Logo".into(),
            }))
        );

        let untitled_lower = agent_notice(
            AgentNotify::Banner,
            false,
            false,
            false,
            "Codex",
            "untitled",
            Outcome::Done,
        );
        assert_eq!(
            untitled_lower,
            Some(Delivery::Banner(Notice {
                title: "Codex finished".into(),
                body: "Ready in ZigZag".into(),
            }))
        );

        let err = agent_notice(
            AgentNotify::Banner,
            false,
            false,
            false,
            "Claude Code",
            "Untitled",
            Outcome::Error,
        );
        assert_eq!(
            err,
            Some(Delivery::Banner(Notice {
                title: "Claude Code stopped with an error".into(),
                body: "Check the Agent panel in ZigZag".into(),
            }))
        );

        let late = agent_notice(
            AgentNotify::Banner,
            false,
            false,
            false,
            "Claude Code",
            "Star Patch",
            Outcome::OutOfTime,
        );
        assert_eq!(
            late,
            Some(Delivery::Banner(Notice {
                title: "Claude Code ran out of time".into(),
                body: "Check the Agent panel in Star Patch".into(),
            }))
        );
    }
}
