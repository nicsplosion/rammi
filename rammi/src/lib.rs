//! Shared parts of the rammi desktop widgets: colors and schemes, the btop-style frame,
//! the settings list and color picker, the kitty panel and moving it with draga, and what
//! the host terminal can do.

pub mod cache;
pub mod chip;
#[cfg(feature = "cli")]
pub mod cli;
pub mod color;
pub mod colors;
pub mod config;
pub mod dots;
pub mod frame;
pub mod hexfield;
pub mod hold;
pub mod host;
pub mod hud;
pub mod image;
pub mod list;
pub mod look;
pub mod names;
pub mod palette;
pub mod panel;
pub mod par;
pub mod picker;
pub mod screens;
pub mod shaders;
pub mod shell;
pub mod status;
pub mod term;
pub mod textfield;
#[cfg(feature = "thumb")]
pub mod thumb;
