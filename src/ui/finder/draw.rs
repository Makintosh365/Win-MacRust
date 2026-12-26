//! Drawing for large windows. `Canvas` works out the outline for every pixel, which is right for a tile of glass and far
//! too slow for a list that fills a 4K display.
//!
//! What is to be seen is first written down as a `Scene`, a list of simple things: plates, pictures and masks. Then the
//! scene is drawn in bands low enough to stay in the cache of a processor, on several of them where the window is large,
//! and straight into the pixels that Windows shows. Nothing is drawn into a picture of its own and copied afterwards.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gfx::canvas::{Canvas, Rect, Rgba, Shape};
use crate::gfx::text::{Text, Weight};
use crate::ui::sign::{Mask, Sign};

/// The pixels of a window as Windows keeps them. The finder paints straight into them.
pub struct Surface<'a> {
    pub px: &'a mut [[u8; 4]],
    pub w: i32,
    pub h: i32,
    /// Pixels from one row to the next: the memory may be larger than the window.
    pub stride: i32,
}

impl Surface<'_> {
    pub fn new(px: &mut [[u8; 4]], w: i32, h: i32) -> Surface<'_> {
        Surface { px, w, h, stride: w }
    }
}

/// Rows of one band.
const BAND: i32 = 48;
/// A processor is only worth waking up for this many pixels.
const SHARE: i32 = 500_000;
const MOST_HANDS: i32 = 8;

/// Left, top, right, bottom in whole pixels.
type Area = (i32, i32, i32, i32);

fn meet(a: Area, b: Area) -> Area {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

fn whole(r: Rect) -> Area {
    (r.x.round() as i32, r.y.round() as i32, r.right().round() as i32, r.bottom().round() as i32)
}

/// A line one pixel thick, or two where the display is fine enough.
pub fn line_width(k: f32) -> f32 {
    (k * 0.5).round().max(1.0)
}

/// How much of every pixel in the upper left corner of a rounded rectangle is covered.
#[derive(Debug)]
pub struct Corner {
    n: i32,
    cover: Vec<u8>,
}

impl Corner {
    fn new(radius: f32, half: f32) -> Corner {
        let shape = Shape::new(Rect::new(0.0, 0.0, half * 2.0, radius.max(half) * 8.0), radius);
        let n = ((radius * 1.28).min(half)).ceil().max(1.0) as i32;
        let at = |i: i32| (0.5 - shape.at((i % n) as f32 + 0.5, (i / n) as f32 + 0.5).0).clamp(0.0, 1.0);
        Corner { n, cover: (0..n * n).map(|i| (at(i) * 255.0 + 0.5) as u8).collect() }
    }
}

#[derive(Clone)]
enum What {
    Block,
    Pill(Arc<Corner>),
    /// A picture, how much of it is there, and whether that lessens from one row to another.
    Picture(Arc<Canvas>, f32),
    Veil(Arc<Canvas>, f32, f32),
    Mask(Arc<Mask>),
    Stroke(Shape, f32),
}

struct Thing {
    /// Where it is, and the part of that which may be seen.
    at: Area,
    seen: Area,
    color: Rgba,
    what: What,
}

/// Everything there is to see in a part of the window.
#[derive(Default)]
pub struct Scene {
    things: Vec<Thing>,
    clip: Area,
    /// The left end of what is being written down.
    x: i32,
}

impl Scene {
    /// Starts anew: everything is meant from the column `x` on and stays inside of `clip`.
    pub fn begin(&mut self, x: i32, clip: Area) {
        self.things.clear();
        (self.x, self.clip) = (x, clip);
    }

    fn add(&mut self, at: Area, color: Rgba, what: What) {
        let at = (at.0 + self.x, at.1, at.2 + self.x, at.3);
        let seen = meet(at, self.clip);
        if seen.2 > seen.0 && seen.3 > seen.1 {
            self.things.push(Thing { at, seen, color, what });
        }
    }

    /// Lets only what is inside of `r` be seen while `f` writes.
    pub fn within(&mut self, r: Rect, f: impl FnOnce(&mut Scene)) {
        let old = self.clip;
        let r = whole(r);
        self.clip = meet(old, (r.0 + self.x, r.1, r.2 + self.x, r.3));
        f(self);
        self.clip = old;
    }

    pub fn block(&mut self, r: Rect, color: Rgba) {
        self.add(whole(r), color, What::Block);
    }

    pub fn pill(&mut self, r: Rect, radius: f32, color: Rgba, corners: &mut Corners) {
        let at = whole(r);
        let corner = corners.get(radius, (at.2 - at.0).min(at.3 - at.1) as f32 * 0.5);
        self.add(at, color, What::Pill(corner));
    }

    pub fn stamp(&mut self, c: &Arc<Canvas>, x: i32, y: i32, opacity: f32) {
        self.add((x, y, x + c.w, y + c.h), Rgba::BLACK, What::Picture(c.clone(), opacity));
    }

    /// Lets everything so far go over into a picture: nothing is left of it at the row `y0`, all of it at `y1`.
    pub fn veil(&mut self, c: &Arc<Canvas>, x: i32, (from, to): (f32, f32), y0: f32, y1: f32) {
        let at = (x + self.x, 0, x + self.x + c.w, c.h);
        let seen = meet(meet(at, self.clip), (i32::MIN, from.floor() as i32, i32::MAX, to.ceil() as i32));
        self.things.push(Thing { at, seen, color: Rgba::BLACK, what: What::Veil(c.clone(), y0, y1) });
    }

    pub fn mask(&mut self, m: &Arc<Mask>, x: i32, y: i32, color: Rgba) {
        let h = m.cover.len().checked_div(m.w).unwrap_or(0) as i32;
        self.add((x, y, x + m.w as i32, y + h), color, What::Mask(m.clone()));
    }

    pub fn sign(&mut self, s: Sign, cx: f32, cy: f32, k: f32, color: Rgba) {
        let m = s.mask(k);
        self.mask(&m, (cx - m.size.0 * 0.5).round() as i32 - 1, (cy - m.size.1 * 0.5).round() as i32 - 1, color);
    }

    /// Letters whose capitals are centred on `cy`.
    pub fn words(&mut self, w: &Words, x: f32, cy: f32, color: Rgba) {
        self.mask(&w.mask, x.round() as i32 - w.left, (cy + w.size * 0.364).round() as i32 - w.base, color);
    }

    /// A line `width` wide along the inside of the outline.
    pub fn stroke(&mut self, r: Rect, radius: f32, width: f32, color: Rgba) {
        let (a, r) = (whole(r), r.shift(self.x as f32, 0.0));
        self.add((a.0 - 1, a.1 - 1, a.2 + 1, a.3 + 1), color, What::Stroke(Shape::new(r, radius), width));
    }

    /// Draws all of it. `finish` gets every band once it is done, with the number of its first row.
    pub fn draw(&self, s: &mut Surface, finish: &(dyn Fn(&mut [[u8; 4]], i32) + Sync)) {
        let (w, top, h) = (s.stride, self.clip.1.max(0), (self.clip.3.min(s.h) - self.clip.1.max(0)).max(0));
        let px = &mut s.px[(w * top) as usize..(w * (top + h)) as usize];
        let area = (self.clip.2 - self.clip.0).max(0) * h;
        let hands = (area / SHARE + 1).min(MOST_HANDS);
        let bands = |rows: &mut [[u8; 4]], first: i32| {
            for (i, px) in rows.chunks_mut((BAND * w) as usize).enumerate() {
                let y = first + i as i32 * BAND;
                let mut t = Target { px, w, y };
                self.things.iter().for_each(|thing| t.put(thing));
                finish(t.px, y);
            }
        };
        if hands < 2 {
            return bands(px, top);
        }
        // Every hand gets a whole number of bands.
        let n = (h + BAND - 1) / BAND;
        let hands = hands.min(n);
        crate::gfx::canvas::draw_rows(px, w, hands, |i| (n * i / hands) * BAND, |band, y| bands(band.px, top + y));
    }
}

/// Corners that were worked out before: a list has the same ones on every row.
#[derive(Default)]
pub struct Corners(HashMap<(u32, u32), Arc<Corner>>);

impl Corners {
    fn get(&mut self, radius: f32, half: f32) -> Arc<Corner> {
        let radius = radius.min(half).max(0.01);
        // From here on the corner does not depend on the size of the rest.
        let half = half.min(radius * 1.3);
        if self.0.len() > 300 {
            self.0.clear();
        }
        self.0.entry((radius.to_bits(), half.to_bits())).or_insert_with(|| Arc::new(Corner::new(radius, half))).clone()
    }
}

/// A colour ready to be put over pixels.
#[derive(Clone, Copy)]
struct Ink {
    /// Blue, green and red as they are, and the opacity.
    parts: [u32; 4],
}

impl Ink {
    fn new(c: Rgba) -> Ink {
        Ink { parts: [c.2, c.1, c.0, c.3].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) }
    }

    #[inline]
    fn dab(&self, d: &mut [u8; 4], cover: u32) {
        let a = (self.parts[3] * cover + 127) / 255;
        let under = 255 - a;
        let own = [self.parts[0], self.parts[1], self.parts[2], 255];
        d.iter_mut().zip(own).for_each(|(d, own)| *d = ((own * a + *d as u32 * under + 127) / 255) as u8);
    }

    fn run(&self, d: &mut [[u8; 4]]) {
        match self.parts[3] {
            0 => {}
            255 => d.fill([self.parts[0] as u8, self.parts[1] as u8, self.parts[2] as u8, 255]),
            _ => d.iter_mut().for_each(|p| self.dab(p, 255)),
        }
    }
}

/// One band of a window.
struct Target<'a> {
    px: &'a mut [[u8; 4]],
    w: i32,
    /// The number of its first row.
    y: i32,
}

impl Target<'_> {
    fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [[u8; 4]] {
        let from = ((y - self.y) * self.w) as usize;
        &mut self.px[from + x0 as usize..from + x1 as usize]
    }

    fn put(&mut self, t: &Thing) {
        let rows = self.px.len() as i32 / self.w;
        let (x0, y0, x1, y1) = meet(t.seen, (0, self.y, self.w, self.y + rows));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let ink = Ink::new(t.color);
        let (left, top, right, bottom) = t.at;
        for y in y0..y1 {
            match &t.what {
                What::Block => ink.run(self.row(y, x0, x1)),
                What::Pill(c) => {
                    let in_corner = (y - top).min(bottom - 1 - y);
                    let row = self.row(y, x0, x1);
                    if in_corner >= c.n {
                        ink.run(row);
                        continue;
                    }
                    let cover = &c.cover[(in_corner * c.n) as usize..][..c.n as usize];
                    let (a, b) = ((left + c.n).clamp(x0, x1), (right - c.n).clamp(x0, x1));
                    let (a, b) = if b > a { (a, b) } else { (x1, x1) };
                    for x in (x0..a).chain(b..x1) {
                        let i = (x - left).min(right - 1 - x).min(c.n - 1);
                        ink.dab(&mut row[(x - x0) as usize], cover[i as usize] as u32);
                    }
                    ink.run(&mut row[(a - x0) as usize..(b - x0) as usize]);
                }
                What::Picture(c, opacity) => {
                    let from = ((y - top) * c.w) as usize;
                    over(self.row(y, x0, x1), &c.px[from + (x0 - left) as usize..from + (x1 - left) as usize], (opacity.clamp(0.0, 1.0) * 256.0) as u32);
                }
                What::Veil(c, from, to) => {
                    let gone = 1.0 - ((y as f32 + 0.5 - from) / (to - from)).clamp(0.0, 1.0);
                    let at = ((y - top) * c.w) as usize;
                    over(self.row(y, x0, x1), &c.px[at + (x0 - left) as usize..at + (x1 - left) as usize], (gone * 256.0) as u32);
                }
                What::Mask(m) => {
                    let from = (y - top) as usize * m.w;
                    let cover = &m.cover[from + (x0 - left) as usize..from + (x1 - left) as usize];
                    self.row(y, x0, x1).iter_mut().zip(cover).filter(|(_, m)| **m > 0).for_each(|(d, m)| ink.dab(d, *m as u32));
                }
                What::Stroke(shape, width) => {
                    let py = y as f32 + 0.5;
                    let deep = (shape.rect.w.min(shape.rect.h) * 0.5).min(24.0 + width * 2.0) as i32;
                    let level = y - top > deep && bottom - y > deep;
                    let row = self.row(y, x0, x1);
                    for x in x0..x1 {
                        if level && x - left > deep && right - x > deep {
                            continue;
                        }
                        let d = shape.at(x as f32 + 0.5, py).0;
                        let a = (0.5 - d).clamp(0.0, 1.0) * (d + width + 0.5).clamp(0.0, 1.0);
                        if a > 0.0 {
                            ink.dab(&mut row[(x - x0) as usize], (a * 255.0) as u32);
                        }
                    }
                }
            }
        }
    }
}

/// Puts pixels over others. Rounds up, so that what is solid stays solid.
fn over(d: &mut [[u8; 4]], s: &[[u8; 4]], light: u32) {
    if light == 0 {
        return;
    }
    for (d, p) in d.iter_mut().zip(s) {
        if light == 256 && p[3] == 255 {
            *d = *p;
        } else if p[3] > 0 {
            let p = p.map(|v| (v as u32 * light) >> 8);
            let under = 256 - (p[3] + (p[3] >> 7));
            *d = std::array::from_fn(|i| (p[i] + ((d[i] as u32 * under + 255) >> 8)).min(255) as u8);
        }
    }
}

/// Draws one thing on a canvas, for small pictures.
pub fn on(c: &mut Canvas, f: impl FnOnce(&mut Scene)) {
    let mut s = Scene::default();
    let (w, h) = (c.w, c.h);
    s.begin(0, (0, 0, w, h));
    f(&mut s);
    let mut t = Target { px: &mut c.px, w, y: 0 };
    s.things.iter().for_each(|thing| t.put(thing));
}

/// A line of text as a mask, ready for any colour.
#[derive(Debug)]
pub struct Words {
    pub width: f32,
    size: f32,
    mask: Arc<Mask>,
    left: i32,
    base: i32,
}

/// Names cut to the room there is, the way the Mac does it: from the middle, so that the ending stays.
#[derive(Default)]
pub struct Labels {
    /// How wide single letters are, to know where to cut without setting the line again and again.
    letters: HashMap<(char, Weight), f32>,
    lines: HashMap<(String, u32, u32, Weight), Arc<Words>>,
}

impl Labels {
    fn letter(&mut self, text: &mut Text, ch: char, weight: Weight) -> f32 {
        *self.letters.entry((ch, weight)).or_insert_with(|| text.line(ch.encode_utf8(&mut [0; 4]), 100.0, weight).width / 100.0)
    }

    fn width(&mut self, text: &mut Text, s: &str, size: f32, weight: Weight) -> f32 {
        s.chars().map(|c| self.letter(text, c, weight)).sum::<f32>() * size
    }

    pub fn fit(&mut self, text: &mut Text, s: &str, size: f32, weight: Weight, max: f32) -> Arc<Words> {
        let key = (s.to_string(), size.to_bits(), max.to_bits(), weight);
        if let Some(l) = self.lines.get(&key) {
            return l.clone();
        }
        if self.lines.len() > 3000 {
            self.lines.clear();
        }
        let fits = self.width(text, s, size, weight) <= max * 1.05 + 2.0 && text.line(s, size, weight).width <= max;
        let line = if fits { text.line(s, size, weight) } else { self.cut(text, s, size, weight, max) };
        let (left, base) = ((size * 0.3).ceil() as i32, (size * 1.15).ceil() as i32);
        let mut c = Canvas::new(line.width.ceil() as i32 + 2 * left, base + (size * 0.45).ceil() as i32);
        text.draw(&mut c, &line, left as f32, base as f32, Rgba::WHITE);
        let mask = Mask { size: (c.w as f32, c.h as f32), w: c.w as usize, cover: c.px.iter().map(|p| p[3]).collect() };
        let words = Arc::new(Words { width: line.width, size, mask: Arc::new(mask), left, base });
        self.lines.insert(key, words.clone());
        words
    }

    fn cut(&mut self, text: &mut Text, s: &str, size: f32, weight: Weight, max: f32) -> std::rc::Rc<crate::gfx::text::Line> {
        let letters: Vec<char> = s.chars().collect();
        let mut room = max / size - self.letter(text, '…', weight);
        let (mut head, mut tail) = (0, 0);
        while head + tail < letters.len() {
            // The beginning gets the odd letter.
            let first = head <= tail;
            let w = self.letter(text, if first { letters[head] } else { letters[letters.len() - 1 - tail] }, weight);
            if w > room {
                break;
            }
            room -= w;
            if first { head += 1 } else { tail += 1 }
        }
        loop {
            let (a, b): (String, String) = (letters[..head].iter().collect(), letters[letters.len() - tail..].iter().collect());
            let line = text.line(&format!("{}…{}", a.trim_end(), b.trim_start()), size, weight);
            if line.width <= max || head == 0 {
                return line;
            }
            if tail >= head { tail -= 1 } else { head -= 1 }
        }
    }

    /// A name under an icon: one line, or two when it is too long for that.
    pub fn wrap(&mut self, text: &mut Text, s: &str, size: f32, weight: Weight, max: f32) -> (Arc<Words>, Option<Arc<Words>>) {
        if self.width(text, s, size, weight) <= max {
            return (self.fit(text, s, size, weight, max), None);
        }
        let (mut w, mut here, mut nice) = (0.0, 0, 0);
        for (i, c) in s.char_indices() {
            w += self.letter(text, c, weight) * size;
            if w > max {
                break;
            }
            here = i + c.len_utf8();
            if matches!(c, ' ' | '-' | '_') {
                nice = here;
            }
        }
        // A break far to the left would waste more than it helps.
        let at = if nice * 3 > here { nice } else { here };
        (self.fit(text, s[..at].trim_end(), size, weight, max), Some(self.fit(text, s[at..].trim_start(), size, weight, max)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_shapes_look_like_the_exact_ones() {
        for (r, radius) in [(Rect::new(4.0, 3.0, 90.0, 33.0), 9.0), (Rect::new(4.0, 3.0, 90.0, 20.0), 10.0), (Rect::new(2.0, 2.0, 15.0, 30.0), 6.5)] {
            for color in [Rgba(0.2, 0.5, 0.9, 1.0), Rgba(1.0, 1.0, 1.0, 0.3)] {
                let (mut a, mut b) = (Canvas::new(100, 40), Canvas::new(100, 40));
                for c in [&mut a, &mut b] {
                    c.px.fill([0x44, 0x33, 0x22, 255]);
                }
                on(&mut a, |s| {
                    s.pill(r, radius, color, &mut Corners::default());
                    s.stroke(r, radius, 2.0, Rgba::WHITE);
                });
                b.fill(r, radius, color);
                b.stroke(r, radius, 2.0, Rgba::WHITE);
                let off = a.px.iter().zip(&b.px).flat_map(|(p, q)| (0..4).map(|i| p[i].abs_diff(q[i]))).max().unwrap();
                assert!(off <= 3, "{r:?}: {off}");
            }
        }
    }

    #[test]
    fn nothing_is_drawn_outside() {
        let mut c = Canvas::new(20, 20);
        let small = Arc::new(Canvas { w: 8, h: 8, px: vec![[9, 9, 9, 255]; 64] });
        on(&mut c, |s| {
            s.pill(Rect::new(-30.0, -30.0, 200.0, 35.0), 8.0, Rgba::WHITE, &mut Corners::default());
            s.block(Rect::new(15.0, -5.0, 90.0, 90.0), Rgba::WHITE);
            for (x, y) in [(-4, -4), (16, 16), (40, 0), (-40, 3)] {
                s.stamp(&small, x, y, 1.0);
            }
            s.within(Rect::new(4.0, 10.0, 2.0, 2.0), |s| s.block(Rect::new(0.0, 0.0, 20.0, 20.0), Rgba::hex(0x050505)));
        });
        assert_eq!((c.px[0], c.px[19 * 20 + 19], c.px[14 * 20 + 4]), ([9, 9, 9, 255], [9, 9, 9, 255], [0; 4]));
        assert_eq!((c.px[11 * 20 + 5], c.px[11 * 20 + 6]), ([5, 5, 5, 255], [0; 4]));
    }

    #[test]
    fn many_hands_draw_the_same_as_one() {
        let (mut text, mut labels, mut corners, mut s) = (Text::new(), Labels::default(), Corners::default(), Scene::default());
        let (w, h) = (1700, 1100);
        s.begin(100, (100, 0, w, h));
        s.block(Rect::new(0.0, 0.0, 1600.0, 1100.0), Rgba::hex(0x223344));
        for i in 0..60 {
            let y = i as f32 * 19.0 - 7.0;
            s.pill(Rect::new(10.0, y, 900.0, 18.0), 6.0, Rgba::WHITE.alpha(0.2), &mut corners);
            let words = labels.fit(&mut text, &format!("Строка {i}"), 15.0, Weight::Regular, 300.0);
            s.words(&words, 30.0, y + 9.0, Rgba::WHITE);
            s.sign(Sign::Home, 500.0, y + 9.0, 1.0, Rgba::WHITE);
        }
        let mut many = vec![[7; 4]; (w * h) as usize];
        s.draw(&mut Surface::new(&mut many, w, h), &|_, _| ());
        let mut one = Canvas { w, h, px: vec![[7; 4]; (w * h) as usize] };
        let mut t = Target { px: &mut one.px, w, y: 0 };
        s.things.iter().for_each(|thing| t.put(thing));
        assert!(many == one.px);
        assert_eq!(many[99], [7; 4], "what is to the left belongs to somebody else");
    }

    #[test]
    fn long_names_keep_their_ending() {
        let (mut t, mut l) = (Text::new(), Labels::default());
        let long = "Очень длинное название отчёта за декабрь.docx";
        let line = l.fit(&mut t, long, 13.0, Weight::Regular, 150.0);
        assert!(line.width <= 150.0 && line.width > 125.0, "{}", line.width);
        assert_eq!(l.fit(&mut t, "Файл.txt", 13.0, Weight::Regular, 150.0).width, t.line("Файл.txt", 13.0, Weight::Regular).width);
        assert!(l.fit(&mut t, long, 13.0, Weight::Regular, 4.0).width < 20.0, "no room at all does no harm");
    }

    #[test]
    fn a_name_under_an_icon_breaks_after_a_hyphen() {
        let (mut t, mut l) = (Text::new(), Labels::default());
        // Scene 164: "desktop-switching.mp4" takes two lines, "finder-resize.mp4" one.
        let (first, second) = l.wrap(&mut t, "desktop-switching.mp4", 12.0, Weight::Regular, 104.0);
        assert!(first.width == t.line("desktop-", 12.0, Weight::Regular).width && second.is_some());
        assert!(l.wrap(&mut t, "finder-resize.mp4", 12.0, Weight::Regular, 104.0).1.is_none());
        let (a, b) = l.wrap(&mut t, &"а".repeat(90), 12.0, Weight::Regular, 104.0);
        assert!(a.width <= 104.0 && b.unwrap().width <= 104.0);
    }
}
