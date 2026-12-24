//! What a lesson can depend on, both in the window and in its rehearsal.
use super::*;
use crate::canvas::StitchView;
use crate::view_tools::PenMode;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Review measures visible shape changes. A lesson can also change the
/// document settings, a group, a guide or individual needle points.
pub(super) fn lesson_key(doc: &Document) -> u64 {
    let mut h = DefaultHasher::new();
    crate::review::doc_key(doc).hash(&mut h);
    let mut settings = doc.settings.clone();
    settings.chats = None;
    format!("{settings:?}").hash(&mut h);
    for s in &doc.shapes {
        s.id.hash(&mut h);
        s.groups.hash(&mut h);
        s.satin_guides.hash(&mut h);
        s.stitches.as_ref().map(|st| st.key()).hash(&mut h);
    }
    h.finish()
}

impl Before {
    pub(super) fn indices(&self) -> Vec<usize> {
        let indices: HashMap<_, _> = self.doc.shapes.iter().enumerate().map(|(i, s)| (s.uid, i)).collect();
        self.selected
            .iter()
            .filter_map(|uid| indices.get(uid).copied())
            .collect()
    }

    pub(super) fn playback_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (self.key, self.doc.rev(), self.tool, &self.selected, &self.controls).hash(&mut h);
        h.finish()
    }
}

/// In-process identity only. A blank tab is distinct from any other blank tab.
#[derive(PartialEq)]
pub(super) struct Source {
    rec: u32,
    revision: u64,
    design: u64,
    tool: Tool,
    selection: Vec<usize>,
    controls: Value,
}

impl Studio {
    pub(super) fn lesson_source(&self) -> Source {
        Source {
            rec: self.session.rec,
            revision: self.ed.doc.rev(),
            design: lesson_key(&self.ed.doc),
            tool: self.ws.tool,
            selection: self.sel_indices().to_vec(),
            controls: self.lesson_controls(),
        }
    }

    /// Stable names shared by screen, Back, Replay, saved lessons and the
    /// subprocess. Do not clone transient gestures or the entire workspace.
    pub(super) fn lesson_controls(&self) -> Value {
        let v = &self.ws.view_tools;
        serde_json::json!({
            "grid": v.grid, "snap_to_grid": self.prefs.snap_to_grid, "needle_points": v.points, "density_map": v.density,
            "sewing_order": v.order_labels, "smart_guides": self.prefs.smart_guides,
            "pen_smart_guides": self.prefs.pen_smart_guides,
            "pen_grid": self.prefs.pen_grid,
            "jump_stitches": self.prefs.show_jumps, "sewing_area": self.prefs.show_sewing_area, "edit_direction": self.prefs.edit_direction,
            "edit_connections": self.prefs.edit_connections,
            "display": match v.stitch_view {
                StitchView::Thread => "Thread", StitchView::Lines => "Lines", StitchView::Shapes => "Shapes",
            },
            "pen_mode": match v.pen_mode {
                PenMode::Shape => "Shape", PenMode::Satin => "Satin", PenMode::Manual => "Manual",
            },
            "satin_mode": if self.ws.satin_guides.slice { "Virtual Divisions" } else { "Stitch Direction" },
        })
    }

    pub(super) fn restore_lesson_controls(&mut self, state: &Value) {
        // Older saved lessons have no view state.
        let v = &mut self.ws.view_tools;
        for (key, value) in [
            ("grid", &mut v.grid),
            ("snap_to_grid", &mut self.prefs.snap_to_grid),
            ("needle_points", &mut v.points),
            ("density_map", &mut v.density),
            ("sewing_order", &mut v.order_labels),
            ("smart_guides", &mut self.prefs.smart_guides),
            ("pen_smart_guides", &mut self.prefs.pen_smart_guides),
            ("pen_grid", &mut self.prefs.pen_grid),
            ("jump_stitches", &mut self.prefs.show_jumps),
            ("sewing_area", &mut self.prefs.show_sewing_area),
            ("edit_direction", &mut self.prefs.edit_direction),
            ("edit_connections", &mut self.prefs.edit_connections),
        ] {
            if let Some(on) = state[key].as_bool() {
                *value = on;
            }
        }
        v.stitch_view = match state["display"].as_str() {
            Some("Shapes") => StitchView::Shapes,
            Some("Lines") => StitchView::Lines,
            Some("Thread") => StitchView::Thread,
            _ => v.stitch_view,
        };
        v.pen_mode = match state["pen_mode"].as_str() {
            Some("Shape") => PenMode::Shape,
            Some("Manual") => PenMode::Manual,
            Some("Satin") => PenMode::Satin,
            _ => v.pen_mode,
        };
        if let Some(mode) = state["satin_mode"].as_str() {
            self.ws.satin_guides.slice = mode == "Virtual Divisions";
        }
    }

    /// A kept lesson is over: the person's `own` controls again, where
    /// they're still as the lesson was `kept` with. (One changed since, by
    /// a step or by the person, stays as it is, as after any lesson.)
    pub(super) fn lesson_controls_back(&mut self, own: &Value, kept: &Value) {
        let now = self.lesson_controls();
        let (Some(now), Some(own)) = (now.as_object(), own.as_object()) else { return };
        let back: serde_json::Map<String, Value> =
            own.iter().filter(|(k, v)| now[*k] != **v && now[*k] == kept[k.as_str()]).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !back.is_empty() {
            self.restore_lesson_controls(&Value::Object(back));
            // (A step's own command can have saved the lesson's.)
            self.keep_view();
            self.prefs.save();
        }
    }
}
