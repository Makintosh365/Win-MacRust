//! A question on a panel of its own: a picture, what is asked, what comes of it, and two buttons.
//!
//! The description only says that there is one before the bin is emptied, with a picture, "Cancel" and a blue button. Its
//! measures are those of the menus and the windows of Orchard.

use std::sync::Arc;

use super::motion::Ramp;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};

/// It gets wider when its buttons need that, with so much room around their names.
const WIDTH: f32 = 300.0;
const AROUND: f32 = 15.0;
const PAD: f32 = 18.0;
const RADIUS: f32 = 22.0;
const PICTURE: f32 = 54.0;
const TITLE: f32 = 13.5;
const WORDS: f32 = 12.0;
/// From one line to the next, as a part of the size of the letters.
const LEADING: f32 = 1.34;
const BUTTON: f32 = 30.0;
const BETWEEN: f32 = 8.0;
/// Room around the panel for its shadow.
const MARGIN: f32 = 34.0;
/// How long it takes to come and to go.
const COME: f32 = 0.12;
const GO: f32 = 0.10;
/// Before that nobody has read it.
const PAUSE: f32 = 0.6;

pub struct Alert {
    title: Vec<String>,
    words: Vec<String>,
    /// The one that leaves everything as it is, and the one that does what is asked.
    buttons: [String; 2],
    picture: Option<Arc<Bitmap>>,
    dark: bool,
    rect: Rect,
    /// The button on which the mouse went down, and whether the pointer is still on it.
    pressed: Option<usize>,
    there: bool,
    seen: Ramp,
    age: f32,
    open: bool,
    stale: bool,
    ground: Option<Canvas>,
}

/// Breaks a text into lines that fit into a width.
fn lines(text: &mut Text, words: &str, size: f32, weight: Weight, most: f32) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in words.split_whitespace() {
        let longer = all.last().map(|l| format!("{l} {word}")).filter(|l| text.line(l, size, weight).width <= most);
        match (longer, all.last_mut()) {
            (Some(l), Some(last)) => *last = l,
            _ => all.push(word.into()),
        }
    }
    all
}

impl Alert {
    /// In the upper half of a display, below `top`, as system questions are.
    #[allow(clippy::too_many_arguments)]
    pub fn new(title: &str, words: &str, buttons: [&str; 2], picture: Option<Arc<Bitmap>>, screen: (f32, f32), top: f32, dark: bool, text: &mut Text) -> Alert {
        let longest = buttons.iter().map(|b| text.line(b, 13.0, Weight::Medium).width).fold(0.0, f32::max);
        let wide = WIDTH.max(2.0 * (longest + 2.0 * AROUND + PAD) + BETWEEN).ceil();
        let room = wide - 2.0 * PAD;
        let title = lines(text, title, TITLE, Weight::SemiBold, room);
        let words = lines(text, words, WORDS, Weight::Regular, room);
        let h = PAD + PICTURE + 12.0 + title.len() as f32 * TITLE * LEADING + 5.0 + words.len() as f32 * WORDS * LEADING + 18.0 + BUTTON + PAD;
        let rect = Rect::new(((screen.0 - wide) * 0.5).round(), (top + (screen.1 - top - h) * 0.30).round(), wide, h.ceil());
        Alert { title, words, buttons: buttons.map(String::from), picture, dark, rect, pressed: None, there: false, seen: Ramp::at(0.0), age: 0.0, open: true, stale: true, ground: None }
    }

    /// The part of the screen it needs with its shadow.
    pub fn window(&self) -> Rect {
        self.rect.grow(MARGIN)
    }

    /// Makes the glass; `behind` is a picture of the part of the screen under `window()`.
    pub fn dress(&mut self, behind: &Backdrop, k: f32) {
        let win = self.window();
        let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        plate(&mut c, self.rect.shift(-win.x, -win.y).scale(k), RADIUS * k, &Pane::new(Glass::menu(self.dark), behind), (0.0, 0.0), k);
        self.ground = Some(c);
    }

    fn button(&self, i: usize) -> Rect {
        let w = (self.rect.w - 2.0 * PAD - BETWEEN) * 0.5;
        Rect::new(self.rect.x + PAD + i as f32 * (w + BETWEEN), self.rect.bottom() - PAD - BUTTON, w, BUTTON)
    }

    fn at(&self, p: (f32, f32)) -> Option<usize> {
        (0..2).find(|i| self.button(*i).contains(p.0, p.1))
    }

    pub fn press(&mut self, p: (f32, f32)) {
        (self.pressed, self.there, self.stale) = (self.at(p).filter(|_| self.open), true, true);
    }

    /// The pointer moves with the button held: next to it nothing would happen.
    pub fn point(&mut self, p: (f32, f32)) {
        let there = self.pressed.is_some() && self.at(p) == self.pressed;
        self.stale |= self.pressed.is_some() && there != self.there;
        self.there = there;
    }

    /// Returns what was answered: whether it is to be done.
    pub fn release(&mut self, p: (f32, f32)) -> Option<bool> {
        let was = self.pressed.take();
        self.stale |= was.is_some();
        self.at(p).filter(|b| self.open && Some(*b) == was).map(|b| self.answer(b == 1))
    }

    /// The same with the keyboard: Enter or Escape. Enter that was meant for another program, a moment after the question
    /// has come, is no answer.
    pub fn key(&mut self, enter: bool) -> Option<bool> {
        (self.open && (!enter || self.age > PAUSE)).then(|| self.answer(enter))
    }

    fn answer(&mut self, yes: bool) -> bool {
        self.open = false;
        yes
    }

    /// Whether it is there for so short a time that it has to be told how that passes.
    pub fn is_new(&self) -> bool {
        self.open && self.age <= PAUSE
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn gone(&self) -> bool {
        !self.open && self.seen.even() == 0.0
    }

    /// Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.seen.step(self.open, if self.open { COME } else { GO }, dt) | std::mem::take(&mut self.stale)
    }

    /// Draws it on a canvas that covers `window()`.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, k: f32) {
        let Some(ground) = self.ground.as_ref().filter(|g| (g.w, g.h) == (c.w, c.h)) else { return };
        c.px.copy_from_slice(&ground.px);
        let win = self.window();
        let px = |r: Rect| r.shift(-win.x, -win.y).scale(k);
        let ink = if self.dark { Rgba::WHITE.alpha(0.95) } else { Rgba::BLACK.alpha(0.87) };
        let x = self.rect.x + PAD;
        let mut y = self.rect.y + PAD;
        if let Some(b) = &self.picture {
            // Pictures of the Dock have some air around them.
            c.image(px(Rect::new(x - PICTURE * 0.08, y, PICTURE, PICTURE)), b, 1.0, 0.0);
        }
        y += PICTURE + 12.0;
        let mut write = |c: &mut Canvas, y: &mut f32, l: &str, size: f32, weight: Weight, color: Rgba| {
            let line = text.line(l, size * k, weight);
            text.draw_centered(c, &line, (x - win.x) * k, (*y + size * LEADING * 0.5 - win.y) * k, color);
            *y += size * LEADING;
        };
        for l in &self.title {
            write(c, &mut y, l, TITLE, Weight::SemiBold, ink);
        }
        y += 5.0;
        for l in &self.words {
            write(c, &mut y, l, WORDS, Weight::Regular, ink.alpha(0.72));
        }
        for (i, name) in self.buttons.iter().enumerate() {
            let r = px(self.button(i));
            let down = self.pressed == Some(i) && self.there;
            let (ground, letters) = if i == 1 {
                (Rgba::hex(0x0a7aff).mix(Rgba::BLACK, if down { 0.18 } else { 0.0 }), Rgba::WHITE)
            } else {
                (ink.alpha(if down { 0.24 } else { 0.11 }), ink)
            };
            c.fill(r, r.h * 0.5, ground);
            let line = text.line_within(name, 13.0 * k, Weight::Medium, r.w - 16.0 * k);
            text.draw_centered(c, &line, r.cx() - line.width * 0.5, r.cy(), letters);
        }
        c.fade(self.seen.value());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(text: &mut Text) -> Alert {
        Alert::new("Вы действительно хотите навсегда удалить объекты из Корзины?", "Это действие нельзя отменить.", ["Отменить", "Очистить Корзину"], None, (1440.0, 900.0), 28.0, false, text)
    }

    fn middle(a: &Alert, i: usize) -> (f32, f32) {
        (a.button(i).cx(), a.button(i).cy())
    }

    #[test]
    fn only_the_blue_button_does_it() {
        let mut text = Text::new();
        for (down, up, answer) in [(1, 1, Some(true)), (0, 0, Some(false)), (1, 0, None), (0, 1, None)] {
            let mut a = alert(&mut text);
            let (from, to) = (middle(&a, down), middle(&a, up));
            a.press(from);
            a.point(to);
            assert_eq!((a.release(to), a.is_open()), (answer, answer.is_none()), "{down} {up}");
            // Nothing can be answered twice.
            let blue = middle(&a, 1);
            if answer.is_some() {
                a.press(blue);
                assert_eq!(a.release(blue), None);
            }
        }
        let mut a = alert(&mut text);
        let (blue, beside) = (middle(&a, 1), (20.0, 20.0));
        assert_eq!((a.release(blue), a.press(beside), a.release(beside), a.is_open()), (None, (), None, true), "a click that began elsewhere is no answer");
    }

    #[test]
    fn a_key_that_was_meant_for_something_else_empties_nothing() {
        let mut text = Text::new();
        let mut a = alert(&mut text);
        a.step(0.05);
        assert_eq!((a.key(true), a.is_open()), (None, true));
        assert_eq!((alert(&mut text).key(false), a.step(0.7), a.key(true), a.key(true)), (Some(false), true, Some(true), None));
    }

    #[test]
    fn it_is_in_the_upper_half_and_everything_has_room() {
        let mut text = Text::new();
        let a = alert(&mut text);
        assert!(a.rect.cy() < 450.0 && a.rect.y > 28.0 && (a.rect.cx() - 720.0).abs() < 1.0);
        assert!(a.title.len() == 2 && a.words.len() == 1, "{:?}", a.title);
        assert!(a.button(1).right() < a.rect.right() - 10.0 && a.button(0).right() < a.button(1).x);
        let long = text.line(&a.buttons[1], 13.0, Weight::Medium).width;
        assert!(long + 16.0 < a.button(1).w, "{long}");
    }

    #[test]
    fn it_comes_and_goes_and_then_rests() {
        let mut text = Text::new();
        let mut a = alert(&mut text);
        assert!(a.step(0.01) && !a.gone());
        while a.step(0.01) {}
        a.press(middle(&a, 0));
        assert!(a.step(0.01) && !a.step(0.01), "a button that is held is drawn once");
        a.release(middle(&a, 0));
        assert!(!a.gone());
        while a.step(0.01) {}
        assert!(a.gone());
    }
}
