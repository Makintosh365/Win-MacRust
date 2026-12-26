//! The parts of the desktop that Orchard draws. Lengths are in points (1/96 inch before the display's scaling).

pub mod alert;
pub mod art;
pub mod banner;
pub mod bar;
pub mod control;
pub mod corner;
pub mod deeds;
pub mod displays;
pub mod dock;
pub mod field;
pub mod find;
pub mod finder;
pub mod full;
pub mod genie;
pub mod glyph;
pub mod lights;
pub mod menu;
pub mod mission;
pub mod motion;
pub mod net;
pub mod prefs;
pub mod side;
pub mod sign;
pub mod slider;
pub mod snap;
pub mod split;
pub mod spotlight;
pub mod spread;
pub mod stack;
pub mod stage;
pub mod switcher;
pub mod time;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static RUSSIAN: AtomicBool = AtomicBool::new(true);

pub fn set_russian(on: bool) {
    RUSSIAN.store(on, Relaxed);
}

pub fn is_russian() -> bool {
    RUSSIAN.load(Relaxed)
}

/// Picks the text for the interface language.
pub fn t(ru: &'static str, en: &'static str) -> &'static str {
    if is_russian() { ru } else { en }
}
