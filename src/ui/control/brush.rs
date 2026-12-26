//! Drawing in points of the screen, for the tiles in Control Center, in the gallery and in the hand.

use super::super::glyph::Glyph;
use super::super::slider::{self, Colours, Grip};
use super::tiles::Mark;
use super::{ACCENT, Panes};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba, over};
use crate::gfx::text::{Text, Weight};

pub struct Brush<'a> {
    pub c: &'a mut Canvas,
    pub text: &'a mut Text,
    pub k: f32,
    /// The point in the corner of the canvas.
    pub origin: (f32, f32),
    pub ink: Rgba,
    /// The part of a slider that is not filled.
    pub groove: Rgba,
    /// The ground and the sign of something that is switched on.
    pub on: (Rgba, Rgba),
    /// How much of everything is there.
    pub there: f32,
}

impl<'a> Brush<'a> {
    pub fn new(c: &'a mut Canvas, text: &'a mut Text, panes: &Panes, origin: (f32, f32), k: f32) -> Brush<'a> {
        let accent = Rgba::hex(ACCENT);
        Brush { c, text, k, origin, ink: panes.ink(), groove: panes.groove, on: if panes.white { (Rgba::WHITE.alpha(0.97), accent) } else { (accent, Rgba::WHITE) }, there: 1.0 }
    }

    pub fn px(&self, r: Rect) -> Rect {
        r.shift(-self.origin.0, -self.origin.1).scale(self.k)
    }

    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.origin.0) * self.k, (y - self.origin.1) * self.k)
    }

    pub fn plate(&mut self, panes: &Panes, r: Rect, radius: f32) {
        let (area, k) = (self.px(r), self.k);
        panes.plate(self.c, area, radius * k, (self.origin.0 * k, self.origin.1 * k), k);
    }

    pub fn fill(&mut self, r: Rect, radius: f32, color: Rgba) {
        let area = self.px(r);
        self.c.fill(area, radius * self.k, color.alpha(self.there));
    }

    pub fn stroke(&mut self, r: Rect, radius: f32, width: f32, color: Rgba) {
        let area = self.px(r);
        self.c.stroke(area, radius * self.k, (width * self.k).max(1.0), color.alpha(self.there));
    }

    pub fn glyph(&mut self, g: Glyph, x: f32, y: f32, size: f32, color: Rgba) {
        self.mark(Mark::Bold(g), x, y, size, color);
    }

    pub fn mark(&mut self, m: Mark, x: f32, y: f32, size: f32, color: Rgba) {
        if self.there * color.3 > 0.004 {
            let (x, y) = self.at(x, y);
            m.draw(self.c, x, y, self.k * size, color.alpha(self.there));
        }
    }

    pub fn picture(&mut self, r: Rect, picture: &Bitmap) {
        let area = self.px(r);
        self.c.image(area, picture, self.there, 0.0);
    }

    /// Writes from `x` on.
    #[allow(clippy::too_many_arguments)]
    pub fn left(&mut self, s: &str, size: f32, w: Weight, x: f32, y: f32, max: f32, color: Rgba) {
        if self.there > 0.004 {
            let line = self.text.line_within(s, size * self.k, w, max * self.k);
            let (x, y) = self.at(x, y);
            self.text.draw_centered(self.c, &line, x, y, color.alpha(self.there));
        }
    }

    /// Writes with its middle at `x`.
    #[allow(clippy::too_many_arguments)]
    pub fn centered(&mut self, s: &str, size: f32, w: Weight, x: f32, y: f32, max: f32, color: Rgba) {
        if self.there > 0.004 {
            let line = self.text.line_within(s, size * self.k, w, max * self.k);
            let (x, y) = self.at(x, y);
            self.text.draw_centered(self.c, &line, x - line.width * 0.5, y, color.alpha(self.there));
        }
    }

    /// Writes up to `right` and returns how wide that is.
    pub fn right(&mut self, s: &str, size: f32, right: f32, y: f32, max: f32, color: Rgba) -> f32 {
        let line = self.text.line_within(s, size * self.k, Weight::Regular, max * self.k);
        let (x, y) = self.at(right, y);
        self.text.draw_centered(self.c, &line, x - line.width, y, color.alpha(self.there));
        line.width / self.k
    }

    pub fn width(&mut self, s: &str, size: f32, w: Weight) -> f32 {
        self.text.line(s, size * self.k, w).width / self.k
    }

    #[allow(clippy::too_many_arguments)]
    pub fn disc(&mut self, x: f32, y: f32, r: f32, on: bool, sign: Mark, size: f32) {
        let (ground, ink) = if on { self.on } else { (self.ink.alpha(0.20), self.ink) };
        self.fill(Rect::new(x - r, y - r, 2.0 * r, 2.0 * r), r, ground);
        self.mark(sign, x, y, size, ink);
    }

    /// Cuts a text into at most `most` lines, as few as possible.
    pub fn lines(&mut self, s: &str, size: f32, w: Weight, max: f32, most: usize) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for word in s.split(' ') {
            let longer = all.last().map(|l| format!("{l} {word}"));
            match longer {
                Some(l) if self.width(&l, size, w) <= max || all.len() == most => *all.last_mut().unwrap_or(&mut String::new()) = l,
                _ => all.push(word.into()),
            }
        }
        all
    }

    /// A name in up to two lines, or three where it is long; one with a long word is written smaller. Returns the lines
    /// and their size.
    pub fn name(&mut self, s: &str, size: f32, max: f32) -> (Vec<String>, f32) {
        let widest = s.split(' ').map(|w| self.width(w, size, Weight::SemiBold)).fold(0.0, f32::max);
        let size = size * (max / widest.max(1.0)).clamp(0.78, 1.0);
        let two = self.lines(s, size, Weight::SemiBold, max, 2);
        if two.iter().all(|l| self.width(l, size, Weight::SemiBold) <= max + 0.5) {
            return (two, size);
        }
        let small = size.min(11.0);
        (self.lines(s, small, Weight::SemiBold, max, 3), small)
    }

    /// The slider of Control Center between two points.
    pub fn slider(&mut self, (a, b, y): (f32, f32, f32), level: f32, grip: Grip, there: f32) {
        // What is filled gives way to the finger: it is a little darker while the knob is held (scene 110).
        let fill = self.ink.alpha((1.0 - 0.14 * grip.glass()) * self.there);
        let colours = Colours { groove: self.groove.alpha(self.there), fill };
        let ((a, y), (b, _)) = (self.at(a, y), self.at(b, y));
        slider::paint(self.c, &slider::CONTROL, (a, b), y, level, grip, there * self.there, colours, self.k);
    }

    /// Draws something as a thing of its own, of which only a part is there. `area` has to hold all of it.
    pub fn apart(&mut self, area: Rect, there: f32, f: impl FnOnce(&mut Brush)) {
        let r = self.px(area);
        let (x, y) = (r.x.floor(), r.y.floor());
        let mut c = Canvas::new((r.right() - x).ceil() as i32, (r.bottom() - y).ceil() as i32);
        let origin = (self.origin.0 + x / self.k, self.origin.1 + y / self.k);
        f(&mut Brush { c: &mut c, text: self.text, origin, ..*self });
        lay(self.c, &c, (x as i32, y as i32), there);
    }
}

/// Puts a part of a canvas over another one.
pub fn lay(to: &mut Canvas, from: &Canvas, (x, y): (i32, i32), there: f32) {
    let (x0, x1) = (x.max(0), (x + from.w).min(to.w));
    if x1 <= x0 || there <= 0.0 {
        return;
    }
    for row in y.max(0)..(y + from.h).min(to.h) {
        let src = &from.px[((row - y) * from.w + x0 - x) as usize..][..(x1 - x0) as usize];
        for (d, s) in to.row(row)[x0 as usize..x1 as usize].iter_mut().zip(src) {
            let [b, g, r, a] = s.map(|v| v as f32 * there);
            over(d, b, g, r, a);
        }
    }
}

/// Fills a round place that lies under everything that is on the canvas already.
pub fn under(c: &mut Canvas, r: Rect, radius: f32, color: Rgba) {
    let shape = crate::gfx::canvas::Shape::new(r, radius);
    let (x0, y0, x1, y1) = c.span(r.grow(1.0));
    let parts = [color.2, color.1, color.0, 1.0].map(|v| v * color.3);
    for y in y0..y1 {
        for x in x0..x1 {
            let d = &mut c.row(y)[x as usize];
            let cover = (0.5 - shape.at(x as f32 + 0.5, y as f32 + 0.5).0).clamp(0.0, 1.0);
            let room = (255 - d[3]) as f32 * cover;
            if room > 0.0 {
                *d = std::array::from_fn(|i| (d[i] as f32 + parts[i] * room + 0.5) as u8);
            }
        }
    }
}
