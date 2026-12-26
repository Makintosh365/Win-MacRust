//! Text in Inter, the open font closest to the Mac's own, with the system's fonts for what Inter lacks.

use std::collections::HashMap;
use std::rc::Rc;

use swash::scale::{Render, ScaleContext, Source, image::Content};
use swash::shape::ShapeContext;
use swash::zeno::{Format, Vector};
use swash::{FontRef, GlyphId};

use super::canvas::{Canvas, Rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

struct Face {
    data: Vec<u8>,
    index: usize,
}

impl Face {
    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index)
    }
}

struct Glyph {
    left: i32,
    top: i32,
    w: usize,
    mask: Vec<u8>,
}

struct Placed {
    face: usize,
    id: GlyphId,
    x: f32,
}

/// One line of text, ready to draw.
pub struct Line {
    glyphs: Vec<Placed>,
    size: f32,
    pub width: f32,
}

/// The last part: whether all digits are equally wide.
type LineKey = (String, u32, Weight, bool);
type GlyphKey = (usize, GlyphId, u32, u8);

pub struct Text {
    faces: Vec<Face>,
    shaper: ShapeContext,
    scaler: ScaleContext,
    lines: HashMap<LineKey, Rc<Line>>,
    glyphs: HashMap<GlyphKey, Option<Rc<Glyph>>>,
}

/// Number of faces that belong to Inter; the ones after them are fallbacks.
const OWN: usize = 4;

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Text {
    pub fn new() -> Text {
        let own: [&[u8]; OWN] = [
            include_bytes!("../../assets/fonts/Inter-Regular.otf"),
            include_bytes!("../../assets/fonts/Inter-Medium.otf"),
            include_bytes!("../../assets/fonts/Inter-SemiBold.otf"),
            include_bytes!("../../assets/fonts/Inter-Bold.otf"),
        ];
        Text {
            faces: own.iter().map(|d| Face { data: d.to_vec(), index: 0 }).collect(),
            shaper: ShapeContext::new(),
            scaler: ScaleContext::new(),
            lines: HashMap::new(),
            glyphs: HashMap::new(),
        }
    }

    /// Adds a font for characters the ones before it do not have.
    pub fn add_fallback(&mut self, data: Vec<u8>) {
        if FontRef::from_index(&data, 0).is_some() {
            self.faces.push(Face { data, index: 0 });
            self.lines.clear();
        }
    }

    fn face_for(&self, ch: char, own: usize) -> usize {
        let has = |i: usize| self.faces[i].font().is_some_and(|f| f.charmap().map(ch) != 0);
        if ch.is_whitespace() || has(own) { own } else { (OWN..self.faces.len()).find(|&i| has(i)).unwrap_or(own) }
    }

    /// Lays out `text` at `size` pixels.
    pub fn line(&mut self, text: &str, size: f32, weight: Weight) -> Rc<Line> {
        self.set(text, size, weight, false)
    }

    /// As `line`, but all digits are equally wide: for numbers that change while one looks at them.
    pub fn figures(&mut self, text: &str, size: f32, weight: Weight) -> Rc<Line> {
        self.set(text, size, weight, true)
    }

    fn set(&mut self, text: &str, size: f32, weight: Weight, even: bool) -> Rc<Line> {
        let key = (text.to_string(), size.to_bits(), weight, even);
        if let Some(l) = self.lines.get(&key) {
            return l.clone();
        }
        if self.lines.len() > 600 {
            self.lines.clear();
        }
        let own = weight as usize;
        // Runs of characters that share a face.
        let mut runs: Vec<(usize, String)> = Vec::new();
        for ch in text.chars().filter(|c| !c.is_control()) {
            let f = self.face_for(ch, own);
            match runs.last_mut() {
                Some((g, s)) if *g == f => s.push(ch),
                _ => runs.push((f, ch.to_string())),
            }
        }
        let (mut glyphs, mut x) = (Vec::new(), 0.0);
        for (face, run) in runs {
            let Some(font) = FontRef::from_index(&self.faces[face].data, self.faces[face].index) else { continue };
            let mut shaper = self.shaper.builder(font).size(size).features(&[("tnum", even as u16)]).build();
            shaper.add_str(&run);
            shaper.shape_with(|cluster| {
                for g in cluster.glyphs {
                    glyphs.push(Placed { face, id: g.id, x: x + g.x });
                    x += g.advance;
                }
            });
        }
        let line = Rc::new(Line { glyphs, size, width: x });
        self.lines.insert(key, line.clone());
        line
    }

    /// As `line`, but cut with "…" when it is wider than `max`.
    pub fn line_within(&mut self, text: &str, size: f32, weight: Weight, max: f32) -> Rc<Line> {
        let whole = self.line(text, size, weight);
        if whole.width <= max {
            return whole;
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut fits, mut over) = (0, chars.len());
        while over - fits > 1 {
            let mid = (fits + over) / 2;
            let cut: String = chars[..mid].iter().collect::<String>().trim_end().to_string() + "…";
            if self.line(&cut, size, weight).width <= max { fits = mid } else { over = mid }
        }
        let cut: String = chars[..fits].iter().collect::<String>().trim_end().to_string() + "…";
        self.line(&cut, size, weight)
    }

    fn glyph(&mut self, key: GlyphKey) -> Option<Rc<Glyph>> {
        if let Some(g) = self.glyphs.get(&key) {
            return g.clone();
        }
        if self.glyphs.len() > 4000 {
            self.glyphs.clear();
        }
        let (face, id, size, quarter) = key;
        let font = FontRef::from_index(&self.faces[face].data, self.faces[face].index)?;
        let mut scaler = self.scaler.builder(font).size(f32::from_bits(size)).hint(false).build();
        let image = Render::new(&[Source::Outline]).format(Format::Alpha).offset(Vector::new(quarter as f32 * 0.25, 0.0)).render(&mut scaler, id);
        let glyph = image.filter(|i| i.content == Content::Mask && i.placement.width > 0).map(|i| {
            Rc::new(Glyph { left: i.placement.left, top: i.placement.top, w: i.placement.width as usize, mask: i.data })
        });
        self.glyphs.insert(key, glyph.clone());
        glyph
    }

    /// Draws a line with its left end at `x` and its baseline at `y`.
    pub fn draw(&mut self, c: &mut Canvas, line: &Line, x: f32, y: f32, color: Rgba) {
        let base = y.round() as i32;
        for g in &line.glyphs {
            // Letters may start at quarters of a pixel, which keeps their spacing even.
            let at = ((x + g.x) * 4.0).round() as i32;
            if let Some(m) = self.glyph((g.face, g.id, line.size.to_bits(), at.rem_euclid(4) as u8)) {
                c.mask(at.div_euclid(4) + m.left, base - m.top, m.w, &m.mask, color);
            }
        }
    }

    /// Draws a line whose capital letters are centred on `cy`.
    pub fn draw_centered(&mut self, c: &mut Canvas, line: &Line, x: f32, cy: f32, color: Rgba) {
        self.draw(c, line, x, cy + line.size * 0.364, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_and_english_are_both_there() {
        let t = Text::new();
        for ch in "Съешь ещё этих мягких булок ЁЪЫЭ, Quick brown fox 0123456789 %…–«»⌘✓".chars() {
            let f = t.faces[0].font().unwrap();
            assert!(ch == ' ' || f.charmap().map(ch) != 0, "no {ch}");
        }
    }

    #[test]
    fn figures_do_not_make_a_clock_wider_and_narrower() {
        let mut t = Text::new();
        let mut wide = |s: &str| t.figures(s, 13.0, Weight::Medium).width;
        assert_eq!(wide("11:11:11"), wide("20:48:36"));
        assert!(t.line("11:11:11", 13.0, Weight::Medium).width < t.line("20:48:36", 13.0, Weight::Medium).width - 5.0);
    }

    #[test]
    fn long_text_is_cut_to_the_room_there_is() {
        let mut t = Text::new();
        let l = t.line_within("Очень длинное название документа — программа", 13.0, Weight::Regular, 120.0);
        assert!(l.width <= 120.0 && l.width > 90.0, "{}", l.width);
        assert_eq!(t.line_within("Файл", 13.0, Weight::Regular, 120.0).width, t.line("Файл", 13.0, Weight::Regular).width);
    }
}
