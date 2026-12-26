//! How the window with the settings is drawn.

use super::*;
use crate::gfx::canvas::{Canvas, Rgba, Shape, over};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};
use crate::ui::bar::sign_of;
use crate::ui::glyph::Glyph;
use crate::ui::lights;
use crate::ui::sign::Sign as Thin;

/// The corners of the cards, the sheet and the buttons.
const CARD: f32 = 10.5;
const SHEET_RADIUS: f32 = 25.0;
const CORNER: f32 = 6.0;
/// The shadow of the sheet and the room for it.
const SHADE: (f32, f32, f32) = (22.0, 9.0, 0.30);
const MARGIN: f32 = 44.0;

struct Colours {
    ink: Rgba,
    soft: Rgba,
    /// A card, the line between two rows, what a button and an empty box stand on.
    card: Rgba,
    line: Rgba,
    button: Rgba,
    empty: Rgba,
    /// What is switched on, and the button that ends it.
    on: Rgba,
    done: Rgba,
    sheet: Rgba,
    /// How much light the sheet leaves the window behind it: on the frames 191 of 245.
    dim: f32,
}

impl Colours {
    /// Light ones from frames 4919 and 21367. There is no frame with dark ones: those are of the finder's kind.
    fn new(dark: bool) -> Colours {
        let on = |a: f32| if dark { Rgba::WHITE.alpha(a) } else { Rgba::BLACK.alpha(a) };
        Colours {
            ink: on(0.86),
            soft: on(0.50),
            card: on(if dark { 0.050 } else { 0.032 }),
            line: on(if dark { 0.095 } else { 0.048 }),
            button: on(if dark { 0.13 } else { 0.082 }),
            empty: on(if dark { 0.17 } else { 0.105 }),
            on: Rgba::hex(0x1173e8),
            done: Rgba::hex(0x0b79f7),
            sheet: Rgba::hex(if dark { 0x2a2a2c } else { 0xfefefc }),
            dim: if dark { 0.62 } else { 0.78 },
        }
    }
}

/// The body of the window: nearly solid, with a trace of the wallpaper in it.
fn glass(dark: bool) -> Glass {
    Glass {
        bend: 10.0,
        depth: 8.0,
        saturation: if dark { 0.9 } else { 0.37 },
        range: if dark { (0.100, 0.165) } else { (0.985, 1.0) },
        body: 0.965,
        limit: 1.0,
        rim: if dark { 0.26 } else { 0.8 },
        shadow: 0.0,
        shadow_blur: 0.0,
        shadow_y: 0.0,
    }
}

/// What the picture of the page depends on: first what hardly ever changes, then its controls.
#[derive(Clone, Copy, PartialEq)]
struct Still {
    scroll: f32,
    facts: Facts,
    signs: Signs,
    pressed: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Live {
    prefs: Prefs,
    active: bool,
    covered: bool,
    at: (Option<Spot>, Option<Spot>),
    glow: f32,
    knobs: [[f32; 3]; 6],
    light: f32,
    leaving: bool,
}

/// The pictures that are kept from one frame to the next, each only drawn anew when something on it has changed.
pub struct Base {
    glass: Canvas,
    still: Kept<Still>,
    page: Kept<(Still, Live)>,
    /// The empty sheet with its shadow, and one with everything on it.
    bare: Canvas,
    sheet: Kept<Live>,
}

struct Kept<K> {
    key: Option<K>,
    c: Canvas,
}

impl<K: PartialEq> Kept<K> {
    fn new(w: i32, h: i32) -> Kept<K> {
        Kept { key: None, c: Canvas::new(w, h) }
    }

    /// Makes it a copy of `under` to draw on, unless it is still right.
    fn renew(&mut self, key: K, under: &Canvas) -> Option<&mut Canvas> {
        if self.key.as_ref() == Some(&key) {
            return None;
        }
        self.key = Some(key);
        self.c.px.copy_from_slice(&under.px);
        Some(&mut self.c)
    }
}

impl Base {
    /// `behind` is the blurred wallpaper of the display, and `at` where the window lies on it, in pixels.
    pub fn new(w: &Window, behind: &Backdrop, at: (f32, f32), k: f32, text: &mut Text) -> Base {
        let (size, sheet, colours) = (w.size(), w.sheet_rect(), Colours::new(w.dark));
        let px = |v: f32| (v * k).round() as i32;
        let mut window = Canvas::new(px(size.0), px(size.1));
        let all = Rect::new(0.0, 0.0, window.w as f32, window.h as f32);
        let pane = Pane::new(glass(w.dark), behind);
        window.bands(6, |band, y| {
            let from = y as f32;
            plate(band, all.shift(0.0, -from), RADIUS * k, &pane, (at.0, at.1 + from), k);
        });
        ring(&mut window, all, RADIUS * k, k, if w.dark { Rgba::WHITE.alpha(0.14) } else { Rgba::BLACK.alpha(0.10) });
        let mut s = Canvas::new(px(sheet.w + 2.0 * MARGIN), px(sheet.h + 2.0 * MARGIN));
        let r = sheet.shift(MARGIN - sheet.x, MARGIN - sheet.y).scale(k);
        let r = Rect::new(r.x.round(), r.y.round(), r.w.round(), r.h.round());
        s.shadow(r, SHEET_RADIUS * k, SHADE.0 * k, SHADE.1 * k, SHADE.2);
        solid(&mut s, r, SHEET_RADIUS * k, colours.sheet);
        ring(&mut s, r, SHEET_RADIUS * k, k, if w.dark { Rgba::WHITE.alpha(0.13) } else { Rgba::BLACK.alpha(0.06) });
        w.paint_bare(&mut Brush { c: &mut s, text, k, origin: (sheet.x - MARGIN, sheet.y - MARGIN) }, &colours);
        Base { still: Kept::new(window.w, window.h), page: Kept::new(window.w, window.h), sheet: Kept::new(s.w, s.h), glass: window, bare: s }
    }
}

/// A large rounded rectangle on whole pixels: only its corners are worked out singly.
fn solid(c: &mut Canvas, r: Rect, radius: f32, color: Rgba) {
    let shape = Shape::new(r, radius);
    let (x0, y0, x1, y1) = c.span(r);
    let (s0, s1) = shape.straight(0.0, x0, x1);
    let parts = [color.2, color.1, color.0].map(|v| v * color.3 * 255.0);
    for y in y0..y1 {
        let row = c.row(y);
        let mut dab = |x: i32, cover: f32| {
            let [b, g, r] = parts.map(|v| v * cover);
            over(&mut row[x as usize], b, g, r, color.3 * 255.0 * cover);
        };
        for x in (x0..s0).chain(s1..x1) {
            dab(x, (0.5 - shape.at(x as f32 + 0.5, y as f32 + 0.5).0).clamp(0.0, 1.0));
        }
        (s0..s1).for_each(|x| dab(x, 1.0));
    }
}

/// A thin line along the inside of a large outline.
fn ring(c: &mut Canvas, r: Rect, radius: f32, k: f32, color: Rgba) {
    let (shape, width) = (Shape::new(r, radius), (k * 0.5).round().max(1.0));
    let (x0, y0, x1, y1) = c.span(r);
    let (s0, s1) = shape.straight(0.0, x0, x1);
    let edge = width as i32 + 1;
    for y in y0..y1 {
        let near = y < y0 + edge || y >= y1 - edge;
        let row = c.row(y);
        for x in (x0..s0).chain(if near { s0..s1 } else { s0..s0 }).chain(s1..x1) {
            let d = shape.at(x as f32 + 0.5, y as f32 + 0.5).0;
            let a = (0.5 - d).clamp(0.0, 1.0) * (d + width + 0.5).clamp(0.0, 1.0) * color.3 * 255.0;
            over(&mut row[x as usize], color.2 * a, color.1 * a, color.0 * a, a);
        }
    }
}

/// Draws in points, `origin` being the point in the corner of the canvas.
struct Brush<'a> {
    c: &'a mut Canvas,
    text: &'a mut Text,
    k: f32,
    origin: (f32, f32),
}

impl Brush<'_> {
    fn px(&self, r: Rect) -> Rect {
        r.shift(-self.origin.0, -self.origin.1).scale(self.k)
    }

    /// With its edges on whole pixels.
    fn even(&self, r: Rect) -> Rect {
        let r = self.px(r);
        let (x, y) = (r.x.round(), r.y.round());
        Rect::new(x, y, r.right().round() - x, r.bottom().round() - y)
    }

    fn fill(&mut self, r: Rect, radius: f32, color: Rgba) {
        let area = self.px(r);
        self.c.fill(area, radius * self.k, color);
    }

    fn card(&mut self, r: Rect, color: Rgba) {
        let r = self.even(r);
        solid(self.c, r, CARD * self.k, color);
    }

    fn line(&mut self, x0: f32, x1: f32, y: f32, color: Rgba) {
        let r = self.px(Rect::new(x0, y, x1 - x0, 1.0));
        self.c.fill(Rect::new(r.x, r.y.round(), r.w, (self.k * 0.75).round().max(1.0)), 0.0, color);
    }

    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.origin.0) * self.k, (y - self.origin.1) * self.k)
    }

    /// Writes from `x` on and returns how wide that is.
    #[allow(clippy::too_many_arguments)]
    fn left(&mut self, s: &str, size: f32, w: Weight, x: f32, y: f32, max: f32, color: Rgba) -> f32 {
        let line = self.text.line_within(s, size * self.k, w, max * self.k);
        let (x, y) = self.at(x, y);
        self.text.draw_centered(self.c, &line, x, y, color);
        line.width / self.k
    }

    fn right(&mut self, s: &str, x: f32, y: f32, color: Rgba) {
        let line = self.text.line(s, 13.0 * self.k, Weight::Regular);
        let (x, y) = self.at(x, y);
        self.text.draw_centered(self.c, &line, x - line.width, y, color);
    }

    fn middle(&mut self, s: &str, r: Rect, w: Weight, color: Rgba) {
        let line = self.text.line(s, 13.0 * self.k, w);
        let (x, y) = self.at(r.cx(), r.cy());
        self.text.draw_centered(self.c, &line, x - line.width * 0.5, y, color);
    }

    fn glyph(&mut self, g: Glyph, x: f32, y: f32, size: f32, color: Rgba) {
        let (x, y) = self.at(x, y);
        g.draw(self.c, x, y, self.k * size, color);
    }

    fn thin(&mut self, s: Thin, x: f32, y: f32, size: f32, color: Rgba) {
        let (x, y) = self.at(x, y);
        s.draw(self.c, x, y, self.k * size, color);
    }
}

impl Window {
    /// Draws the window on a canvas of its size.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, base: &mut Base, k: f32) {
        if c.px.len() != base.glass.px.len() {
            return;
        }
        let colours = Colours::new(self.dark);
        let still = Still { scroll: self.scroll.value, facts: self.facts, signs: self.prefs.signs, pressed: self.pressed == Some(Spot::Options) };
        let live = Live {
            prefs: self.prefs,
            active: self.active,
            covered: self.covered(),
            at: (self.hover, self.pressed),
            glow: self.glow.1.value(),
            knobs: self.knobs.map(|k| k.look()),
            light: self.light.value(),
            leaving: self.is_leaving(),
        };
        if let Some(c) = base.still.renew(still, &base.glass) {
            self.paint_still(&mut Brush { c, text, k, origin: (0.0, 0.0) }, &colours);
        }
        // Under the sheet nothing is pointed at.
        let page = if live.covered { Live { at: (None, None), glow: 0.0, leaving: false, ..live } } else { live };
        if let Some(c) = base.page.renew((still, page), &base.still.c) {
            self.paint_page(&mut Brush { c, text, k, origin: (0.0, 0.0) }, &colours);
            self.trim(c, &base.glass, k);
            self.paint_title(&mut Brush { c, text, k, origin: (0.0, 0.0) }, &colours);
        }
        let Some(way) = self.sheet.as_ref().map(Sheet::way) else { return c.px.copy_from_slice(&base.page.c.px) };
        let r = self.sheet_rect();
        if let Some(c) = base.sheet.renew(live, &base.bare) {
            self.paint_sheet(&mut Brush { c, text, k, origin: (r.x - MARGIN, r.y - MARGIN) }, &colours);
        }
        let light = ((1.0 - (1.0 - colours.dim) * way.dim) * 256.0) as u32;
        let at = (((r.x - MARGIN) * k).round() as i32, ((r.y - MARGIN + way.drop) * k).round() as i32);
        let (page, sheet) = (&base.page.c, &base.sheet.c);
        c.bands(6, |band, first| {
            let from = (first * band.w) as usize;
            for (d, p) in band.px.iter_mut().zip(&page.px[from..]) {
                *d = [((p[0] as u32 * light) >> 8) as u8, ((p[1] as u32 * light) >> 8) as u8, ((p[2] as u32 * light) >> 8) as u8, p[3]];
            }
            lay(band.px, band.w, sheet, (at.0, at.1 - first), way.there);
        });
    }

    /// The sheet is on its way out and its button has lost its colour (frame 23165).
    fn is_leaving(&self) -> bool {
        self.sheet.as_ref().is_some_and(|s| s.going.is_some_and(|t| t > 0.0))
    }

    /// What has scrolled under the title, and over the round corners below, is taken back.
    fn trim(&self, c: &mut Canvas, glass: &Canvas, k: f32) {
        if self.most() <= 0.0 {
            return;
        }
        let (w, h) = (c.w as usize, c.h as usize);
        let title = ((TITLE * k) as usize).min(h);
        c.px[..title * w].copy_from_slice(&glass.px[..title * w]);
        if self.scroll.value > 0.5 {
            let line = Colours::new(self.dark).line;
            c.fill(Rect::new(0.0, title as f32, w as f32, (k * 0.75).round().max(1.0)), 0.0, line);
        }
        let last = h.saturating_sub((RADIUS * 1.4 * k) as usize) * w;
        for (d, s) in c.px[last..].iter_mut().zip(&glass.px[last..]).filter(|(_, s)| s[3] < 255) {
            *d = *s;
        }
    }

    fn paint_title(&self, b: &mut Brush, colours: &Colours) {
        let hot = matches!(self.hover, Some(Spot::Light(_)));
        for i in 0..3 {
            // The window has nothing larger or smaller to become, and while the sheet is there it cannot be closed either.
            let alive = i == 0 && !self.covered();
            let r = self.light_rect(i);
            let grey = Rgba::hex(if self.dark { 0x4a4a4c } else { 0xd3d3d6 });
            b.fill(r, LIGHT * 0.5, if alive && (self.active || hot) { lights::colour(i, self.pressed == Some(Spot::Light(i))) } else { grey });
            if hot && alive {
                b.thin(lights::sign(i, false), r.cx(), r.cy(), 0.92, Rgba::BLACK.alpha(0.55));
            }
        }
        let ink = if self.active { colours.ink } else { colours.ink.alpha(0.55) };
        b.left(t("Строка меню", "Menu Bar"), 15.0, Weight::Bold, LIGHTS.0 + 2.0 * LIGHT_STEP + 27.0, LIGHTS.1, 300.0, ink);
    }

    /// The page without its controls.
    fn paint_still(&self, b: &mut Brush, colours: &Colours) {
        let ink = colours.ink;
        let g = self.general();
        b.card(g, colours.card);
        let x = g.x + IN;
        for (i, name) in [t("Автоматически скрывать и показывать строку меню", "Automatically hide and show the menu bar"), t("Показывать фон строки меню", "Show menu bar background")].into_iter().enumerate() {
            b.left(name, 13.0, Weight::Regular, x, Self::row(g, i), 360.0, ink);
        }
        b.line(x, g.right() - IN, Self::row(g, 0) + ROW * 0.5, colours.line);

        let n = self.note();
        b.left(t("Элементы строки меню", "Menu Bar Controls"), 13.0, Weight::Bold, x, n.y - AFTER, 400.0, ink);
        b.card(n, colours.card);
        let words = [t("Отмеченные значки видны справа в строке меню,", "Checked items are shown on the right of the menu bar."), t("изменения действуют сразу и запоминаются.", "Changes take effect at once and are remembered.")];
        for (i, s) in words.into_iter().enumerate() {
            b.left(s, 11.0, Weight::Regular, x, n.cy() - 7.0 + 14.0 * i as f32, 400.0, colours.soft);
        }
        self.paint_model(b, colours, n);

        let l = self.list();
        b.card(l, colours.card);
        let names = [t("Часы", "Clock"), "Spotlight", t("Сеть", "Network"), t("Аккумулятор", "Battery"), t("Звук", "Sound"), t("Пункт управления", "Control Center")];
        for (i, name) in names.into_iter().enumerate() {
            let y = self.sign_row(i);
            if i > 0 {
                b.line(x, l.right() - IN, y - SIGN_ROW * 0.5, colours.line);
                b.right(self.note_of(SIGNS[i - 1]), l.right() - IN - 4.0, y, colours.soft);
            }
            self.paint_tile(b, Rect::new(l.x + 44.9 - 9.75, y - 9.75, 19.5, 19.5), i);
            b.left(name, 13.0, Weight::Regular, l.x + 60.5, y, 240.0, ink);
        }
        let r = self.options_rect();
        b.fill(r, CORNER, if self.pressed == Some(Spot::Options) { colours.button.alpha(1.7) } else { colours.button });
        b.middle(options(), r, Weight::Regular, ink);
    }

    fn paint_page(&self, b: &mut Brush, colours: &Colours) {
        self.paint_choice(b, colours, Spot::Hide, self.prefs.hide.name(), 1.0);
        self.paint_switch(b, colours, Switch::Ground);
        (0..SIGNS.len()).for_each(|i| self.paint_check(b, colours, i));
        self.paint_bar(b);
    }

    fn paint_choice(&self, b: &mut Brush, colours: &Colours, spot: Spot, value: &str, there: f32) {
        let d = self.disc(spot);
        // The value stands on a grey ground while the pointer is on it, and for a moment after its menu is gone.
        let idle = there < 1.0 || self.covered() && spot == Spot::Hide;
        let glow = if self.hover == Some(spot) && !idle { 1.0 } else if self.glow.0 == spot && !idle { self.glow.1.value() } else { 0.0 };
        if glow > 0.0 {
            let w = b.text.line(value, 13.0 * b.k, Weight::Regular).width / b.k;
            let x = d.x - 11.5 - w - 8.0;
            b.fill(Rect::new(x, d.cy() - BUTTON * 0.5, d.right() + 3.0 - x, BUTTON), CORNER, colours.button.alpha(glow));
        }
        b.fill(d, DISC * 0.5, colours.button.alpha((1.0 - glow) * there));
        b.right(value, d.x - 11.5, d.cy(), colours.ink.alpha(if there < 1.0 { 0.38 } else { 1.0 }));
        b.thin(Thin::UpDown, d.cx(), d.cy(), 0.86, colours.ink.alpha(if there < 1.0 { 0.45 } else { 1.0 }));
    }

    fn paint_switch(&self, b: &mut Brush, colours: &Colours, s: Switch) {
        let i = SWITCHES.iter().position(|o| *o == s).unwrap_or(0);
        let track = self.switch_rect(s).shift(-b.origin.0, -b.origin.1);
        // One that cannot be used keeps its place and loses its colour (frame 22218).
        let there = if self.lives(s) { 1.0 } else { 0.45 };
        self.knobs[i].paint(b.c, track, (colours.empty.alpha(there), colours.on), there, b.k);
    }

    fn paint_check(&self, b: &mut Brush, colours: &Colours, i: usize) {
        let (r, s) = (self.check_rect(i), SIGNS[i]);
        let on = {
            let s = &self.prefs.signs;
            [s.search, s.network, s.battery, s.sound, s.controls][i]
        };
        let down = self.pressed == Some(Spot::Sign(s));
        // In a window that is not in front nothing is blue.
        let blue = on && self.active && !self.covered();
        b.fill(r, 4.2, if blue { colours.on } else { colours.empty });
        if down {
            b.fill(r, 4.2, Rgba::BLACK.alpha(if on { 0.05 } else { 0.11 }));
        }
        if on {
            b.glyph(Glyph::Check, r.cx() + 0.2, r.cy(), 0.92, if blue { Rgba::WHITE } else { colours.ink });
        }
    }

    /// The sign of a row on its coloured tile, as the System Settings have them.
    fn paint_tile(&self, b: &mut Brush, r: Rect, i: usize) {
        let grey = 0x8e8e93;
        let hue = Rgba::hex([grey, 0x2f8ef0, 0x2f8ef0, 0x3bc75a, 0xf5335d, grey][i]);
        let px = b.px(r);
        b.c.gradient(px, 5.2 * b.k, hue.mix(Rgba::WHITE, 0.16), hue.mix(Rgba::BLACK, 0.05));
        let (x, y) = (r.cx(), r.cy());
        match i {
            0 => {
                b.fill(Rect::new(x - 6.4, y - 6.4, 12.8, 12.8), 6.4, Rgba::WHITE);
                b.c.fill(Rect::new(px.cx() - 0.5 * b.k, px.cy() - 4.2 * b.k, b.k, 4.7 * b.k), 0.5 * b.k, hue);
                b.c.fill(Rect::new(px.cx() - 3.4 * b.k, px.cy() - 0.5 * b.k, 3.9 * b.k, b.k), 0.5 * b.k, hue);
            }
            1 => b.glyph(Glyph::Search, x, y, 0.76, Rgba::WHITE),
            2 => b.glyph(sign_of(self.facts.net), x, y, 0.72, Rgba::WHITE),
            3 => b.glyph(Glyph::Battery(1.0, false), x + 0.4, y, 0.56, Rgba::WHITE),
            4 => b.glyph(Glyph::Volume(Some(3)), x + 0.3, y, 0.70, Rgba::WHITE),
            _ => b.glyph(Glyph::Controls, x, y, 0.72, Rgba::WHITE),
        }
    }

    /// A small bar with its signs in a corner of the note.
    fn paint_model(&self, b: &mut Brush, colours: &Colours, n: Rect) {
        let r = Rect::new(n.right() - 128.0, n.cy() - 7.5, 118.0, 15.0);
        b.fill(r, 7.5, colours.empty);
        let white = Rgba::WHITE.alpha(if self.dark { 0.55 } else { 0.95 });
        b.fill(Rect::new(r.x + 7.0, r.cy() - 2.0, 15.0, 4.0), 2.0, white);
        let s = &self.prefs.signs;
        let mut x = r.right() - 24.0;
        b.fill(Rect::new(x, r.cy() - 2.0, 17.0, 4.0), 2.0, white);
        for _ in [s.controls, s.sound, s.battery, s.network, s.search].iter().filter(|on| **on) {
            x -= 9.5;
            b.fill(Rect::new(x, r.cy() - 2.5, 5.0, 5.0), 2.5, white);
        }
    }

    fn paint_bar(&self, b: &mut Brush) {
        let (light, most) = (self.light.value(), self.most());
        if light <= 0.0 || most <= 0.0 {
            return;
        }
        let (seen, track) = (self.height - TITLE, self.height - TITLE - 2.0 * 8.0 - 10.0);
        let len = (track * seen / (seen + most)).max(28.0);
        let y = TITLE + 8.0 + (track - len) * self.scroll.value / most;
        b.fill(Rect::new(WIDTH - 10.0, y, 6.5, len), 3.25, if self.dark { Rgba::WHITE.alpha(0.50 * light) } else { Rgba::BLACK.alpha(0.52 * light) });
    }

    /// The sheet without its controls.
    fn paint_bare(&self, b: &mut Brush, colours: &Colours) {
        let (s, [date, time]) = (self.sheet_rect(), self.cards());
        let ink = colours.ink;
        let x = date.x + IN;
        for (card, title, names) in [
            (date, t("Дата", "Date"), &[t("Показывать дату", "Show date"), t("Показывать день недели", "Show the day of the week")][..]),
            (time, t("Время", "Time"), &[t("Вид", "Style"), t("24-часовой формат", "24-hour time"), t("Показывать AM/PM", "Show AM/PM"), t("Мигающие разделители", "Flash the time separators"), t("Показывать секунды", "Display the time with seconds")][..]),
        ] {
            b.left(title, 13.0, Weight::Bold, x, card.y - AFTER, 200.0, ink);
            b.card(card, colours.card);
            for (i, name) in names.iter().enumerate() {
                b.left(name, 13.0, Weight::Regular, x, Self::row(card, i), 230.0, ink);
                if i > 0 {
                    b.line(x, card.right() - IN, Self::row(card, i) - ROW * 0.5, colours.line);
                }
            }
        }
        for analog in [false, true] {
            let r = self.style_rect(analog);
            b.left(style(analog), 13.0, Weight::Regular, r.x + CHECK + 5.0, r.cy(), r.w, ink);
        }
        b.line(s.x, s.right(), s.bottom() - SHEET_FOOT, colours.line);
    }

    fn paint_sheet(&self, b: &mut Brush, colours: &Colours) {
        let clock = &self.prefs.clock;
        self.paint_choice(b, colours, Spot::Date, clock.date.name(), if clock.analog { 0.5 } else { 1.0 });
        for s in SWITCHES.into_iter().filter(|s| *s != Switch::Ground) {
            self.paint_switch(b, colours, s);
        }
        for analog in [false, true] {
            let r = self.style_rect(analog);
            let (ring, chosen) = (Rect::new(r.x, r.y, CHECK, CHECK), clock.analog == analog);
            b.fill(ring, CHECK * 0.5, if chosen { colours.on } else { colours.empty });
            if chosen {
                b.fill(ring.grow(-CHECK * 0.32), CHECK * 0.18, Rgba::WHITE);
            } else if self.pressed == Some(Spot::Analog(analog)) {
                b.fill(ring, CHECK * 0.5, Rgba::BLACK.alpha(0.10));
            }
        }
        let (r, name) = (self.done_rect(), t("Готово", "Done"));
        if self.is_leaving() {
            b.fill(r, CORNER, colours.button);
            return b.middle(name, r, Weight::Regular, colours.ink);
        }
        let down = self.pressed == Some(Spot::Done);
        b.fill(r, CORNER, if down { Rgba::hex(0x076be3) } else { colours.done });
        b.middle(name, r, Weight::Medium, Rgba::WHITE);
    }
}

/// Puts a canvas on some rows of another one. Where that has nothing, nothing comes: the shadow of the sheet ends with
/// the window.
fn lay(rows: &mut [[u8; 4]], w: i32, from: &Canvas, (x, y): (i32, i32), there: f32) {
    let there = (there.clamp(0.0, 1.0) * 256.0) as u32;
    let (x0, x1) = (x.max(0), (x + from.w).min(w));
    if there == 0 || x1 <= x0 {
        return;
    }
    for row in y.max(0)..(y + from.h).min(rows.len() as i32 / w) {
        let src = &from.px[((row - y) * from.w + x0 - x) as usize..][..(x1 - x0) as usize];
        let dst = &mut rows[(row * w + x0) as usize..][..(x1 - x0) as usize];
        for (d, s) in dst.iter_mut().zip(src).filter(|(d, s)| s[3] > 0 && d[3] > 0) {
            if there == 256 && s[3] == 255 && d[3] == 255 {
                *d = *s;
                continue;
            }
            let solid = d[3] as u32;
            let s = s.map(|v| (v as u32 * there * solid / 255) >> 8);
            *d = std::array::from_fn(|i| if i == 3 { d[3] } else { (s[i] + d[i] as u32 * (255 - s[3] * 255 / solid) / 255).min(255) as u8 });
        }
    }
}
