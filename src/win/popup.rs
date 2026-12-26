//! An open menu and the branches that open from it, for the Dock, the menu bar and the finder. Each sheet has a window of
//! its own. None of them takes the keyboard: who has it passes on what is typed.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::core::w;

use super::window::{self, Layer};
use crate::gfx::canvas::Canvas;
use crate::gfx::glass::Backdrop;
use crate::gfx::text::Text;
use crate::ui::finder::Key;
use crate::ui::menu::{Chain, Item, Menu};

struct Sheet {
    layer: Layer,
    glass: Canvas,
    canvas: Canvas,
}

pub struct Popup<C> {
    chain: Chain<C>,
    /// One for every menu of the chain.
    sheets: Vec<Sheet>,
    k: f32,
    /// The corner of the display in pixels.
    origin: (i32, i32),
    buttons: (bool, bool),
}

fn buttons() -> (bool, bool) {
    let held = |k: u16| !cfg!(test) && unsafe { GetAsyncKeyState(k as i32) < 0 };
    (held(super::physical(VK_LBUTTON).0), held(super::physical(VK_RBUTTON).0))
}

impl<C: Clone> Popup<C> {
    /// `at` is a point of the display, in points.
    pub fn open(items: Vec<Item<C>>, at: (f32, f32), origin: (i32, i32), screen: (f32, f32), k: f32, dark: bool, text: &mut Text) -> Option<Popup<C>> {
        let mut menu = Menu::new(items, at.0, at.1, false, screen, text);
        menu.dark = dark;
        menu.keep_above(screen.1);
        Popup::show(menu, origin, screen, k)
    }

    /// Opens a menu that has its place already.
    pub fn show(menu: Menu<C>, origin: (i32, i32), screen: (f32, f32), k: f32) -> Option<Popup<C>> {
        window::take_click();
        let mut p = Popup { chain: Chain::new(menu, screen), sheets: Vec::new(), k, origin, buttons: buttons() };
        p.keep_up();
        (!p.sheets.is_empty()).then_some(p)
    }

    /// Gives every menu of the chain a window, and takes away those of menus that are closed.
    fn keep_up(&mut self) {
        self.sheets.truncate(self.chain.kept());
        while let Some(m) = self.chain.menus.get(self.sheets.len()) {
            let Some(s) = Sheet::new(m, self.origin, self.k) else { return self.chain.cut(self.sheets.len()) };
            self.sheets.push(s);
        }
    }

    pub fn close(&mut self, chosen: bool) {
        self.chain.close(chosen);
        self.sheets.iter().for_each(|s| s.layer.let_clicks_through());
    }

    pub fn gone(&self) -> bool {
        self.chain.gone()
    }

    pub fn menus(&mut self) -> &mut [Menu<C>] {
        &mut self.chain.menus
    }

    /// Tells what the branch of a row has, also when that is open.
    pub fn fill(&mut self, is: impl Fn(&C) -> bool, rows: &[Item<C>], text: &mut Text) {
        self.chain.fill(is, rows, text);
        self.keep_up();
    }

    /// Whether a point is on one of the sheets, and whether a window is one of them.
    pub fn covers(&self, at: (f32, f32)) -> bool {
        self.chain.over(at).is_some()
    }
    pub fn owns(&self, window: isize) -> bool {
        self.sheets.iter().any(|s| s.layer.id() == window)
    }

    pub fn wheel(&mut self, at: (f32, f32), notches: f32) {
        self.chain.wheel(at, notches);
    }

    /// Lights what is under the pointer and opens its branch. Returns what the row there does.
    pub fn point(&mut self, at: (f32, f32), text: &mut Text) -> Option<C> {
        self.chain.point(at, text);
        self.keep_up();
        self.chain.command(at)
    }

    /// Moves everything on and draws what has changed.
    pub fn draw(&mut self, dt: f32, text: &mut Text) {
        for (m, s) in self.chain.menus.iter_mut().zip(&mut self.sheets) {
            if m.step(dt) | m.is_stale() {
                s.canvas.px.copy_from_slice(&s.glass.px);
                m.paint_rows(&mut s.canvas, text, self.k);
                let (x, y) = corner(m, self.origin, self.k);
                s.layer.show(&s.canvas, x, y);
            }
        }
    }

    /// All of it for one frame, the buttons of the mouse included. Returns what was chosen.
    pub fn step(&mut self, at: (f32, f32), dt: f32, text: &mut Text) -> Option<C> {
        let mut chosen = None;
        if !self.chain.going() {
            let now = buttons();
            let command = self.point(at, text);
            let (pressed, let_go) = ((now.0 && !self.buttons.0) || (now.1 && !self.buttons.1), (!now.0 && self.buttons.0) || (!now.1 && self.buttons.1));
            self.buttons = now;
            let clicked = window::take_click();
            let let_go = let_go || clicked != 0 && self.owns(clicked);
            if self.covers(at) {
                chosen = command.filter(|_| let_go);
                if chosen.is_some() {
                    self.close(true);
                }
            } else if pressed {
                self.close(false);
            }
        }
        self.draw(dt, text);
        chosen
    }

    /// The arrow keys walk through the rows. Returns what was chosen with Enter.
    pub fn key(&mut self, key: Key, text: &mut Text) -> Option<C> {
        let was = self.chain.going();
        let chosen = self.chain.key(key, text);
        self.keep_up();
        if self.chain.going() && !was {
            self.sheets.iter().for_each(|s| s.layer.let_clicks_through());
        }
        chosen
    }
}

/// Where the window of a menu begins on the screen, in pixels.
fn corner<C: Clone>(m: &Menu<C>, origin: (i32, i32), k: f32) -> (i32, i32) {
    let win = m.window();
    ((win.x * k).round() as i32 + origin.0, (win.y * k).round() as i32 + origin.1)
}

impl Sheet {
    fn new<C: Clone>(m: &Menu<C>, origin: (i32, i32), k: f32) -> Option<Sheet> {
        let (win, (x, y)) = (m.window(), corner(m, origin, k));
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let shot = window::capture(x, y, w, h);
        let mut glass = Canvas::new(w, h);
        m.paint_glass(&mut glass, &m.pane(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k)), k);
        Some(Sheet { layer: Layer::new(w!("Orchard Menu")).ok()?, glass, canvas: Canvas::new(w, h) })
    }
}
