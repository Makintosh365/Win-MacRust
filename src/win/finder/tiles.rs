//! The window of the menu under the green button. The keyboard stays with the finder, as with its other menus.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::core::w;

use super::super::split;
use super::super::window::{self, Layer};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::glass::{Backdrop, Pane};
use crate::gfx::text::Text;
use crate::ui::finder::Tiler;
use crate::ui::full::Choice;

pub struct Tiles {
    ui: Tiler,
    layer: Layer,
    pane: Pane,
    canvas: Canvas,
    k: f32,
    /// The corner of the display in pixels.
    origin: (i32, i32),
    held: bool,
    drawn: bool,
}

fn is_held() -> bool {
    [VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}

impl Tiles {
    /// For a button at a place of the display, in points.
    pub fn open(button: Rect, origin: (i32, i32), screen: (f32, f32), k: f32, dark: bool) -> Option<Tiles> {
        let ui = Tiler::new(button, screen, dark);
        let ui = if split::is_on() { ui.with_sides(screen) } else { ui };
        let win = ui.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let shot = window::capture((win.x * k).round() as i32 + origin.0, (win.y * k).round() as i32 + origin.1, w, h);
        let pane = ui.pane(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k));
        let layer = Layer::new(w!("Orchard Menu")).ok()?;
        Some(Tiles { ui, layer, pane, canvas: Canvas::new(w, h), k, origin, held: is_held(), drawn: false })
    }

    pub fn close(&mut self) {
        self.ui.close();
        self.layer.let_clicks_through();
    }

    pub fn owns(&self, window: isize) -> bool {
        self.layer.id() == window
    }

    /// The button was let go there. A quick click begins and ends between two looks at it, but its message is never lost.
    pub fn click(&mut self, at: (f32, f32)) -> Option<Choice> {
        if self.ui.is_closing() {
            return None;
        }
        self.ui.point(at.0, at.1);
        self.ui.choice().inspect(|_| self.close())
    }

    pub fn gone(&self) -> bool {
        self.ui.gone()
    }

    /// Follows the pointer, which is at a point of the display. Returns what was chosen.
    pub fn step(&mut self, at: (f32, f32), dt: f32, text: &mut Text) -> Option<Choice> {
        let now = is_held();
        let (pressed, let_go) = (now && !self.held, !now && self.held);
        self.held = now;
        let mut chosen = None;
        let was_going = self.ui.is_closing();
        let mut moved = false;
        if !was_going {
            moved = self.ui.point(at.0, at.1);
            let inside = self.ui.holds(at.0, at.1);
            if let_go {
                chosen = self.ui.choice();
            }
            if chosen.is_some() || pressed && !inside {
                self.close();
            }
        }
        moved |= self.ui.step(self.ui.holds(at.0, at.1), dt);
        if self.ui.is_closing() && !was_going {
            self.layer.let_clicks_through();
        }
        if moved || !self.drawn {
            self.drawn = true;
            self.ui.paint(&mut self.canvas, text, &self.pane, self.k);
            let win = self.ui.window();
            self.layer.show(&self.canvas, (win.x * self.k).round() as i32 + self.origin.0, (win.y * self.k).round() as i32 + self.origin.1);
        }
        chosen
    }
}
