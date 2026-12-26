//! Quick Look: a sheet of glass that shows what is in a file without opening it.
//!
//! Its outline stays as it is while one file after the other is looked at (scenes 159 to 165): the next one takes the
//! place of the last as soon as it is read, and until then the last one stays.

use super::Preview;
use super::draw::{Corners, line_width, on};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};
use crate::ui::motion::Spring;
use crate::ui::sign::Sign;
use crate::ui::t;

/// The bar with the name, and the button on its right (frame 92).
const BAR: f32 = 37.0;
const BUTTON: f32 = 22.0;
const RADIUS: f32 = 20.0;
const MARGIN: f32 = 34.0;
/// How long it takes to grow out of its file and to go back. This is not on any recording.
const GROW: f32 = 0.24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookAct {
    Close,
    Open,
    /// The bar was pressed: the sheet is to be moved.
    Grab,
}

pub struct Look {
    /// The sheet on the screen, in points.
    pub rect: Rect,
    pub dark: bool,
    /// Where it comes out of.
    from: Rect,
    grown: Spring,
    closing: bool,
    shown: Option<Preview>,
    name: String,
    facts: String,
    hot: Option<LookAct>,
    dirty: bool,
    /// The finished sheet, for the way.
    face: Option<Bitmap>,
}

impl Look {
    /// `from` is the icon of the file on the screen.
    pub fn new(p: Preview, name: String, facts: String, from: Rect, screen: (f32, f32), text: &mut Text) -> Look {
        let (most_w, most_h) = (screen.0 * 0.62, screen.1 * 0.70);
        let (w, h) = match &p.picture {
            Some(b) if p.photo => {
                let (bw, bh) = (b.full().w as f32, b.full().h as f32);
                let k = (most_w / bw).min((most_h - BAR) / bh).min(1.4);
                (bw * k, bh * k)
            }
            _ if !p.lines.is_empty() => (560.0, 620.0),
            _ => (500.0, 210.0),
        };
        let bar = text.line(&name, 13.0, Weight::Bold).width.min(300.0) + 250.0;
        let (w, h) = (w.max(bar).max(420.0).min(most_w.max(420.0)).round(), (h.max(160.0) + BAR).min(most_h).round());
        let rect = Rect::new(((screen.0 - w) * 0.5).round(), ((screen.1 - h) * 0.42).round(), w, h);
        Look { rect, dark: false, from, grown: Spring::at(0.0), closing: false, shown: Some(p), name, facts, hot: None, dirty: true, face: None }
    }

    /// The part of the screen its window has to cover.
    pub fn window(&self) -> Rect {
        self.rect.grow(MARGIN)
    }

    pub fn pane(&self, behind: &Backdrop) -> Pane {
        Pane::new(Glass { shadow: 0.30, ..Glass::menu(self.dark) }, behind)
    }

    pub fn set(&mut self, p: Preview, name: String, facts: String) {
        (self.shown, self.name, self.facts, self.dirty) = (Some(p), name, facts, true);
    }

    /// Goes back to where the file is now.
    pub fn close(&mut self, to: Rect) {
        (self.closing, self.from) = (true, to);
    }

    pub fn is_closing(&self) -> bool {
        self.closing
    }

    pub fn gone(&self) -> bool {
        self.closing && self.grown.value < 0.02
    }

    fn close_rect(&self) -> Rect {
        Rect::new(self.rect.x + 9.0, self.rect.y + BAR * 0.5 - 9.0, 18.0, 18.0)
    }

    fn open_rect(&self, text: &mut Text) -> Rect {
        let w = text.line(&self.open_words(), 12.0, Weight::Medium).width + 22.0;
        Rect::new(self.rect.right() - 8.0 - w, self.rect.y + (BAR - BUTTON) * 0.5, w, BUTTON)
    }

    fn open_words(&self) -> String {
        match self.shown.as_ref().and_then(|p| p.app.as_ref()) {
            Some(app) => format!("{} «{app}»", t("Открыть в", "Open with")),
            None => t("Открыть", "Open").into(),
        }
    }

    pub fn hit(&self, x: f32, y: f32, text: &mut Text) -> Option<LookAct> {
        if self.close_rect().grow(3.0).contains(x, y) {
            Some(LookAct::Close)
        } else if self.open_rect(text).contains(x, y) {
            Some(LookAct::Open)
        } else {
            (self.rect.contains(x, y) && y < self.rect.y + BAR).then_some(LookAct::Grab)
        }
    }

    pub fn point(&mut self, x: f32, y: f32, text: &mut Text) {
        let hot = self.hit(x, y, text).filter(|a| *a != LookAct::Grab);
        self.dirty |= hot != self.hot;
        self.hot = hot;
    }

    /// Moves on; returns whether it has to be drawn.
    pub fn step(&mut self, dt: f32) -> bool {
        let to = if self.closing { 0.0 } else { 1.0 };
        let moves = self.grown.value != to;
        if moves {
            self.grown.step(to, GROW, dt);
        }
        moves | std::mem::take(&mut self.dirty)
    }

    /// Draws on a canvas that covers `window()`.
    pub fn paint(&mut self, c: &mut Canvas, text: &mut Text, pane: &Pane, k: f32) {
        let g = self.grown.value;
        if g >= 1.0 {
            self.face = None;
            return self.paint_face(c, text, pane, k);
        }
        let face = self.face.take().unwrap_or_else(|| {
            let mut whole = Canvas::new(c.w, c.h);
            self.paint_face(&mut whole, text, pane, k);
            Bitmap::from_canvas(whole)
        });
        c.clear();
        let (win, a) = (self.window(), self.from);
        // The sheet and not its shadow grows out of the icon.
        let l = |a: f32, b: f32| a + (b - a) * g;
        let r = Rect::new(l(a.x, self.rect.x), l(a.y, self.rect.y), l(a.w, self.rect.w), l(a.h, self.rect.h));
        let (sx, sy) = (r.w / self.rect.w, r.h / self.rect.h);
        let whole = Rect::new(r.x - MARGIN * sx, r.y - MARGIN * sy, win.w * sx, win.h * sy);
        c.image(whole.shift(-win.x, -win.y).scale(k), &face, (g * 2.5).min(1.0), 0.0);
        self.face = Some(face);
    }

    fn paint_face(&self, c: &mut Canvas, text: &mut Text, pane: &Pane, k: f32) {
        c.clear();
        let win = self.window();
        let px = |r: Rect| r.shift(-win.x, -win.y).scale(k);
        let sheet = px(self.rect);
        plate(c, sheet, RADIUS * k, pane, (0.0, 0.0), k);
        let ink = if self.dark { Rgba::WHITE.alpha(0.92) } else { Rgba::BLACK.alpha(0.86) };
        let cy = sheet.y + BAR * 0.5 * k;
        let cross = px(self.close_rect());
        on(c, |s| s.pill(cross, cross.h * 0.5, ink.alpha(if self.hot == Some(LookAct::Close) { 0.30 } else { 0.16 }), &mut Corners::default()));
        Sign::Shut.draw(c, cross.cx(), cross.cy(), k, ink);
        let open = px(self.open_rect(text));
        on(c, |s| s.pill(open, open.h * 0.5, ink.alpha(if self.hot == Some(LookAct::Open) { 0.20 } else { 0.11 }), &mut Corners::default()));
        let words = text.line(&self.open_words(), 12.0 * k, Weight::Medium);
        text.draw_centered(c, &words, open.cx() - words.width * 0.5, open.cy(), ink);
        let title = text.line_within(&self.name, 13.0 * k, Weight::Bold, open.x - cross.right() - 26.0 * k);
        text.draw_centered(c, &title, cross.right() + 9.0 * k, cy, ink);
        let Some(p) = &self.shown else { return };
        let body = Rect::new(sheet.x, sheet.y + BAR * k, sheet.w, sheet.h - BAR * k);
        if !p.lines.is_empty() {
            let page = Rect::new(body.x + 8.0 * k, body.y, body.w - 16.0 * k, body.h - 8.0 * k);
            on(c, |s| s.pill(page, 13.0 * k, if self.dark { Rgba::hex(0x1e1e20) } else { Rgba::WHITE }, &mut Corners::default()));
            let step = 17.0 * k;
            for (i, line) in p.lines.iter().take(((page.h - 24.0 * k) / step) as usize).enumerate() {
                let part: String = line.chars().take(200).collect::<String>().replace('\t', "    ");
                let l = text.line_within(&part, 12.0 * k, Weight::Regular, page.w - 32.0 * k);
                text.draw_centered(c, &l, page.x + 16.0 * k, page.y + 20.0 * k + i as f32 * step, ink);
            }
            return;
        }
        let Some(b) = &p.picture else { return };
        let (bw, bh) = (b.full().w as f32, b.full().h as f32);
        if p.photo {
            let room = Rect::new(body.x + 8.0 * k, body.y, body.w - 16.0 * k, body.h - 8.0 * k);
            let fit = (room.w / bw).min(room.h / bh).min(1.4 * k);
            let r = Rect::new((room.cx() - bw * fit * 0.5).round(), (room.cy() - bh * fit * 0.5).round(), (bw * fit).round(), (bh * fit).round());
            c.image(r, b, 1.0, 0.0);
            return;
        }
        // Nothing to look into: the icon, the name and what is known.
        let side = (body.h - 40.0 * k).min(128.0 * k);
        let fit = side / bw.max(bh);
        c.image(Rect::new((body.x + 34.0 * k).round(), (body.cy() - bh * fit * 0.5).round(), (bw * fit).round(), (bh * fit).round()), b, 1.0, 0.0);
        let (x, room) = (body.x + side + 62.0 * k, body.right() - body.x - side - 86.0 * k);
        let name = text.line_within(&self.name, 20.0 * k, Weight::SemiBold, room);
        text.draw_centered(c, &name, x, body.cy() - 30.0 * k, ink);
        let what = text.line_within(&self.facts, 13.0 * k, Weight::Regular, room);
        text.draw_centered(c, &what, x, body.cy() - 4.0 * k, ink.alpha(0.62));
        for (i, (n, v)) in p.facts.iter().take(2).enumerate() {
            let l = text.line_within(&format!("{n}: {v}"), 12.0 * k, Weight::Regular, room);
            text.draw_centered(c, &l, x, body.cy() + (20.0 + i as f32 * 18.0) * k, ink.alpha(0.5));
        }
        on(c, |s| s.block(Rect::new(x, body.cy() + 7.0 * k, room, line_width(k)), ink.alpha(0.10)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn look(w: usize, h: usize) -> (Look, Text) {
        let mut text = Text::new();
        let p = Preview { picture: Some(Arc::new(Bitmap::new(w, h, vec![[9, 9, 200, 255]; w * h]))), photo: true, ..Preview::default() };
        (Look::new(p, "finder.png".into(), String::new(), Rect::new(100.0, 700.0, 64.0, 64.0), (1440.0, 900.0), &mut text), text)
    }

    #[test]
    fn it_fits_the_picture_and_the_screen() {
        for (w, h) in [(3000, 1000), (400, 2400), (64, 64)] {
            let (l, _) = look(w, h);
            assert!(l.rect.x > 20.0 && l.rect.right() < 1420.0 && l.rect.y > 30.0 && l.rect.bottom() < 850.0, "{:?}", l.rect);
        }
    }

    #[test]
    fn its_outline_stays_while_the_files_change() {
        // Scene 165.
        let (mut l, _) = look(1600, 900);
        let before = l.rect;
        l.set(Preview { lines: vec!["текст".into()], ..Preview::default() }, "a.txt".into(), String::new());
        assert!(l.step(0.001) && l.rect == before);
    }

    #[test]
    fn it_grows_out_of_the_file_and_goes_back() {
        let (mut l, _) = look(1600, 900);
        let mut frames = 0;
        while l.step(1.0 / 144.0) {
            frames += 1;
            assert!(frames < 90);
        }
        assert!(!l.gone());
        l.close(Rect::new(10.0, 10.0, 16.0, 16.0));
        (0..60).for_each(|_| {
            l.step(1.0 / 144.0);
        });
        assert!(l.gone());
    }

    #[test]
    fn its_buttons_are_where_they_are_drawn() {
        let (l, mut text) = look(1600, 900);
        let (close, open) = (l.close_rect(), l.open_rect(&mut text));
        assert_eq!(l.hit(close.cx(), close.cy(), &mut text), Some(LookAct::Close));
        assert_eq!(l.hit(open.cx(), open.cy(), &mut text), Some(LookAct::Open));
        assert_eq!(l.hit(l.rect.cx(), l.rect.y + 6.0, &mut text), Some(LookAct::Grab));
        assert_eq!(l.hit(l.rect.cx(), l.rect.cy(), &mut text), None);
    }
}
