//! Split View: two windows side by side over all of a display, with a black bar between them. One goes to its half at
//! once, the others shrink into the free half to be chosen from, and the chosen one unfolds there.
//!
//! The numbers come from two recordings of macOS 26 ("window3" to "window7" and "split" of the description, a picture of
//! 820 by 461 pixels for a display of 1440 points); the tests hold what was measured on them.

use super::mission::{self, Caption, Window};
use super::motion::Ramp;
use super::t;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::text::Text;

/// The bar is about 5 of 820 pixels wide, and the light handle in its middle about 28 of 461 high.
const BAR: f32 = 9.0;
const HANDLE: (f32, f32) = (3.0, 54.0);
const GREY: u32 = 0xc9c9ce;
/// How long the first window takes to its half, and the others to become small.
const ARRIVE: f32 = 0.23;
/// How long the chosen one takes to unfold, and all of them to go back.
const UNFOLD: f32 = 0.30;
const LEAVE: f32 = 0.26;
/// The bar goes to the middle after a double click. There is no recording of that.
const EVEN: f32 = 0.23;
/// For so long a window stays chosen while the pointer is on its way to the next one.
const LINGER: f32 = 0.5;
/// Room around the small windows.
const ROOM: (f32, f32) = (18.0, 40.0);
/// How far the wallpaper in the free half is blurred.
pub const BLUR: f32 = 26.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    pub fn other(self) -> Side {
        if self == Side::Left { Side::Right } else { Side::Left }
    }
}

/// How a display is divided, in whole pixels from its corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    size: (f32, f32),
    bar: f32,
    /// The left edge of the bar.
    at: f32,
    /// How narrow the windows can get.
    least: [f32; 2],
}

impl Cut {
    /// In the middle.
    pub fn new(size: (f32, f32), k: f32) -> Cut {
        let mut c = Cut { size, bar: (BAR * k).round().max(3.0), at: 0.0, least: [0.0; 2] };
        c.at = c.middle();
        c
    }

    fn middle(&self) -> f32 {
        ((self.size.0 - self.bar) * 0.5).round()
    }

    /// So wide can a window get next to one that needs so much.
    pub fn room_beside(&self, least: f32) -> f32 {
        self.size.0 - self.bar - least
    }

    /// The windows cannot get narrower than this. The bar makes way, as far as there is room for both.
    pub fn need(&mut self, side: Side, least: f32) {
        self.least[side as usize] = least.min(self.size.0 - self.bar).max(0.0);
        self.drag(self.at);
    }

    /// Puts the bar there, or as near as the windows allow. Returns whether it has moved.
    pub fn drag(&mut self, to: f32) -> bool {
        let (low, high) = (self.least[0], self.room_beside(self.least[1]));
        // Two that need more than there is overlap, half of it each.
        let to = if low > high { (low + high) * 0.5 } else { to.clamp(low, high) };
        std::mem::replace(&mut self.at, to.round()) != self.at
    }

    pub fn at(&self) -> f32 {
        self.at
    }

    /// Both halves alike, if the windows allow that.
    pub fn even(&self) -> f32 {
        Cut { ..*self }.dragged(self.middle())
    }

    fn dragged(mut self, to: f32) -> f32 {
        self.drag(to);
        self.at
    }

    /// The windows have changed places; the bar stays, as far as they allow.
    pub fn swap(&mut self) {
        self.least.swap(0, 1);
        self.drag(self.at);
    }

    pub fn half(&self, side: Side) -> Rect {
        match side {
            Side::Left => Rect::new(0.0, 0.0, self.at, self.size.1),
            Side::Right => Rect::new(self.at + self.bar, 0.0, self.size.0 - self.at - self.bar, self.size.1),
        }
    }

    pub fn bar(&self) -> Rect {
        Rect::new(self.at, 0.0, self.bar, self.size.1)
    }
}

/// The bar on its way to the middle.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    from: f32,
    to: f32,
    time: Ramp,
}

impl Way {
    pub fn new(from: f32, to: f32) -> Way {
        Way { from, to, time: Ramp::at(0.0) }
    }

    /// Where it is now, and whether it goes on.
    pub fn step(&mut self, dt: f32) -> (f32, bool) {
        self.time.step(true, EVEN, dt);
        (self.from + (self.to - self.from) * self.time.value(), self.time.even() < 1.0)
    }
}

/// Draws the bar on a canvas of its size.
pub fn paint_bar(c: &mut Canvas, k: f32) {
    c.fill(Rect::new(-1.0, -1.0, c.w as f32 + 2.0, c.h as f32 + 2.0), 0.0, Rgba::BLACK);
    let (w, h) = ((HANDLE.0 * k).round().max(2.0), (HANDLE.1 * k).round().min(c.h as f32));
    let r = Rect::new(((c.w as f32 - w) * 0.5).floor(), ((c.h as f32 - h) * 0.5).round(), w, h);
    c.fill(r, w * 0.5, Rgba::hex(GREY));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// This one gets the other half.
    Choose(isize),
    /// Everything goes back.
    Back,
}

struct Placed {
    window: Window,
    /// Its place among those that can be chosen; the same as at home if it cannot.
    small: Rect,
    /// Its half, once it has one.
    seat: Option<Rect>,
    offered: bool,
}

/// All windows of the display while two of them come together or part again. The real ones are hidden meanwhile: these
/// are their pictures.
pub struct Scene {
    /// The one in front first.
    windows: Vec<Placed>,
    size: (f32, f32),
    /// The half that is free, for as long as nobody has it.
    free: Rect,
    first: isize,
    arrive: Ramp,
    unfold: Ramp,
    chosen: Option<isize>,
    closing: bool,
    pointer: Option<(f32, f32)>,
    lit: Option<isize>,
    /// How long the pointer has been on nothing.
    lost: f32,
    pressed: Option<Option<Act>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moved {
    pub windows: bool,
    pub lit: bool,
}

impl Scene {
    /// `first` gets its half, and those that `may` do so are offered for the other one. The size of the display and the
    /// halves are in points.
    pub fn choose(windows: Vec<Window>, size: (f32, f32), first: isize, seat: Rect, free: Rect, may: impl Fn(isize) -> bool) -> Scene {
        let area = Rect::new(free.x + ROOM.0, ROOM.1, (free.w - 2.0 * ROOM.0).max(60.0), (size.1 - 2.0 * ROOM.1).max(60.0));
        let offered: Vec<bool> = windows.iter().map(|w| w.id != first && may(w.id)).collect();
        // The same windows get the same places, whichever lies on which.
        let mut order: Vec<usize> = (0..windows.len()).filter(|i| offered[*i]).collect();
        order.sort_by_key(|i| windows[*i].id);
        let homes: Vec<Rect> = order.iter().map(|i| windows[*i].home).collect();
        let small = mission::arrange(&homes, Rect::new(0.0, 0.0, size.0, size.1), area);
        let placed = |(i, window): (usize, Window)| Placed {
            small: order.iter().position(|o| *o == i).map_or(window.home, |at| small[at]),
            seat: (window.id == first).then_some(seat),
            offered: offered[i],
            window,
        };
        Scene {
            windows: windows.into_iter().enumerate().map(placed).collect(),
            size,
            free,
            first,
            arrive: Ramp::at(0.0),
            unfold: Ramp::at(0.0),
            chosen: None,
            closing: false,
            pointer: None,
            lit: None,
            lost: 0.0,
            pressed: None,
        }
    }

    /// Two that have their halves go back to where they were; the other windows are there already.
    pub fn part(windows: Vec<Window>, size: (f32, f32), seats: [(isize, Rect); 2]) -> Scene {
        let mut s = Scene::choose(windows, size, seats[0].0, seats[0].1, seats[1].1, |_| false);
        for w in &mut s.windows {
            w.seat = seats.iter().find(|s| s.0 == w.window.id).map(|s| s.1);
        }
        (s.arrive, s.unfold, s.chosen, s.closing) = (Ramp::at(1.0), Ramp::at(1.0), Some(seats[1].0), true);
        s
    }

    pub fn close(&mut self) {
        (self.closing, self.pressed) = (true, None);
    }

    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Everything is back where it was.
    pub fn gone(&self) -> bool {
        self.closing && self.arrive.even() <= 0.0
    }

    /// Both have their halves.
    pub fn done(&self) -> bool {
        !self.closing && self.chosen.is_some() && self.arrive.even() >= 1.0 && self.unfold.even() >= 1.0
    }

    /// This one gets the free half, which is a little different if it cannot be so narrow, and `first` keeps the rest.
    pub fn take(&mut self, id: isize, seat: Rect, first: Rect) {
        self.chosen = Some(id);
        for w in &mut self.windows {
            if w.window.id == id {
                w.seat = Some(seat);
            } else if w.window.id == self.first {
                w.seat = Some(first);
            }
        }
        // It lies on the others from now on.
        if let Some(i) = self.windows.iter().position(|w| w.window.id == id) {
            let w = self.windows.remove(i);
            self.windows.insert(0, w);
        }
    }

    pub fn remove(&mut self, id: isize) {
        self.windows.retain(|w| w.window.id != id);
    }

    /// Where a window will really be when everything is back.
    pub fn set_home(&mut self, id: isize, home: Rect) {
        for w in self.windows.iter_mut().filter(|w| w.window.id == id) {
            w.window.home = home;
        }
    }

    pub fn point(&mut self, at: Option<(f32, f32)>) {
        self.pointer = at;
    }

    pub fn step(&mut self, dt: f32) -> Moved {
        let on = !self.closing;
        let settled = self.arrive.even() >= 1.0;
        let mut windows = self.arrive.step(on, if on { ARRIVE } else { LEAVE }, dt);
        if self.chosen.is_some() {
            windows |= self.unfold.step(on, if on { UNFOLD } else { LEAVE }, dt);
        }
        let lit = self.look(dt);
        // The caption can be there only once nothing moves any more.
        Moved { windows: windows || settled != (self.arrive.even() >= 1.0), lit }
    }

    fn look(&mut self, dt: f32) -> bool {
        let now = if self.closing || self.chosen.is_some() || self.arrive.even() < 1.0 {
            None
        } else {
            let on = self.pointer.and_then(|p| self.window_at(p));
            self.lost = if on.is_some() { 0.0 } else { self.lost + dt };
            let still = self.pointer.is_some_and(|(x, y)| self.free.contains(x, y)) && self.lost < LINGER;
            on.or(self.lit.filter(|id| still && self.windows.iter().any(|w| w.window.id == *id)))
        };
        std::mem::replace(&mut self.lit, now) != now
    }

    fn window_at(&self, (x, y): (f32, f32)) -> Option<isize> {
        self.windows.iter().find(|w| w.offered && self.place(w).contains(x, y)).map(|w| w.window.id)
    }

    fn place(&self, w: &Placed) -> Rect {
        let between = mission::between;
        let small = between(w.window.home, w.small, self.arrive.value());
        match w.seat {
            Some(seat) if w.window.id == self.first => between(w.window.home, seat, self.arrive.value()),
            Some(seat) => between(small, seat, self.unfold.value()),
            None => small,
        }
    }

    /// Where every window is now, the one in front first, and how solid. Those that cannot be chosen fade away.
    pub fn places(&self) -> impl Iterator<Item = (isize, Rect, f32)> {
        self.windows.iter().map(|w| {
            let parts = self.chosen.is_some() && self.closing;
            let solid = if w.offered || w.seat.is_some() || parts { 1.0 } else { 1.0 - self.arrive.value() };
            (w.window.id, self.place(w), solid)
        })
    }

    /// How far the display is dark on one side and blurred on the other.
    pub fn cover(&self) -> f32 {
        self.arrive.value()
    }

    /// While two windows part nothing is left of the free half but black.
    pub fn is_offering(&self) -> bool {
        self.chosen.is_none() || !self.closing
    }

    /// The window under the pointer and where it is.
    pub fn lit(&self) -> Option<(&Window, Rect)> {
        self.windows.iter().find(|w| Some(w.window.id) == self.lit).map(|w| (&w.window, self.place(w)))
    }

    /// The name of the lit window, or the words that there is none.
    pub fn caption(&self, text: &mut Text) -> Option<Caption> {
        if self.closing || self.chosen.is_some() || self.arrive.even() < 1.0 {
            return None;
        }
        if !self.windows.iter().any(|w| w.offered) {
            let words = t("Нет доступных окон", "No Available Windows");
            return Some(Caption::new(words, None, (self.free.cx(), self.size.1 * 0.5), self.free.w - 24.0, text));
        }
        let (w, r) = self.lit()?;
        Some(Caption::new(&w.title, w.icon.clone(), (r.cx(), r.cy()), (r.w - 24.0).max(150.0), text))
    }

    /// A click next to the windows does nothing; one on the window that has its half already leads back.
    fn hit(&self, at: (f32, f32)) -> Option<Act> {
        let first = self.windows.iter().find(|w| w.window.id == self.first).is_some_and(|w| self.place(w).contains(at.0, at.1));
        self.window_at(at).map(Act::Choose).or(first.then_some(Act::Back))
    }

    fn is_open(&self) -> bool {
        !self.closing && self.chosen.is_none() && self.arrive.even() >= 1.0
    }

    pub fn press(&mut self, at: (f32, f32)) {
        self.pressed = self.is_open().then(|| self.hit(at));
    }

    /// What a click has chosen, if it was let go where it began.
    pub fn release(&mut self, at: (f32, f32)) -> Option<Act> {
        let pressed = self.pressed.take()??;
        (self.is_open() && self.hit(at) == Some(pressed)).then_some(pressed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (1440.0, 900.0);

    fn window(id: isize, x: f32, y: f32, w: f32, h: f32) -> Window {
        Window { id, home: Rect::new(x, y, w, h), title: format!("Окно {id}"), icon: None }
    }

    fn cut() -> Cut {
        Cut::new(SIZE, 1.0)
    }

    /// Safari at the place it has in "window3", and three others behind it.
    fn scene() -> Scene {
        let c = cut();
        let all = vec![window(1, 353.0 / 820.0 * 1440.0, 60.0, 700.0, 640.0), window(2, 300.0, 100.0, 800.0, 500.0), window(3, 900.0, 80.0, 420.0, 600.0), window(4, 250.0, 380.0, 780.0, 440.0)];
        Scene::choose(all, SIZE, 1, c.half(Side::Left), c.half(Side::Right), |_| true)
    }

    fn at(s: &Scene, id: isize) -> Rect {
        s.places().find(|p| p.0 == id).unwrap().1
    }

    fn run(s: &mut Scene, seconds: f32) {
        (0..(seconds * 1000.0).round() as i32).for_each(|_| {
            s.step(0.001);
        });
    }

    #[test]
    fn the_first_window_reaches_its_half_as_on_the_mac() {
        // "window3": the left edge in pixels of the recording, with the time since the menu was gone.
        let s = scene();
        let home = at(&s, 1).x;
        for (t, seen) in [(0.133, 299.0), (0.2, 157.0), (0.267, 27.0), (0.333, 0.0)] {
            let mut s = scene();
            // It began between the second and the third picture.
            run(&mut s, t - 0.077);
            let x = at(&s, 1).x / 1440.0 * 820.0;
            assert!((x - seen).abs() < 6.0, "at {t}: {x} and not {seen}");
        }
        assert!((home / 1440.0 * 820.0 - 353.0).abs() < 0.1);
        let mut s = scene();
        run(&mut s, 0.4);
        assert_eq!(at(&s, 1), cut().half(Side::Left));
    }

    #[test]
    fn the_chosen_one_unfolds_as_on_the_mac() {
        // "window5": 0.4 s after the first picture it has grown visibly, at 0.6 s nothing is left of the free half. Between
        // 0.2 and 0.4 s it began.
        let mut s = scene();
        run(&mut s, 0.4);
        let (small, seat) = (at(&s, 4), cut().half(Side::Right));
        s.take(4, seat, cut().half(Side::Left));
        run(&mut s, 0.12);
        let r = at(&s, 4);
        assert!(r.w > small.w * 1.1 && r.w < seat.w * 0.95 && r.y < small.y, "{r:?}");
        run(&mut s, 0.2);
        assert!(s.done() && at(&s, 4) == seat);
        assert_eq!(s.places().next().unwrap().0, 4, "it lies on the others");
    }

    #[test]
    fn the_others_share_the_free_half() {
        let mut s = scene();
        run(&mut s, 0.4);
        let free = cut().half(Side::Right);
        let scale = at(&s, 2).w / 800.0;
        let all: Vec<Rect> = [2, 3, 4].iter().map(|id| at(&s, *id)).collect();
        for (i, r) in all.iter().enumerate() {
            assert!(r.x > free.x + 10.0 && r.right() < free.right() - 10.0 && r.y > 20.0 && r.bottom() < 880.0, "{r:?}");
            assert!(all[i + 1..].iter().all(|o| r.right() < o.x || o.right() < r.x || r.bottom() < o.y || o.bottom() < r.y));
        }
        assert!((at(&s, 3).w / 420.0 - scale).abs() < 1e-3 && scale > 0.3, "one scale for all: {scale}");
        // The one that lies on the left at home stays on the left of the other.
        assert!(at(&s, 2).cx() < at(&s, 3).cx());
    }

    #[test]
    fn a_window_that_cannot_be_chosen_fades_and_comes_back() {
        let c = cut();
        let mut s = Scene::choose(vec![window(1, 100.0, 60.0, 700.0, 640.0), window(2, 700.0, 100.0, 500.0, 500.0)], SIZE, 1, c.half(Side::Right), c.half(Side::Left), |_| false);
        run(&mut s, 0.4);
        assert_eq!(s.places().find(|p| p.0 == 2).unwrap().2, 0.0);
        assert!(s.caption(&mut Text::new()).is_some(), "it says that there is none");
        s.press((900.0, 300.0));
        assert_eq!(s.release((900.0, 300.0)), Some(Act::Back), "that is the first window now");
        s.close();
        run(&mut s, 0.4);
        assert!(s.gone() && s.places().all(|p| p.2 == 1.0) && at(&s, 1) == Rect::new(100.0, 60.0, 700.0, 640.0));
    }

    #[test]
    fn the_light_stays_on_the_way_to_the_next_window() {
        let mut s = scene();
        s.point(Some((at(&s, 3).cx(), at(&s, 3).cy())));
        run(&mut s, 0.1);
        assert!(s.lit().is_none(), "not while they move");
        run(&mut s, 0.3);
        let r = at(&s, 3);
        s.point(Some((r.cx(), r.cy())));
        run(&mut s, 0.01);
        assert_eq!(s.lit().unwrap().0.id, 3);
        s.point(Some((725.0, 890.0)));
        run(&mut s, 0.4);
        assert_eq!(s.lit().unwrap().0.id, 3, "for a while");
        run(&mut s, 0.2);
        assert!(s.lit().is_none());
        s.point(Some((r.cx(), r.cy())));
        run(&mut s, 0.01);
        s.point(Some((100.0, 100.0)));
        run(&mut s, 0.01);
        assert!(s.lit().is_none(), "not over the other half");
    }

    #[test]
    fn a_click_counts_only_where_it_began() {
        let mut s = scene();
        let r = at(&s, 2);
        s.press((r.cx(), r.cy()));
        assert_eq!(s.release((r.cx(), r.cy())), None, "too early");
        run(&mut s, 0.4);
        let (a, b) = (at(&s, 2), at(&s, 3));
        s.press((a.cx(), a.cy()));
        assert_eq!(s.release((b.cx(), b.cy())), None);
        s.press((a.cx(), a.cy()));
        assert_eq!(s.release((a.cx() + 2.0, a.cy())), Some(Act::Choose(2)));
        s.press((730.0, 895.0));
        assert_eq!(s.release((730.0, 895.0)), None, "nothing is there");
        s.take(2, cut().half(Side::Right), cut().half(Side::Left));
        s.press((b.cx(), b.cy()));
        assert_eq!(s.release((b.cx(), b.cy())), None, "too late");
    }

    #[test]
    fn two_that_part_go_home() {
        let c = cut();
        let all = vec![window(5, 100.0, 60.0, 700.0, 640.0), window(6, 700.0, 100.0, 500.0, 500.0), window(7, 10.0, 10.0, 300.0, 300.0)];
        let mut s = Scene::part(all, SIZE, [(5, c.half(Side::Left)), (6, c.half(Side::Right))]);
        assert!(at(&s, 5) == c.half(Side::Left) && at(&s, 6) == c.half(Side::Right) && s.cover() == 1.0 && !s.is_offering());
        assert_eq!(at(&s, 7), Rect::new(10.0, 10.0, 300.0, 300.0));
        run(&mut s, 0.13);
        assert!(at(&s, 6).x < c.half(Side::Right).x && at(&s, 6).w < c.half(Side::Right).w);
        run(&mut s, 0.2);
        assert!(s.gone() && at(&s, 6) == Rect::new(700.0, 100.0, 500.0, 500.0));
    }

    #[test]
    fn the_bar_keeps_to_what_the_windows_can_do() {
        for k in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let size = (1440.0 * k, 900.0 * k);
            let mut c = Cut::new(size, k);
            let whole = |c: &Cut| {
                let (l, b, r) = (c.half(Side::Left), c.bar(), c.half(Side::Right));
                assert!([l.w, b.x, b.w, r.x, r.w].iter().all(|v| v.fract() == 0.0), "whole pixels at {k}");
                assert!(l.right() == b.x && b.right() == r.x && r.right() == size.0 && l.h == size.1);
            };
            whole(&c);
            assert!((c.half(Side::Left).w - c.half(Side::Right).w).abs() <= 1.0);
            assert!((c.bar().w / size.0 * 820.0 - 5.0).abs() < 0.6, "about 5 pixels of the recording");
            assert!(c.drag(300.0 * k) && c.at() == (300.0 * k).round());
            whole(&c);
            c.need(Side::Left, 500.0 * k);
            assert_eq!(c.at(), (500.0 * k).round(), "it makes way");
            c.need(Side::Right, 600.0 * k);
            assert!(!c.drag(100.0) && c.drag(5000.0) && c.half(Side::Right).w >= 600.0 * k - 1.0);
            assert!((c.even() - (size.0 - c.bar().w) * 0.5).abs() <= 1.0 && c.at() > c.even());
            // One that needs more than half keeps it, also when both are to be alike.
            c.need(Side::Left, 900.0 * k);
            assert_eq!(c.even(), c.at());
            whole(&c);
        }
        let mut c = cut();
        c.need(Side::Left, 1000.0);
        c.need(Side::Right, 1000.0);
        assert!((c.at() - 716.0).abs() < 1.0, "both cannot have it: {}", c.at());
    }

    #[test]
    fn a_double_click_leads_to_the_middle() {
        let mut w = Way::new(300.0, 716.0);
        let (first, going) = w.step(0.01);
        assert!(going && first > 300.0 && first < 310.0);
        assert_eq!(w.step(1.0), (716.0, false));
    }

    #[test]
    fn the_handle_lies_in_the_middle_of_the_bar() {
        for k in [1.0, 1.25, 1.5, 2.0] {
            let bar = Cut::new((1440.0 * k, 900.0 * k), k).bar();
            let mut c = Canvas::new(bar.w as i32, bar.h as i32);
            paint_bar(&mut c, k);
            let (w, h) = (c.w as usize, c.h as usize);
            let see = |x: usize, y: usize| c.px[y * w + x];
            assert_eq!(see(w / 2, h / 2)[..3], [0xce, 0xc9, 0xc9]);
            for (x, y) in [(0, h / 2), (w - 1, h / 2), (w / 2, h / 2 - (30.0 * k) as usize), (w / 2, 0), (0, 0)] {
                assert_eq!(see(x, y), [0, 0, 0, 255], "black at {x} {y}, scale {k}");
            }
            let lit = (0..h).filter(|y| see(w / 2, *y)[0] > 100).count();
            assert!((lit as f32 / h as f32 * 461.0 - 28.0).abs() < 1.5, "28 of 461: {lit} of {h}");
        }
    }
}
