//! The words in a stitch file, read on this computer: from its needle
//! points by StitchLetter, a small model that comes with the app, and on a
//! Mac from a picture of them too, by Vision. (Each reads some that the
//! other doesn't.) With neither here, letters stay shapes.

use super::Readers;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};
use zigzag::document::{Needle, SewnText};
#[cfg(target_os = "macos")]
use zigzag::document::{Picture, SeenText};
use zigzag::geom::P;
use zigzag_letters::Engine;

/// What there is here to read words with.
pub(super) fn here() -> Readers {
    #[allow(unused_mut)]
    let mut readers = Readers { picture: None, stitches: model().map(|_| stitches as _) };
    #[cfg(target_os = "macos")]
    if objc2::runtime::AnyClass::get(c"VNRecognizeTextRequest").is_some() {
        readers.picture = Some(picture);
    }
    readers
}

/// StitchLetter's model, a file with its own license: in the Mac app's
/// Resources, or beside the program elsewhere; in a debug build, the source
/// tree's. (A fork's app has to leave it out, so it may not be there.)
fn model() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let by_exe = exe.parent()?;
    #[allow(unused_mut)]
    let mut places = vec![by_exe.join("../Resources/letters"), by_exe.join("letters")];
    // (Not in a release build: that would name the folder it was built in.)
    #[cfg(debug_assertions)]
    places.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("letters"));
    places.into_iter().map(|p| p.join("stitchletter.onnx")).find(|p| p.is_file())
}

/// The lines of text StitchLetter reads in needle points.
fn stitches(needles: &[Needle]) -> Vec<SewnText> {
    // (Kept once it's read: it's 3 MB.)
    static ENGINE: LazyLock<Option<Mutex<Engine>>> = LazyLock::new(|| {
        let engine = Engine::load(&model()?).inspect_err(|e| eprintln!("StitchLetter: {e:#}"));
        engine.ok().map(Mutex::new)
    });
    let Some(engine) = &*ENGINE else {
        return Vec::new();
    };
    // (One reading that fails loses its own words, not all the others'. The
    // engine keeps nothing from it.)
    let read = || engine.lock().unwrap_or_else(PoisonError::into_inner).read(needles).ok();
    let read = zigzag::design::caught(read).ok().flatten();
    read.unwrap_or_default()
        .into_iter()
        .map(|l| SewnText {
            guesses: l.guesses,
            baseline: l.baseline.iter().map(|p| P::new(p[0], p[1])).collect(),
            points: l.points,
        })
        .collect()
}

/// The text Vision reads in a picture.
#[cfg(target_os = "macos")]
fn picture(picture: &Picture) -> Vec<SeenText> {
    vision(picture).unwrap_or_default()
}

#[cfg(target_os = "macos")]
#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// Core Graphics' point.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

// SAFETY: laid out as CGPoint is on every 64-bit Mac.
#[cfg(target_os = "macos")]
unsafe impl objc2::Encode for Point {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

#[cfg(target_os = "macos")]
fn png(picture: &Picture) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, picture.width as u32, picture.height as u32);
    e.set_color(png::ColorType::Grayscale);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.write_header().ok()?.write_image_data(&picture.gray).ok()?;
    Some(out)
}

#[cfg(target_os = "macos")]
fn vision(picture: &Picture) -> Option<Vec<SeenText>> {
    use objc2::{
        class, msg_send,
        rc::{Allocated, Retained, autoreleasepool},
        runtime::{AnyClass, AnyObject},
    };
    use objc2_foundation::{NSArray, NSData, NSError, NSString};

    let png = png(picture)?;
    let (w, h) = (picture.width as f64, picture.height as f64);
    // SAFETY: selectors, argument types and ownership follow
    // VNRecognizeTextRequest.h, VNRequestHandler.h and VNObservation.h.
    // Everything read is copied out before the pool is drained.
    autoreleasepool(|_| unsafe {
        let class = AnyClass::get(c"VNRecognizeTextRequest")?;
        let request: Retained<AnyObject> = msg_send![class, new];
        // (Accurate: the fast one reads letters one by one, and few of
        // these.)
        let _: () = msg_send![&*request, setRecognitionLevel: 0isize];
        // Names and initials aren't in its dictionary.
        let _: () = msg_send![&*request, setUsesLanguageCorrection: false];
        let _: () = msg_send![&*request, setMinimumTextHeight: 0.012f32];
        let languages = ["en-US", "fr-FR", "de-DE", "es-ES", "it-IT", "pt-BR"].map(NSString::from_str);
        let languages = NSArray::from_retained_slice(&languages);
        let _: () = msg_send![&*request, setRecognitionLanguages: &*languages];
        let data = NSData::with_bytes(&png);
        let options: Retained<AnyObject> = msg_send![class!(NSDictionary), new];
        let alloc: Allocated<AnyObject> = msg_send![class!(VNImageRequestHandler), alloc];
        let handler: Retained<AnyObject> = msg_send![alloc, initWithData: &*data, options: &*options];
        let requests = NSArray::from_slice(&[&*request]);
        let mut error: *mut NSError = std::ptr::null_mut();
        let ok: bool = msg_send![&*handler, performRequests: &*requests, error: &mut error];
        if !ok {
            return None;
        }
        let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
        let mut out = Vec::new();
        for seen in results?.iter() {
            let top: Retained<NSArray<AnyObject>> = msg_send![&*seen, topCandidates: 3usize];
            let sure = match top.firstObject() {
                Some(t) => msg_send![&*t, confidence],
                None => 0.0f32,
            };
            let guesses = top
                .iter()
                .map(|t| {
                    let s: Retained<NSString> = msg_send![&*t, string];
                    s.to_string()
                })
                .collect();
            let corners: [Point; 4] = [
                msg_send![&*seen, topLeft],
                msg_send![&*seen, topRight],
                msg_send![&*seen, bottomRight],
                msg_send![&*seen, bottomLeft],
            ];
            // (Measured up from the bottom, from 0 to 1.)
            let corners = corners.map(|c| P::new(c.x * w, (1.0 - c.y) * h));
            out.push(SeenText { guesses, sure, corners });
        }
        Some(out)
    })
}
