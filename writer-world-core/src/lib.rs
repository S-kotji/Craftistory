//! Ядро Writer World на Rust.
//!
//! Формат файла проекта (схема SQLite) полностью совместим с версией на Python:
//! один и тот же `.storyproj` можно открывать и там, и там.

pub mod a4_layout;
pub mod board_adaptive;
pub mod board_fields;
pub mod document;
pub mod editor;
pub mod error;
pub mod font_measure;
pub mod game_export;
pub mod html;
pub mod layout;
pub mod map_model;
pub mod manuscript_export;
pub mod mcp;
pub mod models;
pub mod publication;
pub mod recipe;
pub mod storage;
pub mod story_graph;
pub mod story_play;

pub use error::{Error, Result};
pub use storage::ProjectDatabase;
