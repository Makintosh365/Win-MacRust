//! Springs, the way the Mac moves things: they start from whatever speed they have, so a change of mind is smooth.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    speed: f32,
}

impl Spring {
    pub fn at(value: f32) -> Spring {
        Spring { value, speed: 0.0 }
    }

    /// Moves towards `target` for `dt` seconds without overshooting. `response` is roughly how long the way takes.
    /// Returns whether it is still moving.
    pub fn step(&mut self, target: f32, response: f32, dt: f32) -> bool {
        // The exact solution of a critically damped spring: the frame rate does not change the movement.
        let w = 2.0 * std::f32::consts::PI / response;
        let x = self.value - target;
        let c = self.speed + w * x;
        let e = (-w * dt).exp();
        self.value = target + (x + c * dt) * e;
        self.speed = (self.speed - w * c * dt) * e;
        if (self.value - target).abs() < 0.0008 && self.speed.abs() < 0.02 {
            *self = Spring::at(target);
            return false;
        }
        true
    }

    /// As `step`, but it may swing past its target: `damping` below 1 is how much of that is held back, `speed` its
    /// frequency in radians a second.
    pub fn swing(&mut self, target: f32, speed: f32, damping: f32, dt: f32) -> bool {
        // Again the exact solution, for a spring that is not quite damped.
        let (x, fall) = (self.value - target, speed * damping);
        let turn = speed * (1.0 - damping * damping).max(1e-6).sqrt();
        let b = (self.speed + fall * x) / turn;
        let (e, (sin, cos)) = ((-fall * dt).exp(), (turn * dt).sin_cos());
        self.value = target + e * (x * cos + b * sin);
        self.speed = e * ((b * turn - fall * x) * cos - (x * turn + fall * b) * sin);
        if (self.value - target).abs() < 0.0008 && self.speed.abs() < 0.02 {
            *self = Spring::at(target);
            return false;
        }
        true
    }
}

/// A bar at the edge of the screen that slides out of sight and back, as the Dock and the menu bar do.
#[derive(Clone, Copy, Debug)]
pub struct Drawer {
    /// 0 in its place, 1 out of sight. Time and not distance, so that a change of mind on the way is no jump.
    phase: f32,
    show: f32,
    hide: f32,
    bend: f32,
}

impl Drawer {
    /// In its place; `show` and `hide` are how long the ways take, in seconds.
    pub fn new(show: f32, hide: f32) -> Drawer {
        Drawer { phase: 0.0, show, hide, bend: 1.6 }
    }

    /// One that moves evenly all the way, as the menu bar of a Mac does in full screen.
    pub fn even(show: f32, hide: f32) -> Drawer {
        Drawer { bend: 1.0, ..Drawer::new(show, hide) }
    }

    /// The same one from where it is now, but evenly and within these times.
    pub fn evenly(self, show: f32, hide: f32) -> Drawer {
        Drawer { phase: self.offset(), show, hide, bend: 1.0 }
    }

    /// Returns whether it moved.
    pub fn step(&mut self, away: bool, dt: f32) -> bool {
        let before = self.phase;
        self.phase = if away { (before + dt / self.hide).min(1.0) } else { (before - dt / self.show).max(0.0) };
        self.phase != before
    }

    /// The part of its way out that it has gone. It leaves slowly and arrives slowly; the power fits what was measured
    /// on a Mac to within a few hundredths, both ways.
    pub fn offset(&self) -> f32 {
        self.phase.powf(self.bend)
    }

    pub fn gone(&self) -> bool {
        self.phase >= 1.0
    }
}

/// Something that comes and goes within a set time, slowly at both ends. A change of mind on the way is no jump.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    phase: f32,
}

impl Ramp {
    pub fn at(phase: f32) -> Ramp {
        Ramp { phase }
    }

    /// Moves on; `time` is how long the whole way takes in this direction. Returns whether it moved.
    pub fn step(&mut self, on: bool, time: f32, dt: f32) -> bool {
        let before = self.phase;
        let part = dt / time;
        self.phase = if on { (before + part).min(1.0) } else { (before - part).max(0.0) };
        self.phase != before
    }

    pub fn value(&self) -> f32 {
        self.phase * self.phase * (3.0 - 2.0 * self.phase)
    }

    /// The part of the time that has passed.
    pub fn even(&self) -> f32 {
        self.phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_turns_round_without_a_jump_and_stops() {
        let mut r = Ramp::at(0.0);
        assert!(r.step(true, 0.4, 0.2));
        assert!((r.value() - 0.5).abs() < 1e-5);
        assert!(r.step(false, 0.3, 0.001) && (r.value() - 0.5).abs() < 0.01);
        assert!(r.step(false, 0.3, 1.0) && r.value() == 0.0 && !r.step(false, 0.3, 1.0));
    }

    #[test]
    fn a_drawer_moves_like_the_dock_of_a_mac() {
        // Seconds since the start and the part of the way, from a recording of macOS 26.5 (dock-show, dock-hide).
        let shown = [(0.033, 0.28), (0.067, 0.585), (0.100, 0.78), (0.133, 0.963)];
        let hidden = [(0.050, 0.134), (0.100, 0.378), (0.133, 0.60), (0.167, 0.84)];
        for (t, part) in shown {
            let mut d = Drawer { phase: 1.0, ..Drawer::new(0.16, 0.185) };
            d.step(false, t);
            assert!((1.0 - d.offset() - part).abs() < 0.05, "shown at {t}: {}", 1.0 - d.offset());
        }
        for (t, part) in hidden {
            let mut d = Drawer::new(0.16, 0.185);
            d.step(true, t);
            assert!((d.offset() - part).abs() < 0.05, "hidden at {t}: {}", d.offset());
        }
    }

    #[test]
    fn the_bar_moves_evenly() {
        // The lower edge of the bar over a browser in full screen, as a part of its height: scenes 129 and 131.
        let shown = [(0.0167, 0.111), (0.050, 0.356), (0.083, 0.556), (0.150, 1.0)];
        let hidden = [(0.033, 0.229), (0.067, 0.396), (0.100, 0.667), (0.133, 0.833), (0.150, 1.0)];
        for (t, part) in shown {
            let mut d = Drawer { phase: 1.0, ..Drawer::even(0.15, 0.15) };
            d.step(false, t);
            assert!((1.0 - d.offset() - part).abs() < 0.03, "shown at {t}: {}", 1.0 - d.offset());
        }
        for (t, part) in hidden {
            let mut d = Drawer::even(0.15, 0.15);
            d.step(true, t);
            assert!((d.offset() - part).abs() < 0.06, "hidden at {t}: {}", d.offset());
        }
    }

    #[test]
    fn a_drawer_turns_round_without_a_jump() {
        let mut d = Drawer::new(0.16, 0.185);
        d.step(true, 0.1);
        let there = d.offset();
        assert!(d.step(false, 0.001) && (d.offset() - there).abs() < 0.02);
        assert!(d.step(true, 1.0) && d.gone());
        assert!(!d.step(true, 0.1), "it stays where it is");
        assert!(d.step(false, 1.0) && d.offset() == 0.0);
    }

    #[test]
    fn the_way_does_not_depend_on_the_frame_rate() {
        let run = |fps: i32| {
            let mut s = Spring::at(0.0);
            (0..fps / 10).for_each(|_| {
                s.step(1.0, 0.3, 1.0 / fps as f32);
            });
            s.value
        };
        assert!((run(60) - run(240)).abs() < 1e-3, "{} {}", run(60), run(240));
    }

    #[test]
    fn a_swing_goes_past_its_target_by_what_its_damping_leaves() {
        let mut s = Spring::at(0.0);
        let most = (0..2000).map(|_| (s.swing(1.0, 20.0, 0.7, 0.001), s.value).1).fold(0.0, f32::max);
        let want = 1.0 + (-std::f32::consts::PI * 0.7 / (1.0f32 - 0.49).sqrt()).exp();
        assert!((most - want).abs() < 0.001, "{most} {want}");
        assert_eq!(s.value, 1.0);
        // One long step or many short ones lead to the same place.
        let (mut a, mut b) = (Spring::at(0.0), Spring::at(0.0));
        a.swing(1.0, 20.0, 0.7, 0.08);
        (0..8).for_each(|_| {
            b.swing(1.0, 20.0, 0.7, 0.01);
        });
        assert!((a.value - b.value).abs() < 1e-4);
    }

    #[test]
    fn it_arrives_and_stops() {
        let mut s = Spring::at(0.0);
        let frames = (0..600).take_while(|_| s.step(1.0, 0.25, 1.0 / 60.0)).count();
        assert_eq!(s.value, 1.0);
        assert!(frames < 40, "{frames}");
    }
}
