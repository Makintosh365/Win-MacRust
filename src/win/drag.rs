//! Icons of the Dock in the hand of the user: they are moved along the row, or out of it to be removed.

use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON};
use windows::core::w;

use super::apps::{self, Pin};
use super::window::Layer;
use super::{Desk, held};
use crate::gfx::canvas::Canvas;
use crate::ui::dock::Dropped;
use crate::ui::stack::Shelf;
use crate::ui::t;

/// The pointer has to go this far with the button down, in points, before a click becomes a drag.
const START: f32 = 4.0;

pub struct Hand {
    /// Where the button went down, and the icon that was taken there.
    from: (f32, f32),
    id: String,
    /// The icon has a window of its own: it can go anywhere.
    layer: Option<Layer>,
    canvas: Canvas,
    /// The order of the programs that only run, as the user has arranged it.
    pub order: Vec<String>,
}

impl Hand {
    pub fn new() -> Hand {
        Hand { from: (0.0, 0.0), id: String::new(), layer: None, canvas: Canvas::new(1, 1), order: Vec::new() }
    }
}

/// From now on a window hears of the mouse wherever that goes.
pub fn hold(layer: &Layer) {
    unsafe { SetCapture(layer.hwnd) };
}

/// The mouse belongs to nobody any more.
pub fn release() {
    let _ = unsafe { ReleaseCapture() };
}

impl Desk {
    /// The button went down on the Dock.
    pub(super) fn touch_dock(&mut self, at: (f32, f32)) {
        self.hand.from = at;
        // Outside of the Dock its window hears of the mouse only this way.
        unsafe { SetCapture(self.dock_layer.hwnd) };
    }

    /// Follows the pointer with an icon. Returns whether one is on its way.
    pub(super) fn run_drag(&mut self, at: (f32, f32)) -> bool {
        if self.dock.carries() {
            if held(VK_ESCAPE) {
                self.let_go(true);
            } else if held(VK_LBUTTON) {
                self.dock.carry(at);
            } else {
                self.let_go(false);
            }
        } else if let Some(id) = &self.pressed
            && held(VK_LBUTTON)
            && (at.0 - self.hand.from.0).hypot(at.1 - self.hand.from.1) > START
            && self.dock.lift(id, self.hand.from)
        {
            self.hand.id = self.pressed.take().unwrap_or_default();
            self.dock.carry(at);
            self.dock_dirty = true;
        }
        self.show_hand()
    }

    fn show_hand(&mut self) -> bool {
        let Some(win) = self.dock.carried_window() else {
            self.hand.layer = None;
            return false;
        };
        let k = self.k;
        if self.hand.layer.is_none() {
            self.hand.layer = Layer::new(w!("Orchard Icon")).ok().inspect(Layer::let_clicks_through);
        }
        let Some(layer) = &mut self.hand.layer else { return true };
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        if (self.hand.canvas.w, self.hand.canvas.h) != (w, h) {
            self.hand.canvas = Canvas::new(w, h);
        }
        self.dock.paint_carried(&mut self.hand.canvas, &mut self.text, &self.wall.label, t("Удалить", "Remove"), k);
        layer.show(&self.hand.canvas, (win.x * k).round() as i32 + self.origin.0, (win.y * k).round() as i32 + self.origin.1);
        true
    }

    /// Lets go of the icon. Returns whether there was one.
    pub(super) fn let_go(&mut self, cancel: bool) -> bool {
        if !self.dock.carries() {
            return false;
        }
        release();
        match self.dock.drop(cancel) {
            Dropped::Moved(keys) if Shelf::is_key(&self.hand.id) => self.arrange_shelf(&keys),
            Dropped::Moved(keys) => self.arrange(keys),
            Dropped::Removed(id) if Shelf::is_key(&id) => self.remove_shelf(&id),
            Dropped::Removed(id) => {
                self.pins.retain(|p| p.id != id);
                self.save_pins();
            }
            // What has changed meanwhile was not shown yet.
            Dropped::Nothing => self.refresh_tiles(),
        }
        self.dock_dirty = true;
        true
    }

    /// Takes over a new order. A program that only runs is kept from now on if it was put among those that are.
    fn arrange(&mut self, keys: Vec<String>) {
        let kept: Vec<String> = self.pins.iter().map(|p| p.id.clone()).collect();
        if joins(&keys, &kept, &self.hand.id) {
            let id = self.hand.id.clone();
            let name = self.snapshot.looks.get(&id).map_or_else(|| apps::stem(&id), |l| l.name.clone());
            self.pins.push(Pin { target: apps::shell_name(&id), id, name });
        }
        self.pins.sort_by_key(|p| keys.iter().position(|k| *k == p.id).unwrap_or(usize::MAX));
        self.hand.order = keys;
        if self.pins.iter().map(|p| &p.id).ne(kept.iter()) { self.save_pins() } else { self.refresh_tiles() }
    }
}

/// Whether `id` is to be kept in the Dock, now that the icons are in the order of `keys`.
fn joins(keys: &[String], kept: &[String], id: &str) -> bool {
    let at = |k: &str| keys.iter().position(|o| o == k);
    !kept.iter().any(|k| k == id) && at(id).is_some_and(|i| kept.iter().filter_map(|k| at(k)).any(|k| k > i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_put_among_the_kept_ones_is_kept() {
        let list = |s: &str| -> Vec<String> { s.split(' ').map(String::from).collect() };
        let kept = list("a b c");
        assert!(joins(&list("a x b c y"), &kept, "x"));
        assert!(joins(&list("x a b c y"), &kept, "x"));
        assert!(!joins(&list("a b c x y"), &kept, "x") && !joins(&list("a b c y x"), &kept, "x"));
        assert!(!joins(&list("c a b x y"), &kept, "c"), "it is kept already");
        assert!(!joins(&list("x y"), &[], "x"));
    }
}
