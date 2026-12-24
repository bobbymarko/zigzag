//! Trace Image's persistent settings. The document owns the images and
//! frame. No paths, model downloads or external URLs are read from an SVG.
use super::*;
use crate::palettes::Source;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use zigzag::document::{Document, SavedTrace, references::embedded_raster_data};

#[derive(serde::Serialize, serde::Deserialize)]
struct Recipe {
    mode: Mode,
    shape: TraceOptions,
    edits: ImageEdits,
    chart: Option<String>,
    palette: Option<String>,
    model: Option<String>,
    mask_method: Option<String>,
    no_subject: bool,
    cleanup: Option<MaskOptions>,
    drawing: bool,
    lines: lines::Settings,
    threshold: f64,
    satin: bool,
    satin_mm: f64,
    photo_background: bool,
    photo_angle: f64,
    photo_spacing: f64,
    contrast: f64,
    dark: bool,
    tolerance: f64,
}

fn bytes(source: &str) -> Result<Vec<u8>> {
    let data = embedded_raster_data(source).context("Missing embedded image")?;
    if data.bytes().any(|c| c.is_ascii_whitespace()) {
        return Ok(STANDARD.decode(data.split_ascii_whitespace().collect::<String>())?);
    }
    Ok(STANDARD.decode(data)?)
}

/// The preview worker keeps the soft mask ready both for cleanup and for
/// saving. Neither moving a slider nor pressing Apply runs the codec again.
#[derive(Default)]
pub(super) struct Foreground {
    pub raw: OnceLock<Result<Option<Vec<u8>>, String>>,
    pub encoded: OnceLock<Arc<str>>,
}

impl Foreground {
    pub fn missing(&self) -> bool {
        self.raw.get().is_none() && self.encoded.get().is_none()
    }

    pub fn prepare(&self, size: (u32, u32)) -> Result<()> {
        if let Some(uri) = self.encoded.get() {
            if self.raw.get().is_none() {
                let alpha = decode_mask(uri, size)?;
                let _ = self.raw.set(Ok(Some(alpha)));
            }
        } else if let Some(Ok(Some(alpha))) = self.raw.get() {
            let _ = self.encoded.set(encode_mask(alpha, size)?);
        }
        Ok(())
    }
}

fn encode_mask(alpha: &[u8], (w, h): (u32, u32)) -> Result<Arc<str>> {
    ensure!(
        u64::from(w) * u64::from(h) == alpha.len() as u64,
        "Invalid mask length"
    );
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, w, h);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(alpha)?;
    writer.finish()?;
    let mut uri = String::from("data:image/png;base64,");
    STANDARD.encode_string(data, &mut uri);
    Ok(uri.into())
}

fn decode_mask(uri: &str, size: (u32, u32)) -> Result<Vec<u8>> {
    let data = bytes(uri)?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(data)).read_info()?;
    let info = reader.info();
    ensure!(
        (info.width, info.height) == size && info.animation_control.is_none(),
        "Invalid saved mask size"
    );
    // Early 0.1.23 files used the same gray value in R, G and B.
    let stride = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::Rgba => 4,
        _ => anyhow::bail!("Unsupported trace mask format"),
    };
    ensure!(
        info.bit_depth == png::BitDepth::Eight,
        "Invalid saved mask depth"
    );
    let n = reader.output_buffer_size().context("Invalid saved mask")?;
    let mut out = vec![0; n];
    reader.next_frame(&mut out)?;
    if stride == 4 {
        for i in 0..n / 4 {
            out[i] = out[4 * i];
        }
        out.truncate(n / 4);
        out.shrink_to_fit();
    }
    Ok(out)
}

impl TraceUi {
    fn saved(&self, studio: &Studio) -> Result<SavedTrace> {
        let mut shape = self.opts.clone();
        let (chart, palette) = match self.threads {
            Some(Source::Chart(b)) => (Some(b.id().to_string()), None),
            Some(Source::Mine(i)) => {
                shape.threads = studio.trace_threads(Source::Mine(i));
                (None, studio.palettes.mine.get(i).map(|p| p.name.clone()))
            }
            None => (None, None),
        };
        let raw = self.mask.raw.get().and_then(|r| r.as_ref().ok());
        let mask = self.mask.encoded.get().cloned();
        ensure!(
            !matches!(raw, Some(Some(_))) || mask.is_some(),
            "Missing trace mask"
        );
        let recipe = Recipe {
            mode: self.mode,
            shape,
            edits: self.edits,
            chart,
            palette,
            model: self.models.explicit_model().map(str::to_owned),
            mask_method: raw.map(|_| self.models.mask_method().to_owned()),
            no_subject: matches!(raw, Some(None)),
            cleanup: self.cleanup,
            drawing: self.drawing,
            lines: self.line_settings.clone(),
            threshold: self.threshold,
            satin: self.satin,
            satin_mm: self.satin_mm,
            photo_background: self.flash.remove_background,
            photo_angle: self.flash.angle,
            photo_spacing: self.flash.spacing_mm,
            contrast: self.flash.contrast,
            dark: self.flash.dark_fabric,
            tolerance: self.flash.background_tolerance,
        };
        Ok(SavedTrace {
            original: self
                .original_uri
                .get()
                .context("Missing trace picture")?
                .clone(),
            mask,
            settings: format!("v=1;json={}", serde_json::to_string(&recipe)?),
        })
    }

    pub(super) fn place(
        &self,
        d: &mut Document,
        made: &Made,
        saved: SavedTrace,
    ) -> Result<Vec<usize>> {
        if let Some((_, rev)) = &self.editing {
            ensure!(
                *rev == d.rev(),
                "The design changed while the trace was open"
            );
        }
        let added = match made {
            Made::Shapes(trace) => d.add_svg(&trace.svg, Default::default())?,
            Made::Photo(_) => {
                let src = self.source().context("Missing photo")?;
                let flash = src.photo_options(&self.want().flash);
                let picture = if Arc::ptr_eq(&src.image, &self.image) {
                    saved.original.clone()
                } else {
                    embedded(&[], &src.image)
                };
                vec![d.add_photo(
                    picture,
                    (flash.width_mm, flash.width_mm * self.aspect),
                    (0., 0.),
                    &flash.params(),
                    flash.thread,
                )?]
            }
        };
        d.keep_trace(
            &added,
            saved,
            self.editing.as_ref().map(|(id, _)| id.as_str()),
        )
    }
}

impl Studio {
    pub(super) fn apply_trace(&mut self, t: &TraceUi, made: &Made) -> Result<()> {
        let saved = t.saved(self)?;
        // Its parts are ordinary objects from the start, to select and edit
        // one by one. Converting is a step of its own, so one Undo has the
        // trace back, linked to its picture. (A photo is one object, with
        // settings of its own: it stays linked.)
        let parts = matches!(made, Made::Shapes(_));
        match t.target {
            Target::Open => {
                let mut doc = Document::empty();
                doc.name = t.name.clone();
                doc.settings.hoop = self.hoop_dims();
                doc.settings.hoop_preset = self.ed.doc.settings.hoop_preset.clone();
                doc.settings.set_hoop_shape(self.ed.doc.settings.hoop().shape);
                let added = t.place(&mut doc, made, saved)?;
                let id = added.first().and_then(|&i| doc.trace_id(i)).map(str::to_owned);
                self.open_document(doc);
                if let Some(id) = id.filter(|_| parts) {
                    self.convert_trace(&id);
                    self.set_selection(&[]);
                }
            }
            Target::Place => {
                let mut added = Vec::new();
                self.structural(|d| {
                    added = t.place(d, made, saved)?;
                    Ok(())
                })?;
                let id = added.first().and_then(|&i| self.ed.doc.trace_id(i)).map(str::to_owned);
                self.set_selection(&added);
                if let Some(id) = id.filter(|_| parts) {
                    self.convert_trace(&id);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn edit_trace(&mut self, index: usize) {
        if let Err(e) = self.reopen_trace(index) {
            self.ws.status = tr!("Couldn't open the trace: {error}", error = format!("{e:#}"));
        }
    }

    fn reopen_trace(&mut self, index: usize) -> Result<()> {
        ensure!(self.trace.is_none(), "A trace is already open");
        let doc = &self.ed.doc;
        let id = doc.trace_id(index).context("Trace not found")?.to_owned();
        let rev = doc.rev();
        let saved = doc.saved_trace(&id)?;
        let recipe: Recipe = serde_json::from_str(
            saved
                .settings
                .strip_prefix("v=1;json=")
                .context("Unsupported trace settings")?,
        )?;
        let original = bytes(&saved.original)?;
        let shape = &doc.shapes[index];
        let photo = shape
            .photo
            .as_ref()
            .map(|_| (FlashOptions::of(&shape.params), shape.color));
        let threads = recipe
            .chart
            .as_deref()
            .and_then(crate::threads::Brand::from_id)
            .map(Source::Chart)
            .or_else(|| {
                self.palettes
                    .mine
                    .iter()
                    .position(|p| {
                        Some(&p.name) == recipe.palette.as_ref() && p.colors == recipe.shape.threads
                    })
                    .map(Source::Mine)
            });
        ensure!(
            (0.5..=2000.).contains(&recipe.shape.width_mm)
                && recipe.shape.colors <= 10
                && (0.0..=100.).contains(&recipe.shape.detail)
                && (0.0..=10.).contains(&recipe.shape.speckle_mm)
                && (0.3..=5.).contains(&recipe.shape.line_width_mm)
                && zigzag::photo::SPACING_MM.contains(&recipe.photo_spacing),
            "Invalid trace settings"
        );
        let name = tr("Edit Trace").to_string();
        self.open_image_bytes(Path::new(&name), name.clone(), original, Target::Place);
        let mut t = self.trace.take().context("Invalid trace image")?;
        let (w, h) = t.image.size();
        if let Some([x, y, r, b]) = recipe.edits.crop {
            ensure!(x < r && y < b && r <= w && b <= h, "Invalid trace crop");
        }
        let _ = t.original_uri.set(saved.original);
        t.bytes = None;
        t.editing = Some((id, rev));
        t.mode = recipe.mode;
        t.opts = recipe.shape;
        t.initial_width = t.opts.width_mm;
        t.threads = threads;
        t.edits = recipe.edits;
        t.set_crop(recipe.edits.crop);
        t.models = models::Models::new(recipe.model.as_deref());
        if saved.mask.is_some() || recipe.no_subject {
            t.models.restored_model = recipe.model;
        }
        t.models.restored_method = recipe.mask_method.clone();
        t.cleanup = recipe.cleanup;
        if let Some(uri) = saved.mask {
            let _ = t.mask.encoded.set(uri);
        } else if recipe.no_subject {
            let _ = t.mask.raw.set(Ok(None));
        }
        t.drawing = recipe.drawing;
        t.line_settings = recipe.lines;
        t.threshold = recipe.threshold;
        t.satin = recipe.satin;
        t.satin_mm = recipe.satin_mm;
        t.flash.remove_background = recipe.photo_background;
        t.flash.angle = recipe.photo_angle;
        t.flash.spacing_mm = recipe.photo_spacing;
        t.flash.contrast = recipe.contrast;
        t.flash.dark_fabric = recipe.dark;
        t.flash.background_tolerance = recipe.tolerance;
        // The Stitch panel may have changed the sewing settings since placement.
        if let Some((flash, color)) = photo {
            t.flash.angle = flash.angle;
            t.flash.spacing_mm = flash.spacing_mm;
            t.flash.contrast = flash.contrast;
            t.flash.dark_fabric = flash.dark_fabric;
            if !flash.dark_fabric {
                t.flash.thread = color;
            }
            if recipe.mask_method.is_none() {
                t.flash.remove_background = flash.remove_background;
                if flash.remove_background {
                    t.flash.background_tolerance = flash.background_tolerance;
                }
            }
        }
        self.trace = Some(t);
        Ok(())
    }

    pub(crate) fn convert_trace(&mut self, id: &str) {
        let mut added = Vec::new();
        match self.structural(|d| {
            added = d.convert_trace(id)?;
            Ok(())
        }) {
            Ok(()) => self.set_selection(&added),
            Err(e) => self.ws.status = format!("{e:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grayscale_masks_preserve_soft_edges_and_reuse_the_encoded_source() {
        let mask = Foreground::default();
        let alpha: Vec<_> = (0..=255).collect();
        mask.raw.set(Ok(Some(alpha.clone()))).unwrap();
        mask.prepare((16, 16)).unwrap();
        let uri = mask.encoded.get().unwrap().clone();
        let data = bytes(&uri).unwrap();
        let reader = png::Decoder::new(std::io::Cursor::new(data))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().color_type, png::ColorType::Grayscale);
        assert_eq!(reader.info().bit_depth, png::BitDepth::Eight);
        assert!(decode_mask(&uri, (16, 15)).is_err());
        mask.prepare((16, 16)).unwrap();
        assert!(Arc::ptr_eq(&uri, mask.encoded.get().unwrap()));
        let reopened = Foreground::default();
        reopened.encoded.set(uri.clone()).unwrap();
        assert!(!reopened.missing());
        reopened.prepare((16, 16)).unwrap();
        assert_eq!(reopened.raw.get().unwrap(), &Ok(Some(alpha)));
        assert!(Arc::ptr_eq(&uri, reopened.encoded.get().unwrap()));
    }

    #[test]
    fn reads_earlier_rgba_masks() {
        let png = vectorcraft_trace::Raster::from_fn(3, 1, |x, _| {
            let a = [0, 72, 255][x as usize];
            [a, a, a, 255]
        })
        .encode_png();
        let uri = format!("data:image/png;base64,{}", STANDARD.encode(png));
        assert_eq!(decode_mask(&uri, (3, 1)).unwrap(), [0, 72, 255]);
    }
}
