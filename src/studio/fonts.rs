//! Lettering fonts beyond the computer's own: a few that come with the app
//! (in a `fonts` folder beside it), and the rest of zigzag.diy's catalogue,
//! downloaded the first time they're wanted and kept in ZigZag's settings
//! folder after that.
//!
//! The catalogue (`GET /v1/fonts`) lists each family's files at addresses
//! that never change, each with its SHA-256: a download is checked against
//! it before it's kept. The catalogue itself is kept too, so the font menu
//! still lists the whole of it offline (those not downloaded greyed out).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zigzag::formats::bx::BxFont;
use zigzag::svg::font_files;

use zigzag::{i18n::tr, tr};

pub use zigzag::cloud::fonts::*;

/// Where downloads and the catalogue are kept.
fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("ZIGZAG_FONT_CACHE") {
        return Some(PathBuf::from(d));
    }
    crate::dock::config_file("fonts")
}

/// Every font downloaded before, for lettering from the start (the bundled
/// ones the library finds itself). Called once at launch, before anything
/// is opened (see [`zigzag::svg::use_fonts`]).
pub fn use_kept_fonts() {
    if let Some(d) = cache_dir() {
        zigzag::svg::use_fonts(font_files(&d));
        zigzag::formats::bx::use_fonts(&zigzag::formats::bx::font_files(&bx_dir(&d)));
    }
}

/// Font files that can be added (the font menu's Add Fonts button, File ›
/// Open, a drop): Embrilliance's BX, and outline fonts.
pub const ADDABLE: [&str; 4] = ["bx", "ttf", "otf", "ttc"];

/// Whether a file is named as a font that can be added.
pub fn is_addable(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ADDABLE.contains(&e.to_ascii_lowercase().as_str()))
}

/// Why a font file can't be added, in words, by which kind of why it is
/// (many files' are counted: see `add_fonts`).
#[derive(Debug)]
pub(crate) enum Refused {
    /// A BX font made of shapes (see [`zigzag::formats::bx::is_native`]).
    Native(String),
    /// Not a font, or a damaged one.
    NotAFont(String),
    /// It couldn't be read, or copied.
    File(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Native(why) | Refused::NotAFont(why) | Refused::File(why) => f.write_str(why),
        }
    }
}

impl From<std::io::Error> for Refused {
    fn from(e: std::io::Error) -> Self {
        Refused::File(e.to_string())
    }
}

/// A face of an outline font: its family (as the font menu names it),
/// weight, and whether it's italic.
type Face = (String, u16, bool);

/// The faces in a font file's `bytes`. None in a file that isn't a font.
fn faces_of(bytes: Vec<u8>) -> Vec<Face> {
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(bytes);
    db.faces()
        .filter_map(|f| Some((f.families.first()?.0.clone(), f.weight.0, slanted(f))))
        .collect()
}

fn slanted(f: &usvg::fontdb::FaceInfo) -> bool {
    !matches!(f.style, usvg::fontdb::Style::Normal)
}

/// The faces lettering can use already (families in small letters).
pub(crate) fn faces_here() -> HashSet<Face> {
    zigzag::svg::fontdb()
        .faces()
        .flat_map(|f| f.families.iter().map(move |(fam, _)| (fam.to_lowercase(), f.weight.0, slanted(f))))
        .collect()
}

/// An outline font's file, read and copied to where ZigZag keeps them:
/// lettering can use it once it's registered ([`zigzag::svg::add_fonts`]).
pub(crate) struct KeptOutline {
    pub path: PathBuf,
    /// The copy was made now (it wasn't there, or an older one was).
    pub copied: bool,
    /// The families in it, and those of them with a face (a new weight or
    /// italic of one that's here counts) that wasn't here.
    pub families: Vec<String>,
    pub new: Vec<String>,
}

/// Read an outline font (TTF, OTF, TTC) and keep a copy in `dir`. `here`:
/// [`faces_here`].
pub(crate) fn keep_outline_font(dir: &Path, path: &Path, here: &HashSet<Face>) -> Result<KeptOutline, Refused> {
    let stem = path.file_stem().ok_or_else(|| Refused::NotAFont(tr("That isn't a font file").to_string()))?;
    let bytes = std::fs::read(path)?;
    // (Read before anything is written: a file that isn't a font mustn't
    // replace, then take away, a good one of the same name.)
    let faces = faces_of(bytes.clone());
    if faces.is_empty() {
        return Err(Refused::NotAFont(tr("ZigZag can't read it as a font").to_string()));
    }
    let (mut families, mut new) = (Vec::new(), Vec::new());
    for (fam, weight, italic) in &faces {
        push_name(&mut families, fam);
        if !here.contains(&(fam.to_lowercase(), *weight, *italic)) {
            push_name(&mut new, fam);
        }
    }
    let ext = path.extension().map_or("ttf".into(), |e| e.to_string_lossy());
    // (A face in common makes it another copy of the same font. A family
    // isn't enough: folders called Regular and Bold can each have a
    // font.ttf.)
    let (kept, same) = kept_path(dir, &stem.to_string_lossy(), &ext, &bytes, &|old| {
        faces_of(old).iter().any(|(f, w, i)| {
            faces.iter().any(|(fam, weight, italic)| f.eq_ignore_ascii_case(fam) && (w, i) == (weight, italic))
        })
    });
    if !same {
        std::fs::create_dir_all(dir)?;
        zigzag::safe_write::write(&kept, &bytes)?;
    }
    Ok(KeptOutline { path: kept, copied: !same, families, new })
}

/// Add `name` to `names`, unless it's among them.
pub(crate) fn push_name(names: &mut Vec<String>, name: &str) {
    if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        names.push(name.to_string());
    }
}

/// Where a font's copy is kept in `dir`: as STEM.EXT, in the place of an
/// older copy of it (`ours` tells one from its bytes), or beside another
/// font's as STEM-2, STEM-3…. And whether these very `bytes` are there.
fn kept_path(dir: &Path, stem: &str, ext: &str, bytes: &[u8], ours: &dyn Fn(Vec<u8>) -> bool) -> (PathBuf, bool) {
    let nth = |n: u32| match n {
        1 => dir.join(format!("{stem}.{ext}")),
        _ => dir.join(format!("{stem}-{n}.{ext}")),
    };
    for path in (1..1000).map(nth) {
        // (One that isn't there, or can't be read, is written over.)
        let Ok(old) = std::fs::read(&path) else {
            return (path, false);
        };
        let same = old == bytes;
        if same || ours(old) {
            return (path, same);
        }
    }
    (nth(1), false)
}

/// Add an outline font (TTF, OTF, TTC): a copy kept in `dir` (read at
/// launch with the downloaded ones), and lettering can use it from now on.
/// The families it adds (none if they were here already).
fn add_outline_font(dir: &Path, path: &Path) -> Result<Vec<String>, Refused> {
    let kept = keep_outline_font(dir, path, &faces_here())?;
    if kept.copied || !kept.new.is_empty() {
        zigzag::svg::add_fonts(std::slice::from_ref(&kept.path));
    }
    Ok(kept.new)
}

/// The folders in ZigZag's fonts folder that added fonts are kept in:
/// outline fonts, and BX ones.
pub(crate) fn added_dir(fonts: &Path) -> PathBuf {
    fonts.join("added")
}

pub(crate) fn bx_dir(fonts: &Path) -> PathBuf {
    fonts.join("bx")
}

/// Sanitize a BX font's display name into a safe cross-platform filename stem.
fn safe_bx_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    let upper = trimmed.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "" | "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if trimmed.is_empty() {
        "bx-font".to_string()
    } else if reserved {
        format!("bx-{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// Read an Embrilliance BX font (see [`zigzag::formats::bx`]): it and its
/// file's bytes.
pub(crate) fn read_bx_font(path: &Path) -> Result<(BxFont, Vec<u8>), Refused> {
    let bytes = std::fs::read(path)?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match BxFont::parse(&bytes, &stem) {
        Ok(font) => Ok((font, bytes)),
        Err(e) if zigzag::formats::bx::is_native(&e) => Err(Refused::Native(format!("{e:#}"))),
        Err(e) => Err(Refused::NotAFont(format!("{e:#}"))),
    }
}

/// Keep a copy of a BX font, read from `bytes`, in `dir`. It's named for
/// the font: added again, it's replaced.
pub(crate) fn keep_bx_font(dir: &Path, font: &BxFont, bytes: &[u8]) -> Result<(), Refused> {
    let stem = safe_bx_stem(&font.name);
    // (Two names can make the same file's: Lace 1/2 and Lace 1:2.)
    let (kept, same) = kept_path(dir, &stem, "bx", bytes, &|old| {
        BxFont::parse(&old, &stem).map_or(true, |f| f.name.eq_ignore_ascii_case(&font.name))
    });
    if !same {
        std::fs::create_dir_all(dir)?;
        zigzag::safe_write::write(&kept, bytes)?;
    }
    Ok(())
}

/// Add a BX font: a copy kept in `dir`, and lettering can use it from now
/// on (one of the same name is replaced).
fn add_bx_font(dir: &Path, path: &Path) -> Result<Arc<BxFont>, Refused> {
    let (font, bytes) = read_bx_font(path)?;
    keep_bx_font(dir, &font, &bytes)?;
    Ok(zigzag::formats::bx::insert_font(font))
}

/// Bytes at `url`, by curl (as the rest of the app reaches the network).
fn curl_get(url: &str) -> Result<Vec<u8>, String> {
    let mut c = std::process::Command::new(crate::teach::rehearse::program_quiet("curl"));
    crate::no_console(&mut c);
    let out = c
        .args(["--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https,http", "--proto-redir", "=https"])
        .args(["--connect-timeout", "20"])
        .args(["--max-time", "120", "--max-filesize", "40000000"])
        .args(["--user-agent", concat!("ZigZag/", env!("CARGO_PKG_VERSION"))])
        .arg(url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr)
            .trim()
            .trim_start_matches("curl: ")
            .to_string();
        return Err(if why.is_empty() {
            "no answer".into()
        } else {
            why
        });
    }
    Ok(out.stdout)
}

/// The font store as the desktop has it: its settings folder, zigzag.diy
/// (in ZigZag's own releases), and curl.
pub fn font_store() -> FontStore {
    let mut s = FontStore::default();
    s.dir = cache_dir();
    s.server = crate::share::server();
    s.fetch = curl_get;
    s
}

/// How long opening a design waits for its fonts before planning with a
/// stand-in (planned again when they come).
const HOLD: std::time::Duration = std::time::Duration::from_secs(8);

impl crate::app::Studio {
    /// The document's lettering fonts that another device can't get (see
    /// [`only_here`]).
    pub(crate) fn fonts_only_here(&self) -> Vec<String> {
        let named: Vec<String> = self.ed.doc.lettering_texts().into_iter().map(|t| t.0).collect();
        if named.is_empty() {
            return Vec::new();
        }
        let bundled: Vec<String> = zigzag::svg::bundled_font_dir()
            .map(|d| bundled_list(&d).into_iter().map(|b| b.0).collect())
            .unwrap_or_default();
        only_here(
            &named,
            &bundled,
            &self.font_store.catalogue,
            self.font_store.catalogue_known(),
        )
    }

    /// The fonts the document in front names that aren't here: downloaded
    /// from the catalogue if it has them, else said so. Called when a
    /// document is opened and when its tab comes to the front.
    pub(crate) fn check_document_fonts(&mut self) {
        let rec = self.session.rec;
        // (A design with no text asks nothing of the fonts: the computer's
        // are still being read in the background as the first one opens.)
        let texts = self.ed.doc.lettering_texts();
        if texts.is_empty() {
            self.font_store.stand_in.remove(&rec);
            return;
        }
        let mut named: Vec<String> = Vec::new();
        for (f, _) in &texts {
            if !named.iter().any(|n| n.eq_ignore_ascii_case(f)) {
                named.push(f.clone());
            }
        }
        let here = self.fonts_here();
        // Text with a character its font hasn't got: said.
        self.warn_missing_characters(&texts);
        let is_here = |f: &str| here.iter().any(|h| h.eq_ignore_ascii_case(f));
        // Fonts that arrived while this tab was at the back.
        if self
            .font_store
            .stand_in
            .get(&rec)
            .is_some_and(|was| was.iter().any(|f| is_here(f)))
        {
            self.reload_document_fonts();
        }
        let missing: Vec<String> = named.into_iter().filter(|f| !is_here(f)).collect();
        if missing.is_empty() {
            self.font_store.stand_in.remove(&rec);
            return;
        }
        self.font_store.stand_in.insert(rec, missing.clone());
        for f in missing {
            self.want_font(&f, true);
        }
    }

    /// Lettering was set in `font` (picked in a menu, or by an agent): if
    /// it isn't here, it's downloaded, and the lettering set again in it
    /// when it comes.
    pub(crate) fn lettering_font_used(&mut self, font: &str) {
        let here = self.fonts_here();
        if here.iter().any(|h| h.eq_ignore_ascii_case(font)) {
            // (Here, but has it every character that was typed?)
            let texts = self.ed.doc.lettering_texts();
            self.warn_missing_characters(&texts);
            return;
        }
        let rec = self.session.rec;
        let list = self.font_store.stand_in.entry(rec).or_default();
        if !list.iter().any(|f| f.eq_ignore_ascii_case(font)) {
            list.push(font.to_string());
        }
        self.font_store.reset.insert((rec, font.to_lowercase()));
        self.want_font(font, false);
    }

    /// Start downloading `font` if it isn't here (picked in the Add Text
    /// window, before there's lettering set in it).
    pub(crate) fn fetch_font_if_missing(&mut self, font: &str) {
        if !self.fonts_here().iter().any(|h| h.eq_ignore_ascii_case(font)) {
            self.font_store.want_catalogue();
            if self.font_store.fetch(font) {
                self.ws.status = tr!("Downloading the font {font}…", font = font);
            }
        }
    }

    /// Download `font` from the catalogue; or, when it isn't there (or
    /// can't be read), say so. `opening`: for a design just opened, whose
    /// planning waits a moment for it.
    fn want_font(&mut self, font: &str, opening: bool) {
        self.font_store.want_catalogue();
        if self.font_store.fetch(font) {
            if opening {
                self.font_store.hold_until = Some(std::time::Instant::now() + HOLD);
            }
            self.ws.status = tr!("Downloading the font {font}…", font = font);
        } else if self.font_store.catalogue_known() {
            self.warn_font_missing(font);
        } else {
            // (Looked up once the catalogue comes.)
            self.font_store.wanted.insert(font.to_string());
            if opening {
                self.font_store.hold_until = Some(std::time::Instant::now() + HOLD);
            }
        }
    }

    /// Say so in the status line (once a launch for each font and its
    /// characters) where text has a character its font lacks: it's drawn,
    /// and would sew, as the font's missing-character box (in a single-line
    /// font, usually nothing at all).
    /// `texts`: [`zigzag::document::Document::lettering_texts`].
    fn warn_missing_characters(&mut self, texts: &[(String, String)]) {
        for (font, text) in texts {
            let lacks = zigzag::svg::font_lacks(font, text);
            if lacks.is_empty() {
                continue;
            }
            let chars: String = lacks.iter().collect();
            if !self
                .font_store
                .warned
                .insert(format!("{}\u{0}{chars}", font.to_lowercase()))
            {
                continue;
            }
            let list = lacks
                .iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            self.ws.status = tr!(
                "{font} has no {list}: it's left blank, or as the font's empty box.",
                font = font,
                list = list
            );
        }
    }

    fn warn_font_missing(&mut self, font: &str) {
        if !self.font_store.warned.insert(font.to_lowercase()) {
            return;
        }
        self.ws.status =
            tr!("The font {font} isn't on this computer: a stand-in is shown.", font = font);
        self.font_store.warning = Some(FontWarning {
            family: font.to_string(),
            title: tr!("{font} isn't on this computer", font = font),
            body: tr!(
                "This design's lettering is set in {font}, which isn't installed here and \
                 isn't one ZigZag can download. It's shown, and would sew, in a stand-in \
                 font. Install {font} and open the design again to see it as it was made.",
                font = font
            ),
            retry: false,
        });
    }

    /// Whether planning waits for fonts the document in front is getting.
    pub(crate) fn fonts_hold_plan(&self) -> bool {
        self.font_store
            .hold_until
            .is_some_and(|t| std::time::Instant::now() < t)
            && self.font_store.stand_in.contains_key(&self.session.rec)
            && (self.font_store.busy() || !self.font_store.wanted.is_empty())
    }

    /// Add a font file (Add Fonts, File › Open, a drop): kept, in the font
    /// menu from now on, and lettering already set in it drawn in it. The
    /// text in hand is set in it. (Many at once: see `add_fonts`.)
    pub(crate) fn add_font_file(&mut self, path: &Path) {
        let added = match &self.font_store.dir {
            None => Err(Refused::File(tr("There's no folder to keep fonts in").to_string())),
            Some(d) if zigzag::formats::bx::is_bx(path) => {
                add_bx_font(&bx_dir(d), path).map(|f| vec![f.name.clone()])
            }
            Some(d) => add_outline_font(&added_dir(d), path),
        };
        match added {
            Ok(names) if names.is_empty() => {
                self.ws.status = tr!("{file} is in the font menu already.", file = path.display());
            }
            Ok(names) => {
                self.ws.status = tr!("Added the font “{name}”.", name = names.join(", "));
                self.fonts_added(&names);
                self.use_added_font(&names[0]);
            }
            Err(e) => {
                self.ws.status = tr!("Couldn't add the font {file}: {error}", file = path.display(), error = e);
            }
        }
    }

    /// Fonts were added: marked new in the menu, and lettering in them that
    /// was drawn in a stand-in is drawn again.
    pub(crate) fn fonts_added(&mut self, names: &[String]) {
        self.reload_document_fonts();
        self.lettering.added.extend(names.iter().cloned());
        self.lettering.font_menu = None;
    }

    /// Read the document in front again now that fonts it names are here,
    /// and set again what was set in them while they weren't (see
    /// [`FontStore::reset`]). Planned again on the next frame.
    fn reload_document_fonts(&mut self) {
        let rec = self.session.rec;
        let here = self.fonts_here();
        let is_here = |f: &str| here.iter().any(|h| h.eq_ignore_ascii_case(f));
        if let Err(e) = self.ed.doc.reload_fonts() {
            self.ws.status = tr!("Couldn't redraw the lettering: {error}", error = format!("{e:#}"));
            return;
        }
        let resets: Vec<String> = self
            .font_store
            .reset
            .iter()
            .filter(|(r, f)| *r == rec && is_here(f))
            .map(|(_, f)| f.clone())
            .collect();
        let mut changed = false;
        if !resets.is_empty() {
            let mut before: Option<Option<String>> = None;
            let mut any_reset = false;
            for i in 0..self.ed.doc.shapes.len() {
                let Some(spec) = self.ed.doc.lettering(i) else {
                    continue;
                };
                if resets.iter().any(|f| f.eq_ignore_ascii_case(&spec.font)) {
                    before.get_or_insert_with(|| self.ed.doc.to_svg_without_references().ok());
                    if self.ed.doc.set_lettering(i, &spec).is_ok() {
                        any_reset = true;
                    }
                }
            }
            if any_reset && let Some(before) = before && self.ed.doc.to_svg_without_references().ok() != before {
                changed = true;
            }
            self.font_store
                .reset
                .retain(|(r, f)| !(*r == rec && resets.contains(f)));
        }
        if changed {
            self.ed.modified = true;
        }
        let still: Vec<String> = self
            .font_store
            .stand_in
            .get(&rec)
            .map(|v| v.iter().filter(|f| !is_here(f)).cloned().collect())
            .unwrap_or_default();
        if still.is_empty() {
            self.font_store.stand_in.remove(&rec);
        } else {
            self.font_store.stand_in.insert(rec, still);
        }
        self.ed.stable = self.ed.doc.clone();
        self.ed.dirty = true;
    }

    /// Each frame: take in downloaded fonts and the catalogue, and redraw
    /// the lettering that was waiting on them.
    pub(crate) fn tick_fonts(&mut self, ctx: &eframe::egui::Context) {
        let arrived = self.font_store.poll();
        let any = arrived != Arrived::default();
        if arrived.catalogue {
            let wanted: Vec<String> = self.font_store.wanted.drain().collect();
            for f in wanted {
                self.want_font(&f, false);
            }
        }
        let rec = self.session.rec;
        let waiting_here = |s: &Self, f: &str| {
            s.font_store
                .stand_in
                .get(&rec)
                .is_some_and(|v| v.iter().any(|w| w.eq_ignore_ascii_case(f)))
        };
        if arrived.fonts.iter().any(|f| waiting_here(self, f)) {
            self.reload_document_fonts();
            self.ws.status = tr!("Downloaded {fonts}.", fonts = arrived.fonts.join(", "));
        }
        // (Only of a font the lettering still names: one tried on the way
        // to another is nobody's loss.)
        let named = if arrived.failed.is_empty() {
            Vec::new()
        } else {
            self.ed.doc.lettering_fonts()
        };
        for (f, why) in arrived.failed {
            if waiting_here(self, &f)
                && named.iter().any(|n| n.eq_ignore_ascii_case(&f))
                && self.font_store.warned.insert(f.to_lowercase())
            {
                self.ws.status =
                    tr!("Couldn't download the font {font}: a stand-in is shown.", font = f);
                self.font_store.warning = Some(FontWarning {
                    family: f.clone(),
                    title: tr!("Couldn't download {font}", font = f),
                    body: tr!(
                        "This lettering is set in {font}, which ZigZag couldn't download ({why}). \
                         It's shown, and would sew, in a stand-in font until {font} is here.",
                        font = f,
                        why = why
                    ),
                    retry: true,
                });
            }
        }
        if self.font_store.busy() || !self.font_store.wanted.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        // (What came in shows at once, a dialog included, which egui lays
        // out on its first frame and draws on the next: nothing else may
        // wake the window.)
        if any {
            ctx.request_repaint();
        }
    }

    /// The dialog about a font that can't be had.
    pub(crate) fn font_warning_window(&mut self, ctx: &eframe::egui::Context) {
        use crate::dialog;
        use eframe::egui;
        let Some(w) = self.font_store.warning.clone() else {
            return;
        };
        let (mut close, mut retry) = (false, false);
        dialog::show(ctx, egui::Id::unique("font-warning"), dialog::Place::Top, |ui| {
            dialog::heading(ui, &w.title);
            dialog::body(ui, &w.body);
            dialog::buttons(ui, |ui| {
                if w.retry {
                    retry = dialog::primary(ui, tr("Try Again"), true).clicked();
                    close = dialog::secondary(ui, tr("OK")).clicked();
                } else {
                    close = dialog::primary(ui, tr("OK"), true).clicked();
                }
                close |= ui.input(|i| {
                    i.key_pressed(egui::Key::Escape)
                        || (!w.retry && i.key_pressed(egui::Key::Enter))
                });
            });
        });
        if retry {
            self.font_store.warning = None;
            self.font_store.warned.remove(&w.family.to_lowercase());
            self.want_font(&w.family, false);
        } else if close {
            self.font_store.warning = None;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashMap;
    use serde_json::json;

    #[test]
    fn a_font_only_this_computer_has_is_named_and_shared_ones_are_not() {
        let cat = |f: &str| CatFont {
            family: f.into(),
            slug: f.to_lowercase(),
            category: "display".into(),
            license: "OFL".into(),
            embroidery: false,
            variants: Vec::new(),
        };
        let named: Vec<String> = ["Cooper Black", "lobster", "Hershey Sans", "Cooper Black", "Futura"]
            .map(String::from)
            .to_vec();
        let bundled = vec!["Hershey Sans".to_string()];
        let catalogue = vec![cat("Lobster")];
        assert_eq!(
            only_here(&named, &bundled, &catalogue, true),
            vec!["Cooper Black".to_string(), "Futura".to_string()]
        );
        // Not knowing the catalogue (offline), nothing is said.
        assert!(only_here(&named, &bundled, &catalogue, false).is_empty());
        let note = only_here_note(&["Cooper Black".into(), "Futura".into()]);
        assert!(note.contains("fonts only this computer has (Cooper Black and Futura)"), "{note}");
        assert!(only_here_note(&["Futura".into()]).contains("a font only"));
    }

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // (Over more than one block.)
        assert_eq!(
            sha256_hex(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    fn catalogue() -> Value {
        json!({"fonts": [
            {"family": "Lato", "slug": "lato", "category": "sans-serif", "license": "OFL-1.1",
             "variants": [
                {"style": "normal", "weight": 100, "url": "https://x/lato/1/100.ttf", "size": 1, "sha256": "a".repeat(64)},
                {"style": "normal", "weight": 400, "url": "https://x/lato/1/400.ttf", "size": 1, "sha256": "b".repeat(64)},
                {"style": "normal", "weight": 700, "url": "https://x/lato/1/700.ttf", "size": 1, "sha256": "c".repeat(64)},
                {"style": "normal", "weight": 900, "url": "https://x/lato/1/900.ttf", "size": 1, "sha256": "d".repeat(64)},
                {"style": "italic", "weight": 400, "url": "https://x/lato/1/400i.ttf", "size": 1, "sha256": "e".repeat(64)}
             ]},
            {"family": "Inter", "slug": "inter", "category": "sans-serif", "license": "OFL-1.1",
             "variants": [
                {"style": "normal", "weight": 400, "weights": [100, 900], "url": "https://x/inter/1/normal.ttf", "size": 1, "sha256": "f".repeat(64)}
             ]},
            {"family": "Bad", "slug": "../up", "variants": [
                {"style": "normal", "weight": 400, "url": "https://x/a.ttf", "sha256": "0".repeat(64)}]},
            {"family": "Plain", "slug": "plain", "variants": [
                {"style": "normal", "weight": 400, "url": "http://elsewhere/a.ttf", "sha256": "0".repeat(64)}]},
            {"family": "Run Script", "slug": "run-script", "category": "single-line", "variants": [
                {"style": "normal", "weight": 400, "url": "https://x/r.ttf", "sha256": "1".repeat(64)}]}
        ]})
    }

    #[test]
    fn the_catalogue_is_read_and_unsafe_entries_left_out() {
        let c = parse_catalogue(&catalogue());
        let names: Vec<&str> = c.iter().map(|f| f.family.as_str()).collect();
        // (A slug that would leave the folder, a file not over https.)
        assert_eq!(names, ["Lato", "Inter", "Run Script"]);
        assert!(c[2].embroidery && !c[0].embroidery);
        assert_eq!(c[1].variants[0].weights, Some((100, 900)));
    }

    #[test]
    fn only_the_regular_and_bold_files_are_fetched() {
        let c = parse_catalogue(&catalogue());
        let urls = |f: &CatFont| -> Vec<String> {
            files_to_fetch(f).iter().map(|v| v.url.clone()).collect()
        };
        // Lato's 400 and 700, and its italic (the nearest to bold italic
        // is the same file).
        assert_eq!(
            urls(&c[0]),
            [
                "https://x/lato/1/400.ttf",
                "https://x/lato/1/700.ttf",
                "https://x/lato/1/400i.ttf"
            ]
        );
        // A variable file covers both weights.
        assert_eq!(urls(&c[1]), ["https://x/inter/1/normal.ttf"]);
    }

    #[test]
    fn added_fonts_are_kept_and_what_isnt_one_is_refused() {
        let dir = scratch("added");
        // A file that isn't a font: refused, and not kept.
        let junk = dir.join("junk.ttf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&junk, b"not a font").unwrap();
        let kept = dir.join("kept");
        assert!(add_outline_font(&kept, &junk).is_err());
        assert!(!kept.join("junk.ttf").exists());
        assert!(add_bx_font(&kept, &junk).is_err());
        // A font: kept, and lettering can use it.
        let src = zigzag::svg::bundled_font_dir().unwrap();
        let ttf = font_files(&src).into_iter().next().unwrap();
        assert!(add_outline_font(&kept, &ttf).is_ok());
        assert!(kept.join(ttf.file_name().unwrap()).is_file());
        // A BX font, where the free ones are (see `zigzag::formats::bx`).
        if let Some(samples) = std::env::var_os("ZIGZAG_BX_SAMPLES") {
            let f = add_bx_font(&kept, &Path::new(&samples).join("Textured Font.bx")).unwrap();
            assert!(kept.join("Textured Font.bx").is_file());
            assert!(zigzag::formats::bx::names().contains(&f.name));
        }
        assert!(is_addable(Path::new("a.BX")) && is_addable(Path::new("b.otf")));
        assert!(!is_addable(Path::new("c.pes")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zigzag-fonts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_download_is_kept_only_when_its_hash_matches() {
        let dir = scratch("hash");
        let body = b"font bytes".to_vec();
        let font = CatFont {
            family: "Test".into(),
            slug: "test".into(),
            category: String::new(),
            license: String::new(),
            embroidery: false,
            variants: vec![Variant {
                style: "normal".into(),
                weight: 400,
                weights: None,
                url: "https://x/test/1/400.ttf".into(),
                size: 10,
                sha256: sha256_hex(&body),
            }],
        };
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let good = |_: &str| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(body.clone())
        };
        let files = fetch_family(&dir, &font, &good).unwrap();
        assert_eq!(std::fs::read(&files[0]).unwrap(), body);
        // Kept: the second time nothing is downloaded.
        assert_eq!(fetch_family(&dir, &font, &good).unwrap(), files);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // A file that doesn't match is refused and not kept.
        let _ = std::fs::remove_dir_all(&dir);
        let bad = |_: &str| Ok(b"something else".to_vec());
        assert!(fetch_family(&dir, &font, &bad).is_err());
        assert!(font_files(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A font no computer has: Hershey Sans (bundled) under another
    /// name, the name changed in place in its name table.
    pub(crate) fn renamed_font(to: &str) -> Vec<u8> {
        // (As long as the name it replaces, so nothing moves.)
        assert_eq!(to.len(), "Hershey Sans".len());
        let short = to.replace(' ', "");
        let mut b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/hershey-sans.ttf"))
            .unwrap();
        let swap = |b: &mut Vec<u8>, from: &[u8], to: &[u8]| {
            let mut n = 0;
            let mut i = 0;
            while i + from.len() <= b.len() {
                if &b[i..i + from.len()] == from {
                    b[i..i + from.len()].copy_from_slice(to);
                    n += 1;
                }
                i += 1;
            }
            n
        };
        let utf16 = |t: &str| -> Vec<u8> { t.encode_utf16().flat_map(|u| u.to_be_bytes()).collect() };
        let mut n = swap(&mut b, b"Hershey Sans", to.as_bytes());
        n += swap(&mut b, b"HersheySans", short.as_bytes());
        n += swap(&mut b, &utf16("Hershey Sans"), &utf16(to));
        n += swap(&mut b, &utf16("HersheySans"), &utf16(&short));
        assert!(n >= 4);
        b
    }

    fn studio_with(dir: &Path, files: HashMap<String, Vec<u8>>) -> (crate::app::Studio, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut s = crate::app::Studio::with_file(None, None);
        s.font_store = FontStore::default();
        s.font_store.dir = Some(dir.to_path_buf());
        s.font_store.get = Some({
                let calls = calls.clone();
                std::sync::Arc::new(move |url: &str| {
                    if !url.ends_with("/v1/fonts") {
                        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    files
                        .iter()
                        .find(|(k, _)| url.ends_with(k.as_str()))
                        .map(|(_, v)| v.clone())
                        .ok_or_else(|| "404".to_string())
                })
            });
        (s, calls)
    }

    fn wait_for_fonts(s: &mut crate::app::Studio) {
        let ctx = eframe::egui::Context::default();
        for _ in 0..500 {
            s.tick_fonts(&ctx);
            if !s.font_store.busy() && s.font_store.wanted.is_empty() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the fonts never came");
    }

    #[test]
    fn a_design_in_a_font_not_here_gets_it_and_is_drawn_in_it() {
        let dir = scratch("open");
        let font = renamed_font("Hershey Tset");
        let cat = json!({"fonts": [{
            "family": "Hershey Tset", "slug": "hershey-tset", "category": "single-line",
            "license": "Hershey", "variants": [{"style": "normal", "weight": 400,
                "url": "https://x/v1/fonts/hershey-tset/h1/400.ttf",
                "size": font.len(), "sha256": sha256_hex(&font)}]}]})
        .to_string();
        let files = HashMap::from([
            ("/v1/fonts".to_string(), cat.into_bytes()),
            ("/400.ttf".to_string(), font.clone()),
        ]);
        let (mut s, calls) = studio_with(&dir, files);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="hello_fill" x="4" y="28" font-family="Hershey Tset" font-size="21" fill="#000000">Hi</text></svg>"##;
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        // Not here: drawn in a stand-in (an ordinary font's areas).
        assert!(matches!(doc.shapes[0].geometry, zigzag::svg::Geometry::Fill { .. }));
        s.set_document(doc);
        // Planning waits for it a moment.
        assert!(s.fonts_hold_plan());
        wait_for_fonts(&mut s);
        // Downloaded once, checked, kept, and the design drawn in it: a
        // single-line font's lines.
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(matches!(s.ed.doc.shapes[0].geometry, zigzag::svg::Geometry::Stroke { .. }));
        assert!(s.ed.dirty, "planned again");
        assert!(!s.ed.modified, "opening it changed nothing");
        assert!(s.font_store.warning.is_none());
        let kept = font_files(&dir);
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(&kept[0]).unwrap(), font);
        // The catalogue is kept for offline, and the menu has the font as
        // here now, marked as made for embroidery.
        assert!(dir.join("catalogue.json").is_file());
        let menu = s.fonts();
        let item = menu.iter().find(|i| i.name == "Hershey Tset").unwrap();
        assert_eq!((item.have, item.embroidery), (Have::Here, true));
        // Opened again: nothing more to download.
        let doc = zigzag::document::Document::from_svg(svg, "t", None).unwrap();
        s.set_document(doc);
        wait_for_fonts(&mut s);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_set_in_a_font_still_downloading_is_set_again_once_it_comes() {
        let dir = scratch("pick");
        let font = renamed_font("Hershey Pikk");
        let cat = json!({"fonts": [{
            "family": "Hershey Pikk", "slug": "hershey-pikk", "category": "single-line",
            "variants": [{"style": "normal", "weight": 400,
                "url": "https://x/v1/fonts/hershey-pikk/h1/400.ttf",
                "size": font.len(), "sha256": sha256_hex(&font)}]}]})
        .to_string();
        let files = HashMap::from([
            ("/v1/fonts".to_string(), cat.into_bytes()),
            ("/400.ttf".to_string(), font),
        ]);
        let (mut s, calls) = studio_with(&dir, files);
        let spec = zigzag::document::TextSpec {
            // (A capital alone: the size set is the capitals' height.)
            text: "H".into(),
            font: "Hershey Pikk".into(),
            kind: zigzag::params::Kind::Run,
            ..Default::default()
        };
        let i = s.add_lettering(&spec, (0.0, 0.0)).unwrap();
        let uid = s.ed.doc.shapes[i].uid;
        wait_for_fonts(&mut s);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let i = s.ed.doc.shapes.iter().position(|x| x.uid == uid).unwrap();
        assert!(matches!(s.ed.doc.shapes[i].geometry, zigzag::svg::Geometry::Stroke { .. }));
        // Its size worked out in the font itself: capitals as tall as set.
        let b = zigzag::svg::shapes_bounds(&s.ed.doc.shapes[i..=i]);
        assert!((b.height() / 10.0 - spec.size_mm).abs() < 0.15, "{}", b.height());
        assert!(s.font_store.reset.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn satin_text_picked_into_a_single_line_font_to_download_is_sewn_as_a_run() {
        let dir = scratch("pick-run");
        let font = renamed_font("Hershey Ruun");
        let cat = json!({"fonts": [{
            "family": "Hershey Ruun", "slug": "hershey-ruun", "category": "single-line",
            "embroidery": true,
            "variants": [{"style": "normal", "weight": 400,
                "url": "https://x/v1/fonts/hershey-ruun/h1/400.ttf",
                "size": font.len(), "sha256": sha256_hex(&font)}]}]})
        .to_string();
        let files = HashMap::from([
            ("/v1/fonts".to_string(), cat.into_bytes()),
            ("/400.ttf".to_string(), font),
        ]);
        let (mut s, _) = studio_with(&dir, files);
        let i = s.add_lettering(&zigzag::document::TextSpec::default(), (0.0, 0.0)).unwrap();
        let uid = s.ed.doc.shapes[i].uid;
        assert_eq!(s.ed.doc.shapes[i].params.kind, Some(zigzag::params::Kind::Satin));
        // The menu, once the catalogue is in (it lists the font): picked
        // from it.
        let ctx = eframe::egui::Context::default();
        let mut menu = s.fonts();
        for _ in 0..500 {
            if menu.iter().any(|f| f.name == "Hershey Ruun") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.tick_fonts(&ctx);
            menu = s.fonts();
        }
        assert!(menu.iter().any(|f| f.name == "Hershey Ruun" && f.embroidery));
        let mut spec = s.ed.doc.lettering(i).unwrap();
        spec.font = "Hershey Ruun".into();
        crate::lettering::picked_font(&mut spec, "", &menu);
        s.update_lettering(i, &spec).unwrap();
        wait_for_fonts(&mut s);
        // Drawn in it once it came, and still a run (not the satin it
        // was, read back from the file as it was before the pick).
        let i = s.ed.doc.shapes.iter().position(|x| x.uid == uid).unwrap();
        assert!(s.ed.doc.shapes[i].is_single_line());
        assert_eq!(s.ed.doc.shapes[i].params.kind, Some(zigzag::params::Kind::Run));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_font_newer_than_the_kept_catalogue_is_waited_for_not_warned_about() {
        let dir = scratch("newer");
        let font = renamed_font("Hershey Nuuw");
        // The copy kept from last time doesn't have it; the server does.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("catalogue.json"), r#"{"fonts": []}"#).unwrap();
        let cat = json!({"fonts": [{
            "family": "Hershey Nuuw", "slug": "hershey-nuuw", "category": "single-line",
            "variants": [{"style": "normal", "weight": 400,
                "url": "https://x/v1/fonts/hershey-nuuw/h1/400.ttf",
                "size": font.len(), "sha256": sha256_hex(&font)}]}]})
        .to_string();
        let files = HashMap::from([
            ("/v1/fonts".to_string(), cat.into_bytes()),
            ("/400.ttf".to_string(), font),
        ]);
        let (mut s, calls) = studio_with(&dir, files);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="hello_fill" x="4" y="28" font-family="Hershey Nuuw" font-size="21">Hi</text></svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        assert!(s.font_store.warning.is_none(), "warned before the server answered");
        wait_for_fonts(&mut s);
        assert!(s.font_store.warning.is_none());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(matches!(s.ed.doc.shapes[0].geometry, zigzag::svg::Geometry::Stroke { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_font_nobody_has_is_said_so() {
        let dir = scratch("nowhere");
        let files = HashMap::from([("/v1/fonts".to_string(), b"{\"fonts\": []}".to_vec())]);
        let (mut s, _) = studio_with(&dir, files);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="hello_fill" x="4" y="28" font-family="'No Such Font Anywhere', serif" font-size="21">Hi</text></svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        wait_for_fonts(&mut s);
        let w = s.font_store.warning.clone().expect("a warning");
        assert_eq!(w.family, "No Such Font Anywhere");
        assert!(!w.retry);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_with_a_character_its_font_lacks_is_said_so_once() {
        let dir = scratch("lacks");
        let files = HashMap::from([("/v1/fonts".to_string(), b"{\"fonts\": []}".to_vec())]);
        let (mut s, _) = studio_with(&dir, files);
        let svg = |text: &str| {
            format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="hello_fill" x="4" y="28" font-family="Hershey Sans" font-size="21">{text}</text></svg>"##)
        };
        // Every character there: nothing to say.
        s.set_document(zigzag::document::Document::from_svg(&svg("Mom's"), "t", None).unwrap());
        assert!(s.font_store.warning.is_none());
        // A curly apostrophe Hershey Sans hasn't got: said in the status
        // line, no dialog, and the letters stay Hershey's lines.
        s.set_document(zigzag::document::Document::from_svg(&svg("Mom\u{2019}s"), "t", None).unwrap());
        assert!(s.font_store.warning.is_none());
        assert_eq!(s.ws.status, "Hershey Sans has no \u{2019}: it's left blank, or as the font's empty box.");
        assert!(s.ed.doc.shapes[0].is_single_line());
        // Once: not again for the same font and character.
        s.ws.status.clear();
        s.set_document(zigzag::document::Document::from_svg(&svg("Dad\u{2019}s"), "t", None).unwrap());
        assert!(s.ws.status.is_empty(), "{}", s.ws.status);
        // A design with no text asks nothing of the fonts.
        let plain = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="40mm" viewBox="0 0 40 40"><rect x="5" y="5" width="30" height="30" fill="#c33"/></svg>"##;
        let doc = zigzag::document::Document::from_svg(plain, "t", None).unwrap();
        assert!(doc.lettering_texts().is_empty());
        s.set_document(doc);
        assert!(s.font_store.warning.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_that_fails_is_said_so_and_can_be_tried_again() {
        let dir = scratch("fails");
        let cat = json!({"fonts": [{"family": "Gone Font", "slug": "gone-font", "variants": [
            {"style": "normal", "weight": 400, "url": "https://x/gone.ttf", "sha256": "0".repeat(64)}]}]});
        let files = HashMap::from([("/v1/fonts".to_string(), cat.to_string().into_bytes())]);
        let (mut s, _) = studio_with(&dir, files);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40"><text id="hello_fill" x="4" y="28" font-family="Gone Font" font-size="21">Hi</text></svg>"##;
        s.set_document(zigzag::document::Document::from_svg(svg, "t", None).unwrap());
        wait_for_fonts(&mut s);
        let w = s.font_store.warning.clone().expect("a warning");
        assert_eq!(w.family, "Gone Font");
        assert!(w.retry);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_menu_lists_the_catalogue_with_what_is_not_here_marked() {
        let mut store = FontStore::default();
        store.dir = Some(scratch("menu"));
        store.set_catalogue(&catalogue());
        let menu = store.menu(&["Arial".to_string(), "inter".to_string()]);
        let rows: Vec<(&str, Have, bool)> = menu
            .iter()
            .map(|i| (i.name.as_str(), i.have, i.embroidery))
            .collect();
        assert_eq!(
            rows,
            [
                ("Arial", Have::Here, false),
                // (Here already, by another spelling: listed once.)
                ("inter", Have::Here, false),
                ("Lato", Have::Download, false),
                ("Run Script", Have::Download, true),
            ]
        );
    }
}
