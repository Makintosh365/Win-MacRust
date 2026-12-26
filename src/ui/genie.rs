//! How a window flies into the Dock and back: its outline and what is where in it, at any moment.
//!
//! All of it was measured on recordings of macOS 26 (scenes 82, 83 and 85 for Genie, 86 to 88 for Scale). Genie first
//! bends the sides into a funnel while the title stays where it is, then the window slides down through that funnel.
//! The way back is the same film backwards. Lengths have no unit here: the caller decides whether they are points or
//! pixels.
//!
//! The Dock may stand at a side of the display: then the whole film is turned (`side::Turn`), and heights are how near
//! something is to that edge.

use std::f32::consts::PI;

use super::side::{Side, Turn};
use crate::gfx::canvas::Rect;

/// Genie: how long the sides take to bend, when the window begins to slide, and how long it slides, in seconds.
const BEND: f32 = 0.235;
const SLIDE_AFTER: f32 = 0.145;
const SLIDE: f32 = 0.372;
const GENIE: f32 = SLIDE_AFTER + SLIDE;
/// How long Scale takes, either way.
const SCALE: f32 = 0.25;
/// After a change of mind Genie comes to a stop and speeds up again within this time.
const TURN: f32 = 0.08;
/// How wide the end of the funnel is and how deep the window sinks into the icon, as parts of the icon's cell.
const NECK: f32 = 0.88;
const DEPTH: f32 = 0.72;
/// The funnel is never shorter than this part of the window: one that lies behind the Dock would fold over itself.
const SHORTEST: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Genie,
    Scale,
}

/// Where a window flies to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// The cell of the icon.
    pub icon: Rect,
    /// The upper edge of the Dock: from here down the funnel is no wider than the icon. At a side it is the one that looks
    /// away from the edge of the display.
    pub edge: f32,
    pub side: Side,
}

/// The window at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub top: f32,
    pub bottom: f32,
    rest: Rect,
    /// The sides at the end of the funnel, where it begins and ends, and how much the window has taken its form.
    neck: (f32, f32),
    funnel: (f32, f32),
    bent: f32,
    /// To which edge all of it leads. The heights and the sides above are those of the turned window.
    pub side: Side,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Half a wave: slow, quick, slow.
fn wave(t: f32) -> f32 {
    0.5 - 0.5 * (PI * t.clamp(0.0, 1.0)).cos()
}

/// The curve that macOS uses where nothing else is asked for: a quick start and a long end.
fn ease(t: f32) -> f32 {
    if t >= 1.0 {
        return 1.0;
    }
    // A Bézier curve through (0.25, 0.1) and (0.25, 1): the height at the point where it is `t` wide.
    let at = |a: f32, b: f32, u: f32| 3.0 * a * u * (1.0 - u) * (1.0 - u) + 3.0 * b * u * u * (1.0 - u) + u * u * u;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let u = 0.5 * (low + high);
        if at(0.25, 0.25, u) < t { low = u } else { high = u }
    }
    at(0.1, 1.0, 0.5 * (low + high))
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Shape {
    /// A window in its place.
    pub fn at_rest(rest: Rect) -> Shape {
        Shape { top: rest.y, bottom: rest.bottom(), rest, neck: (rest.x, rest.right()), funnel: (rest.y, rest.bottom()), bent: 0.0, side: Side::Bottom }
    }

    /// `seconds` after it began to be sucked in.
    fn genie(rest: Rect, to: &Target, seconds: f32) -> Shape {
        let turn = Turn::plain(to.side);
        let edge = turn.lay((to.edge, to.edge)).1;
        let (rest, to) = (turn.lay_rect(rest), &Target { icon: turn.lay_rect(to.icon), edge, side: to.side });
        let end = to.icon.y + to.icon.h * DEPTH;
        let gone = wave((seconds - SLIDE_AFTER) / SLIDE);
        // It slides as a whole until its lower edge reaches the icon. From then on it is squeezed.
        let way = (end - rest.y).max(0.0) * gone;
        let bottom = if rest.bottom() < end { (rest.bottom() + way).min(end) } else { mix(rest.bottom(), end, gone) };
        let half = to.icon.w * NECK * 0.5;
        Shape {
            top: rest.y + way,
            bottom,
            rest,
            neck: (to.icon.cx() - half, to.icon.cx() + half),
            funnel: (rest.y, to.edge.max(rest.y + rest.h * SHORTEST)),
            bent: wave(seconds / BEND),
            side: to.side,
        }
    }

    /// `part` of the straight way into the icon.
    fn straight(rest: Rect, to: &Target, part: f32) -> Shape {
        // Not the cell but the picture in it, which leaves some room all around.
        let i = to.icon.grow(-to.icon.w * 0.13);
        let r = Rect::new(mix(rest.x, i.x, part), mix(rest.y, i.y, part), mix(rest.w, i.w, part), mix(rest.h, i.h, part));
        Shape::at_rest(r)
    }

    /// The same window with `k` pixels for every unit.
    pub fn scale(&self, k: f32) -> Shape {
        let pair = |p: (f32, f32)| (p.0 * k, p.1 * k);
        Shape { top: self.top * k, bottom: self.bottom * k, rest: self.rest.scale(k), neck: pair(self.neck), funnel: pair(self.funnel), bent: self.bent, side: self.side }
    }

    /// The left and the right side at the height `y`. A point of the window keeps its place between them.
    pub fn sides(&self, y: f32) -> (f32, f32) {
        let in_funnel = smooth((y - self.funnel.0) / (self.funnel.1 - self.funnel.0).max(1.0)) * self.bent;
        (mix(self.rest.x, self.neck.0, in_funnel), mix(self.rest.right(), self.neck.1, in_funnel))
    }

    /// The part of the window's height that is shown at `y`: 0 at its upper edge, 1 at its lower edge.
    pub fn row(&self, y: f32) -> f32 {
        (y - self.top) / (self.bottom - self.top).max(1e-3)
    }

    /// What it covers at most.
    pub fn bounds(&self) -> Rect {
        // The sides only ever move towards the neck on the way down.
        let (a, b) = (self.sides(self.top), self.sides(self.bottom));
        let (left, right) = (a.0.min(b.0), a.1.max(b.1));
        Turn::plain(self.side).stand_rect(Rect::new(left, self.top, right - left, self.bottom - self.top))
    }
}

/// One window on its way.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    effect: Effect,
    rest: Rect,
    into: bool,
    /// Genie: seconds since it began to be sucked in, and how quickly they pass, from -1 to 1.
    time: f32,
    pace: f32,
    /// Scale: the part of the way at which it set off last, and the seconds since then.
    from: f32,
    since: f32,
}

impl Flight {
    /// `into` the Dock, or out of it to `rest`.
    pub fn new(effect: Effect, rest: Rect, into: bool) -> Flight {
        let (start, pace) = if into { (0.0, 1.0) } else { (1.0, -1.0) };
        Flight { effect, rest, into, time: start * GENIE, pace, from: start, since: 0.0 }
    }

    pub fn is_into(&self) -> bool {
        self.into
    }

    pub fn rest(&self) -> Rect {
        self.rest
    }

    /// The other way, from where it is now.
    pub fn turn(&mut self, into: bool) {
        if self.into != into {
            (self.from, self.since) = (self.part(), 0.0);
            self.into = into;
        }
    }

    pub fn step(&mut self, dt: f32) {
        let wanted = if self.into { 1.0 } else { -1.0 };
        self.pace += (wanted - self.pace).clamp(-2.0 * dt / TURN, 2.0 * dt / TURN);
        self.time = (self.time + self.pace * dt).clamp(0.0, GENIE);
        self.since += dt;
    }

    /// Whether it has arrived.
    pub fn is_over(&self) -> bool {
        match self.effect {
            Effect::Genie => self.time == if self.into { GENIE } else { 0.0 },
            Effect::Scale => self.since >= SCALE,
        }
    }

    /// 1 while it is in its place, 0 as soon as it is clearly on its way.
    pub fn near(&self) -> f32 {
        match self.effect {
            Effect::Genie => 1.0 - smooth(self.time / SLIDE_AFTER),
            Effect::Scale => 1.0 - smooth(self.part() * 2.0),
        }
    }

    fn part(&self) -> f32 {
        // Before the first step it is exactly where it set off.
        if self.since == 0.0 { self.from } else { mix(self.from, if self.into { 1.0 } else { 0.0 }, ease(self.since / SCALE)) }
    }

    /// Where the window is now. The icon may move meanwhile.
    pub fn shape(&self, to: &Target) -> Shape {
        match self.effect {
            Effect::Genie => Shape::genie(self.rest, to, self.time),
            Effect::Scale => Shape::straight(self.rest, to, self.part()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window of OBS in the recording, 1920 × 1080 pixels at 60 frames a second, with the place next to the Trash
    /// into which it went and the icon out of which it came. The cells are 55.6 pixels wide, the Dock begins at 970.
    const OBS: Rect = Rect::new(189.0, 40.0, 1158.0, 808.0);
    const FRAME: f32 = 1.0 / 60.0;

    fn cell(cx: f32, cy: f32, side: f32, edge: f32) -> Target {
        Target { icon: Rect::new(cx - side * 0.5, cy - side * 0.5, side, side), edge, side: Side::Bottom }
    }

    fn slot() -> Target {
        cell(1384.0, 1006.0, 55.6, 970.0)
    }

    fn icon() -> Target {
        cell(1111.0, 1006.0, 55.6, 970.0)
    }

    /// The window `frames` after the first or before the last frame of the way.
    fn obs(to: &Target, frames: f32) -> Shape {
        Shape::genie(OBS, to, frames * FRAME)
    }

    #[test]
    fn the_title_goes_down_as_on_a_mac() {
        // data/windows.csv, genie-in: frames 156 to 183. The bend begins between frames 157 and 158.
        let down = [40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 48, 67, 99, 119, 166, 223, 286, 354, 430, 464, 542, 620, 694, 760, 792, 849, 898];
        for (i, y) in down.into_iter().enumerate() {
            let s = obs(&slot(), 156.0 + i as f32 - 157.0);
            // The recording repeats a few frames by half: up to 40 pixels at the quickest.
            assert!((s.top - y as f32).abs() < 42.0, "frame {}: {} and not {y}", 156 + i, s.top);
        }
        // genie-out: frames 287 to 312, which are even. The window is straight again at 313.0.
        let up = [898, 849, 798, 741, 676, 610, 541, 473, 404, 338, 275, 216, 166, 123, 88, 64, 48, 40, 40, 40, 40, 40, 40, 40, 40, 40];
        for (i, y) in up.into_iter().enumerate() {
            let s = obs(&icon(), 313.0 - (287.0 + i as f32));
            assert!((s.top - y as f32).abs() < 9.0, "frame {}: {} and not {y}", 287 + i, s.top);
        }
    }

    #[test]
    fn the_sides_bend_as_on_a_mac() {
        // Frame, height, left and right side, read off the frames of the way back: there the window is one plain colour.
        let sides = [
            (293, 571, 733, 1222), (293, 691, 898, 1180), (293, 811, 1021, 1151),
            (296, 368, 440, 1288), (296, 488, 609, 1248), (296, 608, 788, 1206), (296, 728, 942, 1170), (296, 848, 1048, 1151),
            (300, 153, 222, 1339), (300, 313, 363, 1305), (300, 473, 580, 1255), (300, 633, 814, 1200), (300, 793, 996, 1156),
            (306, 190, 215, 1339), (306, 350, 300, 1320), (306, 510, 413, 1296), (306, 670, 528, 1268), (306, 790, 592, 1251),
            (312, 230, 190, 1346), (312, 550, 195, 1344), (312, 830, 199, 1344),
        ];
        for (frame, y, left, right) in sides {
            let (l, r) = obs(&icon(), 313.0 - frame as f32).sides(y as f32);
            assert!((l - left as f32).abs() < 12.0 && (r - right as f32).abs() < 9.0, "frame {frame} at {y}: {l} {r} and not {left} {right}");
        }
    }

    #[test]
    fn the_rows_of_the_window_are_where_they_were_on_a_mac() {
        // Frame and height of two lines in the picture, which lay at 75 and 467 before (the frame around the preview).
        for (frame, upper, lower) in [(161, 75, 467), (165, 75, 468), (169, 132, 526), (170, 152, 546), (174, 382, 703), (177, 565, 795), (181, 804, 912)] {
            let s = obs(&slot(), frame as f32 - 157.0);
            // What counts here is how much the window is squeezed: the time of these frames is not even.
            let shown = s.bottom - s.top;
            let row = |y: f32| (y - OBS.y) / OBS.h;
            let height = (row(467.0) - row(75.0)) * shown;
            assert!((height - (lower - upper) as f32).abs() < 27.0, "frame {frame}: {height} and not {}", lower - upper);
            assert!(s.bottom < 1021.0, "it ends in the icon");
        }
    }

    /// The window of Finder in the other recording, 1410 × 960 pixels, and the first icon of its Dock.
    const FINDER: Rect = Rect::new(105.0, 47.0, 1188.0, 745.0);

    #[test]
    fn scale_goes_as_on_a_mac() {
        let to = cell(307.0, 920.0, 55.0, 885.0);
        // Seconds and the height of the upper edge: scale-in, then scale-again, which leads out of the icon.
        let down = [(0.018, 68), (0.038, 225), (0.058, 323), (0.0763, 542), (0.0963, 593), (0.1163, 712), (0.1363, 754), (0.1746, 838), (0.2146, 880)];
        let up = [(0.02, 844), (0.04, 711), (0.06, 606), (0.0783, 418), (0.0983, 341), (0.1183, 277), (0.1383, 182), (0.1566, 119), (0.1966, 66), (0.2166, 55), (0.235, 47)];
        let run = |into: bool, seconds: f32| {
            let mut f = Flight::new(Effect::Scale, FINDER, into);
            f.step(seconds);
            f.shape(&to)
        };
        for (into, all) in [(true, &down[..]), (false, &up[..])] {
            for &(t, y) in all {
                // The recording has no even frames: an error of 0.01 s is up to 80 pixels here.
                let s = run(into, t);
                assert!((s.top - y as f32).abs() < 55.0, "into {into}, {t}: {} and not {y}", s.top);
            }
        }
        // The outline of single frames, at the moment when the upper edge is where it is there.
        for (top, left, right, bottom) in [(225.0, 143.0, 1087.0, 820.0), (542.0, 210.0, 725.0, 875.0), (277.0, 153.0, 1028.0, 830.0), (418.0, 183.0, 867.0, 854.0)] {
            let part = (0..1000).map(|i| i as f32 / 1000.0).find(|p| Shape::straight(FINDER, &to, *p).top >= top).unwrap();
            let s = Shape::straight(FINDER, &to, part);
            let (l, r) = s.sides(s.top + 5.0);
            assert!((l - left).abs() < 6.0 && (r - right).abs() < 9.0 && (s.bottom - bottom).abs() < 6.0, "{l} {r} {} and not {left} {right} {bottom}", s.bottom);
            assert_eq!(s.sides(s.top), s.sides(s.bottom), "its sides stay straight");
        }
    }

    #[test]
    fn it_begins_as_the_window_and_ends_in_the_icon() {
        for effect in [Effect::Genie, Effect::Scale] {
            let to = icon();
            let mut f = Flight::new(effect, OBS, true);
            assert_eq!(f.shape(&to).bounds(), OBS, "{effect:?}");
            assert_eq!(f.near(), 1.0);
            let frames = (0..400).take_while(|_| { f.step(1.0 / 144.0); !f.is_over() }).count();
            assert!(frames < 80 && f.near() == 0.0, "{effect:?}: {frames}");
            let end = f.shape(&to).bounds();
            assert!(end.x >= to.icon.x && end.right() <= to.icon.right() && end.y >= to.icon.y && end.bottom() <= to.icon.bottom(), "{effect:?} {end:?}");
            let mut back = Flight::new(effect, OBS, false);
            assert_eq!(back.shape(&to), f.shape(&to), "{effect:?}");
            back.step(1.0);
            assert!(back.is_over() && back.shape(&to).bounds() == OBS, "{effect:?}");
        }
    }

    #[test]
    fn a_change_of_mind_is_no_jump() {
        let to = icon();
        for effect in [Effect::Genie, Effect::Scale] {
            for stop in 1..60 {
                let mut f = Flight::new(effect, OBS, true);
                let dt = 1.0 / 144.0;
                (0..stop).for_each(|_| f.step(dt));
                let mut before = f.shape(&to);
                f.turn(false);
                assert_eq!(f.shape(&to), before, "{effect:?} {stop}");
                // Nothing ever moves further within a frame than it does on an undisturbed way.
                let most = if effect == Effect::Genie { 32.0 } else { 75.0 };
                let mut frames = 0;
                while !f.is_over() {
                    f.step(dt);
                    let now = f.shape(&to);
                    assert!((now.top - before.top).abs() < most && (now.sides(600.0).0 - before.sides(600.0).0).abs() < most, "{effect:?} {stop}");
                    (before, frames) = (now, frames + 1);
                    assert!(frames < 200);
                }
                assert_eq!(before.bounds(), OBS);
            }
        }
    }

    #[test]
    fn at_the_side_it_is_the_same_film_turned() {
        // A display of 1920 × 1080 with the Dock at its left and at its right edge.
        let turned = |side: Side, r: Rect| Turn { side, screen: (1920.0, 1080.0), top: 0.0 }.stand_rect(r);
        // What lies in a row of 1080 along an edge at 1920, and the same at the lower edge of a display that is as high.
        let (rest, icon) = (Rect::new(120.0, 700.0, 800.0, 900.0), Rect::new(600.0, 1850.0, 56.0, 56.0));
        let below = Target { icon, edge: 1840.0, side: Side::Bottom };
        for (side, edge) in [(Side::Left, 80.0), (Side::Right, 1840.0)] {
            let to = Target { icon: turned(side, icon), edge, side };
            for effect in [Effect::Genie, Effect::Scale] {
                let (mut a, mut b) = (Flight::new(effect, rest, true), Flight::new(effect, turned(side, rest), true));
                for _ in 0..80 {
                    a.step(1.0 / 144.0);
                    b.step(1.0 / 144.0);
                    let (want, is) = (turned(side, a.shape(&below).bounds()), b.shape(&to).bounds());
                    let off = [want.x - is.x, want.y - is.y, want.w - is.w, want.h - is.h].map(f32::abs).into_iter().fold(0.0, f32::max);
                    assert!(off < 0.02, "{side:?} {effect:?}: {is:?} and not {want:?}");
                }
                assert!(b.is_over() && to.icon.grow(1.0).contains(b.shape(&to).bounds().cx(), b.shape(&to).bounds().cy()));
            }
        }
    }

    #[test]
    fn odd_places_are_harmless() {
        // A window that is behind the Dock already, one that fills the screen, and an icon to the side of another display.
        let to = icon();
        for rest in [Rect::new(900.0, 960.0, 500.0, 300.0), Rect::new(0.0, 0.0, 1920.0, 1080.0), Rect::new(1200.0, 1000.0, 3.0, 3.0), Rect::new(3000.0, 100.0, 400.0, 300.0)] {
            for effect in [Effect::Genie, Effect::Scale] {
                let mut f = Flight::new(effect, rest, true);
                while !f.is_over() {
                    f.step(1.0 / 144.0);
                    let s = f.shape(&to);
                    assert!(s.bottom >= s.top && s.top.is_finite(), "{rest:?} {s:?}");
                    let (l, r) = s.sides((s.top + s.bottom) * 0.5);
                    assert!(r >= l && l.is_finite(), "{rest:?} {s:?}");
                }
            }
        }
    }
}
