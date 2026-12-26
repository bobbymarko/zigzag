//! The canvas's tools, each over the workspace and the editor
//! (`impl Workspace { fn tool(&mut self, ed: &mut Editor, input, rect, …) }`),
//! and the agents' ([`agent`]).

pub mod agent;
pub mod around;
pub mod brush;
pub mod column;
pub mod eyedropper;
pub mod fix;
pub mod shapes;
pub mod view_tools;
pub mod pen;
pub mod build_tools;
pub mod curvature;
pub mod stitch_edit;
pub mod strip;
pub mod rotate;
pub mod canvas;
pub mod lasso;
pub mod layout;
pub mod path_edit;
pub mod path_text;
pub mod path_tools;
pub mod select;

pub mod satin_guides;
pub mod sketch;
