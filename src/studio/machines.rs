//! Machines: the ones ZigZag comes with and the ones you add (remembered
//! between launches), and the Document panel's Machine rows. Choosing one
//! copies its settings into the document and makes it the machine new
//! documents start with.

use crate::app::{
    HOOPS, Studio, accessory_hoop,
    standard_hoop,
};
pub use zigzag::editor::machines::{Machines, YOURS};
use crate::theme::Form;
use eframe::egui;
use std::cmp::Ordering;
use zigzag::document::Document;
// (The tests' too.)
#[allow(unused_imports)]
use zigzag::document::Settings;
use zigzag::machine::profile::{self, Profile};
use zigzag::hoop::Hoop;
use zigzag::i18n::tr;
use zigzag::tr;



/// Your machines from last time; saved (and synced) from now on.
pub fn load() -> Machines {
    let mut m = Machines::load_from(crate::dock::config_file("machines.json"));
    m.on_save = Some(crate::sync::touched);
    m
}

/// The same small Z beside a paired machine in Settings and the pickers.
pub(crate) fn connect_mark(ui: &egui::Ui, rect: egui::Rect) {
    let c = rect.center();
    let p = ui.painter();
    p.rect_filled(egui::Rect::from_center_size(c, egui::Vec2::splat(14.)), 3.5, crate::theme::pal_ui(ui).accent);
    let points = [(-3., -3.5), (3., -3.5), (-3., 3.5), (3., 3.5)];
    p.add(egui::Shape::line(
        points.map(|(x, y)| c + egui::vec2(x, y)).to_vec(),
        egui::Stroke::new(1.6, crate::theme::pal_ui(ui).on_accent()),
    ));
}

/// Put the Z first in narrow fields so a truncated name cannot hide it.
pub(crate) fn machine_value(
    text: egui::RichText,
    paired: bool,
) -> egui::Atoms<'static> {
    if paired {
        egui::Atoms::new((egui::Atom::paint([14., 14.], |ui, args| connect_mark(ui, args.rect)), text))
    } else {
        egui::Atoms::new(text)
    }
}

pub(crate) fn machine_choice(
    ui: &mut egui::Ui, name: &str, selected: bool, paired: bool,
) -> egui::Response {
    if paired {
        let z = egui::Atom::paint([14., 14.], |ui, args| connect_mark(ui, args.rect));
        ui.add(egui::Button::selectable(selected, (name, z)).truncate())
            .on_hover_text(crate::settings::Section::Connect.label())
    } else {
        ui.selectable_label(selected, name)
    }
}

/// The Machine menu's width, and how far a brand's models sit in from it.
const MENU_W: f32 = 280.0;
const BRAND_INDENT: f32 = 18.0;

/// A brand in the Machine menu: an arrow (right, or down when its models
/// are showing under it) and its name. True when clicked.
fn brand_row(ui: &mut egui::Ui, brand: &str, open: bool, strong: bool) -> bool {
    use crate::icons::Icon;
    let p = crate::theme::pal_ui(ui);
    let h = ui.spacing().interact_size.y;
    let (r, resp) =
        ui.allocate_exact_size(egui::Vec2::new(ui.available_width(), h), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, brand_shown(brand)));
    if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, p.hover);
    }
    let arrow = egui::Rect::from_center_size(
        egui::Pos2::new(r.left() + BRAND_INDENT / 2.0, r.center().y),
        egui::Vec2::splat(10.0),
    );
    crate::icons::paint(
        ui.painter(),
        arrow,
        if open { Icon::ChevronDown } else { Icon::ChevronRight },
        p.secondary,
    );
    let color = if strong {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let font = egui::TextStyle::Button.resolve(ui.style());
    ui.painter().text(
        egui::Pos2::new(r.left() + BRAND_INDENT, r.center().y),
        egui::Align2::LEFT_CENTER,
        brand_shown(brand),
        font,
        color,
    );
    resp.clicked()
}


/// A brand as it's shown: the two ZigZag names ([`YOURS`] and "Other")
/// in the language in use, a maker's name as it is. (`brand_of` is a key
/// too, and agents see it: it stays English.)
pub fn brand_shown(brand: &str) -> &str {
    match brand {
        YOURS => tr("Your machines"),
        "Other" => tr("Other"),
        b => b,
    }
}




/// A hoop's name in menus: a standard hoop's, or its size.
pub(crate) fn hoop_name((w, h): (f64, f64)) -> String {
    match standard_hoop((w, h)) {
        Some(x) => zigzag::editor::machines::display_hoop(x.1, w, h),
        None => crate::units::fmt_size(w * 10.0, h * 10.0),
    }
}

/// [`hoop_name`], and its shape if it's round or oval.
pub(crate) fn shaped_hoop_name(h: Hoop) -> String {
    match zigzag::editor::machines::shape_word(h.shape, true) {
        Some(word) => format!("{} · {}", crate::units::fmt_size(h.w * 10.0, h.h * 10.0), word),
        None => hoop_name(h.size()),
    }
}

/// A link the Send to Machine window sends by (Wi-Fi, a USB cable).
pub(crate) fn window_link(link: Option<&str>) -> bool {
    matches!(link, Some("brother-wlan" | "brother-wifi" | "brother-usb"))
}

/// What the toolbar and File menu offer. An export never advertises a
/// live connection to agents or to the USB cable and Wi-Fi window.
pub(crate) enum SendTarget<'a> {
    Skitch,
    Transfer,
    MyPatterns(&'a Profile),
    PesToUsb,
    PesToApp,
}

impl Studio {
    /// The document's machine, if this computer knows it (see
    /// `Workspace::machine`).
    pub fn machine(&self) -> Option<&Profile> {
        self.ws.machine(&self.ed)
    }

    pub(crate) fn send_profile(&self) -> Option<&Profile> {
        let id = self.browse_send_override()
            .or(self.ed.doc.settings.machine.as_deref())
            .or(self.ws.machines.current.as_deref())?;
        self.ws.machines.find(id)
    }

    pub(crate) fn send_target(&self) -> Option<SendTarget<'_>> {
        // Keep a Skitch job accessible even if the document changes.
        match self.direct_link() {
            Some("skitch") => return Some(SendTarget::Skitch),
            link if window_link(link) => return Some(SendTarget::Transfer),
            Some(_) => return None,
            None => {}
        }
        let p = self.send_profile()?;
        match p.based_on.as_deref().unwrap_or(&p.id) {
            "necchi-nch05ax" => Some(SendTarget::MyPatterns(p)),
            "brother-innov-is-750e" | "necchi-c2000" | "veritas-isabelle" if p.format == Some("pes") => {
                Some(SendTarget::PesToUsb)
            }
            "veritas-florence" if p.format == Some("pes") => Some(SendTarget::PesToApp),
            _ if self.paired_machine(&p.id) && p.format.is_some_and(|f| f != "pen") => Some(SendTarget::Transfer),
            _ => None,
        }
    }

    /// Whether ZigZag has a direct machine link (see [`Studio::direct_link`]).
    pub(crate) fn sends_direct(&self) -> bool {
        self.direct_link().is_some()
    }

    /// The file Send writes to the document's machine on its USB cable,
    /// for a machine that shows up as a drive there (a Brother or Baby
    /// Lock: link `brother-usb`, or `brother-wlan`, which has both). A
    /// USB stick is Export's.
    pub(crate) fn usb_format(&self) -> Option<&'static str> {
        if !matches!(self.direct_link(), Some("brother-usb" | "brother-wlan")) {
            return None;
        }
        self.send_profile()?.format.filter(|f| *f != "pen")
    }

    /// Send opens the Send to Machine window (Wi-Fi, a USB cable) rather
    /// than the Skitch's.
    pub(crate) fn sends_by_window(&self) -> bool {
        window_link(self.direct_link())
    }

    /// How the design goes straight to the document's machine (one of
    /// [`profile::LINKS`]), if it does. A document set up for no machine
    /// goes by the one new documents start on; with none chosen there
    /// either, there's none to send to (no Send, no machine in the status
    /// bar) until one is chosen.
    /// And the Skitch's while its window is open or a job is on it: there's
    /// a job to see through. (Sending over Wi-Fi has no job to follow, so
    /// it goes only by the machine: see [`Studio::wlan_window`].)
    pub(crate) fn direct_link(&self) -> Option<&'static str> {
        if self.machine.open || self.machine.sent.is_some() {
            return Some("skitch");
        }
        self.send_profile()?.link
    }

    /// The document's machine by name (see `Workspace::machine_label`).
    pub fn machine_label(&self) -> Option<String> {
        self.ws.machine_label(&self.ed)
    }

    /// Read your machines (remembered from now on). A new document starts
    /// set up for the one you chose last.
    pub fn load_machines(&mut self) {
        self.ws.machines = load();
        if self.tab_is_blank() {
            self.start_on_machine();
        }
    }

    /// An empty document, set up for the machine new documents start with.
    pub(crate) fn blank_document(&self) -> Document {
        let mut d = Document::empty();
        if let Some(p) = self
            .ws.machines
            .current
            .as_deref()
            .and_then(|id| self.ws.machines.find(id))
        {
            p.apply(&mut d.settings, false);
        }
        d
    }

    /// Set the empty document in front up for the machine new documents
    /// start with (not a change to it: nothing to undo or save).
    pub(crate) fn start_on_machine(&mut self) {
        self.ed.doc.settings = self.blank_document().settings;
        self.ed.stable.settings = self.ed.doc.settings.clone();
    }

    /// Make `id` the app's machine (or none): the document's in front now,
    /// and every other tab's as it comes to the front. A document with nothing in it moves to the
    /// machine's default hoop; a design stays in its hoop if the machine
    /// has it.
    pub fn choose_machine(&mut self, id: Option<&str>) {
        match id.and_then(|id| self.ws.machines.find(id)).cloned() {
            Some(p) => p.apply(&mut self.ed.doc.settings, !self.ed.doc.shapes.is_empty()),
            None => self.ed.doc.settings.leave_machine(),
        }
        self.hoop_custom = false;
        self.ws.machines.current = self.ed.doc.settings.machine.clone();
        // (Chosen: a machine you have.)
        if let Some(id) = id {
            self.ws.machines.adopt_unsaved(id);
        }
        self.ws.machines.save();
    }

    /// Set the document in front up for the app's machine, if it was set
    /// up for another: the machine is the app's, not each file's, so every
    /// tab is for the one chosen (and a file opened is set up for it as it
    /// opens). Not an edit of the document, nothing to undo: what it was
    /// saved with is the app's to change. A design keeps its hoop if the
    /// machine has it. (A machine this computer no longer has changes
    /// nothing.)
    pub(crate) fn follow_app_machine(&mut self) {
        if self.ed.doc.settings.machine == self.ws.machines.current {
            return;
        }
        let keep_hoop = !self.ed.doc.shapes.is_empty();
        match self.ws.machines.current.as_deref() {
            Some(id) => {
                let Some(p) = self.ws.machines.find(id).cloned() else {
                    return;
                };
                p.apply(&mut self.ed.doc.settings, keep_hoop);
                p.apply(&mut self.ed.stable.settings, keep_hoop);
            }
            None => {
                self.ed.doc.settings.leave_machine();
                self.ed.stable.settings.leave_machine();
            }
        }
        self.hoop_custom = false;
        self.ed.dirty = true;
    }

    /// The Document panel's Machine row: which machine this design is set
    /// up for, and the way to Settings, where machines are made and
    /// changed.
    pub(crate) fn machine_rows(&mut self, fm: &mut Form) {
        let here = self.ed.doc.settings.machine.clone();
        let mut choose: Option<Option<String>> = None;
        let mut settings = false;
        use crate::theme::ShowValue as _;
        fm.row(tr("Machine"), |ui, lid| {
            let about = match self.machine() {
                Some(p) if p.tested => tr!("{source} Sewn from ZigZag.", source = p.source),
                Some(p) if !p.source.is_empty() => {
                    tr!("{source} Not yet sewn from ZigZag.", source = p.source)
                }
                Some(_) => tr("One of your machines.").to_string(),
                None if here.is_some() => {
                    tr("This design was set up for a machine this computer doesn't have.").to_string()
                }
                None => tr("The machine you're making designs for: its hoops, the file it reads and what it asks of the stitches. Every design open is set up for it.").to_string(),
            };
            self.update_connect(ui.ctx(), true);
            let paired = here.as_deref().is_some_and(|id| self.paired_machine(id));
            let name = self.machine_label().unwrap_or(tr("Any machine").into());
            crate::theme::document_menu(ui, "machine")
                .selected_text(machine_value(crate::theme::value_text(ui, name), paired))
                // (Tall enough that, the brands folded, Machine Settings at
                // the end is in reach without scrolling; within the theme's
                // `default_area_size`, or its last rows are cut off.)
                .height(740.0)
                // (Opening a brand doesn't close the list: choosing does.)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_value(ui, |ui| {
                    // (One width: a brand opened doesn't widen it.)
                    ui.set_width(MENU_W);
                    if let Some(id) = self.machine_list(ui, "menu", here.as_deref(), false) {
                        choose = Some(Some(id));
                    }
                    ui.separator();
                    if ui.selectable_label(here.is_none(), tr("Any machine")).clicked() {
                        choose = Some(None);
                        ui.close();
                    }
                    if ui
                        .selectable_label(false, tr("Machine Settings…"))
                        .on_hover_text(tr("Your machines: add one, change one, or take one off"))
                        .clicked()
                    {
                        settings = true;
                        ui.close();
                    }
                })
                .response
                .labelled_by(lid)
                .on_hover_text(about);
        });
        if let Some(id) = choose {
            self.choose_machine(id.as_deref());
        }
        if settings {
            self.open_settings(crate::settings::Section::Machines);
        }
    }

    fn listed_send_machine(&self, p: &Profile) -> bool {
        if self.browse_send_open() {
            window_link(p.link) || self.paired_machine(&p.id)
        } else {
            p.link.is_some() || self.paired_machine(&p.id)
        }
    }

    /// The machines to choose from, as the Machine menu lists them: yours,
    /// under My Machines (none: no heading), then ZigZag's by brand, each
    /// opening its models under it, in the one list. (Choosing one makes
    /// it yours.) The one picked, if one; `on` is marked. With `sends`,
    /// only those ZigZag connects to and sends a design straight to
    /// (Bluetooth, Wi-Fi, a USB cable): the Send to Machine window's list,
    /// where one that only takes a file would be nothing to send to.
    pub(crate) fn machine_list(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        on: Option<&str>,
        sends: bool,
    ) -> Option<String> {
        let mut picked = None;
        let yours: Vec<(String, String)> = self
            .ws.machines
            .yours()
            .iter()
            .filter(|p| !sends || self.listed_send_machine(p))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        if !yours.is_empty() {
            crate::theme::caption(ui, tr("My Machines"));
            for (id, name) in &yours {
                let selected = on == Some(id.as_str());
                if machine_choice(ui, name, selected, self.paired_machine(id)).clicked() {
                    picked = Some(id.clone());
                    ui.close();
                }
            }
            ui.separator();
        }
        self.brand_menus(ui, key, on, sends).or(picked)
    }

    /// ZigZag's machines by brand, in one list: each brand a row with an
    /// arrow that opens its models under it (the brand of `on` starts
    /// open), in the Machine menu and Settings' + (`key` keeps which are
    /// open). The model picked, if one; `on` is marked. With `sends`, only
    /// the models ZigZag sends straight to, and their brands.
    pub(crate) fn brand_menus(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        on: Option<&str>,
        sends: bool,
    ) -> Option<String> {
        let listed = |p: &&Profile| !sends || self.listed_send_machine(p);
        let mut picked = None;
        let on_brand = on
            .and_then(|id| self.ws.machines.find(id))
            .and_then(|p| self.ws.machines.model_of(p))
            .map(|m| self.ws.machines.brand_of(m));
        let open_id = egui::Id::unique(("machine-brands-open", key));
        let mut open: Vec<String> = ui.data_mut(|d| {
            d.get_temp_mut_or_insert_with(open_id, || on_brand.iter().cloned().collect::<Vec<String>>())
                .clone()
        });
        let entries = profile::builtin()
            .iter()
            .filter(listed)
            .map(|p| (self.ws.machines.brand_of(p), p.model().to_string(), p))
            .collect();
        for (b, models) in by_brand_and_model(entries) {
            let is_open = open.contains(&b);
            if brand_row(ui, &b, is_open, false) {
                if is_open {
                    open.retain(|k| *k != b);
                } else {
                    open.push(b.clone());
                }
            }
            if !is_open {
                continue;
            }
            for p in models {
                let here = on == Some(p.id.as_str());
                let clicked = ui
                    .horizontal(|ui| {
                        ui.add_space(BRAND_INDENT);
                        machine_choice(ui, p.model(), here, self.paired_machine(&p.id)).clicked()
                    })
                    .inner;
                if clicked {
                    picked = Some(p.id.clone());
                    ui.close();
                }
            }
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
        picked
    }

    /// The menu label for the document's hoop if it's another maker's, one
    /// of its machine's, or a standard one (without allocating the whole
    /// hoop menu every frame).
    pub(crate) fn hoop_selected_label(&self) -> Option<String> {
        let s = &self.ed.doc.settings;
        if let Some((brand, h)) = accessory_hoop(s) {
            return Some(format!("{} · {} {}", crate::units::fmt_size(s.hoop.0 * 10.0, s.hoop.1 * 10.0), brand.name, h.name));
        }
        let here = s.hoop();
        let same = |h: &Hoop| h.shape == here.shape && zigzag::machine::profile::same_hoop(h.size(), here.size());
        if self.machine().is_some_and(|p| p.all_hoops().any(|h| same(&h))) {
            return Some(shaped_hoop_name(here));
        }
        HOOPS.iter().any(|h| same(&Hoop::rect(h.2, h.3))).then(|| shaped_hoop_name(here))
    }

    /// Other makers' hoops inside the Document panel's Hoop menu, each
    /// maker's folded away. The chosen hoop's id and sewing field (on the
    /// document's machine) when one is clicked.
    pub(crate) fn accessory_hoop_menu(&self, ui: &mut egui::Ui, custom: bool) -> Option<(&'static str, Hoop)> {
        let on = accessory_hoop(&self.ed.doc.settings).filter(|_| !custom).map(|(_, h)| h.id);
        let model = self.machine().map(|p| self.ws.machines.model_of(p).unwrap_or(p).id.as_str());
        let mut picked = None;
        for brand in zigzag::machine::accessory::BRANDS {
            let open_id = egui::Id::unique(("hoop-brand-open", brand.name));
            let mut is_open: bool = ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(open_id, || brand.hoops.iter().any(|h| on == Some(h.id)))
            });
            if brand_row(ui, brand.name, is_open, false) {
                is_open = !is_open;
            }
            ui.data_mut(|d| d.insert_temp(open_id, is_open));
            if !is_open {
                continue;
            }
            for h in brand.hoops {
                let field = h.on(model);
                let label = format!("{} · {}", crate::units::fmt_size(field.w * 10.0, field.h * 10.0), h.name);
                let clicked = ui
                    .horizontal(|ui| {
                        ui.add_space(BRAND_INDENT);
                        ui.selectable_label(on == Some(h.id), label).clicked()
                    })
                    .inner;
                if clicked {
                    picked = Some((h.id, field));
                    ui.close();
                }
            }
        }
        picked
    }

    /// The Document panel's Hoop menu entries: the machine's hoops (if the
    /// document has one this computer knows), then the standard ones it
    /// hasn't. Each is (hoop, name), with `true` on the first of the
    /// second group when both have entries (a separator goes before it).
    pub(crate) fn hoop_menu(&self) -> Vec<(Hoop, String, bool)> {
        let machine = self.machine();
        let mut out: Vec<(Hoop, String, bool)> =
            machine.iter().flat_map(|p| p.all_hoops()).map(|h| (h, shaped_hoop_name(h), false)).collect();
        let own = out.len();
        for h in &HOOPS {
            let h = Hoop::rect(h.2, h.3);
            if !out[..own].iter().any(|o| o.0 == h) {
                out.push((h, shaped_hoop_name(h), own > 0 && out.len() == own));
            }
        }
        out
    }
}

/// Order by letters without regard to case, and a run of digits by its
/// value, so "PE535" comes before "PE800" and "XJ2" before "XJ10".
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let digits = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut run = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        run.push(c);
                    }
                    run.trim_start_matches('0').to_string()
                };
                let (x, y) = (digits(&mut a), digits(&mut b));
                // Longer without its leading zeros is the bigger number.
                let by_value = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
                if by_value != Ordering::Equal {
                    return by_value;
                }
            }
            (Some(x), Some(y)) => {
                let by_letter = x.to_lowercase().cmp(y.to_lowercase());
                if by_letter != Ordering::Equal {
                    return by_letter;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// `(brand, model, machine)` entries as the menu lists them: brands in
/// order, each with its models in order. Your own machines' group, if
/// listed, goes first and "Other" last, wherever they'd fall by name.
fn by_brand_and_model<T>(entries: Vec<(String, String, T)>) -> Vec<(String, Vec<T>)> {
    let mut entries = entries;
    entries.sort_by(|a, b| natural_cmp(&a.1, &b.1));
    let mut brands: Vec<(String, Vec<T>)> = Vec::new();
    for (brand, _, item) in entries {
        match brands.iter_mut().find(|(b, _)| *b == brand) {
            Some((_, models)) => models.push(item),
            None => brands.push((brand, vec![item])),
        }
    }
    let rank = |b: &str| match b {
        YOURS => 0,
        "Other" => 2,
        _ => 1,
    };
    brands.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then_with(|| natural_cmp(&a.0, &b.0)));
    brands
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_machine_of_yours_kept_before_speeds_takes_its_models() {
        let path = std::env::temp_dir().join(format!("zz-machines-spm-{}.json", std::process::id()));
        let json = serde_json::json!({ "machines": [
            { "id": "my-xj1", "name": "My XJ1", "hoops": ["100x100"], "based_on": "brother-stellaire-xj1" },
            { "id": "my-own", "name": "Mine", "hoops": ["100x100"] },
        ] });
        std::fs::write(&path, json.to_string()).unwrap();
        let m = zigzag::editor::machines::Machines::load_from(Some(path.clone()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(m.find("my-xj1").and_then(|p| p.spm), Some(1050.0));
        assert_eq!(m.find("my-own").and_then(|p| p.spm), None);
    }

    use super::*;
    use eframe::egui::Vec2;

    #[test]
    fn names_order_by_letters_without_case_and_numbers_by_value() {
        let less = |a, b| natural_cmp(a, b) == Ordering::Less;
        assert!(less("Brother PE535", "Brother PE800"));
        assert!(less("Brother PE800", "Brother PR1055X"));
        assert!(less("4×4", "5×7"));
        assert!(less("XJ1", "XJ2"));
        assert!(less("XJ2", "XJ10"));
        assert!(less("Baby Lock", "BERNINA"));
        assert!(less("bernette", "BERNINA"));
        assert!(less("Elna", "Elna 2"));
        assert_eq!(natural_cmp("PFAFF", "pfaff"), Ordering::Equal);
        assert_eq!(natural_cmp("PE007", "PE7"), Ordering::Equal);
    }

    #[test]
    fn brands_and_their_models_are_listed_in_order() {
        let entry = |brand: &str, model: &str| (brand.to_string(), model.to_string(), model.to_string());
        let listed = by_brand_and_model(vec![
            entry("Other", "Zed"),
            entry("Singer", "XL-420"),
            entry("Brother", "PR1055X"),
            entry("bernette", "b79"),
            entry(YOURS, "Zzz"),
            entry("Brother", "PE800"),
            entry("Brother", "pe535"),
            entry("BERNINA", "790"),
        ]);
        let brands: Vec<&str> = listed.iter().map(|(b, _)| b.as_str()).collect();
        assert_eq!(brands, [YOURS, "bernette", "BERNINA", "Brother", "Singer", "Other"]);
        let brother = &listed.iter().find(|(b, _)| b == "Brother").unwrap().1;
        assert_eq!(brother, &["pe535", "PE800", "PR1055X"]);
    }

    #[test]
    fn the_built_in_machines_list_in_order() {
        let entries = profile::builtin()
            .iter()
            .map(|p| (p.brand.clone(), p.model().to_string(), p.model().to_string()))
            .collect();
        let listed = by_brand_and_model(entries);
        assert!(listed.windows(2).all(|w| natural_cmp(&w[0].0, &w[1].0) != Ordering::Greater));
        for (_, models) in &listed {
            assert!(models.windows(2).all(|w| natural_cmp(&w[0], &w[1]) != Ordering::Greater));
        }
    }

    #[test]
    fn one_of_yours_that_zigzag_now_comes_with_stays_among_yours() {
        // (Made before ZigZag came with it: named as ZigZag's is, it has
        // its id. ZigZag's takes its place, still among your machines.)
        let file = std::env::temp_dir()
            .join(format!("zigzag-machines-taken-{}.json", std::process::id()));
        let kept = serde_json::json!({
            "added": ["brother-skitch"],
            "current": "janome-550e",
            "machines": [{"id": "janome-550e", "name": "Janome 550E", "hoops": ["200x360"]}],
        });
        std::fs::write(&file, kept.to_string()).unwrap();
        let m = Machines::load_from(Some(file.clone()));
        let _ = std::fs::remove_file(&file);
        assert!(m.mine.is_empty());
        assert_eq!(m.added, ["brother-skitch", "janome-550e"]);
        assert_eq!(m.current.as_deref(), Some("janome-550e"));
        // The same from another computer's.
        let mut other = Machines::load_from(None);
        other.set_mine_json(&kept);
        assert!(other.mine.is_empty());
        assert_eq!(other.added, ["brother-skitch", "janome-550e"]);
    }

    #[test]
    fn your_machines_are_remembered_and_told_apart() {
        let file =
            std::env::temp_dir().join(format!("zigzag-machines-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        // A new install: none of your own, and new documents start on
        // the Skitch until you choose another (or none).
        let mut m = Machines::load_from(Some(file.clone()));
        assert!(m.mine.is_empty());
        assert_eq!(m.current.as_deref(), Some("brother-skitch"));
        let a = m.add("Shop Tajima", (300.0, 200.0));
        let b = m.add("Shop Tajima", (150.0, 150.0));
        // (Nor can one of yours take the id of one of ZigZag's.)
        let c = m.add("Melco Summit", (100.0, 100.0));
        assert_eq!(
            [a.as_str(), b.as_str(), c.as_str()],
            ["shop-tajima", "shop-tajima-2", "melco-summit-2"]
        );
        m.mine[0].format = profile::machine_format("dst");
        m.current = Some(a.clone());
        m.save();
        let mut back = Machines::load_from(Some(file.clone()));
        assert_eq!(back.mine, m.mine);
        assert_eq!(back.current, Some(a.clone()));
        assert_eq!(
            back.named("shop tajima").map(|p| p.id.as_str()),
            Some("shop-tajima")
        );
        assert_eq!(back.all().count(), profile::builtin().len() + 3);
        // Taking the machine in use off your machines: the first of yours
        // (the Skitch a new install has).
        back.let_go(&a);
        let again = Machines::load_from(Some(file.clone()));
        assert_eq!(
            (again.mine.len(), again.current.as_deref()),
            (2, Some("brother-skitch"))
        );
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn send_is_offered_for_a_machine_zigzag_sends_to() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 900.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        h.run_steps(3);
        let offered = |h: &Harness<'_, Studio>| h.query_by_label("Send to Skitch").is_some();
        // No machine chosen anywhere: nothing to send to, so no Send and
        // no machine in the status bar.
        assert!(!h.state().sends_direct() && !offered(&h));
        assert!(h.query_by_label("Skitch status").is_none());
        assert!(h.query_by_label("Wi-Fi machine status").is_none());
        // A machine whose file isn't known: no Send in the toolbar, and
        // the File menu's is greyed.
        h.state_mut().choose_machine(Some("viking-jade-35"));
        h.run_steps(3);
        assert!(!h.state().sends_direct() && !offered(&h));
        assert!(
            !h.state()
                .action_enabled(crate::commands::Action::SendToMachine)
        );
        // An agent is told why, and what to do instead.
        let r = h
            .state_mut()
            .run_tool("send_to_skitch", &serde_json::json!({}));
        let said = match &r.content[0] {
            crate::mcp::Content::Text(t) => t.clone(),
            _ => String::new(),
        };
        assert!(
            r.is_error && said.contains("Designer Jade 35") && said.contains("export"),
            "{said}"
        );
        assert!(!h.state().machine.open, "its window stays shut");
        // One that takes a file (on a stick: Export's), the same.
        h.state_mut().choose_machine(Some("melco-summit"));
        h.run_steps(3);
        assert!(!h.state().sends_direct() && !offered(&h));
        // The 750E reads PES from a stick, without a direct connection.
        h.state_mut().choose_machine(Some("brother-innov-is-750e"));
        assert!(matches!(h.state().send_target(), Some(SendTarget::PesToUsb)));
        assert_eq!(h.state().usb_format(), None);
        // A Brother on its USB cable: Send to Machine.
        h.state_mut().choose_machine(Some("brother-4x4"));
        h.run_steps(3);
        assert!(h.state().sends_direct() && !offered(&h));
        assert!(h.query_by_label("Send to Machine").is_some());
        // The Skitch: there again.
        h.state_mut().choose_machine(Some("brother-skitch"));
        h.run_steps(3);
        assert!(h.state().sends_direct() && offered(&h));
        // A document set up for none goes by the machine new documents
        // start on.
        h.state_mut().ed.doc.settings.machine = None;
        h.state_mut().ws.machines.current = Some("janome-550e".into());
        h.run_steps(3);
        assert!(!offered(&h));
        // One of your own that's a Skitch too (a copy of ZigZag's keeps
        // how it's sent to), and one of your own that isn't.
        let copy = h.state_mut().ws.machines.duplicate("brother-skitch").unwrap();
        assert_eq!(h.state().ws.machines.find(&copy).unwrap().link, Some("skitch"));
        h.state_mut().choose_machine(Some(&copy));
        h.run_steps(3);
        assert!(offered(&h));
        let mut p = h.state().ws.machines.find(&copy).unwrap().clone();
        p.link = None;
        h.state_mut().update_machine(p.clone());
        h.run_steps(3);
        assert!(!offered(&h));
        // (And it's kept that way in the file of your machines.)
        let back = Profile::from_json(&p.to_json()).unwrap();
        assert_eq!(back.link, None);
        p.link = Some("skitch");
        assert_eq!(
            Profile::from_json(&p.to_json()).unwrap().link,
            Some("skitch")
        );
        // While its window is open it stays, whatever the machine: there's
        // a job to see through.
        h.state_mut().choose_machine(Some("melco-summit"));
        h.state_mut().machine.open = true;
        h.run_steps(3);
        assert!(h.state().sends_direct());
    }

    #[test]
    fn zigzag_starts_on_the_default_machine() {
        let dir = std::env::temp_dir().join(format!("zigzag-default-machine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("machines.json");
        let mut m = Machines::load_from(Some(file.clone()));
        // A new install has the Skitch: your only machine, so the default.
        assert_eq!(m.yours().len(), 1);
        assert_eq!(m.default_machine(), Some("brother-skitch"));
        // Automatic, with none: the one used last.
        m.let_go("brother-skitch");
        m.current = Some("janome-550e".into());
        m.save();
        assert_eq!(m.default_machine(), None);
        assert_eq!(Machines::load_from(Some(file.clone())).current.as_deref(), Some("janome-550e"));
        // With just one, that one.
        let mine = m.add_from("Shop machine".into(), &Settings::default());
        assert_eq!(m.default_machine(), Some(mine.as_str()));
        m.save();
        assert_eq!(Machines::load_from(Some(file.clone())).current.as_deref(), Some(mine.as_str()));
        // With two, the one used last again.
        m.duplicate(&mine).unwrap();
        m.save();
        assert_eq!(Machines::load_from(Some(file.clone())).current.as_deref(), Some("janome-550e"));
        // Any machine, chosen with just one of yours, is still Any machine
        // the next time (Automatic doesn't put the one back).
        let mut only = Machines::load_from(Some(file.clone()));
        let spare = only.mine.last().map(|p| p.id.clone()).unwrap();
        only.let_go(&spare);
        assert_eq!(only.yours().len(), 1);
        only.current = None;
        only.save();
        assert_eq!(Machines::load_from(Some(file.clone())).current, None);
        // One chosen: that one, whatever was used last.
        m.default = Some("brother-5x7".into());
        m.save();
        let back = Machines::load_from(Some(file.clone()));
        assert_eq!(back.current.as_deref(), Some("brother-5x7"));
        assert_eq!(back.default.as_deref(), Some("brother-5x7"));
        // Forgetting a default that's yours goes back to Automatic.
        m.default = Some(mine.clone());
        m.let_go(&mine);
        assert_eq!(m.default, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A machine's name in Settings, clicked, is a field: Return keeps
    /// the name typed (one of ZigZag's made yours, in its place), Escape
    /// leaves it.
    #[test]
    fn a_machine_is_renamed_by_clicking_its_name() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut s = Studio::with_file(None, None);
        s.choose_machine(Some("brother-5x7"));
        s.open_settings(crate::settings::Section::Machines);
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1000.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(3);
        let named = "Brother 5×7 (SE2000, PE900)";
        h.get_by_label(&format!("Rename {named}")).click();
        h.run_steps(3);
        h.get_by_label("Machine name").type_text(" upstairs");
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
        let id = h.state().ws.machines.current.clone().unwrap();
        assert!(h.state().ws.machines.is_mine(&id), "yours now");
        assert_eq!(h.state().ws.machines.find(&id).unwrap().name, format!("{named} upstairs"));
        assert!(h.state().settings_ui.renaming.is_none());
        // Escape: as it was.
        h.get_by_label(&format!("Rename {named} upstairs")).click();
        h.run_steps(3);
        h.get_by_label("Machine name").type_text("!");
        h.run_steps(2);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert_eq!(h.state().ws.machines.find(&id).unwrap().name, format!("{named} upstairs"));
        assert!(h.state().settings_ui.open, "Escape ends the renaming, not Settings");
    }

    #[test]
    fn the_machine_is_the_apps_in_every_tab() {
        let mut s = Studio::with_file(None, None);
        s.choose_machine(Some("brother-5x7"));
        // A design set up for another machine (as a file from someone
        // else's would be), in a tab of its own.
        s.new_tab();
        s.ed.doc.shapes = Studio::with_file(None, None).blank_document().shapes;
        let janome = s.ws.machines.find("janome-550e").unwrap().clone();
        janome.apply(&mut s.ed.doc.settings, false);
        s.ed.stable = s.ed.doc.clone();
        s.follow_app_machine();
        assert_eq!(s.ed.doc.settings.machine.as_deref(), Some("brother-5x7"));
        assert_eq!(s.ed.doc.settings.hoop, (130.0, 180.0));
        assert!(!s.ed.modified, "set up for it, not changed");
        // Choosing another in one tab sets every tab up for it.
        s.choose_machine(Some("janome-550e"));
        s.switch_tab(0);
        s.follow_app_machine();
        assert_eq!(s.ed.doc.settings.machine.as_deref(), Some("janome-550e"));
        // Any machine, the same.
        s.choose_machine(None);
        s.switch_tab(1);
        s.follow_app_machine();
        assert_eq!(s.ed.doc.settings.machine, None);
        // An agent choosing one chooses the app's.
        s.run_mcp_call("set_document", &serde_json::json!({"machine": "brother-5x7"}));
        assert_eq!(s.ws.machines.current.as_deref(), Some("brother-5x7"));
    }

    #[test]
    fn a_machine_file_opens_in_the_smallest_hoop_it_fits() {
        // 127.4 × 183.6 mm: too long for 130 × 180.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="140mm" height="200mm" viewBox="0 0 140 200">
          <path id="frame_run" d="M 5 5 H 132.4 V 188.6 H 5 Z" fill="none" stroke="#000"/>
        </svg>"##;
        let plan = zigzag::document::Document::from_svg(svg, "frame", None).unwrap().plan();
        let dir = std::env::temp_dir().join(format!("tl-hoop-fit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("frame.dst");
        std::fs::write(&path, zigzag::formats::write_format(&plan, "dst").unwrap()).unwrap();
        let open = |machine: Option<&str>| {
            let mut s = Studio::with_file(None, None);
            s.choose_machine(machine);
            s.load(&path);
            s.follow_app_machine();
            assert!(!s.ed.modified, "set up for it, not changed");
            assert!(!s.ed.doc.hoop_to_fit);
            s.ed.doc.settings.hoop
        };
        // W6's EU7 has 100 × 100, 130 × 200 and 150 × 250 among its hoops.
        assert_eq!(open(Some("w6-eu7-exklusive")), (130.0, 200.0));
        // No machine: the standard hoops (130 × 200 isn't one).
        assert_eq!(open(None), (140.0, 200.0));
        // Too big for any of the machine's: its biggest.
        assert_eq!(open(Some("brother-5x7")), (130.0, 180.0));
        // Same 82 mm box, different fit in the 90 mm round hoop.
        for (outline, diameter) in [
            (r#"<circle cx="50" cy="50" r="41"/>"#, 90.0),
            (r#"<rect x="9" y="9" width="82" height="82"/>"#, 120.0),
        ] {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
                <g stroke="red" fill="none">{outline}</g></svg>"#);
            let plan = zigzag::document::Document::from_svg(&svg, "frame", None).unwrap().plan();
            std::fs::write(&path, zigzag::formats::write_format(&plan, "dst").unwrap()).unwrap();
            assert_eq!(open(Some("bernina-e-16")), (diameter, diameter));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_document_starts_on_the_machine_chosen() {
        let mut s = Studio::with_file(None, None);
        s.choose_machine(Some("brother-5x7"));
        assert_eq!(s.ed.doc.settings.hoop, (130.0, 180.0));
        assert_eq!(s.ws.machines.current.as_deref(), Some("brother-5x7"));
        s.new_tab();
        assert!(s.tab_is_blank(), "set up for the machine, not changed");
        assert_eq!(s.ed.doc.settings.machine.as_deref(), Some("brother-5x7"));
        assert_eq!(s.ed.doc.settings.hoop, (130.0, 180.0));
        // Closing the only tab leaves a new document, set up the same.
        s.switch_tab(0);
        s.close_tab(0);
        assert_eq!(s.tab_count(), 1);
        s.close_tab(0);
        assert_eq!(s.ed.doc.settings.machine.as_deref(), Some("brother-5x7"));
        // Any machine: new documents are as they always were.
        s.choose_machine(None);
        s.new_tab();
        assert_eq!(s.ed.doc.settings, Settings::default());
    }

    #[test]
    fn the_document_panel_chooses_a_machine_and_settings_makes_them() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        crate::theme::install_look(&h.ctx);
        h.run_steps(4);
        // No machines of yours yet, here: no My Machines, just ZigZag's by
        // brand, each a submenu of its models.
        h.get_by_label("Machine").click();
        h.run_steps(3);
        assert!(h.query_by_label("My Machines").is_none());
        assert!(h.query_by_label("Memory Craft 500E").is_none(), "in its brand");
        h.get_by_label("Janome").click();
        h.run_steps(3);
        assert!(h.query_by_label("Memory Craft 500E").is_some(), "Janome's");
        assert!(h.query_by_label("Luminaire XP3").is_none(), "not Brother's");
        h.get_by_label("Memory Craft 550E").click();
        h.run_steps(4);
        assert_eq!(
            h.state().ed.doc.settings.machine.as_deref(),
            Some("janome-550e")
        );
        assert!(h.state().ws.machines.is_yours("janome-550e"), "chosen: yours now");
        assert_eq!(h.state().hoop_dims(), (200.0, 360.0));
        assert_eq!(
            h.state().hoop_label(),
            "200 × 360 mm · Janome Memory Craft 550E"
        );
        // Its hoops lead the Hoop menu, then the standard ones it hasn't.
        let menu = h.state().hoop_menu();
        let names: Vec<&str> = menu.iter().map(|x| x.1.as_str()).collect();
        assert_eq!(
            names[..5],
            [
                "200 × 360 mm",
                "200 × 200 mm",
                "140 × 200 mm · Janome B",
                "140 × 140 mm",
                "20 × 60 mm"
            ]
        );
        assert_eq!(menu.len(), 4 + HOOPS.len() - 2);
        let rules: Vec<usize> = (0..menu.len()).filter(|&k| menu[k].2).collect();
        assert_eq!(rules, [4]);
        // One of the machine's hoops isn't a custom hoop, standard or not.
        assert!(h.query_by_label("Hoop height").is_none());
        h.get_by_label("Hoop").click();
        h.run_steps(3);
        h.get_by_label("140 × 140 mm").click();
        h.run_steps(4);
        assert_eq!(h.state().hoop_dims(), (140.0, 140.0));
        // The panel chooses machines; making and changing them is in
        // Settings, from the end of the machine menu. Nothing of that is in
        // the panel itself.
        for gone in ["Min stitch", "Tie-ins & tie-offs", "Reads", "Stitch Rules"] {
            assert!(
                h.query_by_label(gone).is_none(),
                "{gone} is in Settings now"
            );
        }
        assert!(!h.state().settings_ui.open);
        assert!(h.query_by_label("Machine Settings").is_none(), "no gear");
        h.get_by_label("Machine").click();
        h.run_steps(3);
        // (Yours now, at the top, under My Machines.)
        assert!(h.query_by_label("My Machines").is_some());
        assert!(h.query_by_label("Janome Memory Craft 550E").is_some());
        // (Janome open, as it was left; folded, the list's end is in
        // reach without scrolling.)
        assert!(h.query_by_label("Memory Craft 500E").is_some());
        h.get_by_label("Janome").click();
        h.run_steps(3);
        h.get_by_label("Machine Settings…").click();
        h.run_steps(4);
        assert!(h.state().settings_ui.open);
        assert_eq!(
            h.state().settings_ui.machine.as_deref(),
            Some("janome-550e")
        );
        // Your machines are listed, each with how it's reached.
        assert!(h.query_all_by_label("Janome Memory Craft 550E").next().is_some());
        // Read only, until a part's pencil (shown with the pointer over
        // it): then one of ZigZag's is made yours to change, under the
        // same name, in its place.
        assert!(h.query_by_label("Machine name").is_none());
        h.get_by_label("File format").hover();
        h.run_steps(3);
        h.get_by_label("Edit Machine").click();
        h.run_steps(4);
        let copy = h.state().settings_ui.machine.clone().unwrap();
        assert!(h.state().ws.machines.is_mine(&copy));
        assert!(!h.state().ws.machines.is_yours("janome-550e"), "in its place");
        assert_eq!(h.state().ws.machines.current.as_deref(), Some(copy.as_str()));
        assert_eq!(h.state().ws.machines.find(&copy).unwrap().name, "Janome Memory Craft 550E");
        assert_eq!(h.state().ws.machines.find(&copy).unwrap().hoops.len(), 4);
        assert!(h.query_by_label("Machine name").is_some());
        h.get_by_label("Done Editing Machine").click();
        h.run_steps(3);
        assert!(h.query_by_label("Machine name").is_none());
        // + adds one: from ZigZag's, by brand (another of one you have is
        // yours, numbered, and says what model it is), or one of your own,
        // which starts from the document's hoop, its name to be typed.
        h.get_by_label("Add Machine…").click();
        h.run_steps(3);
        // (A brand opened scrolls the list: the menu keeps its size.)
        let size = |h: &Harness<'_, Studio>| {
            use egui_kittest::kittest::NodeT;
            h.get_by_label("Custom Machine…").accesskit_node().bounding_box().unwrap()
        };
        let before = size(&h);
        h.get_by_label("Brother").click();
        h.run_steps(3);
        let after = size(&h);
        assert!((after.x1 - after.x0) <= (before.x1 - before.x0) + 1.0, "{before:?} → {after:?}");
        assert!(after.y0 - before.y0 < 40.0, "{before:?} → {after:?}");
        h.get_by_label("Brother").click();
        h.run_steps(3);
        h.get_by_label("Janome").scroll_to_me();
        h.run_steps(20);
        h.get_by_label("Janome").click();
        h.run_steps(3);
        h.get_by_label("Memory Craft 550E").scroll_to_me();
        h.run_steps(20);
        h.get_by_label("Memory Craft 550E").click();
        h.run_steps(4);
        let second = h.state().settings_ui.machine.clone().unwrap();
        assert_ne!(second, copy);
        let m = h.state().ws.machines.find(&second).unwrap().clone();
        assert_eq!(m.name, "Janome Memory Craft 550E 2");
        assert_eq!(h.state().ws.machines.model_of(&m).unwrap().id, "janome-550e");
        assert_eq!(h.state().ws.machines.yours().len(), 2);
        h.get_by_label("Add Machine…").click();
        h.run_steps(3);
        h.get_by_label("Custom Machine…").click();
        h.run_steps(4);
        let new = h.state().settings_ui.machine.clone().unwrap();
        assert!(h.query_by_label("Machine name").is_some());
        let hoop = h.state().ed.doc.settings.hoop;
        assert_ne!(new, copy);
        assert_eq!(h.state().ws.machines.find(&new).unwrap().hoops, [hoop]);
        // The check on a machine's row makes it the default: ZigZag starts
        // on it, and it's the one in use now (new documents too). Again,
        // and it isn't (Automatic); and once more. Done closes the window.
        h.get_by_label("Default: New Machine").click();
        h.run_steps(3);
        assert_eq!(h.state().ws.machines.default.as_deref(), Some(new.as_str()));
        assert_eq!(h.state().ws.machines.current.as_deref(), Some(new.as_str()));
        h.get_by_label("Default: New Machine").click();
        h.run_steps(3);
        assert_eq!(h.state().ws.machines.default, None);
        h.get_by_label("Default: New Machine").click();
        h.run_steps(3);
        assert_eq!(h.state().ws.machines.default.as_deref(), Some(new.as_str()));
        h.get_by_label("Done Editing Machine").click();
        h.run_steps(2);
        h.get_by_label("Done").click();
        h.run_steps(4);
        assert!(!h.state().settings_ui.open);
        h.state_mut().new_tab();
        h.run_steps(3);
        assert_eq!(
            h.state().ed.doc.settings.machine.as_deref(),
            Some(new.as_str())
        );
        assert_eq!(h.state().ed.doc.settings.hoop, hoop);
        // The other sections: units, appearance and the GPU; the agent.
        h.state_mut()
            .open_settings(crate::settings::Section::General);
        h.run_steps(4);
        assert!(h.query_by_label("Draw stitches on the GPU").is_some());
        // (And whether the panels show every setting: they do, until
        // it's turned off here.)
        assert!(h.state().prefs.advanced);
        h.get_by_label("Show advanced settings").click();
        h.run_steps(3);
        assert!(!h.state().prefs.advanced);
        h.get_by_label("Show advanced settings").click();
        h.run_steps(3);
        assert!(h.state().prefs.advanced);
        if cfg!(target_os = "linux") {
            h.state_mut()
                .open_settings(crate::settings::Section::Appearance);
            h.run_steps(4);
            h.get_by_label("One theme").click();
            h.run_steps(3);
            h.get_by_label("Dark").scroll_to_me();
            h.run_steps(20);
            h.get_by_label("Dark").click();
            h.run_steps(3);
            assert_eq!(
                h.state().prefs.appearance,
                crate::settings::Appearance::Dark
            );
            assert_eq!(h.state().prefs.theme, "dark");
        } else {
            h.get_by_label("Dark").scroll_to_me();
            h.run_steps(20);
            h.get_by_label("Dark").click();
            h.run_steps(3);
            assert_eq!(
                h.state().prefs.appearance,
                crate::settings::Appearance::Dark
            );
        }
        // (The Agent panel has the same name as the section: opened here
        // as the menu would.)
        h.state_mut().open_settings(crate::settings::Section::Agent);
        h.run_steps(4);
        assert!(h.query_by_label("Let agents connect").is_some());
        assert!(
            h.query_by_label("Keep a log of what agents do").is_some()
                && h.query_by_label("Show Log").is_some()
        );
        h.get_by_label("Let agents connect").scroll_to_me();
        h.run_steps(20);
        h.get_by_label("Let agents connect").click();
        h.run_steps(3);
        assert_eq!(h.state().prefs.agent_port(), None);
    }

    #[test]
    fn mighty_hoops_are_selectable_in_the_document_panel() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        crate::theme::install_look(&h.ctx);
        h.run_steps(4);

        h.get_by_label("Hoop").click();
        h.run_steps(3);
        assert!(h.query_by_label("115 × 115 mm · 5.5″").is_none(), "collapsed at first");
        h.get_by_label("Mighty Hoop").click();
        h.run_steps(3);
        h.get_by_label("115 × 115 mm · 5.5″").scroll_to_me();
        h.run_steps(20);
        h.get_by_label("115 × 115 mm · 5.5″").click();
        h.run_steps(4);
        assert_eq!(h.state().hoop_dims(), (115.0, 115.0));
        assert_eq!(
            h.state().ed.doc.settings.hoop_preset.as_deref(),
            Some("mighty-115x115")
        );
        assert!(!h.state().hoop_custom);
        assert_eq!(h.state().hoop_label(), "115 × 115 mm · Mighty Hoop 5.5″");
        assert!(h.query_by_label("Hoop height").is_none(), "not custom");

        // Saving and reopening preserves the chosen Mighty Hoop preset label.
        let saved = h.state().ed.doc.to_svg().unwrap();
        assert!(saved.contains("hoop_preset=mighty-115x115"), "{saved}");
        let reopened = Document::from_svg(&saved, "mighty", None).unwrap();
        h.state_mut().new_tab();
        h.state_mut().set_document(reopened);
        h.run_steps(3);
        assert_eq!(h.state().hoop_label(), "115 × 115 mm · Mighty Hoop 5.5″");
        assert!(h.query_by_label("Hoop height").is_none());

        // Switching to Custom with the exact same 115 × 115 mm dimensions
        // clears the preset and keeps the Custom label after reopening.
        h.get_by_label("Hoop").click();
        h.run_steps(3);
        h.get_by_label("Custom").scroll_to_me();
        h.run_steps(20);
        h.get_by_label("Custom").click();
        h.run_steps(4);
        assert_eq!(h.state().hoop_dims(), (115.0, 115.0));
        assert_eq!(h.state().ed.doc.settings.hoop_preset, None);
        assert_eq!(h.state().hoop_label(), "Custom · 115 × 115 mm");
        assert!(h.query_by_label("Hoop height").is_some());

        // A Custom choice in this tab must not override the original tab's preset.
        h.state_mut().switch_tab(0);
        h.run_steps(4);
        assert_eq!(h.state().hoop_label(), "115 × 115 mm · Mighty Hoop 5.5″");
        assert!(!h.state().hoop_custom);
        assert!(h.query_by_label("Hoop height").is_none(), "switched tabs");
        h.state_mut().switch_tab(1);
        h.run_steps(4);
        assert!(h.state().hoop_custom);
        assert!(h.query_by_label("Hoop height").is_some());

        // Undo and redo change only the preset, not the field dimensions.
        h.state_mut().ed.pending_history = Some(crate::app::History::Undo);
        h.run_steps(4);
        assert_eq!(h.state().hoop_label(), "115 × 115 mm · Mighty Hoop 5.5″");
        assert!(h.query_by_label("Hoop height").is_none(), "undid Custom");
        h.state_mut().ed.pending_history = Some(crate::app::History::Redo);
        h.run_steps(4);
        assert_eq!(h.state().hoop_label(), "Custom · 115 × 115 mm");
        assert!(h.query_by_label("Hoop height").is_some());

        let saved_custom = h.state().ed.doc.to_svg().unwrap();
        assert!(!saved_custom.contains("hoop_preset="), "{saved_custom}");
        let reopened_custom = Document::from_svg(&saved_custom, "custom", None).unwrap();
        h.state_mut().set_document(reopened_custom);
        h.run_steps(3);
        assert_eq!(h.state().hoop_dims(), (115.0, 115.0));
        assert_eq!(h.state().hoop_label(), "Custom · 115 × 115 mm");
        assert!(h.query_by_label("Hoop height").is_some());
    }

    #[test]
    fn a_hoops_name_and_place_in_the_menu_say_its_shape() {
        use zigzag::hoop::HoopShape;
        let mut s = Studio::with_file(None, None);
        s.choose_machine(Some("brother-pr1055x"));
        let menu = s.hoop_menu();
        let named = |name: &str| menu.iter().find(|x| x.1 == name).map(|x| x.0);
        let round = named("100 × 100 mm · round").unwrap();
        assert_eq!(round.shape, HoopShape::Round);
        assert_eq!(named("100 × 100 mm · Skitch / PE"), Some(Hoop::rect(100.0, 100.0)));
        s.ed.doc.settings.set_hoop(round, None);
        assert_eq!(s.hoop_selected_label().as_deref(), Some("100 × 100 mm · round"));
        assert_eq!(s.hoop_label(), "100 × 100 mm · round · Brother PR1055X (10-needle)");
        // An extra: never picked for someone, only by them.
        for size in [(120.0, 40.0), (80.0, 135.0)] {
            assert_eq!(s.ws.hoop_for_size(size).unwrap().shape, HoopShape::Rect, "{size:?}");
        }
        // Agents name it as they're told it, and a size alone is the square.
        for (id, shape) in [("130x130 round", "round"), ("100x100", "rect"), ("100x100 round", "round")] {
            let r = s.run_tool("set_document", &serde_json::json!({ "hoop": id }));
            assert!(!r.is_error, "{id}");
            assert_eq!(s.ed.doc.settings.hoop().shape.id(), shape, "{id}");
        }
        s.choose_machine(Some("bernina-e-16"));
        for id in ["90x90", "90 x 90", "90 × 90", "90 x 90 round", "90x90 rect"] {
            let r = s.run_tool("set_document", &serde_json::json!({ "hoop": id }));
            assert!(!r.is_error, "{id}");
            let shape = if id.ends_with("rect") { HoopShape::Rect } else { HoopShape::Round };
            assert_eq!(s.ed.doc.settings.hoop().shape, shape, "{id}");
        }
        // A Mighty Hoop is the size its maker says, and on a Melco, Melco's.
        for (machine, size) in [("brother-pr1055x", (115.0, 115.0)), ("melco-summit", (111.0, 111.0))] {
            s.choose_machine(Some(machine));
            let model = s.machine().map(|p| p.id.clone());
            let field = zigzag::machine::accessory::find("mighty-115x115").unwrap().1.on(model.as_deref());
            assert_eq!(field.size(), size);
            s.ed.doc.settings.set_hoop(field, Some("mighty-115x115"));
            assert!(s.hoop_label().ends_with("· Mighty Hoop 5.5″"), "{}", s.hoop_label());
        }
    }

    #[test]
    fn bai_machines_are_selectable_in_the_document_panel() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;
        let mut h = Harness::builder()
            .with_size(Vec2::new(1400.0, 1500.0))
            .build_ui_state(
                |ui, s: &mut Studio| s.frame(ui),
                Studio::with_file(None, None),
            );
        crate::theme::install_look(&h.ctx);
        h.run_steps(4);

        h.get_by_label("Machine").click();
        h.run_steps(3);
        h.get_by_label("BAi").click();
        h.run_steps(3);
        assert!(h.query_by_label("The Mirror (15-needle)").is_some());
        assert!(h.query_by_label("The Vision (15-needle)").is_some());
        assert!(h.query_by_label("The Vision 2-Head (15-needle)").is_some());
        h.get_by_label("The Vision (15-needle)").click();
        h.run_steps(4);
        assert_eq!(
            h.state().ed.doc.settings.machine.as_deref(),
            Some("bai-the-vision")
        );
        assert_eq!(h.state().hoop_dims(), (500.0, 400.0));
        assert_eq!(
            h.state().hoop_label(),
            "500 × 400 mm · BAi The Vision (15-needle)"
        );
    }
}
