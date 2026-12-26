//! The sign that comes for a moment when a key changes the volume or the brightness: a tile in the place of Control
//! Center, with a slider that has no knob (scenes 227 and 228, two pixels to a point).
//!
//! The recording has neither its coming nor its going, and its upper edge is cut off: those are the ones of Control Center.

use super::super::glyph::Glyph;
use super::super::motion::Spring;
use super::super::sign::Sign;
use super::super::slider::Grip;
use super::brush::Brush;
use super::face::waves;
use super::layout::{COLUMNS, UNIT, span};
use super::tiles::{Kind, Mark};
use super::{BAR, HIDE, HIDE_FROM, PANEL_RADIUS, Panes, RIGHT, SHADOW, SHOW, TOP};
use crate::gfx::canvas::{Canvas, Rect};
use crate::gfx::text::{Text, Weight};

/// The slider from the left end of the tile, its height, and the middle of the signs in front of it and behind it.
const FROM: f32 = 36.5;
const TO: f32 = 254.0;
const HEIGHT: f32 = 41.5;
const SIGNS: (f32, f32) = (23.0, 268.0);
/// The level takes so long to get to a new value.
const FOLLOW: f32 = 0.12;
/// How long it stays after the last key.
const STAY: f32 = 1.4;

pub struct Level {
    kind: Kind,
    title: String,
    level: f32,
    now: Spring,
    shown: Spring,
    /// Seconds until it goes; below zero it is going.
    stay: f32,
    /// How much of it was there when it began to go.
    was: f32,
    right: f32,
    dirty: bool,
}

impl Level {
    /// `width` is that of the display, without a Dock at its right edge.
    pub fn new(kind: Kind, title: String, level: f32, width: f32) -> Level {
        Level { kind, title, level, now: Spring::at(level), shown: Spring::at(0.0), stay: STAY, was: 1.0, right: width - RIGHT, dirty: true }
    }

    /// Another key was pressed. The sign that is there takes over what is new.
    pub fn set(&mut self, kind: Kind, title: String, level: f32) {
        let there = self.opacity();
        let now = if self.kind == kind { self.now } else { Spring::at(level) };
        *self = Level { now, shown: Spring::at(there), ..Level::new(kind, title, level, self.right + RIGHT) };
    }

    fn rect(&self) -> Rect {
        Rect::new(self.right - span(COLUMNS), BAR + TOP, span(COLUMNS), UNIT)
    }

    /// The part of the screen it needs, with its shadow. The bar above it stays free, and so does the next display.
    pub fn window(&self) -> Rect {
        let r = self.rect().grow(SHADOW.1 * 1.5 + SHADOW.2);
        let (x, right) = (r.x.floor(), r.right().ceil().min(self.right + RIGHT));
        Rect::new(x, BAR, right - x, (r.bottom() - BAR).ceil())
    }

    fn opacity(&self) -> f32 {
        if self.stay > 0.0 { self.shown.value } else { self.was * HIDE_FROM * (1.0 + self.stay / HIDE).max(0.0) }
    }

    pub fn gone(&self) -> bool {
        self.stay <= -HIDE
    }

    /// Moves it on. Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.stay > 0.0 && self.stay <= dt {
            self.was = self.shown.value;
        }
        self.stay -= dt;
        let to = self.level;
        std::mem::take(&mut self.dirty) | self.shown.step(1.0, SHOW, dt) | (self.now.value != to && self.now.step(to, FOLLOW, dt)) | (self.stay <= 0.0)
    }

    pub fn paint(&self, c: &mut Canvas, text: &mut Text, panes: &Panes, k: f32) {
        c.clear();
        let (win, r) = (self.window(), self.rect());
        let mut b = Brush::new(c, text, panes, (win.x, win.y), k);
        b.plate(panes, r, PANEL_RADIUS);
        let ink = b.ink;
        let (small, large, y) = (r.x + SIGNS.0, r.x + SIGNS.1, r.y + HEIGHT);
        b.left(&self.title, 12.5, Weight::SemiBold, r.x + 17.0, r.y + 18.5, r.w - 34.0, ink);
        if self.kind == Kind::Sound {
            b.glyph(if waves(self.level).is_none() { Glyph::Volume(None) } else { Glyph::Speaker }, small, y, 0.86, ink);
            b.glyph(Glyph::Volume(Some(3)), large, y, 0.86, ink);
        } else {
            b.mark(Mark::Thin(Sign::Dim), small, y, 1.12, ink);
            b.glyph(Glyph::Sun, large, y, 1.0, ink);
        }
        b.slider((r.x + FROM, r.x + TO, y), self.now.value, Grip::STILL, 0.0);
        c.fade(self.opacity());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::glass::Backdrop;

    fn run(l: &mut Level, seconds: f32) {
        (0..(seconds * 1000.0).round() as usize).for_each(|_| {
            l.step(0.001);
        });
    }

    #[test]
    fn it_has_the_measures_of_the_recording() {
        // Of frame 148, from the left end of the panel in points: its width, both ends of the slider and the two suns.
        let r = Level::new(Kind::Display, String::new(), 0.5, 1440.0).rect();
        assert!((r.w - 292.0).abs() < 1.6 && (r.h - HEIGHT - 22.0).abs() < 1.0);
        for (own, seen) in [(FROM, 36.5), (TO, 254.0), (SIGNS.0, 23.0), (SIGNS.1, 267.5)] {
            assert!((own - seen).abs() < 0.6);
        }
    }

    #[test]
    fn it_stays_as_long_as_keys_are_pressed_and_then_goes() {
        let mut l = Level::new(Kind::Sound, "Звук".into(), 0.5, 1440.0);
        run(&mut l, 1.0);
        assert!(l.opacity() == 1.0 && !l.step(0.001), "at rest there is nothing to draw");
        l.set(Kind::Sound, "Звук".into(), 0.5625);
        assert!(l.step(0.001) && l.opacity() == 1.0 && l.now.value < 0.52, "the level goes there from where it was");
        run(&mut l, 1.0);
        assert!((l.now.value - 0.5625).abs() < 0.001 && !l.gone());
        run(&mut l, 0.45);
        let there = l.opacity();
        assert!(there < 0.85 && there > 0.0, "{there}");
        // A key while it goes brings it back from where it is.
        l.set(Kind::Sound, "Звук".into(), 0.0);
        assert!((l.opacity() - there).abs() < 0.01);
        run(&mut l, STAY + HIDE + 0.01);
        assert!(l.gone() && l.opacity() == 0.0);
    }

    #[test]
    fn it_does_not_reach_into_the_bar_and_can_be_drawn() {
        let mut l = Level::new(Kind::Display, "Экран".into(), 0.3, 1280.0);
        run(&mut l, 1.0);
        let w = l.window();
        assert!(w.y >= BAR && w.right() <= 1280.0 && w.contains(l.rect().x, l.rect().bottom()));
        let mut c = Canvas::new((w.w * 1.5).ceil() as i32, (w.h * 1.5).ceil() as i32);
        l.paint(&mut c, &mut Text::new(), &Panes::new(&Backdrop::flat([200, 90, 30]), (0.0, 0.0)), 1.5);
        let (r, at) = (l.rect(), |x: f32, y: f32| c.px[(((y - w.y) * 1.5) as i32 * c.w + ((x - w.x) * 1.5) as i32) as usize][3]);
        assert!(at(r.cx(), r.y + 4.0) == 255 && at(r.x - 8.0, r.cy()) < 90);
    }
}
