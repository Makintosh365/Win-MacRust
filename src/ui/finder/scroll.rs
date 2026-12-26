//! Scrolling with a wheel, and the thin bar that tells where one is and then fades away.

use crate::ui::motion::{Ramp, Spring};

/// How long the bar takes to come and to go, from scenes 150 and 154, and how long it stays without any movement.
const COME: f32 = 0.45;
const GO: f32 = 0.225;
const STAY: f32 = 0.65;
/// How long one notch of the wheel takes to have its way.
const GLIDE: f32 = 0.22;
/// Points for one notch.
const NOTCH: f32 = 66.0;

#[derive(Clone, Copy, Debug)]
pub struct Scroll {
    at: Spring,
    goal: f32,
    light: Ramp,
    /// Seconds without movement.
    calm: f32,
    /// The bar is being dragged.
    pub held: bool,
}

impl Default for Scroll {
    fn default() -> Self {
        Scroll { at: Spring::at(0.0), goal: 0.0, light: Ramp::at(0.0), calm: 9.0, held: false }
    }
}

impl Scroll {
    pub fn at(&self) -> f32 {
        self.at.value
    }

    /// Where it will come to rest.
    pub fn goal(&self) -> f32 {
        self.goal
    }

    pub fn aim(&mut self, to: f32, most: f32) {
        let to = to.clamp(0.0, most.max(0.0));
        if (to - self.goal).abs() > 0.01 {
            self.goal = to;
            self.show();
        }
    }

    pub fn wheel(&mut self, notches: f32, most: f32) {
        self.aim(self.goal + notches * NOTCH, most);
    }

    /// At once, for the bar that follows the pointer.
    pub fn jump(&mut self, to: f32, most: f32) {
        self.aim(to, most);
        self.at = Spring::at(self.goal);
    }

    pub fn show(&mut self) {
        self.calm = 0.0;
    }

    /// Moves on. Returns whether anything looks different now.
    pub fn step(&mut self, dt: f32, most: f32) -> bool {
        self.goal = self.goal.clamp(0.0, most.max(0.0));
        let moved = self.at.value != self.goal;
        if moved {
            self.at.step(self.goal, GLIDE, dt);
            self.calm = 0.0;
        } else {
            self.calm += dt;
        }
        let on = most > 0.0 && (self.held || self.calm < STAY);
        moved | self.light.step(on, if on { COME } else { GO }, dt)
    }

    /// Nothing moves, but the bar will have to go soon.
    pub fn waits(&self) -> bool {
        self.light.even() > 0.0
    }

    pub fn light(&self) -> f32 {
        self.light.value()
    }

    /// Where the bar begins and how long it is, for a window of `seen` points and a track of `track`.
    pub fn bar(&self, seen: f32, most: f32, track: f32) -> (f32, f32) {
        let len = (track * seen / (seen + most).max(1.0)).max(28.0).min(track);
        ((track - len) * if most > 0.0 { self.at() / most } else { 0.0 }, len)
    }

    /// The offset at which the bar begins at `start`.
    pub fn from_bar(seen: f32, most: f32, track: f32, start: f32) -> f32 {
        let len = (track * seen / (seen + most).max(1.0)).max(28.0).min(track);
        start / (track - len).max(1.0) * most
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_comes_and_goes_as_on_the_recording() {
        // Scenes 150 and 154: seconds, and the brightness of the bar between 32 for none and 145 for all of it.
        let light = |v: f32| (v - 32.0) / 113.0;
        let mut s = Scroll::default();
        s.show();
        let mut now = 0.0;
        for (at, seen) in [(0.05, 36.0), (0.125, 50.0), (0.191, 71.0), (0.283, 105.0), (0.366, 132.0), (0.45, 144.0)] {
            s.step(at - now, 100.0);
            now = at;
            assert!((s.light() - light(seen)).abs() < 0.06, "{at}: {} and not {}", s.light(), light(seen));
        }
        let mut s = Scroll { light: Ramp::at(1.0), ..Scroll::default() };
        now = 0.0;
        for (at, seen) in [(0.033, 134.0), (0.067, 118.0), (0.1, 95.0), (0.142, 62.0), (0.192, 39.0), (0.225, 32.0)] {
            s.step(at - now, 100.0);
            now = at;
            assert!((s.light() - light(seen)).abs() < 0.06, "{at}: {} and not {}", s.light(), light(seen));
        }
        s.step(0.001, 100.0);
        assert!(!s.waits());
    }

    #[test]
    fn it_never_scrolls_beyond_the_end() {
        let mut s = Scroll::default();
        s.wheel(100.0, 300.0);
        (0..200).for_each(|_| {
            s.step(1.0 / 144.0, 300.0);
        });
        assert_eq!(s.at(), 300.0);
        // The window has grown: there is less to scroll.
        (0..200).for_each(|_| {
            s.step(1.0 / 144.0, 120.0);
        });
        assert_eq!(s.at(), 120.0);
        let (start, len) = s.bar(200.0, 120.0, 190.0);
        assert!((start + len - 190.0).abs() < 0.01);
        assert!((Scroll::from_bar(200.0, 120.0, 190.0, start) - 120.0).abs() < 0.1);
    }
}
