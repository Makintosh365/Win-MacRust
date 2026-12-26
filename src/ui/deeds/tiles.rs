//! The icons of the actions: a white sign on a tile of one colour, all of them drawn here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::Deed;
use crate::gfx::bitmap::{BODY, Bitmap, edge_light};
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::ui::glyph::Glyph;
use crate::ui::sign::{self, Do::*, Drawing, Mask, Sign};

/// What a tile stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// An action, and whether what it turns is on now.
    Deed(Deed, bool),
    /// A command line.
    Line,
    Clock,
    Place,
    /// Something that was copied: words, or files.
    Text,
    Files,
}

enum Mark {
    Drawn(Drawing),
    Glyph(Glyph),
    Sign(Sign),
}

// Drawn in a square of 24 points.
const ENVELOPE: Drawing = (24.0, 24.0, &[(Fill, "R 2.2 4.8 19.6 14.4 2.8"), (Cut, "M 3.6 7.6 L 4.7 6.3 L 12 12.3 L 19.3 6.3 L 20.4 7.6 L 12.9 13.8 Q 12 14.5 11.1 13.8 Z")]);
const BELL: Drawing = (24.0, 24.0, &[(Fill, "M 4.6 17.4 Q 3.6 17.4 4.4 16.2 Q 6.4 13.6 6.4 10 Q 6.4 4.6 12 4.6 Q 17.6 4.6 17.6 10 Q 17.6 13.6 19.6 16.2 Q 20.4 17.4 19.4 17.4 Z O 12 4.2 1.5 M 9.4 18.8 L 14.6 18.8 Q 14.2 21.2 12 21.2 Q 9.8 21.2 9.4 18.8 Z")]);
const STOPWATCH: Drawing = (24.0, 24.0, &[(Line(1.9), "O 12 13.4 7.6 M 12 13.6 L 12 9.4 M 9.8 2.8 L 14.2 2.8 M 12 2.8 L 12 5.6 M 18 6.8 L 19.4 5.4")]);
const NOTE: Drawing = (24.0, 24.0, &[(Line(1.9), "M 12 4.4 L 6.6 4.4 Q 4.2 4.4 4.2 6.8 L 4.2 17.4 Q 4.2 19.8 6.6 19.8 L 17.2 19.8 Q 19.6 19.8 19.6 17.4 L 19.6 12"), (Fill, "M 9.4 15 L 10.2 11.6 L 18 3.8 Q 19.2 2.8 20.4 3.9 Q 21.4 5 20.4 6.2 L 12.6 14 Z")]);
const FOLDER: Drawing = (24.0, 24.0, &[(Fill, "M 4.6 4.8 L 9 4.8 L 11 7 L 19.4 7 Q 21.8 7 21.8 9.4 L 21.8 17 Q 21.8 19.4 19.4 19.4 L 4.6 19.4 Q 2.2 19.4 2.2 17 L 2.2 7.2 Q 2.2 4.8 4.6 4.8 Z"), (Cut, "R 11.1 9.6 1.8 7.2 0.8 R 8.4 12.3 7.2 1.8 0.8")]);
const FRAME: Drawing = (24.0, 24.0, &[(Line(1.9), "M 4 8.6 L 4 6.6 Q 4 4.4 6.2 4.4 L 8.2 4.4 M 15.8 4.4 L 17.8 4.4 Q 20 4.4 20 6.6 L 20 8.6 M 20 15.4 L 20 17.4 Q 20 19.6 17.8 19.6 L 15.8 19.6 M 8.2 19.6 L 6.2 19.6 Q 4 19.6 4 17.4 L 4 15.4"), (Fill, "O 12 12 3.7")]);
const PADLOCK: Drawing = (24.0, 24.0, &[(Fill, "R 4.8 10.4 14.4 10.4 2.6"), (Line(2.0), "M 8 10.8 L 8 7.6 Q 8 3.6 12 3.6 Q 16 3.6 16 7.6 L 16 10.8"), (Cut, "O 12 14.6 1.6 R 11.2 14.8 1.6 3.4 0.7")]);
const SLEEP: Drawing = (24.0, 24.0, &[(Line(2.1), "M 4.6 9.6 L 12 9.6 L 4.6 18.8 L 12 18.8"), (Line(1.8), "M 14.6 5 L 19.6 5 L 14.6 11.2 L 19.6 11.2")]);
const AGAIN: Drawing = (24.0, 24.0, &[(Line(2.0), "M 18.9 8.6 C 17.5 6.1 14.9 4.6 12 4.6 C 7.8 4.6 4.5 7.9 4.5 12.1 C 4.5 16.2 7.8 19.6 12 19.6 C 15.8 19.6 18.9 16.9 19.4 13.3 M 19.4 4.2 L 19.4 8.9 L 14.7 8.9")]);
const POWER: Drawing = (24.0, 24.0, &[(Line(2.1), "M 12 3.4 L 12 11.6 M 7.4 6.3 C 5.5 7.7 4.4 9.8 4.4 12.2 C 4.4 16.4 7.8 19.8 12 19.8 C 16.2 19.8 19.6 16.4 19.6 12.2 C 19.6 9.8 18.5 7.7 16.6 6.3")]);
const PROMPT: Drawing = (24.0, 24.0, &[(Line(2.1), "M 4.6 6.6 L 10 12 L 4.6 17.4 M 12.6 17.6 L 19.6 17.6")]);
const CLOCK: Drawing = (24.0, 24.0, &[(Line(1.9), "O 12 12 8.2 M 12 7.2 L 12 12.2 L 15.4 14.2")]);
const WORDS: Drawing = (24.0, 24.0, &[(Line(2.0), "M 4.4 6.4 L 19.6 6.4 M 4.4 12 L 19.6 12 M 4.4 17.6 L 13.4 17.6")]);
/// A flash, for the button with all the actions.
pub(in crate::ui) const FLASH: Drawing = (20.0, 20.0, &[(Line(1.45), "M 11.6 1.6 L 3.8 11.4 L 9.2 11.4 L 8.4 18.4 L 16.2 8.6 L 10.8 8.6 Z")]);

impl Face {
    /// The two colours of the tile, and what is on it.
    fn looks(self) -> (u32, u32, Mark) {
        use Mark::*;
        match self {
            Face::Deed(d, on) => match d {
                Deed::Mail => (0x55b4ff, 0x1a7af0, Drawn(ENVELOPE)),
                Deed::Reminder => (0xffb340, 0xf08a00, Drawn(BELL)),
                Deed::Timer => (0x5b5b60, 0x2b2b2e, Drawn(STOPWATCH)),
                Deed::Note => (0xffd84d, 0xf2b200, Drawn(NOTE)),
                Deed::Folder => (0x74c9f7, 0x2b9be4, Drawn(FOLDER)),
                Deed::Page => (0xa2a2a8, 0x6b6b70, Glyph(self::Glyph::Gear)),
                Deed::Shot => (0x6fd6c4, 0x22a892, Drawn(FRAME)),
                Deed::Sound => (0xff6b88, 0xee2d55, Glyph(self::Glyph::Volume(if on { None } else { Some(3) }))),
                Deed::Dark => (0x4a4a4f, 0x161618, Glyph(if on { self::Glyph::Sun } else { self::Glyph::Contrast })),
                Deed::Quiet => (0x8583ff, 0x5552d6, Glyph(self::Glyph::Moon)),
                Deed::Lock => (0x9aa3b5, 0x5f6a80, Drawn(PADLOCK)),
                Deed::Sleep => (0x7a8cff, 0x4350c8, Drawn(SLEEP)),
                Deed::Restart => (0x6ee088, 0x2aae4a, Drawn(AGAIN)),
                Deed::ShutDown => (0xff7a70, 0xe0352b, Drawn(POWER)),
                Deed::Bin => (0xa2a2a8, 0x6b6b70, Sign(self::Sign::Trash)),
            },
            Face::Line => (0x4a4a4f, 0x161618, Drawn(PROMPT)),
            Face::Clock => (0xffb340, 0xf08a00, Drawn(CLOCK)),
            Face::Place => (0x74c9f7, 0x2b9be4, Glyph(self::Glyph::Folder)),
            Face::Text => (0xa2a2a8, 0x6b6b70, Drawn(WORDS)),
            Face::Files => (0x74c9f7, 0x2b9be4, Glyph(self::Glyph::Page)),
        }
    }

    /// Its picture, `side` pixels large with the room for its shadow; with `lit` its colour is the one of something that
    /// has just been done.
    pub fn picture(self, side: i32, lit: bool) -> Arc<Bitmap> {
        thread_local! {
            static MADE: RefCell<HashMap<(Face, i32, bool), Arc<Bitmap>>> = RefCell::default();
        }
        MADE.with_borrow_mut(|all| {
            if all.len() > 200 {
                all.clear();
            }
            all.entry((self, side, lit)).or_insert_with(|| Arc::new(self.draw(side, lit))).clone()
        })
    }

    fn draw(self, side: i32, lit: bool) -> Bitmap {
        let (top, bottom, mark) = self.looks();
        let (top, bottom) = if lit { (0x5ab0ff, 0x0a7cf0) } else { (top, bottom) };
        let full = side as f32;
        let w = full * BODY;
        let body = Rect::new((full - w) * 0.5, (full - w) * 0.5 - full / 128.0, w, w);
        let mut c = Canvas::new(side, side);
        c.shadow(body, w * 0.225, full * 0.035, full * 0.016, 0.30);
        c.gradient(body, w * 0.225, Rgba::hex(top), Rgba::hex(bottom));
        // The signs take up about two thirds of the tile.
        match mark {
            Mark::Drawn(d) => stamp(&mut c, &sign::trace(d, w * 0.68 / 24.0), body.cx(), body.cy()),
            Mark::Glyph(g) => g.draw(&mut c, body.cx(), body.cy(), w * 0.60 / g.size().0.max(g.size().1), Rgba::WHITE),
            Mark::Sign(s) => s.draw(&mut c, body.cx(), body.cy(), w * 0.58 / 18.0, Rgba::WHITE),
        }
        edge_light(&mut c, body, w * 0.225);
        Bitmap::from_canvas(c)
    }
}

fn stamp(c: &mut Canvas, m: &Mask, x: f32, y: f32) {
    c.mask((x - m.size.0 * 0.5).round() as i32 - 1, (y - m.size.1 * 0.5).round() as i32 - 1, m.w, &m.cover, Rgba::WHITE);
}

/// Draws one of the thin signs above in any colour.
pub(in crate::ui) fn draw_thin(c: &mut Canvas, d: Drawing, x: f32, y: f32, k: f32, color: Rgba) {
    let m = sign::trace(d, k);
    c.mask((x - m.size.0 * 0.5).round() as i32 - 1, (y - m.size.1 * 0.5).round() as i32 - 1, m.w, &m.cover, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_a_tile_with_a_sign_on_it() {
        let all = Deed::ALL.into_iter().flat_map(|d| [Face::Deed(d, true), Face::Deed(d, false)]).chain([Face::Line, Face::Clock, Face::Place, Face::Text, Face::Files]);
        for f in all {
            let b = f.picture(64, false);
            let l = b.full();
            assert_eq!((l.w, l.h), (64, 64));
            let white = l.px.iter().filter(|p| p.iter().all(|v| *v > 235)).count();
            assert!((60..1400).contains(&white), "{f:?}: {white}");
            assert!(l.px[0][3] < 20 && l.px[32 * 64 + 8][3] == 255, "{f:?}");
        }
        assert!(Arc::ptr_eq(&Face::Clock.picture(64, false), &Face::Clock.picture(64, false)), "each is drawn once");
    }
}
