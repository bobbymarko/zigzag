//! Hoops other makers sell for many machines (Mighty Hoop, SewTalent…), out
//! of `accessory_hoops.json`. A design in one keeps its id
//! (`Settings::hoop_preset`) beside its sewing field.

use crate::hoop::{Hoop, HoopShape};
use crate::machine::profile::same_hoop;

/// One maker's hoops, smallest first.
pub struct Brand {
    pub name: &'static str,
    /// Where the sizes and shapes come from.
    pub source: &'static str,
    pub hoops: &'static [Accessory],
}

pub struct Accessory {
    pub id: &'static str,
    /// The maker's name for it, without the brand: its nominal size, mostly.
    pub name: &'static str,
    /// Its sewing field.
    pub field: Hoop,
    /// Its sewing field on a Melco, where Melco's own software has another.
    pub melco: Option<Hoop>,
}

include!(concat!(env!("OUT_DIR"), "/accessory_hoops.rs"));

impl Accessory {
    /// Its sewing field on a machine of model `model` (a built-in
    /// machine's id), if any.
    pub fn on(&self, model: Option<&str>) -> Hoop {
        match self.melco {
            Some(h) if model.is_some_and(|m| m.starts_with("melco-")) => h,
            _ => self.field,
        }
    }

    /// The field of this size it has, on one machine or another.
    pub fn of_size(&self, size: (f64, f64)) -> Option<Hoop> {
        [Some(self.field), self.melco].into_iter().flatten().find(|h| same_hoop(h.size(), size))
    }
}

/// The hoop with this id, and its maker.
pub fn find(id: &str) -> Option<(&'static Brand, &'static Accessory)> {
    BRANDS.iter().find_map(|b| Some((b, b.hoops.iter().find(|h| h.id == id)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accessory_hoop_is_whole_and_its_own() {
        let all: Vec<_> = BRANDS.iter().flat_map(|b| b.hoops.iter().map(move |h| (b, h))).collect();
        assert!(BRANDS.len() >= 3 && all.len() >= 50);
        for (i, (b, h)) in all.iter().enumerate() {
            assert_eq!(h.id, crate::machine::profile::slug(h.id));
            assert!(!b.source.is_empty() && !h.name.is_empty() && !h.name.contains(b.name), "{}", h.id);
            assert!(!all[..i].iter().any(|(_, o)| o.id == h.id), "{} twice", h.id);
            assert_eq!(h.of_size(h.field.size()), Some(h.field));
        }
    }

    /// A design kept by 0.1.27 in any of its Mighty Hoops is still in it.
    #[test]
    fn hoops_already_in_files_keep_their_ids_and_sizes() {
        for h in BRANDS[0].hoops {
            let size = h.id.strip_prefix("mighty-").and_then(crate::document::parse_hoop);
            assert_eq!(size, Some(h.field.size()), "{}", h.id);
        }
    }

    #[test]
    fn melcos_sizes_are_for_melcos() {
        let h = find("mighty-115x115").unwrap().1;
        assert_eq!(h.on(None).size(), (115.0, 115.0));
        assert_eq!(h.on(Some("brother-pr")).size(), (115.0, 115.0));
        assert_eq!(h.on(Some("melco-summit")).size(), (111.0, 111.0));
        assert_eq!(h.of_size((111.0, 111.0)).unwrap().shape, HoopShape::Rounded { radius: 17.0 });
    }
}
