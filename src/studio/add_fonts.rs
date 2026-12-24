//! Many fonts added at once: several files picked or dropped together, or a
//! folder with every font in it and in the folders inside. They're read and
//! copied off the window's thread (a folder can hold hundreds), then the
//! document in front is read again once, and the status line says once what
//! came of them all.
//!
//! One file by itself is added by `Studio::add_font_file`, which also sets
//! the text in hand in it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crate::app::Studio;
use crate::fonts::{self, Refused, push_name};
use zigzag::formats::bx;
use zigzag::{i18n::tr, tr, trn};

/// What Add Fonts asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum From {
    #[default]
    Files,
    Folder,
}

/// Fonts being added off the window's thread.
pub(crate) struct Adding {
    answer: mpsc::Receiver<Outcome>,
    /// Asked for meanwhile: added after these, and told of with them.
    next: Vec<PathBuf>,
}

/// What came of adding them: fonts by name, files by their names.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Outcome {
    pub added: Vec<String>,
    /// In the font menu before.
    pub here: Vec<String>,
    /// BX fonts called what another is, with other letters: left out
    /// (lettering knows a font by its name).
    pub same_name: Vec<String>,
    /// BX fonts made of shapes.
    pub native: Vec<String>,
    /// Not fonts, or damaged ones.
    pub not_fonts: Vec<String>,
    /// Files and folders that couldn't be read or copied, and why the
    /// first of them couldn't.
    pub failed: Vec<String>,
    pub why: String,
    /// Folders with no fonts in them.
    pub empty: Vec<String>,
}

impl Outcome {
    fn refused(&mut self, path: &Path, why: Refused) {
        let name = name_of(path);
        match why {
            Refused::Native(_) => self.native.push(name),
            Refused::NotAFont(_) => self.not_fonts.push(name),
            Refused::File(why) => {
                if self.failed.is_empty() {
                    self.why = why;
                }
                self.failed.push(name);
            }
        }
    }

    /// It all in a line, what matters most first (a narrow window cuts the
    /// end off).
    pub(crate) fn said(&self) -> String {
        let mut said = Vec::new();
        match self.added.as_slice() {
            [] => {}
            [name] => said.push(tr!("Added the font “{name}”.", name = name)),
            many => said.push(trn!("Added {n} font.", "Added {n} fonts.", n = many.len())),
        }
        if !self.native.is_empty() {
            said.push(trn!(
                "Couldn't read {n} native BX font.",
                "Couldn't read {n} native BX fonts.",
                n = self.native.len()
            ));
            // (Embrilliance keeps them to itself, but not what's sewn with
            // them.)
            said.push(tr("Type your text in Embrilliance, export it as a PES and open that here.").into());
        }
        if !self.not_fonts.is_empty() {
            said.push(trn!(
                "Couldn't read {n} file as a font: {files}.",
                "Couldn't read {n} files as fonts: {files}.",
                n = self.not_fonts.len(),
                files = few(&self.not_fonts)
            ));
        }
        if !self.failed.is_empty() {
            said.push(tr!("Couldn't add {files}: {error}.", files = few(&self.failed), error = self.why));
        }
        if !self.same_name.is_empty() {
            said.push(trn!(
                "Left out {n} font with another's name: {files}.",
                "Left out {n} fonts with another's name: {files}.",
                n = self.same_name.len(),
                files = few(&self.same_name)
            ));
        }
        if !self.here.is_empty() {
            said.push(trn!(
                "{n} font was in the font menu already.",
                "{n} fonts were in the font menu already.",
                n = self.here.len()
            ));
        }
        if said.is_empty() {
            said.push(tr!("No BX, TTF or OTF fonts in {folder}.", folder = few(&self.empty)));
        }
        said.join(" ")
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The first few of `names`, and how many more there are.
fn few(names: &[String]) -> String {
    const FEW: usize = 3;
    if names.len() <= FEW {
        return names.join(", ");
    }
    tr!("{files} and {n} more", files = names[..FEW].join(", "), n = names.len() - FEW)
}

/// Every font file `paths` name: files as they are, and what's in the
/// folders and the folders inside those.
fn files_of(paths: &[PathBuf], out: &mut Outcome) -> Vec<PathBuf> {
    // (Not the `._Font.bx` a Mac leaves beside each file it writes to a USB
    // stick or a zip: named as a font, and not one.)
    let wanted = |p: &Path| fonts::is_addable(p) && !name_of(p).starts_with('.');
    let mut files = Vec::new();
    for p in paths {
        if !p.is_dir() {
            files.push(p.clone());
            continue;
        }
        if let Err(e) = std::fs::read_dir(p) {
            out.refused(p, e.into());
            continue;
        }
        let found = zigzag::svg::files_in(p, &wanted);
        if found.is_empty() {
            out.empty.push(name_of(p));
        }
        files.extend(found);
    }
    // (A folder, and a file in it, picked together.)
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(f.clone()));
    files
}

/// Add every font in `paths`, files and folders, copied into ZigZag's
/// `fonts` folder. They're registered together, once they're all copied:
/// the font menu is made again once, not for each.
fn add_all(fonts: &Path, paths: &[PathBuf], out: &mut Outcome) {
    let files = files_of(paths, out);
    let (added_dir, bx_dir) = (fonts::added_dir(fonts), fonts::bx_dir(fonts));
    let here = fonts::faces_here();
    let mut outline: Vec<PathBuf> = Vec::new();
    // BX fonts by name, in small letters.
    let mut stitched: HashMap<String, bx::BxFont> = HashMap::new();
    for file in &files {
        if !bx::is_bx(file) {
            match fonts::keep_outline_font(&added_dir, file, &here) {
                Ok(kept) => {
                    if (kept.copied || !kept.new.is_empty()) && !outline.contains(&kept.path) {
                        outline.push(kept.path);
                    }
                    for name in &kept.new {
                        push_name(&mut out.added, name);
                    }
                    for name in &kept.families {
                        push_name(&mut out.here, name);
                    }
                }
                Err(why) => out.refused(file, why),
            }
            continue;
        }
        let (font, bytes) = match fonts::read_bx_font(file) {
            Ok(read) => read,
            Err(why) => {
                out.refused(file, why);
                continue;
            }
        };
        let key = font.name.to_lowercase();
        if let Some(first) = stitched.get(&key) {
            // (The same font twice is one font: nothing to say.)
            if first.glyphs != font.glyphs {
                out.same_name.push(name_of(file));
            }
            continue;
        }
        if let Err(why) = fonts::keep_bx_font(&bx_dir, &font, &bytes) {
            out.refused(file, why);
            continue;
        }
        let known = bx::font(&font.name).is_some_and(|f| f.glyphs == font.glyphs);
        push_name(if known { &mut out.here } else { &mut out.added }, &font.name);
        stitched.insert(key, font);
    }
    // (A family that got a new weight was added, not here already.)
    out.here.retain(|h| !out.added.iter().any(|a| a.eq_ignore_ascii_case(h)));
    zigzag::svg::add_fonts(&outline);
    for font in stitched.into_values() {
        bx::insert_font(font);
    }
}

impl Studio {
    /// Add Fonts in the font menu: files, or a folder of them, to add.
    pub(crate) fn ask_add_fonts(&mut self, from: From) {
        use crate::file_dialog::{Request, Then};
        let req = match from {
            From::Files => Request::open()
                .filter(tr("Fonts"), &fonts::ADDABLE)
                .filter(tr("BX fonts"), &["bx"]),
            From::Folder => Request::folder(),
        };
        self.file_dialog(req.several(), Then::AddFonts);
    }

    /// Add these font files, and the ones in these folders. A file by
    /// itself is added at once, and the text in hand set in it.
    pub(crate) fn add_fonts(&mut self, paths: Vec<PathBuf>) {
        if let [path] = paths.as_slice()
            && !path.is_dir()
        {
            return self.add_font_file(path);
        }
        match &mut self.adding_fonts {
            _ if paths.is_empty() => {}
            Some(adding) => adding.next.extend(paths),
            None => self.start_adding(paths, Outcome::default()),
        }
    }

    fn start_adding(&mut self, paths: Vec<PathBuf>, so_far: Outcome) {
        let Some(dir) = self.font_store.dir.clone() else {
            self.ws.status =
                tr!("Couldn't add the fonts: {error}", error = tr("There's no folder to keep fonts in"));
            return;
        };
        let (tx, answer) = mpsc::channel();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let mut out = so_far;
            add_all(&dir, &paths, &mut out);
            let _ = tx.send(out);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.ws.status = tr("Adding fonts…").to_string();
        self.adding_fonts = Some(Adding { answer, next: Vec::new() });
    }

    /// Each frame: say what came of the fonts being added, once they are.
    pub(crate) fn poll_adding_fonts(&mut self) {
        // (The document is read again with them: not under a drag, or a
        // dialog previewing in it.)
        if self.adding_fonts.is_none() || self.mid_gesture_own() {
            return;
        }
        let Some(adding) = &mut self.adding_fonts else {
            return;
        };
        let done = match adding.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            done => done,
        };
        let next = std::mem::take(&mut adding.next);
        self.adding_fonts = None;
        match done {
            Ok(so_far) if !next.is_empty() => self.start_adding(next, so_far),
            Ok(out) => {
                self.ws.status = out.said();
                if !out.added.is_empty() {
                    self.fonts_added(&out.added);
                }
            }
            Err(_) => {
                self.ws.status =
                    tr!("Couldn't add the fonts: {error}", error = tr("it stopped before it was done"));
                if !next.is_empty() {
                    self.start_adding(next, Outcome::default());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::tests::{renamed_font, scratch};
    use zigzag::document::TextSpec;

    /// A BX font of the stitch-based kind called `name`: an H, `tall` units
    /// high (see `zigzag::formats::bx` for the file).
    fn bx_font(name: &str, tall: i16) -> Vec<u8> {
        use std::io::Write;
        let u32s = |to: &mut Vec<u8>, all: &[u32]| all.iter().for_each(|v| to.extend(v.to_le_bytes()));
        let entry = |to: &mut Vec<u8>, name: &[u8], value: &[u8]| {
            to.extend((name.len() as u32).to_le_bytes());
            to.extend(name);
            to.extend((value.len() as u32).to_le_bytes());
            to.extend(value);
        };
        // One letter's stitches: a jump to its foot, up, across, down.
        let (dx, dy) = ([-100i16, 0, 200, 0], [0i16, tall, 0, -tall]);
        let mut letters = Vec::new();
        u32s(&mut letters, &[1, 2, 2, 4, 0, 0, 0, 0, 2, 0, 0, 0]);
        dx.iter().chain(&dy).for_each(|v| letters.extend(v.to_le_bytes()));
        // Its baseline (0, the 17th number of what follows the record).
        letters.extend(b"IDMDTL");
        u32s(&mut letters, &[1]);
        entry(&mut letters, b"Expanded\0", b"\0");
        letters.extend([0u8; 2 + 18 * 4]);
        // Its index, its file's name and its key.
        letters.extend(b"IDMDTL");
        u32s(&mut letters, &[4]);
        entry(&mut letters, b"treeitem\0", b"\0");
        entry(&mut letters, b"index\0", &0u32.to_le_bytes());
        entry(&mut letters, b"file\0", b"\t\t\tH.pes\t\0");
        entry(&mut letters, b"key\0", b"HU\0");
        let mut packed = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best());
        packed.write_all(&letters).unwrap();
        let packed = packed.finish().unwrap();
        let mut file = b"BX001".to_vec();
        file.extend(b"installName\0");
        u32s(&mut file, &[name.len() as u32 + 1]);
        file.extend(name.as_bytes());
        file.push(0);
        file.extend(b"BRITONLEAPDIG003\0");
        u32s(&mut file, &[letters.len() as u32]);
        file.extend(&packed[4..]);
        file
    }

    /// One made of shapes, as far as it's looked at: no packed letters.
    fn native_bx() -> Vec<u8> {
        b"BX001installName\0\x06\0\0\0Shape\0 and its shapes".to_vec()
    }

    /// The font as its family's bold: the weight in its OS/2 table.
    fn bold(mut font: Vec<u8>) -> Vec<u8> {
        let entry = font.windows(4).position(|w| w == b"OS/2").unwrap();
        let table = u32::from_be_bytes(font[entry + 8..entry + 12].try_into().unwrap()) as usize;
        font[table + 4..table + 6].copy_from_slice(&700u16.to_be_bytes());
        font
    }

    fn write(path: PathBuf, bytes: &[u8]) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// A test's own folder, gone with it.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A studio that keeps its fonts in a folder of its own, and a folder
    /// to add fonts from.
    fn studio(name: &str) -> (Studio, PathBuf, Scratch) {
        let dir = scratch(name);
        let mut s = Studio::with_file(None, None);
        s.font_store.dir = Some(dir.join("kept"));
        (s, dir.join("from"), Scratch(dir))
    }

    fn wait(s: &mut Studio) {
        for _ in 0..1000 {
            s.poll_adding_fonts();
            if s.adding_fonts.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the fonts were never added");
    }

    fn kept(s: &Studio) -> Vec<String> {
        let dir = s.font_store.dir.clone().unwrap();
        zigzag::svg::files_in(&dir, &|_| true)
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn several_files_are_added_with_one_message_and_the_text_in_hand_left_as_it_is() {
        let (mut s, from, _dir) = studio("several");
        let i = s.add_lettering(&TextSpec { text: "Hi".into(), ..TextSpec::default() }, (0.0, 0.0)).unwrap();
        s.set_selection(&[i]);
        let was = s.ed.doc.lettering(i).unwrap();
        let undo = s.ed.undo.len();
        let files = vec![
            write(from.join("Several One.bx"), &bx_font("Several One", 300)),
            write(from.join("Several Two.bx"), &bx_font("Several Two", 300)),
            write(from.join("three.ttf"), &renamed_font("Hershey Sevr")),
        ];
        s.add_fonts(files.clone());
        // Off the window's thread, and said so.
        assert_eq!(s.ws.status, "Adding fonts…");
        wait(&mut s);
        assert_eq!(s.ws.status, "Added 3 fonts.");
        assert_eq!(kept(&s), ["added/three.ttf", "bx/Several One.bx", "bx/Several Two.bx"]);
        let menu = s.fonts();
        for name in ["Several One", "Several Two", "Hershey Sevr"] {
            assert!(menu.iter().any(|f| f.name == name && f.new), "{name}");
        }
        assert_eq!(s.ed.doc.lettering(i).unwrap(), was);
        assert_eq!(s.ed.undo.len(), undo);
        // Added again: nothing's new, and nothing's kept twice.
        s.add_fonts(files);
        wait(&mut s);
        assert_eq!(s.ws.status, "3 fonts were in the font menu already.");
        assert_eq!(kept(&s).len(), 3);
    }

    #[test]
    fn a_file_by_itself_is_what_the_text_in_hand_is_set_in() {
        let (mut s, from, _dir) = studio("single");
        let i = s.add_lettering(&TextSpec { text: "H".into(), ..TextSpec::default() }, (0.0, 0.0)).unwrap();
        s.set_selection(&[i]);
        s.add_fonts(vec![write(from.join("Single Bx.bx"), &bx_font("Single Bx", 300))]);
        assert!(s.adding_fonts.is_none());
        assert_eq!(s.ws.status, "Added the font “Single Bx”.");
        assert_eq!(s.ed.doc.lettering(i).unwrap().font, "Single Bx");
        assert_eq!(kept(&s), ["bx/Single Bx.bx"]);
    }

    #[test]
    fn a_folder_is_searched_with_the_folders_in_it() {
        let (mut s, from, _dir) = studio("nested");
        write(from.join("Nested Top.bx"), &bx_font("Nested Top", 300));
        write(from.join("scripts/large/Nested Deep.BX"), &bx_font("Nested Deep", 300));
        // (Two folders' files of one name, two weights of one family or
        // not: they're all kept.)
        write(from.join("a/font.ttf"), &renamed_font("Hershey Nesa"));
        write(from.join("a/bold/font.ttf"), &bold(renamed_font("Hershey Nesa")));
        write(from.join("b/font.ttf"), &renamed_font("Hershey Nesb"));
        // Not fonts: a readme, and what a Mac leaves beside each file on a
        // USB stick.
        write(from.join("Read me.txt"), b"hello");
        write(from.join("scripts/._Nested Deep.bx"), b"\0\x05\x16\x07");
        s.add_fonts(vec![from]);
        wait(&mut s);
        assert_eq!(s.ws.status, "Added 4 fonts.");
        assert_eq!(
            kept(&s),
            ["added/font-2.ttf", "added/font-3.ttf", "added/font.ttf", "bx/Nested Deep.bx", "bx/Nested Top.bx"]
        );
        let here = s.fonts_here();
        for name in ["Nested Top", "Nested Deep", "Hershey Nesa", "Hershey Nesb"] {
            assert!(here.iter().any(|f| f == name), "{name}");
        }
    }

    #[test]
    fn what_cant_be_read_is_counted_and_the_rest_added() {
        let (mut s, from, _dir) = studio("unreadable");
        write(from.join("Good One.bx"), &bx_font("Unread Good", 300));
        write(from.join("Shapes A.bx"), &native_bx());
        write(from.join("Shapes B.bx"), &native_bx());
        write(from.join("Broken.ttf"), b"not a font");
        write(from.join("Broken.bx"), b"not one either");
        s.add_fonts(vec![from]);
        wait(&mut s);
        assert_eq!(
            s.ws.status,
            "Added the font “Unread Good”. \
             Couldn't read 2 native BX fonts. \
             Type your text in Embrilliance, export it as a PES and open that here. \
             Couldn't read 2 files as fonts: Broken.bx, Broken.ttf."
        );
        assert_eq!(kept(&s), ["bx/Unread Good.bx"]);
    }

    #[test]
    fn fonts_of_one_name_are_one_font_and_a_different_one_is_said_so() {
        let (mut s, from, dir) = studio("duplicate");
        write(from.join("1/Twice.bx"), &bx_font("Same Named", 300));
        write(from.join("2/Twice (1).bx"), &bx_font("Same Named", 300));
        s.add_fonts(vec![from.clone()]);
        wait(&mut s);
        assert_eq!(s.ws.status, "Added the font “Same Named”.");
        assert_eq!(kept(&s), ["bx/Same Named.bx"]);
        // Another font by that name in the folder: the first stays.
        write(from.join("3/Other.bx"), &bx_font("same named", 500));
        s.add_fonts(vec![from]);
        wait(&mut s);
        assert_eq!(
            s.ws.status,
            "Left out 1 font with another's name: Other.bx. 1 font was in the font menu already."
        );
        assert_eq!(bx::font("Same Named").unwrap().cap, 300.0);
        // Two names that make one file's name: both are kept.
        let from = dir.0.join("files");
        write(from.join("a.bx"), &bx_font("Slash 1/2", 300));
        write(from.join("b.bx"), &bx_font("Slash 1:2", 300));
        s.add_fonts(vec![from]);
        wait(&mut s);
        assert_eq!(s.ws.status, "Added 2 fonts.");
        assert_eq!(kept(&s), ["bx/Same Named.bx", "bx/Slash 1_2-2.bx", "bx/Slash 1_2.bx"]);
    }

    #[test]
    fn a_folder_with_no_fonts_is_said_so_and_one_dropped_meanwhile_is_added_after() {
        let (mut s, from, _dir) = studio("empty");
        write(from.join("designs/rose.pes"), b"#PES");
        s.add_fonts(vec![from.join("designs")]);
        wait(&mut s);
        assert_eq!(s.ws.status, "No BX, TTF or OTF fonts in designs.");
        // Asked for while others are being added: told of together.
        write(from.join("x/Queue One.bx"), &bx_font("Queue One", 300));
        write(from.join("y/Queue Two.bx"), &bx_font("Queue Two", 300));
        s.add_fonts(vec![from.join("x")]);
        s.add_fonts(vec![from.join("y")]);
        wait(&mut s);
        assert_eq!(s.ws.status, "Added 2 fonts.");
    }

    #[test]
    fn many_names_are_cut_short() {
        let named = |n: usize| (1..=n).map(|i| format!("{i}.ttf")).collect::<Vec<_>>();
        assert_eq!(few(&named(3)), "1.ttf, 2.ttf, 3.ttf");
        assert_eq!(few(&named(5)), "1.ttf, 2.ttf, 3.ttf and 2 more");
        let out = Outcome { failed: named(200), why: "disk full".into(), ..Outcome::default() };
        assert_eq!(out.said(), "Couldn't add 1.ttf, 2.ttf, 3.ttf and 197 more: disk full.");
    }

    /// Embrilliance's own free fonts (see `zigzag::formats::bx`'s tests).
    #[test]
    fn a_folder_of_embrilliance_fonts_is_added() {
        let Some(dir) = std::env::var_os("ZIGZAG_BX_SAMPLES") else {
            eprintln!("ZIGZAG_BX_SAMPLES not set: skipped");
            return;
        };
        let (mut s, _, _dir) = studio("samples");
        s.add_fonts(vec![PathBuf::from(dir)]);
        wait(&mut s);
        assert!(!kept(&s).is_empty());
        assert!(!s.ws.status.contains("Couldn't"), "{}", s.ws.status);
    }
}
