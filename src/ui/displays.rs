//! Several displays: how they lie next to each other, at which of their edges a pointer can be pushed against something,
//! and when that calls the Dock to another one.
//!
//! No recording shows a Mac with two displays. The behaviour is the one Apple describes; the times were chosen here.

use crate::gfx::canvas::{Canvas, Rect};

/// One display, as Windows counts: the main one begins at zero, and what lies left of it or above it is below that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    /// What Windows calls it.
    pub id: isize,
    /// Its corner and its size, in pixels.
    pub origin: (i32, i32),
    pub size: (i32, i32),
    /// Pixels to a point.
    pub k: f32,
}

impl Display {
    pub fn is_main(&self) -> bool {
        self.origin == (0, 0)
    }

    /// Its size in points.
    pub fn points(&self) -> (f32, f32) {
        (self.size.0 as f32 / self.k, self.size.1 as f32 / self.k)
    }

    pub fn right(&self) -> i32 {
        self.origin.0 + self.size.0
    }

    pub fn bottom(&self) -> i32 {
        self.origin.1 + self.size.1
    }

    /// Whether a pixel of the desktop is on it.
    pub fn has(&self, (x, y): (i32, i32)) -> bool {
        (self.origin.0..self.right()).contains(&x) && (self.origin.1..self.bottom()).contains(&y)
    }

    /// How many pixels away from it one of the desktop is.
    fn distance(&self, (x, y): (i32, i32)) -> i64 {
        let away = |v: i32, from: i32, to: i32| (from - v).max(v - to + 1).max(0) as i64;
        let (dx, dy) = (away(x, self.origin.0, self.right()), away(y, self.origin.1, self.bottom()));
        dx * dx + dy * dy
    }
}

/// The display a pixel of the desktop is on, by its number.
pub fn at(all: &[Display], p: (i32, i32)) -> Option<usize> {
    all.iter().position(|d| d.has(p))
}

/// The display that is nearest to a pixel: there are places on the desktop where none is.
pub fn nearest(all: &[Display], p: (i32, i32)) -> usize {
    (0..all.len()).min_by_key(|i| all[*i].distance(p)).unwrap_or(0)
}

/// The number that a display has among `new` ones: by what Windows calls it, and by its place if that has changed.
pub fn again(new: &[Display], old: &Display) -> Option<usize> {
    new.iter().position(|d| d.id == old.id).or_else(|| new.iter().position(|d| (d.origin, d.size) == (old.origin, old.size)))
}

/// How much is left of a menu bar whose display is not in use, and how long it takes to get there and back.
pub const PALE: f32 = 0.45;
pub const WAKE: f32 = 0.2;

/// Takes that much of its strength from the picture of a bar; `awake` is 1 on the display in use. To make the window paler
/// instead would cost nothing, but clicks would fall through the empty middle of the bar then.
pub fn fade(c: &mut Canvas, awake: f32) {
    if awake < 1.0 {
        c.fade(PALE + (1.0 - PALE) * awake);
        c.catch_clicks(Rect::new(0.0, 0.0, c.w as f32, c.h as f32));
    }
}

/// An edge of a display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// So many of the outermost pixels belong to an edge.
pub const RIM: i32 = 2;

impl Side {
    /// The strip along this edge that is so many pixels deep: left, top, right, bottom.
    pub fn strip(self, d: &Display, depth: i32) -> (i32, i32, i32, i32) {
        let (left, top, right, bottom) = (d.origin.0, d.origin.1, d.right(), d.bottom());
        match self {
            Side::Top => (left, top, right, top + depth),
            Side::Bottom => (left, bottom - depth, right, bottom),
            Side::Left => (left, top, left + depth, bottom),
            Side::Right => (right - depth, top, right, bottom),
        }
    }

    pub fn touches(self, d: &Display, p: (i32, i32)) -> bool {
        let (left, top, right, bottom) = self.strip(d, RIM);
        (left..right).contains(&p.0) && (top..bottom).contains(&p.1)
    }

    /// The first pixel beyond this edge next to one of the display.
    fn beyond(self, d: &Display, (x, y): (i32, i32)) -> (i32, i32) {
        match self {
            Side::Top => (x, d.origin.1 - 1),
            Side::Bottom => (x, d.bottom()),
            Side::Left => (d.origin.0 - 1, y),
            Side::Right => (d.right(), y),
        }
    }
}

/// The display at whose edge on this side the pointer is held up. Where another display lies beyond the edge the pointer
/// just goes on to that.
pub fn stopped(all: &[Display], side: Side, p: (i32, i32)) -> Option<usize> {
    let i = at(all, p)?;
    (side.touches(&all[i], p) && at(all, side.beyond(&all[i], p)).is_none()).then_some(i)
}

impl From<super::side::Side> for Side {
    fn from(dock: super::side::Side) -> Side {
        match dock {
            super::side::Side::Left => Side::Left,
            super::side::Side::Bottom => Side::Bottom,
            super::side::Side::Right => Side::Right,
        }
    }
}

/// Whether the Dock can stand at this edge of a display. At the left and at the right that is only so on the outermost one,
/// as on a Mac; there are several of them where displays lie one above the other.
pub fn may_stand(all: &[Display], side: Side, i: usize) -> bool {
    match side {
        Side::Left => all.iter().all(|d| d.origin.0 >= all[i].origin.0),
        Side::Right => all.iter().all(|d| d.right() <= all[i].right()),
        _ => true,
    }
}

/// Where the Dock is before anybody calls it: at the lower edge on the main display, at the side on the outermost one.
pub fn home(all: &[Display], side: Side) -> usize {
    let main = all.iter().position(Display::is_main).unwrap_or(0);
    let best = match side {
        Side::Left => (0..all.len()).min_by_key(|i| (all[*i].origin.0, *i != main)),
        Side::Right => (0..all.len()).min_by_key(|i| (-all[*i].right(), *i != main)),
        _ => None,
    };
    best.unwrap_or(main)
}

/// What the mouse has said since the last look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Push {
    /// How far it went against the edge, in its own steps. The pointer does not move by that.
    pub by: i32,
    /// It only says where it is and not how it moves: pens, and the mouse of a computer far away.
    pub only_place: bool,
}

/// How long the pointer has to be pushed against the edge, and by how much. Whoever only throws it there is past the
/// edge for less than that, and one that rests there pushes nothing.
const HOLD: f64 = 0.2;
const LEAST: i32 = 20;
/// After a pause as long as this the push begins anew.
const GAP: f64 = 0.25;
/// How long a pointer that cannot push has to be there.
const REST: f64 = 0.6;

/// Finds out when the Dock is called to another display.
#[derive(Clone, Copy, Debug, Default)]
pub struct Call {
    on: Option<isize>,
    since: f64,
    /// Since when it is pushed, until when it was, and by how much.
    push: Option<(f64, f64, i32)>,
    done: bool,
}

impl Call {
    /// `at` is the display without the Dock at whose edge the pointer is held up, `now` the time in seconds. `true` once,
    /// when the Dock is to come; for the next time the pointer has to leave the edge first.
    pub fn step(&mut self, now: f64, at: Option<isize>, push: Push) -> bool {
        if at != self.on {
            *self = Call { on: at, since: now, ..Call::default() };
        }
        if self.on.is_none() || self.done {
            return false;
        }
        if push.by > 0 {
            let (first, sum) = self.push.filter(|p| now - p.1 <= GAP).map_or((now, 0), |p| (p.0, p.2));
            self.push = Some((first, now, sum + push.by));
        }
        let pushed = self.push.is_some_and(|(first, last, sum)| last - first >= HOLD && sum >= LEAST);
        self.done = pushed || push.only_place && now - self.since >= REST;
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Display = Display { id: 1, origin: (0, 0), size: (3840, 2160), k: 1.5 };
    /// The one next to it on the computer of the user.
    const NEXT: Display = Display { id: 2, origin: (3840, 0), size: (2560, 1440), k: 1.25 };
    const LEFT: Display = Display { id: 3, origin: (-1920, 300), size: (1920, 1080), k: 1.0 };
    const ABOVE: Display = Display { id: 4, origin: (400, -1440), size: (2560, 1440), k: 1.0 };
    const BELOW: Display = Display { id: 5, origin: (1000, 2160), size: (1280, 720), k: 1.0 };

    #[test]
    fn every_pixel_belongs_to_the_display_it_is_on() {
        let all = [MAIN, NEXT, LEFT, ABOVE];
        for (p, want) in [((0, 0), Some(0)), ((3839, 2159), Some(0)), ((3840, 0), Some(1)), ((6399, 1439), Some(1)), ((3840, 1440), None), ((-1, 300), Some(2)), ((-1, 299), None), ((400, -1), Some(3)), ((399, -1), None)] {
            assert_eq!(at(&all, p), want, "{p:?}");
        }
        // Below the second display there is nothing: the pointer is never there, but a window may be.
        for (p, want) in [((5000, 1500), 1), ((3850, 2100), 0), ((-3000, -900), 2), ((1000, -5000), 3), ((9999, 9999), 1)] {
            assert_eq!(nearest(&all, p), want, "{p:?}");
        }
    }

    #[test]
    fn strips_lie_along_the_edges_of_their_own_display() {
        assert_eq!(Side::Top.strip(&NEXT, 33), (3840, 0, 6400, 33));
        assert_eq!(Side::Bottom.strip(&NEXT, 100), (3840, 1340, 6400, 1440));
        assert_eq!(Side::Bottom.strip(&LEFT, 80), (-1920, 1300, 0, 1380));
        assert_eq!(Side::Left.strip(&ABOVE, 80), (400, -1440, 480, 0));
        assert_eq!(Side::Right.strip(&LEFT, 80), (-80, 300, 0, 1380));
    }

    #[test]
    fn the_pointer_is_only_held_up_where_the_desktop_ends() {
        let all = [MAIN, NEXT, LEFT, ABOVE, BELOW];
        let low = |p| stopped(&all, Side::Bottom, p);
        assert_eq!((low((10, 2159)), low((10, 2158)), low((10, 2157))), (Some(0), Some(0), None));
        assert_eq!((low((5000, 1439)), low((-5, 1379)), low((3839, 2159))), (Some(1), Some(2), Some(0)));
        // Below the middle of the main display lies another one, and below the one above it the main one.
        assert_eq!((low((1000, 2159)), low((2279, 2159)), low((2280, 2159)), low((1500, 2879))), (None, None, Some(0), Some(4)));
        assert_eq!((low((400, -1)), low((2959, -1))), (None, None));
        assert_eq!((stopped(&all, Side::Left, (0, 100)), stopped(&all, Side::Left, (0, 400)), stopped(&all, Side::Left, (-1920, 400))), (Some(0), None, Some(2)));
        assert_eq!(stopped(&all, Side::Right, (6399, 5)), Some(1));
    }

    #[test]
    fn the_dock_begins_on_the_main_display_or_at_the_outer_side() {
        let all = [NEXT, MAIN, LEFT];
        assert_eq!([Side::Bottom, Side::Left, Side::Right].map(|s| home(&all, s)), [1, 2, 0]);
        assert_eq!([Side::Bottom, Side::Left, Side::Right].map(|s| home(&[MAIN], s)), [0, 0, 0]);
        // One above the other: both ends of the row are the same.
        assert_eq!(home(&[ABOVE, Display { origin: (400, 0), ..MAIN }], Side::Bottom), 0, "without a main one the first has to do");
        assert_eq!(home(&[Display { origin: (0, -1440), ..ABOVE }, MAIN], Side::Left), 1);
    }

    #[test]
    fn at_the_side_the_dock_stands_only_where_the_desktop_ends() {
        let all = [MAIN, NEXT, LEFT];
        let on = |side: Side| (0..3).filter(|i| may_stand(&all, side, *i)).collect::<Vec<_>>();
        assert_eq!((on(Side::Left), on(Side::Right), on(Side::Bottom)), (vec![2], vec![1], vec![0, 1, 2]));
        // Two that lie one above the other end at the same column.
        let all = [MAIN, Display { origin: (0, -1440), ..ABOVE }];
        assert!(may_stand(&all, Side::Left, 0) && may_stand(&all, Side::Left, 1));
        for side in [Side::Left, Side::Right, Side::Bottom] {
            assert!(may_stand(&all, side, home(&all, side)), "it begins where it can stand");
        }
    }

    #[test]
    fn a_display_is_known_again() {
        let old = [MAIN, NEXT];
        // Windows may give every one another name, or move one to another place.
        assert_eq!(again(&[Display { id: 9, ..NEXT }, Display { id: 8, ..MAIN }], &old[1]), Some(0));
        assert_eq!(again(&[MAIN, Display { origin: (-2560, 0), ..NEXT }], &old[1]), Some(1));
        assert_eq!(again(&[MAIN], &old[1]), None);
    }

    #[test]
    fn a_pale_bar_is_still_there_for_clicks() {
        let bar = || {
            let mut c = Canvas::new(40, 10);
            c.px[0..5].fill([250, 250, 250, 250]);
            c.catch_clicks(Rect::new(0.0, 0.0, 40.0, 10.0));
            c
        };
        let mut c = bar();
        fade(&mut c, 1.0);
        assert!(c.px == bar().px, "nothing is done to the one in use");
        fade(&mut c, 0.0);
        assert!((105..=115).contains(&c.px[0][3]) && c.px.iter().all(|p| p[3] > 0), "{:?}", c.px[0]);
        let mut half = bar();
        fade(&mut half, 0.5);
        assert!(half.px[0][3] > c.px[0][3] + 30);
    }

    /// One look every 12 ms, as long as the mouse says something. Returns when the Dock was called.
    fn feed(call: &mut Call, from: f64, seconds: f64, at: Option<isize>, push: impl Fn(f64) -> Push) -> Option<f64> {
        (0..=(seconds / 0.012) as usize).map(|i| i as f64 * 0.012).find(|t| call.step(from + t, at, push(*t)))
    }

    const fn by(n: i32) -> Push {
        Push { by: n, only_place: false }
    }

    #[test]
    fn a_push_calls_the_dock_and_a_throw_does_not() {
        let mut c = Call::default();
        let t = feed(&mut c, 0.0, 1.0, Some(2), |_| by(6)).unwrap();
        assert!((HOLD..HOLD + 0.03).contains(&t), "{t}");
        assert_eq!(feed(&mut c, 1.1, 3.0, Some(2), |_| by(6)), None, "once is enough");
        assert_eq!(feed(&mut c, 5.0, 0.1, None, |_| by(0)), None);
        assert!(feed(&mut c, 6.0, 1.0, Some(2), |_| by(6)).is_some(), "and after a while again");
        // Thrown down hard: it is past the edge for a tenth of a second and then rests, or goes along the edge.
        let mut c = Call::default();
        assert_eq!(feed(&mut c, 0.0, 4.0, Some(2), |t| by(if t < 0.12 { 90 } else { 0 })), None);
        // Several throws with pauses between them are no push either.
        assert_eq!(feed(&mut c, 5.0, 4.0, Some(2), |t| by(if t % 0.5 < 0.1 { 60 } else { 0 })), None);
        // A hand that trembles.
        let mut c = Call::default();
        assert_eq!(feed(&mut c, 0.0, 0.2, Some(2), |_| by(1)), None);
        // Away from the edge.
        assert_eq!(feed(&mut c, 1.0, 1.0, Some(2), |_| by(-6)), None);
    }

    #[test]
    fn the_push_begins_anew_on_another_display() {
        let mut c = Call::default();
        assert_eq!(feed(&mut c, 0.0, 0.15, Some(2), |_| by(6)), None);
        let t = feed(&mut c, 0.16, 1.0, Some(3), |_| by(6)).unwrap();
        assert!(t >= HOLD, "{t}");
    }

    #[test]
    fn a_pen_has_to_stay_there() {
        let pen = |_| Push { by: 0, only_place: true };
        let mut c = Call::default();
        assert_eq!(feed(&mut c, 0.0, 0.5, Some(2), pen), None);
        let mut c = Call::default();
        assert!(feed(&mut c, 0.0, 1.0, Some(2), pen).is_some_and(|t| t >= REST));
    }
}
