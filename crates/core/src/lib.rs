//! Everything in jshot that does not need macOS.
//!
//! The app crate owns windows, permissions and capture. This crate owns the
//! rules: how a drag becomes a selection, what an arrow looks like, what undo
//! does. It builds and tests on any platform.

pub mod bitmap;
pub mod color;
pub mod document;
pub mod draw;
pub mod geometry;
pub mod h264;
pub mod hotkey;
pub mod install;
pub mod layout;
pub mod markup;
pub mod mp4;
pub mod recording;
pub mod selection;
pub mod settings;
pub mod sketch;
pub mod update;
pub mod voice;

pub use bitmap::{Bitmap, IRect};
pub use color::Color;
pub use geometry::{Point, Rect, Size};
