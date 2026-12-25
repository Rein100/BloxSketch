// Rust 2021 | crates/core/src/lib.rs | crate root of the PocketFrame core (no UI, no rendering) | all targets
//! PocketFrame core: the scene graph, constraints, auto layout, undo/redo, project files and the
//! Roblox-oriented export bundle of a Figma-like mobile design editor. No UI and no rendering here.
//!
//! ```
//! use pocketframe_core::export::{write_bundle, ExportOptions};
//! use pocketframe_core::node::{AutoLayout, Direction, Padding, SizeMode, Sizing, TextData};
//! use pocketframe_core::{Document, Editor, Node, Rect, Rgba};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut editor = Editor::new(Document::new("My app"));
//! let screen = editor.add_node(
//!     None,
//!     None,
//!     Node::frame("Menu", Rect::new(0.0, 0.0, 390.0, 844.0))
//!         .with_solid(Rgba::rgb(0x11, 0x11, 0x1B))
//!         .with_auto_layout(AutoLayout {
//!             direction: Direction::Vertical,
//!             spacing: 12.0,
//!             padding: Padding::all(24.0),
//!             ..AutoLayout::default()
//!         }),
//! )?;
//! let play = editor.add_node(
//!     Some(screen),
//!     None,
//!     Node::button(
//!         "Play",
//!         Rect::new(0.0, 0.0, 342.0, 56.0),
//!         TextData::new("Play", 18.0, Rgba::WHITE),
//!     )
//!     .with_solid(Rgba::rgb(0x89, 0xB4, 0xFA))
//!     .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Fixed)),
//! )?;
//! // The auto layout placed the button inside the padding, in the same undo step as the insert.
//! assert_eq!(editor.document().node(play).map(|n| n.rect), Some(Rect::new(24.0, 24.0, 342.0, 56.0)));
//!
//! let (zip_bytes, report) = write_bundle(editor.document(), &ExportOptions::default(), &[])?;
//! assert_eq!((report.screens, report.nodes), (1, 2));
//! assert!(zip_bytes.starts_with(b"PK"));
//!
//! editor.undo()?; // removes the button again
//! assert!(!editor.document().contains(play));
//! # Ok(())
//! # }
//! ```
pub mod assets;
pub mod color;
pub mod command;
pub mod document;
pub mod editor;
pub mod error;
pub mod export;
pub mod geometry;
pub mod layout;
pub mod node;
pub mod persist;
pub mod sample;
pub mod style;
pub mod validate;
mod zipio;

pub use color::Rgba;
pub use document::Document;
pub use editor::Editor;
pub use error::{ExportError, ModelError, PersistError};
pub use geometry::{Rect, Size};
pub use node::{Node, NodeId};
