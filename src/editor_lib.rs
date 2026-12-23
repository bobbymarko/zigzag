//! Window-independent editing and optional rendering on top of the engine.
#![recursion_limit = "256"]
#![cfg(feature = "editor")]

pub use zigzag_core::*;
pub mod editor;
