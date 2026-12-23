//! The words in a picture of stitches, read by the computer's own text
//! reader: Vision on a Mac. (There's none to count on elsewhere yet, so
//! letters stay shapes there.)

use zigzag::document::{Picture, SeenText};

/// Whether there's a reader here.
pub(super) fn here() -> bool {
    #[cfg(target_os = "macos")]
    return objc2::runtime::AnyClass::get(c"VNRecognizeTextRequest").is_some();
    #[cfg(not(target_os = "macos"))]
    false
}

pub(super) fn read(picture: &Picture) -> Vec<SeenText> {
    #[cfg(target_os = "macos")]
    return vision(picture).unwrap_or_default();
    #[cfg(not(target_os = "macos"))]
    {
        let _ = picture;
        Vec::new()
    }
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
    use zigzag::geom::P;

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
