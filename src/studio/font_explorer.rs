//! Compare installed lettering in isolation. Opening, searching and previewing
//! never mutate the document. Only Use Font commits a change.
mod preview;

use crate::app::Studio;
use crate::canvas::{self, View};
use crate::cloth_view::{self, Ground};
use crate::fonts::{FontItem, Have};
use crate::icons::Icon;
use crate::preview_zoom::PreviewZoom;
use crate::{dialog, theme, units};
use eframe::egui::{self, Align, Align2, FontId, Rect, Sense, TextureHandle, Vec2, pos2, vec2};
use preview::{Sample, Worker};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc;
use zigzag::document::{Settings, TextSpec};
use zigzag::params::Params;
use zigzag::svg::{self, FontLike};
use zigzag::{i18n::tr, tr};

const REQUEST: &str = "explore-fonts";
const KEEP: usize = 48;

pub(crate) fn request(ui: &egui::Ui, uid: Option<usize>) {
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::unique(REQUEST), uid));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    row: usize,
    style: usize,
    height: u64,
    revision: u64,
}

struct Row {
    font: FontItem,
    search: String,
    styles: [bool; 4],
    style: usize,
    height: f64,
    category: Option<Category>,
    /// The text's font, that isn't on this computer: drawn in a stand-in.
    missing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    All,
    Serif,
    Sans,
    Script,
    Display,
    Mono,
    Embroidery,
}

impl Category {
    fn known(s: &str) -> Option<Self> {
        Some(match s {
            "serif" => Self::Serif,
            "sans" | "sans-serif" => Self::Sans,
            "handwriting" | "script" => Self::Script,
            "display" => Self::Display,
            "monospace" => Self::Mono,
            _ => return None,
        })
    }

    fn local(name: &str) -> Option<Self> {
        Some(match svg::font_like(name)? {
            FontLike::Serif => Self::Serif,
            FontLike::Sans => Self::Sans,
            FontLike::Mono => Self::Mono,
            FontLike::Script => Self::Script,
        })
    }
}

struct Picture {
    texture: TextureHandle,
    outline: Option<std::sync::Arc<zigzag::document::lettering::thumbnail::Thumbnail>>,
    width: f64,
    height: f64,
}

struct Detail {
    design: zigzag::design::Design,
    generation: u64,
}

struct Previews {
    visible: Vec<Key>,
    first_row: usize,
    ahead: Vec<Key>,
    quick: Worker<preview::Thumbnail, preview::Pass>,
    full: Worker<zigzag::design::Design>,
    pictures: VecDeque<(Key, Option<Picture>)>,
    details: Vec<(Key, Option<Detail>)>,
}

impl Previews {
    fn new(ctx: &egui::Context) -> Self {
        Self {
            visible: Vec::new(),
            first_row: 0,
            ahead: Vec::new(),
            quick: Worker::new(ctx, preview::thumbnail),
            full: Worker::new(ctx, preview::plan),
            pictures: VecDeque::new(),
            details: Vec::new(),
        }
    }

    fn poll(&mut self, ctx: &egui::Context, revision: u64, shown: &[Key]) {
        while let Some((key, image)) = self.quick.take() {
            if key.revision != revision {
                continue;
            }
            let picture = image.map(|t| Picture {
                texture: ctx.load_texture(
                    "lettering sample",
                    t.image,
                    egui::TextureOptions::LINEAR,
                ),
                outline: t.outline,
                width: t.width_mm,
                height: t.height_mm,
            });
            self.pictures.retain(|(k, _)| *k != key);
            self.pictures.push_front((key, picture));
            self.pictures.truncate(KEEP);
        }
        self.details.retain(|(k, _)| shown.contains(k));
        while let Some((key, design)) = self.full.take() {
            if !shown.contains(&key) {
                continue;
            }
            self.details.push((
                key,
                design.map(|design| Detail {
                    design,
                    // Both panes may finish on the same frame. Give
                    // each its own mesh even when switching back to Single.
                    generation: ctx.cumulative_frame_nr().wrapping_mul(2)
                        + u64::from(shown.first() != Some(&key)),
                }),
            ));
        }
    }
}

pub(crate) struct Explorer {
    tab: usize,
    uid: Option<usize>,
    base: TextSpec,
    params: Option<Params>,
    settings: Settings,
    fonts: std::sync::Arc<[FontItem]>,
    rows: Vec<Row>,
    chosen: usize,
    other: Option<usize>,
    active_right: bool,
    zoom: [PreviewZoom; 2],
    word: String,
    revision: u64,
    search: String,
    category: Category,
    show_incompatible: bool,
    /// Whether each font has the preview text's letters, as it's found out.
    supported: Vec<Option<bool>>,
    checking: Option<mpsc::Receiver<(usize, bool)>>,
    classifying: Option<mpsc::Receiver<(usize, Option<Category>)>>,
    classified: bool,
    previews: Option<Previews>,
    changed_at: f64,
    /// How much of the room the preview takes (`Prefs::font_preview_share`),
    /// and how tall it was when the bar below it was taken hold of.
    share: Option<f32>,
    split_from: f32,
    /// The rows listed, how far they're scrolled, and the row at the top
    /// with how much of it is past it: kept there while others come and go.
    listed: Vec<usize>,
    scroll: f32,
    anchor: (usize, f32),
}

/// How tall a font is in the list.
const ROW: f32 = 70.;

/// The preview and the list share this much less than the room they're in:
/// what's between them, which is dragged to make one taller.
const SPLIT: f32 = 8.;
/// The least either is made: the preview's controls and a line of
/// stitches, and two fonts of the list.
const PREVIEW_MIN: f32 = 126.;
const LIST_MIN: f32 = 140.;

/// How tall the preview is in `area`, for the share of it asked for.
fn preview_height(area: f32, share: Option<f32>) -> f32 {
    match share {
        Some(share) => (area * share).clamp(PREVIEW_MIN, (area - SPLIT - LIST_MIN).max(PREVIEW_MIN)),
        None => (area * 0.38).clamp(PREVIEW_MIN, 210.),
    }
}

impl Studio {
    pub(crate) fn open_font_explorer(&mut self) {
        let uid = if self.lettering.new.is_some() {
            None
        } else {
            self.sel_index()
                .filter(|&i| self.ed.doc.is_lettering(i))
                .map(|i| self.ed.doc.shapes[i].uid)
        };
        self.explore(uid);
    }

    fn explore(&mut self, uid: Option<usize>) {
        let (base, params) = if let Some(uid) = uid {
            let Some(i) = self.ed.doc.shapes.iter().position(|s| s.uid == uid) else {
                return;
            };
            let spec = self
                .lettering
                .edit
                .as_ref()
                .filter(|(u, _)| *u == uid)
                .map(|(_, s)| s.clone())
                .or_else(|| self.ed.doc.lettering(i));
            let Some(spec) = spec else { return };
            (spec, Some(self.ed.doc.shapes[i].params.clone()))
        } else {
            (
                self.lettering
                    .new
                    .clone()
                    .unwrap_or_else(|| self.new_text_spec()),
                None,
            )
        };
        let fonts = self.fonts();
        let catalogue: HashMap<_, _> = self
            .font_store
            .catalogue
            .iter()
            .filter_map(|f| Category::known(&f.category).map(|c| (f.family.as_str(), c)))
            .collect();
        let db = svg::fontdb();
        let mut styles = HashMap::new();
        for f in db.faces() {
            let index = usize::from(f.weight.0 >= 600)
                + 2 * usize::from(f.style != usvg::fontdb::Style::Normal);
            for (name, _) in &f.families {
                styles.entry(name.as_str()).or_insert([false; 4])[index] = true;
            }
        }
        // A variable font is one face, listed at its usual weight, that's
        // drawn at any its file covers. (Only where a family has no other
        // face for the weight: it means opening the file.)
        for f in db.faces() {
            let italic = 2 * usize::from(f.style != usvg::fontdb::Style::Normal);
            let lacks = |s: &[bool; 4]| s[italic] != s[italic + 1];
            if f.families.iter().any(|(n, _)| styles.get(n.as_str()).is_some_and(lacks))
                && let Some((lightest, heaviest)) = weights(&db, f.id)
            {
                for (name, _) in &f.families {
                    if let Some(s) = styles.get_mut(name.as_str()) {
                        s[italic] |= lightest < 600.0;
                        s[italic + 1] |= heaviest >= 600.0;
                    }
                }
            }
        }
        let wanted = usize::from(base.bold) + 2 * usize::from(base.italic);
        let mut rows = Vec::new();
        for item in fonts.iter().filter(|f| f.have == Have::Here) {
            let mut available = styles
                .get(item.name.as_str())
                .copied()
                .unwrap_or([false; 4]);
            if item.bx || !available.contains(&true) {
                available = [true, false, false, false];
            }
            // (The text's own font keeps the style it has, whatever its
            // files say: opening this and choosing it changes nothing.)
            if item.name == base.font {
                available[wanted] = true;
            }
            let style = [wanted, wanted & 2, wanted & 1, 0, 1, 2, 3]
                .into_iter()
                .find(|&s| available[s])
                .unwrap();
            let category =
                catalogue
                    .get(item.name.as_str())
                    .copied()
                    .or(match item.name.as_str() {
                        "Dancing Script" | "Cookie" | "Satisfy" | "Yellowtail" | "Sacramento" => {
                            Some(Category::Script)
                        }
                        "Graduate" | "Bebas Neue" | "Righteous" | "Staatliches" => {
                            Some(Category::Display)
                        }
                        _ => None,
                    });
            // Apply the BX digitizer's default once. Subsequent edits to
            // the field are authoritative for both the sample and Use Font.
            let height = if item.bx && item.name != base.font {
                let mut spec = base.clone();
                spec.font.clone_from(&item.name);
                crate::lettering::picked_font(&mut spec, &base.font, std::slice::from_ref(item));
                spec.size_mm
            } else {
                base.size_mm
            };
            rows.push(Row {
                font: item.clone(),
                search: item.name.to_lowercase(),
                styles: available,
                style,
                height,
                category,
                missing: false,
            });
        }
        if rows.is_empty() {
            return;
        }
        // The text's font isn't here: it's listed all the same, so it's
        // kept unless another is picked.
        if !rows.iter().any(|r| r.font.name == base.font) {
            let mut styles = [false; 4];
            styles[wanted] = true;
            rows.push(Row {
                font: fonts.iter().find(|f| f.name == base.font).cloned().unwrap_or_else(|| FontItem {
                    name: base.font.clone(),
                    have: Have::Download,
                    embroidery: false,
                    bx: false,
                    new: false,
                }),
                search: base.font.to_lowercase(),
                styles,
                style: wanted,
                height: base.size_mm,
                category: catalogue.get(base.font.as_str()).copied(),
                // (Named in other letters, big or small, it may be here.)
                missing: svg::font_like(&base.font).is_none(),
            });
        }
        // In name order, whatever is picked: the list opens at the text's
        // own font, with the one before it in view.
        rows.sort_by(|a, b| (&a.search, &a.font.name).cmp(&(&b.search, &b.font.name)));
        let chosen = rows.iter().position(|r| r.font.name == base.font).unwrap_or(0);
        self.lettering.explorer = Some(Explorer {
            tab: self.active_tab(),
            uid,
            other: None,
            active_right: false,
            zoom: Default::default(),
            word: if base.text.trim().is_empty() {
                tr("Hello").into()
            } else {
                base.text.clone()
            },
            base,
            params,
            settings: self.ed.doc.settings.clone(),
            fonts,
            rows,
            chosen,
            revision: 0,
            search: String::new(),
            category: Category::All,
            show_incompatible: false,
            supported: Vec::new(),
            checking: None,
            classifying: None,
            classified: false,
            previews: None,
            changed_at: f64::NEG_INFINITY,
            share: self.prefs.font_preview_share,
            split_from: 0.,
            listed: Vec::new(),
            scroll: 0.,
            anchor: (chosen, -ROW),
        });
    }

    pub(crate) fn font_explorer_window(&mut self, ctx: &egui::Context) {
        if let Some(uid) =
            ctx.data_mut(|d| d.remove_temp::<Option<usize>>(egui::Id::unique(REQUEST)))
        {
            self.explore(uid);
        }
        let Some(mut e) = self.lettering.explorer.take() else {
            return;
        };
        if self.active_tab() != e.tab {
            return;
        }
        let shown = dialog::show_with(
            ctx,
            egui::Id::unique("font-explorer"),
            dialog::Place::Center,
            16,
            |ui| e.ui(ui, self),
        );
        // (Kept once it's let go, not at every step of the drag.)
        if e.share != self.prefs.font_preview_share && !ctx.input(|i| i.pointer.any_down()) {
            self.prefs.font_preview_share = e.share;
            self.prefs.save();
        }
        match shown.inner {
            Some(true) => {
                let mut spec = e.spec(e.chosen);
                if let Some(uid) = e.uid {
                    let Some(i) = self.ed.doc.shapes.iter().position(|s| s.uid == uid) else {
                        return;
                    };
                    if self.ed.doc.lettering(i).as_ref() != Some(&spec) {
                        if let Err(err) = self.update_lettering(i, &spec) {
                            self.ws.status = tr!(
                                "Couldn't update lettering: {error}",
                                error = format!("{err:#}")
                            );
                            return;
                        }
                        self.lettering.edit = None;
                        self.plan_lettering(ctx);
                    }
                } else {
                    if spec.text.is_empty() {
                        spec.text = e.word;
                    }
                    self.lettering.new = Some(spec);
                }
            }
            Some(false) => {}
            None if !shown.should_close() => self.lettering.explorer = Some(e),
            None => {}
        }
    }
}

/// Read font files off the UI thread. Publish results in list order.
fn scan_fonts<T: Send + 'static>(
    ctx: &egui::Context,
    results: impl Iterator<Item = T> + Send + 'static,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("font-scan".into())
        .spawn(move || {
            for (i, result) in results.enumerate() {
                if tx.send(result).is_err() {
                    return;
                }
                if i % 32 == 0 {
                    ctx.request_repaint();
                }
            }
            drop(tx);
            ctx.request_repaint();
        });
    rx
}

impl Explorer {
    fn spec(&self, i: usize) -> TextSpec {
        let row = &self.rows[i];
        let mut spec = self.base.clone();
        spec.font = row.font.name.clone();
        spec.bold = row.style & 1 != 0;
        spec.italic = row.style & 2 != 0;
        if spec.font != self.base.font {
            crate::lettering::picked_font(&mut spec, &self.base.font, &self.fonts);
        }
        spec.size_mm = row.height;
        spec
    }

    fn sample(&self, i: usize) -> Sample {
        let mut spec = self.spec(i);
        if spec.text != self.word {
            spec.text = self.word.clone();
            spec.kern.clear();
        }
        Sample {
            spec,
            settings: self.settings.clone(),
            params: self.params.clone(),
        }
    }

    fn key(&self, i: usize) -> Key {
        Key {
            row: i,
            style: self.rows[i].style,
            height: self.rows[i].height.to_bits(),
            revision: self.revision,
        }
    }

    /// Check the first screen immediately. Reading a whole font library can
    /// take much longer, so append matches in order on a worker. Editing the
    /// word drops the receiver, stopping the old scan at its next send.
    fn check_fonts(&mut self, ctx: &egui::Context) {
        if self.supported.is_empty() {
            let text = self.base.case.apply(&self.word);
            self.supported = vec![None; self.rows.len()];
            // The ones in view first: six rows of the list and what's in
            // the preview. Then outward from there.
            let panes: Vec<_> = self.panes().into_iter().flatten().collect();
            let middle = self.anchor.0 + 2;
            let mut order: Vec<_> = (0..self.rows.len()).collect();
            order.sort_by_key(|&i| (!panes.contains(&i), i.abs_diff(middle)));
            let rest = order.split_off(order.len().min(8));
            for i in order {
                let lacks = svg::font_lacks(&self.rows[i].font.name, &text);
                self.supported[i] = Some(lacks.is_empty());
            }
            if !rest.is_empty() {
                let names: Vec<_> = rest
                    .into_iter()
                    .map(|i| (i, self.rows[i].font.name.clone()))
                    .collect();
                let results = names
                    .into_iter()
                    .map(move |(i, name)| (i, svg::font_lacks(&name, &text).is_empty()));
                self.checking = Some(scan_fonts(ctx, results));
            }
        }
        if let Some(rx) = &self.checking {
            loop {
                match rx.try_recv() {
                    Ok((i, supported)) => self.supported[i] = Some(supported),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.checking = None;
                        // If the worker couldn't run, leave unchecked fonts available.
                        self.supported.iter_mut().for_each(|s| *s = s.or(Some(true)));
                        break;
                    }
                }
            }
        }
    }

    fn classify(&mut self, ctx: &egui::Context) {
        if !self.classified
            && self.classifying.is_none()
            && !matches!(self.category, Category::All | Category::Embroidery)
        {
            let unknown: Vec<_> = self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.category.is_none())
                .map(|(i, r)| (i, r.font.name.clone()))
                .collect();
            let results = unknown.into_iter().map(|(i, name)| (i, Category::local(&name)));
            self.classifying = Some(scan_fonts(ctx, results));
        }
        if let Some(rx) = &self.classifying {
            loop {
                match rx.try_recv() {
                    Ok((i, c)) => self.rows[i].category = c,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.classifying = None;
                        self.classified = true;
                        break;
                    }
                }
            }
        }
    }

    fn filters(&mut self, ui: &mut egui::Ui, first: bool) -> (bool, bool) {
        let width = ui.available_width();
        let p = theme::pal_ui(ui);
        let mut edited = false;
        let mut reset = false;
        let old_category = self.category;
        let label = |ui: &mut egui::Ui, s: &str| {
            ui.label(egui::RichText::new(s).size(12.).color(p.secondary))
        };
        let gap = 12.;
        let field_width = (width - 2. * gap) / 3.;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.spacing_mut().item_spacing.y = 4.;
            ui.spacing_mut().interact_size.y = 30.;
            ui.allocate_ui_with_layout(
                vec2(field_width, 0.),
                egui::Layout::top_down(Align::LEFT),
                |ui| {
                    let l = label(ui, tr("Preview text"));
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.word)
                                .hint_text(tr("Type a word"))
                                .font(FontId::proportional(16.))
                                .margin(egui::Margin::symmetric(9, 4))
                                .align(Align2::LEFT_CENTER)
                                .min_size(vec2(0., 30.))
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(l.id);
                    edited = r.changed();
                    if first {
                        r.request_focus();
                    }
                },
            );
            ui.allocate_ui_with_layout(
                vec2(field_width, 0.),
                egui::Layout::top_down(Align::LEFT),
                |ui| {
                    let l = label(ui, tr("Search fonts"));
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text(tr("Font name"))
                                .margin(egui::Margin {
                                    left: 28,
                                    right: 6,
                                    top: 4,
                                    bottom: 4,
                                })
                                .align(Align2::LEFT_CENTER)
                                .min_size(vec2(0., 30.))
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(l.id);
                    crate::icons::paint(
                        ui.painter(),
                        Rect::from_center_size(
                            pos2(r.rect.left() + 14., r.rect.center().y),
                            Vec2::splat(13.),
                        ),
                        Icon::Search,
                        p.secondary,
                    );
                    reset |= r.changed();
                },
            );
            ui.allocate_ui_with_layout(
                vec2(field_width, 0.),
                egui::Layout::top_down(Align::LEFT),
                |ui| {
                    let l = label(ui, tr("Category"));
                    use Category::*;
                    let choices = [
                        (All, tr("All fonts")),
                        (Serif, tr("Serif")),
                        (Sans, tr("Sans serif")),
                        (Script, tr("Script")),
                        (Display, tr("Display")),
                        (Mono, tr("Monospace")),
                        (Embroidery, tr("Embroidery")),
                    ];
                    let current = choices.iter().find(|(c, _)| *c == self.category).unwrap().1;
                    egui::ComboBox::from_id_salt("font-categories")
                        .width(field_width)
                        .truncate()
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (c, title) in choices {
                                ui.selectable_value(&mut self.category, c, title);
                            }
                        })
                        .response
                        .labelled_by(l.id);
                },
            );
        });
        ui.checkbox(&mut self.show_incompatible, tr("Show incompatible fonts"));
        ui.add_space(4.);
        (edited, reset || self.category != old_category)
    }
    pub(crate) fn capture(&mut self, view: &str) {
        if view == "font-compare" {
            let next = self
                .rows
                .iter()
                .enumerate()
                .find(|(i, r)| *i != self.chosen && r.category == Some(Category::Script))
                .map(|(i, _)| i);
            self.compare(next);
        } else if view == "font-zoom" {
            for _ in 0..3 {
                self.zoom[0].zoom_in();
            }
        }
    }

    fn panes(&self) -> [Option<usize>; 2] {
        if self.active_right {
            [self.other, Some(self.chosen)]
        } else {
            [Some(self.chosen), self.other]
        }
    }

    fn select(&mut self, i: usize) {
        if self.other == Some(i) {
            self.other = Some(self.chosen);
            self.active_right = !self.active_right;
        } else if i != self.chosen {
            self.zoom[usize::from(self.active_right)] = PreviewZoom::default();
        }
        self.chosen = i;
    }

    fn compare(&mut self, candidate: Option<usize>) {
        if let Some(i) = candidate {
            self.other = Some(self.chosen);
            self.active_right = true;
            self.select(i);
        } else {
            self.other = None;
            if self.active_right {
                self.zoom.swap(0, 1);
            }
            self.active_right = false;
            self.zoom[1] = PreviewZoom::default();
        }
    }

    fn filtered(&self) -> Vec<usize> {
        let search = self.search.trim().to_lowercase();
        let all = self.show_incompatible || self.word.trim().is_empty();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let category = match self.category {
                    Category::All => true,
                    Category::Embroidery => r.font.embroidery,
                    c => r.category == Some(c),
                };
                (category
                    && (all || self.supported.get(i) == Some(&Some(true)))
                    && r.search.contains(&search))
                .then_some(i)
            })
            .collect()
    }

    fn ui(&mut self, ui: &mut egui::Ui, studio: &Studio) -> Option<bool> {
        let ctx = ui.ctx().clone();
        let available = ctx.content_rect().size();
        let width = (available.x - 60.).clamp(340., 700.);
        ui.set_width(width);
        let now = ui.input(|i| i.time);
        let first = self.previews.is_none();
        let mut previews = self.previews.take().unwrap_or_else(|| Previews::new(&ctx));
        let mut compare = self.other.is_some();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("Font Explorer")).font(theme::semibold(17.)));
            if self.rows.len() > 1 {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    if theme::icon_button(ui, Icon::Compare, tr("Side by Side"), compare, 30.)
                        .clicked()
                    {
                        compare = true;
                    }
                    if theme::icon_button(ui, Icon::SinglePane, tr("Single"), !compare, 30.)
                        .clicked()
                    {
                        compare = false;
                    }
                });
            }
        });
        ui.add_space(4.);
        let (edited, reset) = self.filters(ui, first);
        if edited {
            self.revision += 1;
            self.checking = None;
            self.supported.clear();
            self.changed_at = now;
            previews.pictures.clear();
            self.zoom = Default::default();
        }
        let empty = self.word.trim().is_empty();
        let ready = now - self.changed_at >= 0.12;
        if !ready {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        if ready && !empty && !self.show_incompatible {
            self.check_fonts(&ctx);
        }
        self.classify(&ctx);
        let mut listed = self.filtered();
        if compare != self.other.is_some() {
            let next = listed.iter().copied().find(|&i| i != self.chosen);
            self.compare(next.filter(|_| compare));
            compare = self.other.is_some();
            listed = self.filtered();
        }
        let panes = self.panes();
        let shown: Vec<_> = panes.iter().flatten().map(|&i| self.key(i)).collect();
        previews.poll(&ctx, self.revision, &shown);
        let area_h = (available.y - 242.).clamp(210., 570.);
        let selected_h = preview_height(area_h, self.share);
        let top = ui.cursor().min;
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            let pane_w = if compare { (width - gap) / 2. } else { width };
            for (slot, idx) in panes.into_iter().enumerate() {
                let Some(i) = idx else { continue };
                let (rect, _) = ui.allocate_exact_size(vec2(pane_w, selected_h), Sense::hover());
                let mut pane = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("font-pane", slot))
                        .max_rect(rect),
                );
                self.selected(&mut pane, studio, &previews, i, slot);
            }
        });
        ui.add_space(2.);
        let list_h = area_h - selected_h - SPLIT;
        let between = Rect::from_min_max(
            pos2(top.x, top.y + selected_h),
            pos2(top.x + width, ui.cursor().top()),
        );
        self.list(ui, &mut previews, &listed, list_h, reset);
        self.split(ui, between, area_h, selected_h);
        let run = !empty && ready;
        let shown: Vec<_> = self
            .panes()
            .into_iter()
            .flatten()
            .map(|i| self.key(i))
            .collect();
        let selected = shown
            .iter()
            .copied()
            .filter(|key| run && !previews.details.iter().any(|(k, _)| k == key));
        previews.full.schedule(selected, |k| self.sample(k.row));
        let thumbnails = shown
            .iter()
            .chain(&previews.ahead)
            .chain(&previews.visible)
            .copied()
            .filter(|&key| run && previews.picture(key).is_none());
        // Every visible word gets its flat silhouette before we spend
        // time on shading. Keep showing that texture until its replacement
        // arrives. Only shade rows that have stayed on screen.
        let outline = |key| {
            previews
                .picture(key)
                .flatten()
                .and_then(|p| p.outline.as_ref())
        };
        let refine = previews
            .visible
            .iter()
            .copied()
            .filter(|&key| run && previews.ahead.is_empty() && outline(key).is_some());
        previews
            .quick
            .schedule(thumbnails.chain(refine), |k| match outline(k) {
                Some(t) => preview::Pass::Thread(t.clone()),
                None => preview::Pass::Flat(Box::new(self.sample(k.row))),
            });
        let mut choice = None;
        dialog::buttons(ui, |ui| {
            let valid = self.uid.is_some() || !self.base.text.is_empty() || !empty;
            if dialog::primary(ui, tr("Use Font"), valid).clicked() {
                choice = Some(true);
            }
            if dialog::secondary(ui, tr("Cancel")).clicked() {
                choice = Some(false);
            }
        });
        self.previews = Some(previews);
        choice
    }

    /// The bar between the preview and the list: dragged, it makes one
    /// taller and the other shorter; double-clicked, it goes back to where
    /// it started.
    fn split(&mut self, ui: &egui::Ui, bar: Rect, area_h: f32, selected_h: f32) {
        let r = ui.interact(
            bar.expand2(vec2(0., 2.)),
            ui.scope_id().with("split"),
            Sense::click_and_drag(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, tr("Preview height")));
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            ui.painter().hline(
                bar.x_range(),
                bar.center().y,
                egui::Stroke::new(2., theme::pal_ui(ui).accent),
            );
        }
        if r.drag_started() {
            self.split_from = selected_h;
        }
        if let Some(by) = r.total_drag_delta().filter(|_| r.dragged()) {
            let share = (self.split_from + by.y) / area_h;
            self.share = Some(preview_height(area_h, Some(share)) / area_h);
        }
        if r.double_clicked() {
            self.share = None;
        }
    }

    fn selected(
        &mut self,
        ui: &mut egui::Ui,
        studio: &Studio,
        previews: &Previews,
        i: usize,
        slot: usize,
    ) {
        let rect = ui.max_rect();
        let row = &self.rows[i];
        let name = &row.font.name;
        let ground = Ground::of(&self.settings);
        let ink = label_color(ground);
        let accent = theme::pal_ui(ui).accent;
        let active = self.chosen == i;
        let pick = ui.interact(rect, ui.scope_id().with("choose"), Sense::click());
        pick.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, name));
        let key = self.key(i);
        let detail = previews
            .details
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, d)| d.as_ref());
        let warning = if row.missing {
            Some(tr!("The font {font} isn't on this computer: a stand-in is shown.", font = name))
        } else {
            row.font.bx.then(|| crate::lettering::bx_size_warning(&self.spec(i))).flatten()
        };
        let zoom = &mut self.zoom[slot];
        let frame = rect
            .shrink2(vec2(14., 0.))
            .with_min_y(rect.top() + 43.)
            .with_max_y(rect.bottom() - 42.);
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let clipped = painter.with_clip_rect(
            painter
                .clip_rect()
                .intersect(rect.with_min_y(rect.top() + 38.)),
        );
        if let Some(detail) = detail {
            let bounds = detail.design.bounds();
            let size = vec2(bounds.width() as f32, bounds.height() as f32) + Vec2::splat(8.);
            let image = zoom.image_rect(ui, frame, size);
            let view = View {
                center: bounds.center(),
                scale: image.width() * 10. / size.x,
            };
            cloth_view::fill(&painter, rect, 7., image, &view, ground);
            // Keep the GPU viewport fixed within the dialog. Pan the view,
            // not the viewport, even at the highest magnification.
            let view = View {
                center: view.to_design(image, frame.center()),
                ..view
            };
            draw_plan(studio, &clipped, frame, detail, ground, view, slot);
        } else {
            let view = View {
                scale: frame.height() / row.height as f32,
                ..Default::default()
            };
            cloth_view::fill(&painter, rect, 7., rect, &view, ground);
            match previews.picture(key) {
                Some(Some(pic)) => paint_sample(&clipped, frame, pic, view.scale),
                Some(None) => {
                    clipped.text(
                        frame.center(),
                        Align2::CENTER_CENTER,
                        tr("Missing glyphs"),
                        FontId::proportional(13.),
                        ink,
                    );
                }
                None => {}
            }
        }
        if self.other.is_some() && active {
            painter.rect_stroke(
                rect,
                7.,
                egui::Stroke::new(2., accent),
                egui::StrokeKind::Inside,
            );
        }
        let mut choose = pick.clicked();
        if let Some(d) = detail {
            let b = d.design.bounds();
            let tip = if zoom.is_zoomed() {
                tr("Drag to pan").into()
            } else {
                format!(
                    "{}  ·  {} {}  ·  {}",
                    units::fmt_size(b.width(), b.height()),
                    d.design.stitch_count(),
                    tr("stitches"),
                    tr("Lettering only")
                )
            };
            pick.on_hover_text(tip);
        }
        let header = rect.shrink2(vec2(14., 8.)).with_max_y(rect.top() + 33.);
        let row = &mut self.rows[i];
        let old = (row.style, row.height);
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(header)
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        let multi = row.styles.iter().filter(|s| **s).count() > 1;
        let compact = header.width() < 264.;
        let reserved = if compact {
            0.
        } else if multi {
            182.
        } else {
            80.
        };
        let name = bar
            .allocate_ui_with_layout(
                vec2(header.width() - reserved, 24.),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&row.font.name)
                                .font(theme::semibold(14.))
                                .color(ink),
                        )
                        .truncate()
                        .sense(Sense::click()),
                    )
                },
            )
            .inner;
        choose |= name.clicked();
        if !compact {
            if multi {
                let style = egui::ComboBox::from_id_salt("style")
                    .selected_text(style_name(row.style))
                    .width(98.)
                    .truncate()
                    .show_ui(&mut bar, |ui| {
                        for (s, &exists) in row.styles.iter().enumerate() {
                            if exists {
                                ui.selectable_value(&mut row.style, s, style_name(s));
                            }
                        }
                    });
                ui.ctx().accesskit_node_builder(style.response.id, |n| n.set_label(tr("Style")));
            }
            let max_height = crate::lettering::max_height(&row.font.name).max(self.base.size_mm);
            let field = units::drag_mm(&mut row.height, 3.0..=max_height, 0.1)
                .clamp_existing_to_range(false);
            theme::number(&mut bar, field).on_hover_text(tr("Letter height"));
        }
        if let Some(warning) = warning {
            let label =
                egui::Label::new(egui::RichText::new(&warning).size(11.).color(ink)).truncate();
            let area = rect
                .shrink2(vec2(14., 8.))
                .with_min_y(rect.bottom() - 36.)
                .with_max_x(rect.right() - 106.);
            if area.width() > 0. {
                ui.put(area, label).on_hover_text(warning);
            }
        }
        let changed = old != (row.style, row.height);
        zoom.buttons(ui, rect);
        if changed {
            self.changed_at = ui.input(|i| i.time);
            *zoom = PreviewZoom::default();
        }
        if choose || changed {
            self.select(i);
        }
    }

    fn list(
        &mut self,
        ui: &mut egui::Ui,
        previews: &mut Previews,
        listed: &[usize],
        height: f32,
        reset: bool,
    ) {
        let width = ui.available_width();
        previews.visible.clear();
        previews.ahead.clear();
        let mut list = egui::ScrollArea::vertical()
            .id_salt("font-rows")
            .max_height(height)
            .auto_shrink([false, false]);
        // Searched, it starts at the top. Otherwise the row at the top is
        // left there, however many come and go above it.
        let moved = reset || self.listed != listed;
        if moved {
            let offset = if reset {
                0.
            } else {
                let (row, past) = self.anchor;
                listed.partition_point(|&i| i < row) as f32 * ROW + past
            };
            self.scroll = offset.clamp(0., (listed.len() as f32 * ROW - height).max(0.));
            self.listed = listed.to_vec();
            list = list.vertical_scroll_offset(self.scroll);
        }
        let area = Rect::from_min_size(ui.cursor().min, vec2(width, height));
        let view = View {
            scale: 42. / self.base.size_mm as f32,
            ..Default::default()
        };
        let ground = Ground::of(&self.settings);
        let ink = label_color(ground);
        let accent = theme::pal_ui(ui).accent;
        cloth_view::fill(ui.painter(), area, 7., area, &view, ground);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if moved {
                // (It would spring back from what was the end until now.)
                ui.spacing_mut().scroll.kinetic.rubber_band = false;
            }
            let out = list.show_rows(ui, ROW, listed.len().max(1), |ui, range| {
                if listed.is_empty() {
                    if !self.show_incompatible
                        && !self.word.trim().is_empty()
                        && (self.supported.is_empty() || self.supported.contains(&None))
                    {
                        egui::Spinner::new().color(ink).paint_at(
                            ui,
                            Rect::from_center_size(area.center(), Vec2::splat(18.)),
                        );
                        return;
                    }
                    let message = if self.classifying.is_some() {
                        tr("Reading font categories…")
                    } else {
                        tr("No matching fonts")
                    };
                    ui.painter().text(
                        area.center(),
                        Align2::CENTER_CENTER,
                        message,
                        FontId::proportional(14.),
                        ink,
                    );
                    return;
                }
                // At speed the next paint may be a whole page away. Warm just
                // the incoming rows, bounded by one screen. On a stop, turn
                // or filter change the worker drops the old predictions.
                let delta = range.start as isize - previews.first_row as isize;
                previews.first_row = range.start;
                if !moved && delta != 0 {
                    let n = delta.unsigned_abs().min(range.len());
                    let next = if delta > 0 {
                        range.end..(range.end + n).min(listed.len())
                    } else {
                        range.start.saturating_sub(n)..range.start
                    };
                    previews.ahead.extend(next.map(|k| self.key(listed[k])));
                }
                for k in range {
                    let i = listed[k];
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    // (Known by its font, not its place in the list: one that
                    // comes in above while it's pressed doesn't take the click.)
                    let pick = ui.interact(rect, egui::Id::unique(("font-row", i)), Sense::click());
                    let row = &self.rows[i];
                    let (chosen, beside) = (i == self.chosen, self.other == Some(i));
                    pick.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            chosen || beside,
                            &row.font.name,
                        )
                    });
                    let painter = ui
                        .painter()
                        .with_clip_rect(ui.clip_rect().intersect(rect).intersect(area));
                    if k > 0 {
                        painter.hline(
                            rect.left() + 16. ..=rect.right() - 16.,
                            rect.top() + 0.5,
                            egui::Stroke::new(1., ink.gamma_multiply(0.10)),
                        );
                    }
                    // (What's in the preview stays in its place here, marked:
                    // nothing moves when another is picked.)
                    if chosen || beside {
                        painter.rect_filled(
                            rect.shrink2(vec2(6., 5.)),
                            6.,
                            if chosen { accent.gamma_multiply(0.16) } else { ink.gamma_multiply(0.07) },
                        );
                    }
                    let name_w = (width * 0.28).max(108.);
                    let name = rect.with_max_x(rect.left() + name_w - 8.);
                    let font = if pick.hovered() || chosen {
                        theme::semibold(14.)
                    } else {
                        FontId::proportional(14.)
                    };
                    let bounds = painter
                        .with_clip_rect(painter.clip_rect().intersect(name))
                        .text(
                            pos2(rect.left() + 16., rect.center().y),
                            Align2::LEFT_CENTER,
                            &row.font.name,
                            font,
                            ink,
                        );
                    previews.visible.push(self.key(i));
                    let sample = rect
                        .with_min_x(rect.left() + name_w)
                        .with_max_x(rect.right() - 48.);
                    match previews.picture(self.key(i)) {
                        Some(Some(pic)) => paint_sample(&painter, sample, pic, view.scale),
                        Some(None) => {
                            painter.text(
                                sample.center(),
                                Align2::CENTER_CENTER,
                                tr("Missing glyphs"),
                                FontId::proportional(12.),
                                ink,
                            );
                        }
                        None => {}
                    }
                    let click = pick.clicked();
                    if bounds.right() > name.right() {
                        pick.on_hover_text(&row.font.name);
                    }
                    if click {
                        self.select(i);
                        ui.ctx().request_repaint();
                    }
                }
            });
            let y = out.state.clamped_offset().y;
            if (reset || y != self.scroll)
                && let Some(&row) = listed.get((y / ROW) as usize)
            {
                self.anchor = (row, y % ROW);
            }
            self.scroll = y;
        });
    }
}

fn label_color(ground: Ground) -> egui::Color32 {
    let [r, g, b] = ground.color.map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 145. {
        egui::Color32::from_gray(36)
    } else {
        egui::Color32::from_gray(248)
    }
}
impl Previews {
    fn picture(&self, key: Key) -> Option<Option<&Picture>> {
        self.pictures
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, p)| p.as_ref())
    }
}

/// The weights a variable font's file covers, lightest and heaviest.
/// Looked up once for each font (its id is its own while the app runs):
/// with a thousand fonts here, opening every file takes a while.
fn weights(db: &usvg::fontdb::Database, id: usvg::fontdb::ID) -> Option<(f32, f32)> {
    type Seen = HashMap<usvg::fontdb::ID, Option<(f32, f32)>>;
    thread_local!(static SEEN: std::cell::RefCell<Seen> = Default::default());
    if let Some(known) = SEEN.with_borrow(|s| s.get(&id).copied()) {
        return known;
    }
    let found = db.with_face_data(id, |data, index| {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        let axis = face.variation_axes().into_iter().find(|a| a.tag == ttf_parser::Tag::from_bytes(b"wght"))?;
        Some((axis.min_value, axis.max_value))
    });
    SEEN.with_borrow_mut(|s| *s.entry(id).or_insert(found.flatten()))
}

fn style_name(i: usize) -> &'static str {
    [tr("Regular"), tr("Bold"), tr("Italic"), tr("Bold Italic")][i]
}

fn draw_plan(
    studio: &Studio,
    painter: &egui::Painter,
    rect: Rect,
    detail: &Detail,
    ground: Ground,
    view: View,
    slot: usize,
) {
    let thread_mm = studio.prefs.preview_thread_mm as f32;
    let opts = canvas::DrawOptions {
        show_jumps: false,
        limit: usize::MAX,
        thread_mm,
        view: canvas::StitchView::Thread,
        background: ground.color,
        moving: None,
        copy: false,
        hidden: None,
        faded: false,
    };
    studio.paint_stitches_in(
        painter,
        rect,
        &view,
        &detail.design,
        &opts,
        2 + slot,
        detail.generation,
    );
}

fn paint_sample(painter: &egui::Painter, rect: Rect, pic: &Picture, max_scale: f32) {
    let scale = max_scale
        .min((rect.width() - 10.) / pic.width as f32)
        .min((rect.height() - 20.) / pic.height as f32);
    let size = vec2(pic.width as f32, pic.height as f32) * scale;
    painter.image(
        pic.texture.id(),
        Rect::from_center_size(rect.center(), size),
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        egui::Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Action;
    use egui_kittest::{Harness, kittest::Queryable};

    /// Search for a font, until it's been looked at and is listed.
    fn search(h: &mut Harness<'_, Studio>, name: &str) {
        h.state_mut().lettering.explorer.as_mut().unwrap().search = name.into();
        for _ in 0..1000 {
            h.run_steps(2);
            if h.query_by_label(name).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("{name} isn't listed");
    }

    /// Only the fonts that come with ZigZag: what's in view is the same on
    /// every computer.
    fn only_bundled(s: &mut Studio) {
        let bundled = crate::fonts::bundled_list(&svg::bundled_font_dir().unwrap());
        let e = s.lettering.explorer.as_mut().unwrap();
        let chosen = e.rows[e.chosen].font.name.clone();
        e.rows.retain(|r| r.font.name == chosen || bundled.iter().any(|(f, _)| *f == r.font.name));
        e.chosen = e.rows.iter().position(|r| r.font.name == chosen).unwrap();
        e.anchor.0 = e.chosen;
        // (Rows are known by their number: start again.)
        e.supported.clear();
        e.checking = None;
        e.revision += 1;
    }

    #[test]
    #[ignore = "timed scroll benchmark, run with --ignored --nocapture"]
    fn font_explorer_flick() {
        use std::time::{Duration, Instant};
        let mut s = Studio::with_file(None, None);
        s.add_lettering(&lettering(), (0., 0.)).unwrap();
        s.open_font_explorer();
        let mut h = Harness::builder()
            .with_size(vec2(1360., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        let explorer = |h: &Harness<'_, Studio>| {
            let e = h.state().lettering.explorer.as_ref().unwrap();
            let p = e.previews.as_ref().unwrap();
            let missing = p
                .visible
                .iter()
                .filter(|&&key| p.picture(key).is_none())
                .count();
            let first = p.visible.first().map_or(0, |key| key.row);
            let pending = p
                .visible
                .iter()
                .filter(|&&key| {
                    p.picture(key)
                        .flatten()
                        .is_some_and(|p| p.outline.is_some())
                })
                .count();
            (first, missing, p.pictures.len(), e.rows.len(), pending)
        };
        let tick = Duration::from_secs_f64(1. / 60.);
        for _ in 0..20 {
            h.run_steps(1);
            std::thread::sleep(tick);
        }
        let over = h.get_by_label("Dancing Script").rect().center();
        h.hover_at(over);
        h.run_steps(2);
        let mut ms = Vec::new();
        let mut misses = Vec::new();
        let mut peak = 0;
        let mut end = 0;
        for _ in 0..80 {
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -350.),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            });
            let start = Instant::now();
            h.run_steps(1);
            let t = start.elapsed();
            ms.push(t.as_secs_f64() * 1000.);
            let (top, miss, cache, _, _) = explorer(&h);
            end = top;
            misses.push(miss);
            peak = peak.max(cache);
            std::thread::sleep(tick.saturating_sub(t));
        }
        let stop = Instant::now();
        let mut filled = None;
        let mut shaded = None;
        for _ in 0..50 {
            let frame = Instant::now();
            h.run_steps(1);
            let (top, missing, _, _, pending) = explorer(&h);
            if top != end {
                filled = None;
                shaded = None;
                end = top;
            }
            if missing == 0 {
                filled.get_or_insert_with(|| stop.elapsed());
                if pending == 0 {
                    shaded.get_or_insert_with(|| stop.elapsed());
                }
            }
            std::thread::sleep(tick.saturating_sub(frame.elapsed()));
        }
        ms.sort_by(f64::total_cmp);
        println!(
            "library {} fonts, scrolled to row {end}, UI ms p50 {:.2} p95 {:.2} max {:.2}, mean uncached rows {:.1}, peak cache {peak}, flat after last wheel event {:?}, shaded {shaded:?}",
            explorer(&h).3,
            ms[40],
            ms[75],
            ms[79],
            misses.iter().sum::<usize>() as f32 / 80.,
            filled
        );
        assert!(end > 25 && filled.is_some() && shaded.is_some() && peak <= KEEP);
    }

    #[test]
    fn font_explorer_comparison_zooms_independently_and_uses_the_active_font() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        only_bundled(&mut s);
        let mut h = Harness::builder()
            .with_size(vec2(1360., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(8);
        h.get_by_label("Side by Side").click();
        h.run_steps(4);
        {
            let e = h.state().lettering.explorer.as_ref().unwrap();
            assert!(e.active_right);
            assert_eq!(e.panes()[0], Some(0));
            assert_eq!(e.rows[e.chosen].font.name, "Cookie");
        }
        for _ in 0..3 {
            h.query_all_by_label("Zoom In")
                .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
                .unwrap()
                .click();
            h.run_steps(2);
        }
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert!(e.zoom[1].is_zoomed() && !e.zoom[0].is_zoomed());
        assert_eq!(e.rows[e.chosen].height, 8.);
        let fit = h
            .query_all_by_label("Zoom to Fit")
            .find(|node| node.rect().center().x > 680. && node.rect().center().y < 500.)
            .unwrap();
        fit.click();
        h.run_steps(3);
        assert!(!h.state().lettering.explorer.as_ref().unwrap().zoom[1].is_zoomed());
        h.query_all_by_label("Bebas Neue").next().unwrap().click();
        h.run_steps(3);
        assert_eq!(h.state().lettering.explorer.as_ref().unwrap().chosen, 0);
        h.get_by_label("Dancing Script").click();
        h.run_steps(4);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert_eq!(e.rows[e.panes()[1].unwrap()].font.name, "Cookie");
        h.get_by_label("Single").click();
        h.run_steps(3);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert!(e.other.is_none());
        h.get_by_label("Use Font").click();
        h.run_steps(3);
        assert_eq!(
            h.state().lettering.new.as_ref().unwrap().font,
            "Dancing Script"
        );
    }

    #[test]
    fn font_explorer_bar_shares_the_room_between_the_preview_and_the_list() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        let mut h = Harness::builder()
            .with_size(vec2(1360., 860.))
            // (Quick enough for two clicks to be a double click.)
            .with_step_dt(1. / 60.)
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(6);
        let bar = |h: &Harness<'_, Studio>| h.get_by_label("Preview height").rect().center();
        let buttons = |h: &Harness<'_, Studio>| h.get_by_label("Use Font").rect();
        let drag = |h: &mut Harness<'_, Studio>, by: f32| {
            let at = bar(h);
            h.drag_at(at);
            h.run_steps(2);
            for k in 1..=4 {
                h.hover_at(at + vec2(0., by * k as f32 / 4.));
                h.run_steps(2);
            }
            h.drop_at(at + vec2(0., by));
            h.run_steps(3);
        };
        let (start, foot) = (bar(&h), buttons(&h));
        // It follows the pointer, and the window stays as it is.
        drag(&mut h, 90.);
        assert!((bar(&h).y - start.y - 90.).abs() < 2., "{start:?} {:?}", bar(&h));
        assert_eq!(buttons(&h), foot);
        // Kept for the next time it opens.
        let share = h.state().prefs.font_preview_share;
        assert!(share.is_some());
        h.get_by_label("Cancel").click();
        h.run_steps(3);
        h.state_mut().open_font_explorer();
        h.run_steps(6);
        assert!((bar(&h).y - start.y - 90.).abs() < 2.);
        // Neither can be dragged away.
        drag(&mut h, 900.);
        let low = bar(&h).y;
        assert!(low < foot.top() - LIST_MIN, "{low}");
        drag(&mut h, -900.);
        assert!(bar(&h).y < start.y && low - bar(&h).y > 100.);
        // A double click puts it back.
        let at = bar(&h);
        for _ in 0..2 {
            h.drag_at(at);
            h.step();
            h.drop_at(at);
            h.step();
        }
        h.run_steps(3);
        assert_eq!(h.state().prefs.font_preview_share, None);
        assert_eq!(bar(&h), start);
    }

    #[test]
    fn font_explorer_list_is_in_name_order_and_stays_put() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(TextSpec { font: "EMS Tech".into(), ..lettering() });
        s.open_font_explorer();
        let e = s.lettering.explorer.as_ref().unwrap();
        let names: Vec<_> = e.rows.iter().map(|r| r.font.name.to_lowercase()).collect();
        assert!(names.is_sorted(), "{names:?}");
        assert_eq!(e.rows[e.chosen].font.name, "EMS Tech");
        let mut h = Harness::builder()
            .with_size(vec2(1360., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        // Where a font is in the list (its name's in the preview too, if
        // it's the one picked).
        let place = |h: &Harness<'_, Studio>, name: &str| {
            let top = h.get_by_label("Preview height").rect().bottom();
            h.query_all_by_label(name).map(|n| n.rect().top() - top).max_by(f32::total_cmp)
        };
        // It opens at the text's font, and that stays where it is while the
        // rest are looked through.
        h.run_steps(4);
        let at = place(&h, "EMS Tech").unwrap();
        for _ in 0..1000 {
            h.run_steps(1);
            let e = h.state().lettering.explorer.as_ref().unwrap();
            assert_eq!(place(&h, "EMS Tech"), Some(at), "{:?} {}", e.anchor, e.listed.len());
            if e.checking.is_none() && !e.supported.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Picked, a font is marked where it is; nothing moves.
        let e = h.state().lettering.explorer.as_ref().unwrap();
        let before = e.filtered();
        assert!(before.is_sorted() && before.contains(&e.chosen));
        let k = before.iter().position(|&i| i == e.chosen).unwrap();
        let next = e.rows[before[k + 1]].font.name.clone();
        let there = place(&h, &next).unwrap();
        assert!((there - at - ROW).abs() < 1., "{at} {there}");
        h.get_by_label(&next).click();
        h.run_steps(4);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert_eq!(e.rows[e.chosen].font.name, next);
        assert_eq!(e.filtered(), before);
        assert_eq!(place(&h, "EMS Tech"), Some(at));
        assert_eq!(place(&h, &next), Some(there));
        // Side by side starts with another font, not the same one twice.
        h.get_by_label("Side by Side").click();
        h.run_steps(4);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert!(e.other.is_some_and(|o| o != e.chosen));
        assert_eq!(e.filtered(), before);
    }

    #[test]
    fn font_explorer_sews_ordinary_letters_in_satin_after_a_single_line_font() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(TextSpec {
            font: "EMS Readability".into(),
            kind: zigzag::params::Kind::Run,
            ..lettering()
        });
        s.open_font_explorer();
        let e = s.lettering.explorer.as_ref().unwrap();
        let kind = |name: &str| e.spec(e.rows.iter().position(|r| r.font.name == name).unwrap()).kind;
        assert_eq!(kind("EMS Readability"), zigzag::params::Kind::Run);
        assert_eq!(kind("EMS Tech"), zigzag::params::Kind::Run);
        assert_eq!(kind("Bebas Neue"), zigzag::params::Kind::Satin);
    }

    #[test]
    fn font_explorer_filters_by_preview_text_and_can_show_incompatible_fonts() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        let e = s.lettering.explorer.as_mut().unwrap();
        let i = e.rows.iter().position(|r| r.font.name == "Bebas Neue").unwrap();
        e.rows.swap(0, i);
        // Keep the target past the first screen so this exercises the
        // background scan, without depending on the system's fonts.
        let i = e.rows.iter().position(|r| r.font.name == "Hershey Sans").unwrap();
        let target = e.rows.remove(i);
        e.rows.truncate(8);
        e.rows.push(target);
        (e.chosen, e.anchor) = (0, (0, 0.));
        e.search = "hershey sans".into();
        let mut h = Harness::builder()
            .with_size(vec2(1100., 760.))
            .build_ui_state(|ui, s: &mut Studio| s.font_explorer_window(ui.ctx()), s);
        let wait_for_scan = |h: &mut Harness<'_, Studio>| {
            for _ in 0..150 {
                h.run_steps(2);
                let e = h.state().lettering.explorer.as_ref().unwrap();
                if !e.supported.is_empty() && !e.supported.contains(&None) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("font scan did not finish");
        };
        wait_for_scan(&mut h);
        h.get_by_label("Hershey Sans");
        // The font can draw Hello but lacks a curly apostrophe.
        h.get_by_label("Preview text").type_text("’");
        h.run_steps(2);
        wait_for_scan(&mut h);
        assert!(h.query_by_label("Hershey Sans").is_none());
        h.get_by_label("Side by Side").click();
        h.run_steps(3);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert!(e.other.is_none());
        assert_eq!(e.rows[e.chosen].font.name, "Bebas Neue");
        h.get_by_label("Show incompatible fonts").click();
        h.run_steps(3);
        h.get_by_label("Hershey Sans");
        assert!(h.query_by_label("Cookie").is_none());
        h.get_by_label("Show incompatible fonts").click();
        h.run_steps(3);
        assert!(h.query_by_label("Hershey Sans").is_none());
        h.get_by_label("Preview text").click();
        h.run_steps(2);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.key_press(egui::Key::Backspace);
        h.run_steps(3);
        assert!(h.state().lettering.explorer.as_ref().unwrap().word.is_empty());
        h.get_by_label("Hershey Sans");
        h.get_by_label("Preview text").type_text("Hello");
        wait_for_scan(&mut h);
        h.get_by_label("Hershey Sans");
        assert_eq!(h.state().lettering.new.as_ref(), Some(&lettering()));
    }

    #[test]
    fn font_explorer_filters_by_family_and_category() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        only_bundled(&mut s);
        let mut h = Harness::builder()
            .with_size(vec2(1100., 760.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(8);
        let category = h.get_by_label("Category");
        for field in ["Preview text", "Search fonts"] {
            let rect = h.get_by_label(field).rect();
            assert!(
                (rect.width() - category.rect().width()).abs() <= 1.,
                "{field} {rect:?} {:?}",
                category.rect()
            );
        }
        category.click();
        h.run_steps(3);
        h.get_by_label("Embroidery").click();
        h.run_steps(3);
        assert!(h.query_by_label("Cookie").is_none());
        h.get_by_label("Search fonts").click();
        h.run_steps(2);
        h.get_by_label("Search fonts").type_text("Allure");
        h.run_steps(3);
        h.get_by_label("EMS Allure").click();
        h.run_steps(3);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert_eq!(e.rows[e.chosen].font.name, "EMS Allure");
        assert_eq!(e.category, Category::Embroidery);
        assert_eq!(e.search, "Allure");
    }

    fn lettering() -> TextSpec {
        TextSpec {
            text: "Hello".into(),
            font: "Bebas Neue".into(),
            size_mm: 8.0,
            color: [30, 40, 80],
            ..TextSpec::default()
        }
    }

    #[test]
    fn bx_height_matches_the_field_in_preview_and_draft() {
        use zigzag::formats::bx;
        let name = "ZigZag test BX 20mm";
        bx::insert_font(bx::BxFont {
            name: name.into(),
            copyright: None,
            usage: None,
            glyphs: Default::default(),
            cap: 20. / bx::UNIT_MM,
        });
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        let e = s.lettering.explorer.as_mut().unwrap();
        let i = e.rows.iter().position(|r| r.font.name == name).unwrap();
        e.select(i);
        assert_eq!(e.rows[i].height, 20.);
        e.rows[i].height = 12.;
        assert_eq!(e.sample(i).spec.size_mm, 12.);
        let mut h = Harness::builder()
            .with_size(vec2(1100., 760.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(12);
        h.get_by_label("Use Font").click();
        h.run_steps(3);
        let applied = h.state().lettering.new.as_ref().unwrap();
        assert_eq!(applied.font, name);
        assert_eq!(applied.size_mm, 12.);
    }

    #[test]
    fn font_explorer_type_menu_opens_a_draft() {
        let mut h = Harness::builder()
            .with_size(vec2(1100., 760.))
            .build_ui_state(
                |ui, s: &mut Studio| {
                    s.menu_bar(ui);
                    s.font_explorer_window(ui.ctx());
                },
                Studio::with_file(None, None),
            );
        h.get_by_label("Type").click();
        h.run_steps(4);
        h.get_by_label("Font Explorer…").click();
        h.run_steps(5);
        assert!(h.state().lettering.explorer.is_some());
        search(&mut h, "Cookie");
        h.get_by_label("Cookie").click();
        h.run_steps(3);
        h.get_by_label("Use Font").click();
        h.run_steps(3);
        assert!(h.state().lettering.explorer.is_none());
        assert_eq!(h.state().lettering.new.as_ref().unwrap().font, "Cookie");
        assert!(h.state().ed.doc.shapes.is_empty());
    }

    #[test]
    fn font_explorer_panel_previews_before_one_undoable_edit() {
        let mut s = Studio::with_file(None, None);
        s.ed.doc.settings.cloth = [232, 220, 208];
        s.add_lettering(&lettering(), (0., 0.)).unwrap();
        let before = s.ed.doc.lettering(0).unwrap();
        let history = s.ed.undo.len();
        let mut h = Harness::builder()
            .with_size(vec2(1400., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        let icon = h.get_by_label("Font Explorer");
        let font = h
            .query_all_by_label("Font")
            .map(|n| n.rect())
            .find(|rect| (icon.rect().center().y - rect.center().y).abs() < 10.)
            .unwrap();
        let plus = h.get_by_label("Add Fonts").rect();
        assert!(icon.rect().left() >= font.right() && icon.rect().right() <= plus.left());
        icon.click();
        h.run_steps(5);
        only_bundled(h.state_mut());
        h.run_steps(3);
        {
            let e = h.state_mut().lettering.explorer.as_mut().unwrap();
            assert_eq!(e.base.color, before.color);
            assert_eq!(e.word, before.text);
            assert_eq!(e.settings.cloth, [232, 220, 208]);
            assert_eq!(e.rows[e.chosen].font.name, before.font);
            e.word = "Magnolia".into();
        }
        h.get_by_label("Cookie").click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.lettering(0).unwrap(), before);
        assert_eq!(h.state().ed.undo.len(), history);
        h.get_by_label("Use Font").click();
        h.run_steps(4);
        let after = h.state().ed.doc.lettering(0).unwrap();
        assert_eq!(after.font, "Cookie");
        assert_eq!(after.text, before.text);
        assert_eq!(after.color, before.color);
        assert_eq!(after.size_mm, before.size_mm);
        assert_eq!(h.state().ed.undo.len(), history + 1);
        h.state_mut().run_action(Action::Undo);
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.lettering(0).unwrap(), before);
    }

    /// The list fills in as fonts are read: one that comes in above while
    /// the button is down leaves the click on the font it was pressed on.
    /// (Rows went by their place in the list, so the one above was picked.)
    #[test]
    fn font_explorer_picks_the_font_pressed_while_the_list_fills() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(TextSpec { font: "Cookie".into(), ..lettering() });
        s.open_font_explorer();
        only_bundled(&mut s);
        let mut h = Harness::builder()
            .with_size(vec2(1400., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        // Every font looked through, but for the list's first: not yet.
        for _ in 0..1000 {
            h.run_steps(1);
            let e = h.state().lettering.explorer.as_ref().unwrap();
            if e.checking.is_none() && !e.supported.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let e = h.state_mut().lettering.explorer.as_mut().unwrap();
        let listed = e.filtered();
        let (first, k) = (listed[0], listed.iter().position(|&i| i == e.chosen).unwrap());
        assert!(k > 0);
        let next = e.rows[listed[k + 1]].font.name.clone();
        e.supported[first] = None;
        h.run_steps(3);
        let at = h.get_by_label(&next).rect().center();
        h.hover_at(at);
        h.step();
        h.drag_at(at);
        h.step();
        h.state_mut().lettering.explorer.as_mut().unwrap().supported[first] = Some(true);
        h.step();
        h.drop_at(at);
        h.run_steps(3);
        let e = h.state().lettering.explorer.as_ref().unwrap();
        assert_eq!(e.rows[e.chosen].font.name, next);
    }

    /// Bold is kept in a variable font, which is listed at one weight, and
    /// offered in it; in a font without one, choosing the same font again
    /// still changes nothing.
    #[test]
    fn font_explorer_keeps_the_texts_bold() {
        for font in ["Oswald", "Fredoka", "Dancing Script", "Cookie"] {
            let mut s = Studio::with_file(None, None);
            let spec = TextSpec { font: font.into(), bold: true, ..lettering() };
            s.add_lettering(&spec, (0., 0.)).unwrap();
            let before = s.ed.doc.lettering(0).unwrap();
            assert!(before.bold);
            s.set_selection(&[0]);
            s.open_font_explorer();
            let e = s.lettering.explorer.as_ref().unwrap();
            assert_eq!(e.spec(e.chosen), before, "{font}");
            let row = |name: &str| e.rows.iter().find(|r| r.font.name == name).unwrap();
            assert_eq!(row("Oswald").styles, [true, true, false, false]);
            assert_eq!(row("Oswald").style, 1, "a bold text stays bold in Oswald");
            assert_eq!(row("Graduate").style, 0, "Graduate has no bold");
        }
    }

    /// Text in a font that isn't here keeps it, and the explorer says so,
    /// until another font is picked.
    #[test]
    fn font_explorer_keeps_a_font_that_isnt_here() {
        let missing = "ZigZag No Such Font";
        let mut s = Studio::with_file(None, None);
        s.add_lettering(&TextSpec { font: missing.into(), bold: true, ..lettering() }, (0., 0.)).unwrap();
        s.set_selection(&[0]);
        s.open_font_explorer();
        let before = s.ed.doc.lettering(0).unwrap();
        let history = s.ed.undo.len();
        let mut h = Harness::builder()
            .with_size(vec2(1400., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        // (The app's own notice of it, and the status line's.)
        h.get_by_label("OK").click();
        h.state_mut().ws.status.clear();
        h.run_steps(3);
        let said = format!("The font {missing} isn't on this computer: a stand-in is shown.");
        h.get_by_label(&said);
        h.get_by_label("Use Font").click();
        h.run_steps(4);
        assert!(h.state().lettering.explorer.is_none());
        assert_eq!(h.state().ed.doc.lettering(0).unwrap(), before);
        assert_eq!(h.state().ed.undo.len(), history);
        h.state_mut().open_font_explorer();
        only_bundled(h.state_mut());
        h.run_steps(5);
        search(&mut h, "Cookie");
        h.get_by_label("Cookie").click();
        h.run_steps(4);
        assert!(h.query_by_label(&said).is_none());
        h.get_by_label("Use Font").click();
        h.run_steps(4);
        assert_eq!(h.state().ed.doc.lettering(0).unwrap().font, "Cookie");
    }

    /// Quit works from the explorer, and asks about unsaved changes over it.
    #[test]
    fn quit_works_with_the_font_explorer_open() {
        let mut s = Studio::with_file(None, None);
        s.add_lettering(&lettering(), (0., 0.)).unwrap();
        s.set_selection(&[0]);
        s.open_font_explorer();
        let mut h = Harness::builder()
            .with_size(vec2(1400., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        let quit = |h: &mut Harness<'_, Studio>| {
            h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Q);
            h.run_steps(4);
        };
        quit(&mut h);
        assert_eq!(h.state().tabs.quit, crate::tabs::Quit::Asking);
        h.get_by_label("Don't Save").click();
        h.run_steps(3);
        assert_eq!(h.state().tabs.quit, crate::tabs::Quit::Go);
    }

    #[test]
    #[ignore = "timing"]
    fn font_explorer_open_cost() {
        let mut s = Studio::with_file(None, None);
        for _ in 0..3 {
            let now = std::time::Instant::now();
            s.open_font_explorer();
            eprintln!("{} fonts {:?}", s.lettering.explorer.as_ref().unwrap().rows.len(), now.elapsed());
        }
    }

    #[test]
    fn font_explorer_cancel_preserves_add_text() {
        let mut s = Studio::with_file(None, None);
        s.run_action(Action::AddText);
        s.lettering.new = Some(lettering());
        let mut h = Harness::builder()
            .with_size(vec2(1200., 800.))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        h.get_by_label("Font Explorer").click();
        h.run_steps(5);
        only_bundled(h.state_mut());
        h.run_steps(3);
        h.get_by_label("Cookie").click();
        h.run_steps(3);
        h.get_by_label("Cancel").click();
        h.run_steps(3);
        assert!(h.state().lettering.explorer.is_none());
        assert_eq!(h.state().lettering.new.as_ref(), Some(&lettering()));
        assert!(h.state().ed.doc.shapes.is_empty());
    }

    #[test]
    fn font_explorer_only_requests_visible_rows_and_the_selection() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        only_bundled(&mut s);
        let mut h = Harness::builder()
            .with_size(vec2(1360., 860.))
            .build_ui_state(|ui, s: &mut Studio| s.font_explorer_window(ui.ctx()), s);
        // Let the preview workers drain. There are five list rows in view,
        // plus egui's overscan row, even with thousands of installed fonts.
        for _ in 0..80 {
            h.run_steps(2);
            let e = h.state().lettering.explorer.as_ref().unwrap();
            let p = e.previews.as_ref().unwrap();
            if p.quick.idle() && p.full.idle() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let e = h.state().lettering.explorer.as_ref().unwrap();
        let p = e.previews.as_ref().unwrap();
        assert!(e.rows.len() > 8);
        assert!(
            (6..=8).contains(&p.pictures.len()),
            "{} previews",
            p.pictures.len()
        );
        assert!(p.pictures.iter().all(|(key, _)| key.row < 8));
        assert!(
            p.details
                .iter()
                .any(|(key, d)| *key == e.key(e.chosen) && d.is_some())
        );
    }

    #[test]
    fn font_explorer_previews_outline_and_single_line_fonts() {
        let mut s = Studio::with_file(None, None);
        s.lettering.new = Some(lettering());
        s.open_font_explorer();
        let e = s.lettering.explorer.as_ref().unwrap();
        for name in ["Cookie", "EMS Allure", "Hershey Sans"] {
            let index = e.rows.iter().position(|r| r.font.name == name).unwrap();
            let sample = e.sample(index);
            let flat =
                preview::thumbnail(&preview::Pass::Flat(Box::new(e.sample(index)))).expect(name);
            assert!(flat.image.pixels.iter().any(|p| p.a() != 0), "{name}");
            let image = preview::thumbnail(&preview::Pass::Thread(flat.outline.unwrap()))
                .unwrap()
                .image;
            assert!(image.pixels.iter().any(|p| p.a() != 0), "{name}");
            assert!(image.width() <= 744 && image.height() <= 120);
            if e.rows[index].font.embroidery {
                assert_eq!(sample.spec.kind, zigzag::params::Kind::Run);
            }
            assert!(preview::plan(&sample).is_some(), "{name}");
        }
    }
}
