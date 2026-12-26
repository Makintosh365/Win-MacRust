//! The switch of macOS 26: under the finger its knob turns to glass and gets larger, then it travels to the other end.
//!
//! Times are counted from the moment in which the knob begins to move, a little before frames 6517, 22358 and 22390; the
//! tests hold where it was on them.

use crate::gfx::canvas::{Canvas, Rect, Rgba};

/// The track, the knob in it, and the room around that: 32.3 by 14.8, 18.9 by 12.4 and 1.35 pixels of the video.
pub const SIZE: (f32, f32) = (35.0, 16.0);
const KNOB: (f32, f32) = (20.5, 13.2);
const INSET: f32 = 1.4;
/// How much larger the knob is while it is held, and how much of its white is left then.
const GROW: (f32, f32) = (4.3, 2.4);
const HELD: f32 = 0.52;
/// How long the way takes, quickly at first, and how long the colour of the track needs for its change. On the way back
/// that begins later.
const WAY: f32 = 0.235;
const TINT: f32 = 0.20;
const LATE: f32 = 0.048;
/// How long it takes to turn to glass, and how quickly that goes again.
const GRIP: f32 = 0.10;
const LOOSEN: f32 = 0.075;

#[derive(Clone, Copy, Debug)]
pub struct Knob {
    on: bool,
    /// Where it set out from, and the seconds since then.
    from: f32,
    time: f32,
    /// How blue the track is.
    tint: f32,
    /// How much of the knob is glass.
    grip: f32,
    pub held: bool,
}

impl Knob {
    pub fn new(on: bool) -> Knob {
        let at = if on { 1.0 } else { 0.0 };
        Knob { on, from: at, time: WAY, tint: at, grip: 0.0, held: false }
    }

    /// Sends it to one of its ends, from wherever it is.
    pub fn set(&mut self, on: bool) {
        if self.on != on {
            (self.from, self.time, self.on) = (self.at(), 0.0, on);
        }
    }

    /// Returns whether it looks other than before.
    pub fn step(&mut self, dt: f32) -> bool {
        let goal = if self.on { 1.0 } else { 0.0 };
        let before = self.look();
        self.time = (self.time + dt).min(1.0);
        if self.on {
            self.tint = (self.tint + dt / TINT).min(goal);
        } else if self.time > LATE {
            self.tint = (self.tint - dt.min(self.time - LATE) / TINT).max(goal);
        }
        self.grip = if self.held { (self.grip + dt / GRIP).min(1.0) } else { self.grip * (-dt / LOOSEN).exp() };
        if self.grip < 0.01 {
            self.grip = 0.0;
        }
        before != self.look()
    }

    /// All that can be seen of it.
    pub fn look(&self) -> [f32; 3] {
        [self.at(), self.tint, self.grip]
    }

    /// 0 is off, 1 on.
    fn at(&self) -> f32 {
        let left = 1.0 - (self.time / WAY).min(1.0);
        let goal = if self.on { 1.0 } else { 0.0 };
        goal + (self.from - goal) * left * left
    }

    /// The knob inside of a track.
    fn place(&self, track: Rect) -> Rect {
        let (w, h) = (KNOB.0 + GROW.0 * self.grip, KNOB.1 + GROW.1 * self.grip);
        let middle = track.x + INSET + KNOB.0 * 0.5 + (track.w - 2.0 * INSET - KNOB.0) * self.at();
        // It never sticks out at the ends.
        let x = (middle - w * 0.5).clamp(track.x + 0.2, track.right() - 0.2 - w);
        Rect::new(x, track.cy() - h * 0.5, w, h)
    }

    /// Draws it into `track`, in points; `there` is how much of its colour is left when it cannot be used.
    pub fn paint(&self, c: &mut Canvas, track: Rect, colours: (Rgba, Rgba), there: f32, k: f32) {
        let px = track.scale(k);
        let (off, on) = colours;
        c.fill(px, px.h * 0.5, off);
        if self.tint > 0.0 {
            c.fill(px, px.h * 0.5, on.alpha(self.tint * there));
        }
        let r = self.place(track).scale(k);
        if self.grip < 0.5 {
            c.shadow(r, r.h * 0.5, 2.0 * k, 0.5 * k, 0.16 * (1.0 - 2.0 * self.grip) * there);
        }
        c.fill(r, r.h * 0.5, Rgba::WHITE.alpha(1.0 - (1.0 - HELD) * self.grip));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a knob from one end to the other and hands over what it is like at some moments.
    fn check(on: bool, seen: &[(f32, f32, f32)]) {
        let mut k = Knob::new(!on);
        k.held = true;
        k.step(GRIP);
        k.held = false;
        k.set(on);
        let mut now = 0.0;
        for &(at, gone, colour) in seen {
            (0..((at - now) * 1000.0f32).round() as usize).for_each(|_| {
                k.step(0.001);
            });
            now = at;
            let of = |v: f32| if on { v } else { 1.0 - v };
            assert!((of(k.at()) - gone).abs() < 0.076, "at {at}: {}, seen {gone}", of(k.at()));
            assert!((of(k.tint) - colour).abs() < 0.13, "at {at}: {} of the colour, seen {colour}", of(k.tint));
        }
    }

    #[test]
    fn it_travels_as_on_the_recording() {
        // Seconds, the part of the way that the middle of the knob has gone, and that of the colour of the track.
        check(true, &[(0.053, 0.37, 0.145), (0.12, 0.707, 0.61), (0.187, 0.925, 0.87), (0.253, 1.0, 0.995)]);
        check(true, &[(0.048, 0.37, 0.195), (0.082, 0.556, 0.40), (0.115, 0.76, 0.58), (0.182, 0.953, 0.865), (0.248, 1.0, 0.99)]);
        check(false, &[(0.058, 0.456, 0.085), (0.092, 0.64, 0.19), (0.158, 0.958, 0.58), (0.225, 1.0, 0.895), (0.258, 1.0, 1.0)]);
    }

    #[test]
    fn under_the_finger_it_is_glass_and_larger() {
        let track = Rect::new(0.0, 0.0, SIZE.0, SIZE.1);
        let mut k = Knob::new(true);
        let rest = k.place(track);
        // Edges in points, from frame 22352.
        assert!((rest.x - 13.1).abs() < 0.4 && (rest.right() - 33.4).abs() < 0.4, "{rest:?}");
        k.held = true;
        k.step(GRIP);
        let held = k.place(track);
        assert!((held.w / rest.w - 1.2).abs() < 0.06 && held.right() <= track.right() && held.h <= track.h);
        // On blue its red is 139 of 255.
        let mut c = Canvas::new(70, 32);
        k.paint(&mut c, track, (Rgba::hex(0xd8d9d4), Rgba::hex(0x0b72e8)), 1.0, 2.0);
        let red = c.px[16 * 70 + 48][2];
        assert!((130..150).contains(&red), "{red}");
        k.held = false;
        k.step(0.12);
        assert!(k.grip < 0.22);
        (0..60).for_each(|_| {
            k.step(0.02);
        });
        assert!(!k.step(0.02) && k.place(track) == rest);
    }

    #[test]
    fn a_change_of_mind_is_no_jump() {
        let mut k = Knob::new(false);
        k.set(true);
        k.step(0.1);
        let here = k.at();
        k.set(false);
        assert_eq!(k.at(), here);
        k.step(1.0);
        assert_eq!((k.at(), k.tint), (0.0, 0.0));
    }
}
