//! The language the studio is in (Settings › General › Language): the
//! system's, unless another is picked. The translations themselves, and
//! how strings are marked for them, are in `zigzag::i18n`.
//!
//! The tests here keep `po/` in step with the code. `po/zigzag.pot` is
//! every string to translate: the menus (read from `commands::menus`) and
//! every `tr("…")`, `trc("…", "…")`, `tr!("…")` and `trn!("…", "…")` in
//! `src/`. When one changes, run
//!
//! ```text
//! ZIGZAG_UPDATE_PO=1 cargo test --features gui --bin zigzag-studio language::
//! ```
//!
//! to write the template again and add what's new to each language's file
//! (with no translation yet, so English shows until there is one).
//!
//! Two more keep new interface text from arriving in English alone: every
//! marked string must be translated in every language, and text written
//! straight into a `ui.label("…")` (or `row`, `note`…) without `tr` may not
//! grow past the counts in `po/english-only.txt`, from before there were
//! translations, which only go down.

use zigzag::i18n::{self, LANGUAGES, PSEUDO};

/// The languages Settings offers, after Match System: code and name.
pub fn choices() -> Vec<(&'static str, &'static str)> {
    let mut out = vec![("en", "English")];
    out.extend(LANGUAGES.iter().map(|l| (l.code, l.name)));
    // (Translators and anyone laying out a panel: what's missed, what's cut.)
    if cfg!(debug_assertions) {
        out.push((PSEUDO, "Pseudo (test)"));
    }
    out
}

/// The name of language `code` in itself.
pub fn name(code: &str) -> &'static str {
    choices()
        .into_iter()
        .find(|(c, _)| *c == code)
        .map_or("English", |(_, n)| n)
}

/// The system's language, if there's a translation for it (else English).
pub fn system() -> Option<&'static str> {
    static ASKED: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| i18n::best_language(sys_locale::get_locales()))
}

/// The language picked in the Windows installer (its code, which the
/// installer writes as `Software\ZigZag\Language`: for this user, or for
/// everyone when it installed for everyone). `None` elsewhere. Asked once
/// a run (settings are read several times as the app starts).
pub fn installer() -> Option<String> {
    static ASKED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    ASKED.get_or_init(ask_installer).clone()
}

fn ask_installer() -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        for root in ["HKCU", "HKLM"] {
            // (One that can't be asked: the other still is.)
            let Ok(out) = std::process::Command::new("reg")
                .args(["query", &format!(r"{root}\Software\ZigZag"), "/v", "Language"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                // (No console window.)
                .creation_flags(0x0800_0000)
                .output()
            else {
                continue;
            };
            if let Some(code) = reg_value(&String::from_utf8_lossy(&out.stdout)) {
                return Some(code);
            }
        }
        None
    }
    #[cfg(not(windows))]
    None
}

/// The value in `reg query … /v Language`'s answer:
/// `    Language    REG_SZ    de`.
#[cfg_attr(not(windows), allow(dead_code))]
fn reg_value(out: &str) -> Option<String> {
    out.lines()
        .find_map(|l| l.trim().strip_prefix("Language")?.trim().strip_prefix("REG_SZ"))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Use the language picked in Settings (`None`: the system's). The code
/// of the one now in use. `ZIGZAG_LANG` wins, for screenshots.
pub fn apply(chosen: Option<&str>) -> &'static str {
    let forced = std::env::var("ZIGZAG_LANG").ok().filter(|s| !s.is_empty());
    let code: Option<&str> = forced.as_deref().or(chosen).or_else(|| system());
    i18n::set_language(code);
    i18n::language()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{
        ABOUT_ITEM, Action, CLEAR_RECENT, Entry, QUIT_ITEM, RECENT_TITLE, SETTINGS_ITEM,
        UPDATES_ITEM, menus,
    };
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use zigzag::i18n::{PoEntry, parse_po, placeholders, quote};

    /// A string to translate, and the files it's in.
    #[derive(Clone, Debug, PartialEq)]
    struct Msg {
        context: Option<String>,
        id: String,
        plural: Option<String>,
        files: BTreeSet<String>,
    }

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    /// Every string to translate, menus first (in menu order), then the
    /// marked ones in `src/` (by file).
    fn template() -> Vec<Msg> {
        let mut out: Vec<Msg> = Vec::new();
        let mut add = |context: Option<&str>, id: &str, plural: Option<&str>, file: &str| {
            if id.is_empty() {
                return;
            }
            if let Some(m) = out
                .iter_mut()
                .find(|m| m.context.as_deref() == context && m.id == id)
            {
                m.files.insert(file.to_string());
                return;
            }
            out.push(Msg {
                context: context.map(str::to_string),
                id: id.to_string(),
                plural: plural.map(str::to_string),
                files: BTreeSet::from([file.to_string()]),
            });
        };
        fn walk(entries: &[Entry], add: &mut dyn FnMut(&str)) {
            for e in entries {
                match e {
                    Entry::Item(
                        Action::About | Action::CheckForUpdates | Action::Settings | Action::Quit,
                        _, _,
                    ) => {}
                    Entry::Item(_, label, _) => add(label),
                    Entry::Sub(title, v) => {
                        add(title);
                        walk(v, add);
                    }
                    Entry::Recent => {
                        add(RECENT_TITLE);
                        add(CLEAR_RECENT);
                        add(crate::commands::SHOW_MORE_RECENT);
                    }
                    Entry::Machine => add(crate::commands::MACHINE_LABEL),
                    Entry::Sep => {}
                }
            }
        }
        let menus_file = "src/studio/commands.rs";
        {
            let mut add_menu = |s: &str| add(None, s, None, menus_file);
            for (title, entries) in menus() {
                add_menu(title);
                walk(&entries, &mut add_menu);
            }
            // These commands move between menus on different systems.
            // Always put their translations last, in the same order.
            for item in [ABOUT_ITEM, UPDATES_ITEM, SETTINGS_ITEM, QUIT_ITEM] {
                if let Entry::Item(_, label, _) = item {
                    add_menu(label);
                }
            }
        }
        // Labels kept in tables, which are also keys or what agents are
        // told, and so are translated where they're shown (`tr(label)`).
        for (_, label) in zigzag::formats::MACHINE_FORMATS {
            add(None, label, None, "src/formats/mod.rs");
        }
        for (_, label) in zigzag::machine::profile::LINKS {
            add(None, label, None, "src/machine/profile.rs");
        }
        let protocol = "src/machine/protocol.rs";
        for b in 0..=u8::MAX {
            add(None, zigzag::machine::protocol::Status::from_byte(b).label(), None, protocol);
            if let Some(h) = zigzag::machine::protocol::error_help(b) {
                for s in [h.title, h.description].into_iter().chain(h.steps.iter().copied()) {
                    add(None, s, None, protocol);
                }
            }
        }
        for m in ["flat logo", "posterized"] {
            add(None, m, None, "src/trace.rs");
        }
        for p in zigzag::document::patterns::STARTERS.iter() {
            add(None, &p.name, None, "src/document/patterns.rs");
            add(None, &p.folder, None, "src/document/patterns.rs");
        }
        for k in crate::widgets::ALL_KINDS {
            add(None, crate::widgets::kind_name(k), None, "src/studio/widgets.rs");
        }
        for k in crate::shapes::KINDS {
            add(None, k.name(), None, "src/studio/shapes.rs");
        }
        for (title, fields) in zigzag::limits::GROUPS {
            add(None, title, None, "src/limits.rs");
            for f in fields {
                add(None, f.label, None, "src/limits.rs");
                add(None, f.help, None, "src/limits.rs");
            }
        }
        for s in zigzag::issue_text::ALL {
            add(None, s.one, s.other, "src/issue_text.rs");
        }
        for k in zigzag::distort::Kind::ALL {
            add(None, crate::distort::label(k), None, "src/studio/distort.rs");
        }
        for h in crate::app::HOOPS {
            add(None, h.1, None, "src/studio/app.rs");
        }
        for k in crate::kits::KITS {
            add(None, k.name, None, "src/studio/kits.rs");
            add(None, k.about, None, "src/studio/kits.rs");
        }
        for c in crate::slash::COMMANDS {
            add(None, c.about, None, "src/studio/slash.rs");
            if let Some(t) = c.takes {
                add(None, t, None, "src/studio/slash.rs");
            }
        }
        let agent = "src/studio/agent.rs";
        for idea in crate::agent::NEW_IDEAS.iter().chain(crate::agent::CHANGE_IDEAS) {
            add(None, idea, None, agent);
        }
        for t in crate::agent::AgentKind::install_texts() {
            add(None, t, None, agent);
        }
        let tools = crate::commands::TOOLS.iter().map(|t| t.1);
        let groups = [
            &crate::flyout::DIRECT_GROUP[..],
            &crate::flyout::PEN_GROUP,
            &crate::flyout::BRUSH_GROUP,
            &crate::flyout::BUILD_GROUP,
            &crate::flyout::SAMPLE_GROUP,
            &crate::flyout::TYPE_GROUP,
        ];
        for name in tools.chain(groups.iter().flat_map(|g| g.iter().map(|e| e.1))) {
            add(Some("tool"), name, None, "src/studio/commands.rs");
        }
        use zigzag::document::Pathfinder;
        for p in Pathfinder::SHAPE_MODES.iter().chain(Pathfinder::PATHFINDERS.iter()) {
            add(None, p.label(), None, "src/document/pathfinder.rs");
            add(None, p.help(), None, "src/document/pathfinder.rs");
        }
        for f in zigzag::params::FABRICS {
            add(None, f.name, None, "src/params.rs");
            add(None, f.about, None, "src/params.rs");
        }
        for c in zigzag::cloth::Cloth::ALL {
            add(Some("cloth"), c.title(), None, "src/cloth.rs");
        }
        for l in zigzag::stitch::motif::Layout::ALL {
            add(None, l.label(), None, "src/stitch/motif.rs");
        }
        for p in crate::dock::ALL {
            add(None, p.title(), None, "src/studio/dock.rs");
        }
        for l in crate::share::LINK_DAYS {
            add(None, l.1, None, "src/studio/share.rs");
            add(None, l.2, None, "src/studio/share.rs");
        }
        for l in crate::share::LICENSES {
            add(None, l.1, None, "src/studio/share.rs");
            add(None, l.2, None, "src/studio/share.rs");
        }
        for st in crate::share::STATUSES {
            add(None, st.1, None, "src/studio/share.rs");
        }
        for t in crate::support::TOPICS {
            add(None, t.1, None, "src/studio/support.rs");
        }
        // All labels shown with a support message, including optional
        // details. Asking this computer would make the template depend on
        // its hardware, locale, sandbox permissions and selected machine.
        for name in [
            "ZigZag", "System", "Chip", "Model", "Memory", "Cores",
            "Screen scale", "Stitches drawn by", "Machine", "Language",
        ] {
            add(None, name, None, "src/studio/support.rs");
        }
        let mut files = Vec::new();
        rust_files(&root().join("src"), &mut files);
        files.sort();
        for f in files {
            // (Not the tests: what they translate is made up.)
            let text = without_tests(&std::fs::read_to_string(&f).unwrap());
            let rel = f
                .strip_prefix(root())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            for (context, id, plural) in marked(&text) {
                add(context.as_deref(), &id, plural.as_deref(), &rel);
            }
        }
        out
    }

    /// Rust source with its `#[cfg(test)] mod … { … }` blocks taken out,
    /// wherever in the file they are (some files go on after theirs).
    fn without_tests(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut rest = src;
        while let Some(i) = rest.find("#[cfg(test)]\nmod ") {
            let Some(open) = rest[i..].find('{').map(|o| i + o) else { break };
            out.push_str(&rest[..i]);
            let end = matching_brace(rest, open).unwrap_or(rest.len());
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }

    /// Just past the `}` that closes the `{` at `open`, stepping over
    /// strings (raw ones too), chars and comments.
    fn matching_brace(src: &str, open: usize) -> Option<usize> {
        let b = src.as_bytes();
        let mut depth = 0usize;
        let mut i = open;
        while i < b.len() {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'/') => {
                    i = src[i..].find('\n').map_or(b.len(), |n| i + n);
                    continue;
                }
                b'r' if (b.get(i + 1) == Some(&b'#') || b.get(i + 1) == Some(&b'"'))
                    && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) =>
                {
                    let hashes = src[i + 1..].bytes().take_while(|&c| c == b'#').count();
                    if b.get(i + 1 + hashes) == Some(&b'"') {
                        let close = format!("\"{}", "#".repeat(hashes));
                        let from = i + 2 + hashes;
                        i = src[from..].find(&close).map_or(b.len(), |n| from + n + close.len());
                        continue;
                    }
                    i += 1;
                }
                b'"' => {
                    let mut at = i;
                    if literal(src, &mut at).is_none() {
                        return None;
                    }
                    i = at;
                    continue;
                }
                b'\'' if b.get(i + 2) == Some(&b'\'') => i += 3,
                b'\'' if b.get(i + 1) == Some(&b'\\') => {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                    i += 1;
                }
                b'{' => {
                    depth += 1;
                    i += 1;
                }
                b'}' => {
                    depth -= 1;
                    i += 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => i += 1,
            }
        }
        None
    }

    #[test]
    fn leaves_out_tests_wherever_they_are() {
        let src = "fn a() { tr(\"A\"); }\n#[cfg(test)]\nmod tests {\n    fn t() { let s = r#\"}\"#; let c = '}'; // }\n tr(\"T\"); }\n}\nfn b() { tr(\"B\"); }\n";
        let kept = without_tests(src);
        assert!(kept.contains("tr(\"A\")") && kept.contains("tr(\"B\")"), "{kept}");
        assert!(!kept.contains("tr(\"T\")"), "{kept}");
    }

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                rust_files(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }

    /// The strings marked for translation in Rust source: (context, id,
    /// plural) for each `tr("…")`, `tr!("…"`, `trc("…", "…")` and
    /// `trn!("…", "…"` outside comments, in order.
    fn marked(src: &str) -> Vec<(Option<String>, String, Option<String>)> {
        let mut out = Vec::new();
        let b = src.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let rest = &src[i..];
            let (name_len, two) = if rest.starts_with("trn!(") {
                (5, true)
            } else if rest.starts_with("trc(") {
                (4, true)
            } else if rest.starts_with("tr!(") {
                (4, false)
            } else if rest.starts_with("tr(") {
                (3, false)
            } else {
                i += rest.chars().next().map_or(1, char::len_utf8);
                continue;
            };
            let after_ident = i > 0 && {
                let c = b[i - 1];
                c.is_ascii_alphanumeric() || c == b'_'
            };
            let line_start = src[..i].rfind('\n').map_or(0, |n| n + 1);
            let in_comment = src[line_start..i].contains("//");
            if after_ident || in_comment {
                i += name_len;
                continue;
            }
            let mut at = i + name_len;
            let first = literal(src, &mut at);
            let second = if two && first.is_some() {
                skip_space(src, &mut at);
                if src[at..].starts_with(',') {
                    at += 1;
                    literal(src, &mut at)
                } else {
                    None
                }
            } else {
                None
            };
            match (first, second) {
                (Some(id), None) if !two => out.push((None, id, None)),
                (Some(ctx), Some(id)) if rest.starts_with("trc(") => {
                    out.push((Some(ctx), id, None))
                }
                (Some(one), Some(other)) => out.push((None, one, Some(other))),
                _ => {}
            }
            i = at.max(i + name_len);
        }
        out
    }

    fn skip_space(src: &str, at: &mut usize) {
        while let Some(c) = src[*at..].chars().next().filter(|c| c.is_whitespace()) {
            *at += c.len_utf8();
        }
    }

    /// The Rust string literal at `at` (after any space), unescaped; `at`
    /// moves past it. `None` if it isn't one (a variable, a raw string).
    fn literal(src: &str, at: &mut usize) -> Option<String> {
        skip_space(src, at);
        let mut chars = src[*at..].char_indices();
        if chars.next()?.1 != '"' {
            return None;
        }
        let mut out = String::new();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    *at += i + 1;
                    return Some(out);
                }
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '0' => out.push('\0'),
                    'u' => {
                        let mut hex = String::new();
                        for (_, c) in chars.by_ref() {
                            match c {
                                '{' => {}
                                '}' => break,
                                c => hex.push(c),
                            }
                        }
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    // A line continued: the next line's leading space goes.
                    '\n' => {
                        while chars.clone().next().is_some_and(|(_, c)| c.is_whitespace()) {
                            chars.next();
                        }
                    }
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        None
    }

    const HEADER: &str = "# ZigZag's interface, for translators. Made by a test (see src/studio/language.rs):\n\
                          # don't edit it, edit the code and run the test again.\n\
                          msgid \"\"\n\
                          msgstr \"\"\n\
                          \"Content-Type: text/plain; charset=UTF-8\\n\"\n";

    fn write_entry(out: &mut String, comments: &[String], m: &Msg, strs: &[String], prefix: &str) {
        for c in comments {
            out.push_str(c);
            out.push('\n');
        }
        if !m.files.is_empty() {
            out.push_str("#: ");
            out.push_str(&m.files.iter().cloned().collect::<Vec<_>>().join(" "));
            out.push('\n');
        }
        if let Some(c) = &m.context {
            out.push_str(&format!("{prefix}msgctxt {}\n", quote(c)));
        }
        out.push_str(&format!("{prefix}msgid {}\n", quote(&m.id)));
        match &m.plural {
            Some(p) => {
                out.push_str(&format!("{prefix}msgid_plural {}\n", quote(p)));
                for (i, s) in strs.iter().enumerate() {
                    out.push_str(&format!("{prefix}msgstr[{i}] {}\n", quote(s)));
                }
            }
            None => {
                let s = strs.first().map_or("", String::as_str);
                out.push_str(&format!("{prefix}msgstr {}\n", quote(s)));
            }
        }
        out.push('\n');
    }

    fn pot_text(t: &[Msg]) -> String {
        let mut out = String::from(HEADER);
        out.push('\n');
        for m in t {
            let strs = if m.plural.is_some() {
                vec![String::new(), String::new()]
            } else {
                vec![String::new()]
            };
            write_entry(&mut out, &[], m, &strs, "");
        }
        out
    }

    /// Language `code`'s file with the template's strings, in its order:
    /// the translations it has kept, the new ones empty, and the ones the
    /// code no longer has kept at the end as obsolete (`#~`).
    fn merged(code: &str, old: &str, t: &[Msg]) -> String {
        let entries = parse_po(old);
        let header = entries
            .iter()
            .find(|e| e.id.is_empty() && e.context.is_none());
        let mut out = String::new();
        match header {
            Some(h) => {
                let comments: Vec<String> = h
                    .comments
                    .iter()
                    .filter(|c| !c.starts_with("#:"))
                    .cloned()
                    .collect();
                write_header(&mut out, &comments, &h.strs[0]);
            }
            None => {
                out.push_str(&format!(
                    "# ZigZag in {}.\nmsgid \"\"\nmsgstr \"\"\n\"Language: {code}\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Plural-Forms: nplurals={}; plural={};\\n\"\n\n",
                    name(code),
                    i18n::plural_count(code),
                    i18n::plural_expr(code),
                ));
            }
        }
        let find = |m: &Msg| -> Option<&PoEntry> {
            entries
                .iter()
                .find(|e| e.context.as_deref() == m.context.as_deref() && e.id == m.id)
        };
        for m in t {
            let (comments, strs) = match find(m) {
                Some(e) => (
                    e.comments
                        .iter()
                        .filter(|c| !c.starts_with("#:"))
                        .cloned()
                        .collect::<Vec<_>>(),
                    e.strs.clone(),
                ),
                None => (
                    Vec::new(),
                    vec![
                        String::new();
                        if m.plural.is_some() {
                            i18n::plural_count(code)
                        } else {
                            1
                        }
                    ],
                ),
            };
            write_entry(&mut out, &comments, m, &strs, "");
        }
        for e in &entries {
            if e.id.is_empty() || t.iter().any(|m| m.context == e.context && m.id == e.id) {
                continue;
            }
            // (Not used: kept for a translator to carry over, as msgmerge does.)
            if e.strs.iter().all(String::is_empty) {
                continue;
            }
            let m = Msg {
                context: e.context.clone(),
                id: e.id.clone(),
                plural: e.plural.clone(),
                files: BTreeSet::new(),
            };
            write_entry(&mut out, &[], &m, &e.strs, "#~ ");
        }
        if out.ends_with("\n\n") {
            out.pop();
        }
        out
    }

    fn write_header(out: &mut String, comments: &[String], s: &str) {
        for c in comments {
            out.push_str(c);
            out.push('\n');
        }
        out.push_str("msgid \"\"\nmsgstr \"\"\n");
        for line in s.split_inclusive('\n') {
            out.push_str(&quote(line));
            out.push('\n');
        }
        out.push('\n');
    }

    fn po_files() -> Vec<(String, PathBuf)> {
        LANGUAGES
            .iter()
            .map(|l| {
                (
                    l.code.to_string(),
                    root().join("po").join(format!("{}.po", l.code)),
                )
            })
            .collect()
    }

    /// `po/` is in step with the code: the template lists every string, and
    /// each language's file has exactly those (with or without a
    /// translation yet). `ZIGZAG_UPDATE_PO=1` makes them so.
    #[test]
    fn translation_files_are_current() {
        let t = template();
        let pot = pot_text(&t);
        let pot_path = root().join("po/zigzag.pot");
        let update = std::env::var_os("ZIGZAG_UPDATE_PO").is_some();
        if update {
            std::fs::write(&pot_path, &pot).unwrap();
        }
        let how =
            "run `ZIGZAG_UPDATE_PO=1 cargo test --features gui --bin zigzag-studio language::`";
        assert!(
            std::fs::read_to_string(&pot_path).ok().as_deref() == Some(pot.as_str()),
            "po/zigzag.pot is out of date: {how}"
        );
        for (code, path) in po_files() {
            let old = std::fs::read_to_string(&path).unwrap_or_default();
            let new = merged(&code, &old, &t);
            if update {
                std::fs::write(&path, &new).unwrap();
            } else {
                assert!(
                    old == new,
                    "po/{code}.po isn't in step with the template: {how}"
                );
            }
            let entries = parse_po(&new);
            let done = entries
                .iter()
                .filter(|e| !e.id.is_empty() && !e.fuzzy && e.strs.iter().all(|s| !s.is_empty()))
                .count();
            eprintln!("{code}: {done} of {} translated", t.len());
        }
    }

    /// A translation has the `{name}`s its English has (or `format` would
    /// leave them unfilled), and as many plural forms as its language has.
    #[test]
    fn translations_keep_their_values() {
        for (code, path) in po_files() {
            let text = std::fs::read_to_string(&path).unwrap();
            for e in parse_po(&text) {
                if e.id.is_empty() {
                    continue;
                }
                let mut want = placeholders(&e.id);
                if let Some(p) = &e.plural {
                    want.extend(placeholders(p));
                }
                want.sort();
                want.dedup();
                for (form, s) in e.strs.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
                    let mut got = placeholders(s);
                    got.sort();
                    got.dedup();
                    // (A form used for 1 alone may leave `{n}` out: "one
                    // stitch". One used for other numbers too can't: in
                    // Japanese, say, it's the only form there is. Counted
                    // from 1: a plural's text isn't shown for none.)
                    let for_one_only = e.plural.is_some()
                        && (1..1000u64).all(|n| (i18n::plural_form(&code, n) == form) == (n == 1));
                    let missing: Vec<_> = want
                        .iter()
                        .filter(|w| !got.contains(w) && !(for_one_only && **w == "n"))
                        .collect();
                    let extra: Vec<_> = got.iter().filter(|g| !want.contains(g)).collect();
                    assert!(
                        missing.is_empty() && extra.is_empty(),
                        "po/{code}.po: {:?} → {s:?} has lost {missing:?} or made up {extra:?}",
                        e.id
                    );
                }
                if e.plural.is_some() {
                    assert_eq!(
                        e.strs.len(),
                        i18n::plural_count(&code),
                        "po/{code}.po: {:?} has the wrong number of plural forms",
                        e.id
                    );
                }
            }
        }
    }

    /// Every string marked for translation is translated into every
    /// language ZigZag offers (all of a plural's forms): new text can't
    /// arrive in English alone. A word that's the same in a language (a
    /// name, a file format) is "translated" as itself.
    #[test]
    fn every_string_is_translated() {
        let t = template();
        for (code, path) in po_files() {
            let entries = parse_po(&std::fs::read_to_string(&path).unwrap());
            let missing: Vec<&str> = t
                .iter()
                .filter(|m| {
                    !entries.iter().any(|e| {
                        e.context == m.context
                            && e.id == m.id
                            && !e.fuzzy
                            && !e.strs.is_empty()
                            && e.strs.iter().all(|s| !s.is_empty())
                    })
                })
                .map(|m| m.id.as_str())
                .collect();
            assert!(
                missing.is_empty(),
                "po/{code}.po has no translation for {} string(s): {missing:#?}\n\
                 Translate them there (msgstr), after making the file current with \
                 `ZIGZAG_UPDATE_PO=1 cargo test --features gui --bin zigzag-studio language::`.",
                missing.len()
            );
        }
    }

    /// The studio's text that's put straight into the interface (a
    /// `ui.label("…")`, `row(ui, "…", …)`, `.on_hover_text(format!("…"))`)
    /// and isn't marked with `tr`, so it can't be translated: by file.
    ///
    /// What it can see: a string literal, or a `format!`, given as an
    /// argument to one of egui's text-taking calls or to one of the
    /// studio's own helpers that takes `ui` and then text (found from their
    /// signatures, so a new helper counts too), or set as the status line
    /// (`self.status = "…".into()`, `= format!(…)`). Text that reaches the
    /// interface through a variable, a table or a `match` it can't see.
    fn english_only() -> Vec<(String, Vec<String>)> {
        const EGUI: &[&str] = &[
            "button",
            "small_button",
            "label",
            "heading",
            "small",
            "strong",
            "weak",
            "on_hover_text",
            "on_disabled_hover_text",
            "on_hover_text_at_pointer",
            "checkbox",
            "radio",
            "radio_value",
            "selectable_value",
            "selectable_label",
            "menu_button",
            "hyperlink_to",
            "selected_text",
            "collapsing",
        ];
        const CONSTRUCTORS: &[&str] = &[
            "RichText::new",
            "Button::new",
            "Label::new",
            "Checkbox::new",
            "Window::new",
            "CollapsingHeader::new",
            "SelectableLabel::new",
        ];
        let mut files = Vec::new();
        rust_files(&root().join("src/studio"), &mut files);
        files.sort();
        let sources: Vec<(String, String)> = files
            .iter()
            .map(|f| {
                let text = without_tests(&std::fs::read_to_string(f).unwrap());
                let rel = f
                    .strip_prefix(root())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                (rel, text)
            })
            .collect();
        let helpers: BTreeSet<String> = sources.iter().flat_map(|(_, t)| text_helpers(t)).collect();
        let mut out = Vec::new();
        for (rel, text) in &sources {
            let mut found = Vec::new();
            let b = text.as_bytes();
            for (open, _) in text.match_indices('(') {
                // The name before the bracket, with its path (`egui::Button::new`).
                let mut start = open;
                while start > 0
                    && (b[start - 1].is_ascii_alphanumeric()
                        || b[start - 1] == b'_'
                        || b[start - 1] == b':')
                {
                    start -= 1;
                }
                let path = &text[start..open];
                let name = path.rsplit("::").next().unwrap_or(path);
                let two = path.rsplitn(3, "::").take(2).collect::<Vec<_>>();
                let ctor = two.len() == 2
                    && CONSTRUCTORS.contains(&format!("{}::{}", two[1], two[0]).as_str());
                let method = start > 0 && b[start - 1] == b'.';
                let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
                let before = &text[line_start..start];
                if before.contains("//")
                    || before.trim_start().starts_with("fn ")
                    || before.contains(" fn ")
                {
                    continue;
                }
                // A helper called through its module (`dialog::primary`),
                // not a type's function of the same name.
                let module_call = path
                    .rsplit("::")
                    .nth(1)
                    .is_none_or(|m| m.starts_with(|c: char| c.is_ascii_lowercase()));
                let ui_call = (method && EGUI.contains(&name))
                    || ctor
                    || (!method && module_call && helpers.contains(name));
                if !ui_call {
                    continue;
                }
                found.extend(loose_text(text, open + 1));
            }
            // The status line, set by assignment (not compared: `==`).
            for (at, m) in text.match_indices("status =") {
                let after = at + m.len();
                let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
                if text[after..].starts_with('=') || text[line_start..at].contains("//") {
                    continue;
                }
                found.extend(loose_text(text, after));
            }
            if !found.is_empty() {
                out.push((rel.clone(), found));
            }
        }
        out
    }

    /// The studio's own functions that take `ui` first and text among
    /// what follows: `fn note(ui: &mut egui::Ui, text: &str)`,
    /// `fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str, …)`.
    fn text_helpers(src: &str) -> Vec<String> {
        const TEXT: &[&str] = &[
            "&str", "&String", "impl Into<egui::WidgetText>", "impl Into<WidgetText>",
            "impl Into<String>", "impl Into<egui::RichText>", "impl Into<RichText>",
        ];
        let mut out = Vec::new();
        for (at, _) in src.match_indices("fn ") {
            let rest = &src[at + 3..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let mut rest = &rest[name.len()..];
            if rest.starts_with('<') {
                let Some(end) = rest.find('>') else { continue };
                rest = &rest[end + 1..];
            }
            let Some(args) = rest.strip_prefix('(') else { continue };
            let args = &args[..args.find('{').unwrap_or(args.len())];
            let args: String = args.split_whitespace().collect::<Vec<_>>().join(" ");
            let Some(args) = args
                .strip_prefix("ui: &mut egui::Ui, ")
                .or_else(|| args.strip_prefix("ui: &mut Ui, "))
            else {
                continue;
            };
            if args
                .split(", ")
                .filter_map(|a| a.split_once(": "))
                .any(|(_, ty)| TEXT.iter().any(|t| ty.starts_with(t)))
            {
                out.push(name);
            }
        }
        out
    }

    /// The text given straight to the call whose arguments start at `at`:
    /// its string literals (with a letter pair: words, not "×") and its
    /// `format!`s, not those inside another call (`tr("…")`).
    fn loose_text(src: &str, mut at: usize) -> Vec<String> {
        let b = src.as_bytes();
        let mut out = Vec::new();
        let mut depth = 0usize;
        // Words: two letters in a row, not "×" or "{n}%". A web address, a
        // path or an id (no spaces, and a / . @ - _ or :) isn't translated.
        let wordy = |s: &str| {
            let address =
                !s.contains(char::is_whitespace) && s.contains(['/', '.', '@', '-', '_', ':']);
            !address
                && s.as_bytes()
                    .windows(2)
                    .any(|w| w.iter().all(u8::is_ascii_alphabetic))
        };
        while at < b.len() {
            match b[at] {
                b'"' => {
                    let start = at;
                    let Some(s) = literal(src, &mut at) else {
                        break;
                    };
                    let in_format = depth == 1 && src[..start].trim_end().ends_with("format!(");
                    if (depth == 0 || in_format) && wordy(&s) {
                        out.push(s);
                    }
                    continue;
                }
                // A char literal ('(' or '\n'), not a lifetime ('a).
                b'\'' if b.get(at + 2) == Some(&b'\'') => at += 3,
                b'\'' if b.get(at + 1) == Some(&b'\\') => {
                    at += 2;
                    while at < b.len() && b[at] != b'\'' {
                        at += 1;
                    }
                    at += 1;
                }
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    at += 1;
                }
                // (The end of a statement: an assignment's text is done.)
                b';' if depth == 0 => break,
                b')' | b']' | b'}' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    at += 1;
                }
                _ => at += 1,
            }
        }
        out
    }

    /// How many of each file's interface strings are still English only
    /// (see `english_only`): `po/english-only.txt`.
    fn english_only_allowed() -> Vec<(String, usize)> {
        std::fs::read_to_string(root().join("po/english-only.txt"))
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let (n, f) = l.trim().split_once(' ')?;
                Some((f.trim().to_string(), n.parse().ok()?))
            })
            .collect()
    }

    /// New interface text is marked for translation. The text from before
    /// there were translations is counted, file by file, in
    /// `po/english-only.txt`: a count can only go down (a new file starts
    /// at none), and when a file's text is marked, its count is lowered with
    /// `ZIGZAG_UPDATE_PO=1` (which never raises one).
    #[test]
    fn new_interface_text_is_translatable() {
        let found = english_only();
        let allowed = english_only_allowed();
        let allowed_for = |f: &str| allowed.iter().find(|(a, _)| a == f).map_or(0, |(_, n)| *n);
        let mut grown = Vec::new();
        let mut lower = Vec::new();
        for (file, strings) in &found {
            let ok = allowed_for(file);
            if strings.len() > ok {
                grown.push(format!(
                    "{file}: {} where {ok} are allowed. Mark the new ones: tr(\"…\"), or tr!(\"… {{name}} …\", name = …) in place of format!:\n    {}",
                    strings.len(),
                    strings.join("\n    ")
                ));
            }
        }
        for (file, n) in &allowed {
            let now = found
                .iter()
                .find(|(f, _)| f == file)
                .map_or(0, |(_, s)| s.len());
            if now < *n {
                lower.push((file.clone(), now));
            }
        }
        let total: usize = found.iter().map(|(_, s)| s.len()).sum();
        eprintln!(
            "{total} interface strings in {} files are still English only",
            found.len()
        );
        if std::env::var_os("ZIGZAG_UPDATE_PO").is_some() && grown.is_empty() {
            let mut text = String::from(
                "# Interface text in each file that isn't marked for translation yet, from\n\
                 # before there were translations (see `new_interface_text_is_translatable`\n\
                 # in src/studio/language.rs). These only go down.\n",
            );
            for (file, n) in &allowed {
                let now = lower
                    .iter()
                    .find(|(f, _)| f == file)
                    .map_or(*n, |(_, m)| *m);
                if now > 0 {
                    text.push_str(&format!("{now} {file}\n"));
                }
            }
            std::fs::write(root().join("po/english-only.txt"), text).unwrap();
            return;
        }
        assert!(
            grown.is_empty(),
            "Interface text that can't be translated:\n{}",
            grown.join("\n")
        );
        assert!(
            lower.is_empty(),
            "Fewer English-only strings than po/english-only.txt allows (good): lower its counts with \
             `ZIGZAG_UPDATE_PO=1 cargo test --features gui --bin zigzag-studio language::`. {lower:?}"
        );
    }

    /// Each language's file says how it picks a plural form, as gettext
    /// writes it (PO editors read it), and as ZigZag picks one.
    #[test]
    fn each_language_file_names_its_plural_rule() {
        for l in LANGUAGES {
            let po = std::fs::read_to_string(root().join(format!("po/{}.po", l.code))).unwrap();
            let want = format!(
                "Plural-Forms: nplurals={}; plural={};",
                i18n::plural_count(l.code),
                i18n::plural_expr(l.code)
            );
            assert!(po.contains(&want), "po/{}.po: its header should have {want}", l.code);
        }
    }

    /// The Mac app says which languages it has, so that the system's own
    /// dialogs (Open, Save) are in the one ZigZag is in.
    #[test]
    fn mac_app_lists_its_languages() {
        let plist = std::fs::read_to_string(root().join("packaging/macos/Info.plist")).unwrap();
        let listed = plist
            .split("<key>CFBundleLocalizations</key>")
            .nth(1)
            .and_then(|s| s.split("</array>").next())
            .expect("Info.plist has CFBundleLocalizations");
        for l in LANGUAGES {
            let apple = l.code.replace('_', "-");
            assert!(
                listed.contains(&format!("<string>{apple}</string>")),
                "packaging/macos/Info.plist: CFBundleLocalizations is missing {apple}"
            );
        }
    }

    /// The Windows installer offers every language there is, each named
    /// by its code (which it hands the app), with ZigZag's own text in it.
    #[test]
    fn windows_installer_offers_every_language() {
        let iss = std::fs::read_to_string(root().join("packaging/windows/installer.iss")).unwrap();
        // Each install offers Windows' own language first, not the last
        // install's (which 0.1.20 could have got wrong).
        assert!(
            iss.lines().any(|l| l.trim() == "UsePreviousLanguage=no"),
            "packaging/windows/installer.iss: needs UsePreviousLanguage=no"
        );
        for code in std::iter::once("en").chain(LANGUAGES.iter().map(|l| l.code)) {
            assert!(
                iss.contains(&format!("Name: \"{code}\"; MessagesFile:")),
                "packaging/windows/installer.iss: [Languages] has no {code}"
            );
            let isl = root().join(format!("packaging/windows/messages/{code}.isl"));
            let bytes = std::fs::read(&isl)
                .unwrap_or_else(|_| panic!("{} is missing", isl.display()));
            assert!(bytes.starts_with(b"\xEF\xBB\xBF"), "{}: needs a UTF-8 byte order mark", isl.display());
            // Each has every message the English one has.
            let keys = |b: &[u8]| -> BTreeSet<String> {
                let text = String::from_utf8_lossy(b);
                let mut section = "";
                let mut out = BTreeSet::new();
                for l in text.lines().map(str::trim) {
                    if l.starts_with('[') {
                        section = l;
                    } else if section == "[CustomMessages]" && let Some((k, _)) = l.split_once('=') {
                        out.insert(k.trim().to_string());
                    }
                }
                out
            };
            let en = std::fs::read(root().join("packaging/windows/messages/en.isl")).unwrap();
            assert_eq!(keys(&bytes), keys(&en), "{}", isl.display());
            // One built on Inno Setup's English (it has none of its own)
            // names itself, or it's a second "English" in the list, and
            // Windows' English can pick it.
            if code != "en" && iss.contains(&format!("Name: \"{code}\"; MessagesFile: \"compiler:Default.isl")) {
                let text = String::from_utf8_lossy(&bytes);
                assert!(
                    text.contains("[LangOptions]")
                        && text.contains("LanguageName=")
                        && text.lines().any(|l| l.starts_with("LanguageID=") && !l.contains("$0409")),
                    "{}: on Default.isl, so needs its own LanguageName and LanguageID",
                    isl.display()
                );
            }
        }
    }

    #[test]
    fn reads_the_installers_choice() {
        let out = "\r\nHKEY_CURRENT_USER\\Software\\ZigZag\r\n    Language    REG_SZ    de\r\n\r\n";
        assert_eq!(reg_value(out).as_deref(), Some("de"));
        assert_eq!(reg_value("ERROR: The system was unable to find the specified registry key"), None);

        let mut p = crate::settings::Prefs::default();
        assert!(p.take_installer_language(Some("de".into())), "the first install's choice");
        assert_eq!(p.language.as_deref(), Some("de"));
        // Settings › Match System, then an update that installs with the same choice.
        p.language = None;
        assert!(!p.take_installer_language(Some("de".into())));
        assert_eq!(p.language, None, "what was picked since stays");
        // Reinstalled with another language: that's the language now.
        assert!(p.take_installer_language(Some("en".into())));
        assert_eq!(p.language.as_deref(), Some("en"));
        assert!(!p.take_installer_language(None));
    }

    #[test]
    fn finds_marked_strings() {
        let src = r#"
            let a = tr("Save");
            let b = tr!("Saved {name}", name = f);
            let c = trc("stitch", "Run");
            let d = trn!("{n} stitch",
                "{n} stitches", n = 3);
            // tr("in a comment")
            let e = attr("not this");
            let f = tr(label);
            let g = tr("Two \
                        lines \"quoted\" …");
        "#;
        let m = marked(src);
        assert_eq!(
            m,
            [
                (None, "Save".into(), None),
                (None, "Saved {name}".into(), None),
                (Some("stitch".into()), "Run".into(), None),
                (None, "{n} stitch".into(), Some("{n} stitches".into())),
                (None, "Two lines \"quoted\" …".into(), None),
            ]
        );
    }
}

/// Translated text has room: each screen drawn in English and in the
/// made-up language (every marked string a third longer, as German and
/// French often are), and the text it paints looked at for
///
/// - text cut off at the side of what holds it (a label wider than its
///   column, a button's text past its edge), and
/// - text drawn over other text in the same place.
///
/// Shortened text ("Lange Bezeichn…", which shows in full on hover) is
/// fine and isn't counted. To check a new panel, add a scene that opens it.
#[cfg(test)]
mod fits {
    use crate::app::Studio;
    use crate::settings::Section;
    use eframe::egui::{self, Rect, Vec2, epaint};
    use egui_kittest::{Harness, kittest::Queryable};
    use zigzag::i18n;

    /// A screen to check: its name, and what to do to the studio to show it.
    type Scene = (&'static str, fn(&mut Studio));

    /// A design to work on (examples/badge.svg: fills, satins, a run).
    fn design(s: &mut Studio, file: &str) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(file);
        s.set_document(zigzag::document::Document::open(&path).unwrap());
    }

    /// The badge with its first object selected, every setting showing.
    fn selected(s: &mut Studio) {
        design(s, "badge.svg");
        s.prefs.advanced = true;
        s.select_index(Some(0));
    }

    fn scenes() -> Vec<Scene> {
        use crate::app::Tool;
        vec![
            ("main window", |_| {}),
            ("a design, nothing selected", |s| design(s, "badge.svg")),
            ("an object selected (Stitch, Transform, task bar)", selected),
            ("two objects selected (Pathfinder)", |s| {
                design(s, "badge.svg");
                s.set_selection(&[0, 1]);
            }),
            ("a photo selected (Stitch)", |s| {
                use base64::Engine;
                let png = vectorcraft_trace::Raster::from_fn(60, 40, |x, _| {
                    let v = if x < 30 { 20 } else { 235 };
                    [v, v, v, 255]
                })
                .encode_png();
                let picture = format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(png)
                );
                // (Its background left out, so every row it has shows.)
                let said = zigzag::photo::FlashOptions { remove_background: true, ..Default::default() }.params();
                let photo = s.ed.doc.add_photo(picture.into(), (60., 40.), (0., 0.), &said, [0x1d, 0x22, 0x38]).unwrap();
                s.prefs.advanced = true;
                s.select_index(Some(photo));
            }),
            ("lettering selected", |s| {
                design(s, "lettering.svg");
                s.prefs.advanced = true;
                s.select_index(Some(0));
            }),
            ("an appliqué selected (Stitch)", |s| {
                let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30"><rect id="leaf_applique" width="20" height="20" fill="#336699"/></svg>"##;
                s.set_document(zigzag::document::Document::from_svg(svg, "applique", None).unwrap());
                s.prefs.advanced = true;
                s.select_index(Some(0));
            }),
            ("Issues", |s| {
                design(s, "badge.svg");
                s.open_issues = true;
            }),
            ("Pen options", |s| s.set_tool(Tool::Pen)),
            ("Shape options", |s| s.set_tool(Tool::Shape)),
            ("Brush options", |s| s.set_tool(Tool::Brush)),
            ("Skitch window", |s| s.toggle_machine_window()),
            ("Share", |s| {
                design(s, "badge.svg");
                s.open_share();
            }),
            ("Export a design that's too big", |s| {
                let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="60mm" viewBox="0 0 120 60"><rect width="120" height="60" fill="#0a55a3"/></svg>"##;
                s.set_document(zigzag::document::Document::from_svg(svg, "Rose", None).unwrap());
                s.choose_machine(Some("brother-4x4"));
                s.export_dialog("pes");
            }),
            ("Contact Support", |s| s.open_support()),
            ("About", |s| s.about = true),
            ("Simplify Design", |s| {
                design(s, "badge.svg");
                s.open_design_dialog();
            }),
            ("Clean Up", |s| s.open_cleanup_dialog()),
            ("Merge Run Segments error", |s| {
                let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="30mm" viewBox="0 0 60 30">
                    <path id="a" d="M10 10 L20 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
                    <path id="b" d="M30 10 L40 10" fill="none" stroke="#cc0000" stroke-width="0.3"/>
                </svg>"##;
                s.set_document(zigzag::document::Document::from_svg(svg, "merge", None).unwrap());
                s.set_selection(&[0, 1]);
                s.run_action(crate::commands::Action::MergeRuns);
            }),
            ("Rotate", |s| {
                selected(s);
                s.open_rotate_dialog(None);
            }),
            ("Round Corners", |s| {
                selected(s);
                s.open_corner_dialog();
            }),
            ("Distort: Transform", |s| {
                selected(s);
                s.open_distort_dialog(zigzag::distort::Kind::Transform);
            }),
            ("Distort: Roughen", |s| {
                selected(s);
                s.open_distort_dialog(zigzag::distort::Kind::Roughen);
            }),
            ("Distort: Tweak", |s| {
                selected(s);
                s.open_distort_dialog(zigzag::distort::Kind::Tweak);
            }),
            ("Test Swatches", |s| {
                selected(s);
                s.open_swatch_dialog();
            }),
            ("Create Pattern", |s| s.show_pattern_dialog(true)),
            ("Edit Pattern", |s| s.show_pattern_dialog(false)),
            ("Add Text", |s| s.open_text_window()),
            ("Offset Path", |s| {
                selected(s);
                s.layout.offset_dialog = Some(1.0);
            }),
            ("Settings › Machines", |s| s.open_settings(Section::Machines)),
            ("Settings › General", |s| s.open_settings(Section::General)),
            #[cfg(target_os = "linux")]
            ("Settings › Appearance", |s| s.open_settings(Section::Appearance)),
            ("Settings › Agent", |s| s.open_settings(Section::Agent)),
            ("Settings › Account", |s| s.open_settings(Section::Account)),
        ]
    }

    /// A piece of text that's painted, where, and what it's clipped to.
    struct Painted {
        text: String,
        rect: Rect,
        clip: Rect,
        /// When it was painted, among everything (later is on top).
        order: usize,
    }

    /// The text painted, line by line, and the solid boxes painted (a
    /// panel or a bar over the canvas hides what's under it).
    fn painted(shapes: &[epaint::ClippedShape]) -> (Vec<Painted>, Vec<(Rect, usize)>) {
        fn walk(
            s: &egui::Shape,
            clip: Rect,
            order: &mut usize,
            out: &mut Vec<Painted>,
            boxes: &mut Vec<(Rect, usize)>,
        ) {
            *order += 1;
            match s {
                // Line by line: text wrapped after something on its row
                // starts its second line under that, so the whole block's
                // box covers what's beside its first line.
                egui::Shape::Text(t) if !t.galley.text().trim().is_empty() && t.angle == 0.0 => {
                    let text = t.galley.text().to_string();
                    for row in &t.galley.rows {
                        if row.row.glyphs.is_empty() {
                            continue;
                        }
                        let rect = row.rect_without_leading_space().translate(t.pos.to_vec2());
                        out.push(Painted { text: text.clone(), rect, clip, order: *order });
                    }
                }
                egui::Shape::Rect(r) if r.fill.a() >= 230 => {
                    boxes.push((r.rect.intersect(clip), *order));
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, order, out, boxes)),
                _ => {}
            }
        }
        let (mut out, mut boxes, mut order) = (Vec::new(), Vec::new(), 0);
        for c in shapes {
            walk(&c.shape, c.clip_rect, &mut order, &mut out, &mut boxes);
        }
        (out, boxes)
    }

    /// What doesn't fit on the screen as it's drawn now.
    fn problems(shapes: &[epaint::ClippedShape]) -> Vec<String> {
        let (texts, boxes) = painted(shapes);
        let mut out = Vec::new();
        const SLACK: f32 = 1.0;
        for t in &texts {
            // (Scrolled out of sight above or below is a scroll area's
            // business; cut off at the side is not.)
            let shown = t.rect.y_range().intersection(t.clip.y_range());
            if shown.span() <= 0.0 || t.rect.x_range().intersection(t.clip.x_range()).span() <= 0.0 {
                continue;
            }
            if t.rect.left() < t.clip.left() - SLACK || t.rect.right() > t.clip.right() + SLACK {
                out.push(format!(
                    "cut off: {:?} ({:.0} wide, {:.0} of it shown)",
                    t.text,
                    t.rect.width(),
                    t.rect.x_range().intersection(t.clip.x_range()).span()
                ));
            }
        }
        for (i, a) in texts.iter().enumerate() {
            for b in &texts[i + 1..] {
                if a.clip != b.clip || a.text == b.text {
                    continue;
                }
                let both = a.rect.intersect(b.rect);
                let visible = both.intersect(a.clip);
                // (Not when a solid box painted between them covers where
                // they meet: the one under it is hidden, not overlapped.)
                let (under, over) = if a.order < b.order { (a, b) } else { (b, a) };
                let hidden = boxes.iter().any(|(r, o)| {
                    *o > under.order && *o < over.order && r.contains_rect(visible)
                });
                if visible.width() > 2.0 && visible.height() > 2.0 && !hidden {
                    out.push(format!("on top of each other: {:?} and {:?}", a.text, b.text));
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// The studio with a screen showing, in a language.
    fn scene(language: Option<&str>, show: fn(&mut Studio)) -> Harness<'static, Studio> {
        // (The harness draws a frame as it's made: in English, before
        // the fonts below are there; then in the language.)
        i18n::set_thread_language(None);
        let mut s = Studio::with_file(None, None);
        show(&mut s);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        i18n::set_thread_language(language);
        crate::theme::install_look(&h.ctx);
        // Characters the UI font hasn't got (Japanese, Chinese,
        // Korean) from the system's fonts, as the app has them; a
        // box where the system hasn't any, rather than stopping.
        // (One for every scene: making it reads the system's fonts.)
        static FONTS: std::sync::OnceLock<
            std::sync::Arc<egui_system_font_provider::SystemFontProvider>,
        > = std::sync::OnceLock::new();
        h.ctx.add_font_provider(
            FONTS
                .get_or_init(|| {
                    std::sync::Arc::new(egui_system_font_provider::SystemFontProvider::new())
                })
                .clone(),
        );
        h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
        h.ctx.set_theme(egui::ThemePreference::Light);
        h.run_steps(4);
        h
    }

    fn check(language: Option<&str>) -> Vec<String> {
        let mut found = Vec::new();
        for (name, show) in scenes() {
            let h = scene(language, show);
            for p in problems(&h.output().shapes) {
                found.push(format!("{name}: {p}"));
            }
        }
        i18n::set_thread_language(None);
        found
    }

    /// It sees text cut off by what holds it, and text drawn over text.
    #[test]
    fn sees_text_that_doesnt_fit() {
        let mut h = Harness::builder()
            .with_size(Vec2::new(400.0, 200.0))
            .build_ui(|ui| {
                ui.allocate_ui(Vec2::new(60.0, 20.0), |ui| {
                    ui.set_clip_rect(ui.max_rect());
                    ui.add(egui::Label::new("A label much wider than sixty points").extend());
                });
                let at = egui::pos2(20.0, 120.0);
                let font = egui::FontId::proportional(13.0);
                let color = egui::Color32::BLACK;
                ui.painter().text(at, egui::Align2::LEFT_TOP, "Overlapping", font.clone(), color);
                ui.painter().text(at + Vec2::new(10.0, 2.0), egui::Align2::LEFT_TOP, "Words", font, color);
            });
        h.run();
        let found = problems(&h.output().shapes);
        assert!(found.iter().any(|p| p.starts_with("cut off: \"A label much")), "{found:?}");
        assert!(found.iter().any(|p| p.contains("on top of each other")), "{found:?}");
    }

    /// The pattern dialogs have three buttons in a row: each keeps clear of
    /// the next, however long its name is.
    #[test]
    fn the_pattern_dialogs_buttons_keep_apart() {
        use zigzag::i18n::tr;
        let dialogs: [(fn(&mut Studio), [&'static str; 3]); 2] = [
            (|s| s.show_pattern_dialog(true), ["Import SVG…", "Cancel", "Create on Canvas"]),
            (|s| s.show_pattern_dialog(false), ["Edit on Canvas", "Cancel", "Save"]),
        ];
        let mut tight = Vec::new();
        for code in std::iter::once(None).chain(i18n::LANGUAGES.iter().map(|l| Some(l.code))) {
            for (show, names) in dialogs {
                let h = scene(code, show);
                let at = names.map(|n| h.get_by_label(tr(n)).rect());
                for i in [0, 1] {
                    let gap = at[i + 1].left() - at[i].right();
                    if gap < 7.5 {
                        tight.push(format!("{code:?}: {gap:.0} from {:?} to {:?}", tr(names[i]), tr(names[i + 1])));
                    }
                }
            }
        }
        i18n::set_thread_language(None);
        assert!(tight.is_empty(), "{tight:#?}");
    }

    #[test]
    fn english_fits() {
        let found = check(None);
        assert!(found.is_empty(), "Text that doesn't fit, in English:\n{}", found.join("\n"));
    }

    #[test]
    fn translated_text_fits() {
        let found = check(Some(i18n::PSEUDO));
        assert!(
            found.is_empty(),
            "Text that doesn't fit when it's a third longer (ZIGZAG_LANG=qps):\n{}",
            found.join("\n")
        );
    }

    /// And in each real translation, as it is. (Each on a thread of its
    /// own, the language being the thread's: one after another they took
    /// longer than every other test together.)
    #[test]
    fn each_translation_fits() {
        let found: Vec<_> = std::thread::scope(|scope| {
            let checks: Vec<_> = i18n::LANGUAGES
                .iter()
                .map(|l| (l, scope.spawn(|| check(Some(l.code)))))
                .collect();
            checks.into_iter().map(|(l, c)| (l, c.join().unwrap())).collect()
        });
        for (l, found) in found {
            assert!(
                found.is_empty(),
                "Text that doesn't fit in {} (ZIGZAG_LANG={}):\n{}",
                l.name,
                l.code,
                found.join("\n")
            );
        }
    }
}
