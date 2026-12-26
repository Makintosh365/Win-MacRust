//! Orchard: a Mac-style Dock and menu bar for Windows.
//!
//! `gfx` draws pixels and `ui` decides what goes where; both know nothing of Windows, so they are tested and
//! previewed on any system. `win` connects them to the real desktop.

pub mod gfx {
    pub mod bitmap;
    pub mod canvas;
    pub mod glass;
    pub mod text;
}
pub mod ui;
#[cfg(windows)]
pub mod win;
