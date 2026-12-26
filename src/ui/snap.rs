//! Windows that are dragged to an edge or a corner take up half or a quarter of the display: where that happens, and the
//! frame that shows it before. All lengths are pixels of the desktop.

use super::full::Tile;
use super::motion::{Ramp, Spring};
use crate::gfx::canvas::{Canvas, Rect, Rgba};

/// The pointer has to stay at the edge this long before the frame shows. The recordings show it 0.2 to 0.3 seconds after
/// the pointer has got there.
const DWELL: f32 = 0.20;
/// How long the frame takes to show in its place, and to fade when the pointer leaves again. When the window is let go
/// it is gone at once.
const SHOW: f32 = 0.125;
const FADE: f32 = 0.15;
/// The spring of the frame that gets another size, and of a window on its way into its place or out of it, in radians a
/// second.
const FAST: f32 = 33.0;
/// This much of a side belongs to each of its corners.
const CORNER: f32 = 0.13;
/// So close to an edge the pointer is at it, in points.
const NEAR: f32 = 3.0;
/// Springs rest when they are nearer than a part of one: this makes that less than half a pixel.
const UNIT: f32 = 500.0;

/// A display as a window sees it that is dragged there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub whole: Rect,
    /// What the menu bar and the Dock leave free.
    pub room: Rect,
    /// Pixels per point.
    pub k: f32,
    /// Whether another display goes on to the left and to the right: there the pointer is not held up by the edge.
    pub open: (bool, bool),
}

/// The place that a window would take that is let go with the pointer at `p`.
pub fn zone(p: (f32, f32), d: &Display) -> Option<Tile> {
    let w = &d.whole;
    if !w.contains(p.0, p.1) {
        return None;
    }
    let near = |away: f32, open: bool| away < if open { 12.0 } else { NEAR } * d.k;
    let (left, right) = (near(p.0 - w.x, d.open.0), near(w.right() - 1.0 - p.0, d.open.1));
    let (top, bottom) = (p.1 < d.room.y.max(w.y + NEAR * d.k), near(w.bottom() - 1.0 - p.1, false));
    if !(left || right || top || bottom) {
        return None;
    }
    let (x, y) = ((p.0 - w.x) / w.w, (p.1 - w.y) / w.h);
    let (first, last) = (left || x < CORNER, right || x > 1.0 - CORNER);
    // Along the upper and lower edge the corners begin where those of the sides end.
    let (high, low) = (top || y < CORNER, bottom || y > 1.0 - CORNER);
    match (high, low, first, last) {
        (true, _, true, _) => Some(Tile::TopLeft),
        (true, _, _, true) => Some(Tile::TopRight),
        (_, true, true, _) => Some(Tile::BottomLeft),
        (_, true, _, true) => Some(Tile::BottomRight),
        _ if left => Some(Tile::Left),
        _ if right => Some(Tile::Right),
        _ if top => Some(Tile::Fill),
        _ => None,
    }
}

fn edges_of(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.right(), r.bottom()]
}

/// A rectangle whose edges glide to those of another one.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    edges: [Spring; 4],
    to: [f32; 4],
}

impl Glide {
    pub fn new(from: Rect, to: Rect) -> Glide {
        Glide { edges: edges_of(from).map(|v| Spring::at(v / UNIT)), to: edges_of(to) }
    }

    pub fn turn(&mut self, to: Rect) {
        self.to = edges_of(to);
    }

    /// Returns whether it is still under way.
    pub fn step(&mut self, dt: f32) -> bool {
        let response = 2.0 * std::f32::consts::PI / FAST;
        self.edges.iter_mut().zip(self.to).fold(false, |going, (e, to)| going | e.step(to / UNIT, response, dt))
    }

    pub fn rect(&self) -> Rect {
        let [l, t, r, b] = self.edges.map(|e| e.value * UNIT);
        Rect::new(l, t, r - l, b - t)
    }

    pub fn goal(&self) -> Rect {
        let [l, t, r, b] = self.to;
        Rect::new(l, t, r - l, b - t)
    }
}

/// The frame around the place that a window would take.
#[derive(Default)]
pub struct Frame {
    waiting: Option<(Tile, f32)>,
    shown: Option<Tile>,
    solid: Option<Ramp>,
    glide: Option<Glide>,
}

impl Frame {
    /// Moves it on. `zone` is where the pointer is, with the place that belongs to it. Returns whether it has to be drawn
    /// again.
    pub fn step(&mut self, zone: Option<(Tile, Rect)>, dt: f32) -> bool {
        let before = (self.shown, self.solid());
        match zone {
            Some((tile, place)) if self.shown.is_some() || self.solid() > 0.0 && self.goal() == Some(place) => {
                // From an edge into its corner the frame only gets another size.
                if self.shown != Some(tile) {
                    self.shown = Some(tile);
                    self.glide.get_or_insert(Glide::new(place, place)).turn(place);
                }
            }
            Some((tile, place)) => {
                let waited = self.waiting.filter(|w| w.0 == tile).map_or(0.0, |w| w.1) + dt;
                self.waiting = Some((tile, waited));
                if waited >= DWELL {
                    (self.waiting, self.shown, self.glide) = (None, Some(tile), Some(Glide::new(place, place)));
                    self.solid = Some(Ramp::at(0.0));
                }
            }
            None => (self.waiting, self.shown) = (None, None),
        }
        let on = self.shown.is_some();
        if let Some(s) = &mut self.solid {
            s.step(on, if on { SHOW } else { FADE }, dt);
        }
        let grows = self.glide.as_mut().is_some_and(|g| g.step(dt));
        if !on && self.solid() == 0.0 {
            (self.solid, self.glide) = (None, None);
        }
        grows || before != (self.shown, self.solid())
    }

    pub fn solid(&self) -> f32 {
        self.solid.map_or(0.0, |s| s.even())
    }

    fn goal(&self) -> Option<Rect> {
        self.glide.map(|g| g.goal())
    }

    pub fn rect(&self) -> Option<Rect> {
        self.glide.map(|g| g.rect())
    }

    /// The window is let go: the place that it takes now. Nothing of the frame is left.
    pub fn take(&mut self) -> Option<(Tile, Rect)> {
        let last = std::mem::take(self);
        last.shown.zip(last.goal())
    }
}

/// Room around the frame for its shadow, in points.
const MARGIN: f32 = 14.0;

/// The part of the screen for the picture of a frame.
pub fn window(frame: Rect, k: f32) -> Rect {
    let r = frame.grow((MARGIN * k).round());
    Rect::new(r.x.round(), r.y.round(), r.w.round(), r.h.round())
}

/// Draws the frame on a canvas that covers `window()`: a light line with round corners and a breath of white in it, so
/// that everything behind can still be read.
pub fn paint(c: &mut Canvas, frame: Rect, k: f32) {
    let win = window(frame, k);
    let r = frame.shift(-win.x, -win.y);
    // It is the same all along its edges: only a small one is really drawn, and then drawn out.
    let end = ((MARGIN + 13.0 + 6.0) * k).ceil() as i32;
    let small = 2 * end + 1;
    if c.w < small || c.h < small {
        c.clear();
        return draw(c, r, k);
    }
    let mut part = Canvas::new(small, small);
    draw(&mut part, Rect { w: r.w - (c.w - small) as f32, h: r.h - (c.h - small) as f32, ..r }, k);
    let (e, w, h) = (end as usize, c.w as usize, c.h);
    for y in 0..h {
        let from = if y < end { y } else { (y - (h - small)).max(end) };
        if y > end && from == end {
            let above = (y as usize - 1) * w;
            c.px.copy_within(above..above + w, y as usize * w);
            continue;
        }
        let (from, to) = (&part.px[(from * small) as usize..][..small as usize], &mut c.px[y as usize * w..][..w]);
        to[..e].copy_from_slice(&from[..e]);
        to[e..w - e].fill(from[e]);
        to[w - e..].copy_from_slice(&from[e + 1..]);
    }
}

fn draw(c: &mut Canvas, frame: Rect, k: f32) {
    let (r, radius) = (frame.grow(-1.5 * k), 13.0 * k);
    c.shadow(r, radius, 10.0 * k, 2.0 * k, 0.30);
    c.fill(r, radius, Rgba::WHITE.alpha(0.09));
    c.stroke(r, radius, 1.6 * k, Rgba::WHITE.alpha(0.82));
}

/// A window that leaves its place gets the size back that it had before, around the pointer that holds it.
#[derive(Clone, Copy, Debug)]
pub struct Release {
    size: [Spring; 2],
    to: (f32, f32),
    /// Where the pointer has it: the part of its width, and the pixels from its top.
    part: f32,
    down: f32,
}

impl Release {
    pub fn new(place: Rect, size: (f32, f32), pointer: (f32, f32)) -> Release {
        let part = ((pointer.0 - place.x) / place.w.max(1.0)).clamp(0.0, 1.0);
        Release { size: [place.w, place.h].map(|v| Spring::at(v / UNIT)), to: size, part, down: pointer.1 - place.y }
    }

    /// Another size, for example because there are more pixels to a point where it is now.
    pub fn turn(&mut self, size: (f32, f32)) {
        self.to = size;
    }

    /// All of it, now and at the end.
    pub fn scale(&mut self, k: f32) {
        self.size.iter_mut().for_each(|s| s.value *= k);
        (self.to, self.down) = ((self.to.0 * k, self.to.1 * k), self.down * k);
    }

    /// Where it is in the end, if the pointer stays there.
    pub fn end(&self, pointer: (f32, f32)) -> Rect {
        Rect::new(pointer.0 - self.part * self.to.0, pointer.1 - self.down, self.to.0, self.to.1)
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let response = 2.0 * std::f32::consts::PI / FAST;
        self.size[0].step(self.to.0 / UNIT, response, dt) | self.size[1].step(self.to.1 / UNIT, response, dt)
    }

    pub fn rect(&self, pointer: (f32, f32)) -> Rect {
        let (w, h) = (self.size[0].value * UNIT, self.size[1].value * UNIT);
        Rect::new(pointer.0 - self.part * w, pointer.1 - self.down, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 144.0;

    /// The main display of a desktop with another one to its right.
    fn display() -> Display {
        Display { whole: Rect::new(0.0, 0.0, 3840.0, 2160.0), room: Rect::new(0.0, 39.0, 3840.0, 1999.0), k: 1.5, open: (false, true) }
    }

    #[test]
    fn edges_and_corners_have_their_places() {
        let d = display();
        for (p, tile) in [
            ((0.0, 1000.0), Some(Tile::Left)),
            ((3.0, 1000.0), Some(Tile::Left)),
            ((6.0, 1000.0), None),
            ((3839.0, 1000.0), Some(Tile::Right)),
            ((3825.0, 1000.0), Some(Tile::Right)),
            ((3800.0, 1000.0), None),
            ((1900.0, 0.0), Some(Tile::Fill)),
            ((1900.0, 38.0), Some(Tile::Fill)),
            ((1900.0, 40.0), None),
            ((1900.0, 2159.0), None),
            ((3.0, 2154.0), Some(Tile::BottomLeft)),
            ((0.0, 0.0), Some(Tile::TopLeft)),
            ((0.0, 200.0), Some(Tile::TopLeft)),
            ((200.0, 0.0), Some(Tile::TopLeft)),
            ((3839.0, 10.0), Some(Tile::TopRight)),
            ((0.0, 2159.0), Some(Tile::BottomLeft)),
            ((0.0, 2000.0), Some(Tile::BottomLeft)),
            ((300.0, 2159.0), Some(Tile::BottomLeft)),
            ((3839.0, 2159.0), Some(Tile::BottomRight)),
            ((3900.0, 1000.0), None),
        ] {
            assert_eq!(zone(p, &d), tile, "{p:?}");
        }
        // Without a menu bar the upper edge is only the edge itself.
        let other = Display { whole: Rect::new(3840.0, 0.0, 2560.0, 1440.0), room: Rect::new(3840.0, 0.0, 2560.0, 1440.0), k: 1.25, open: (true, false) };
        assert_eq!((zone((5000.0, 0.0), &other), zone((5000.0, 5.0), &other)), (Some(Tile::Fill), None));
        assert_eq!((zone((3850.0, 700.0), &other), zone((6399.0, 700.0), &other)), (Some(Tile::Left), Some(Tile::Right)));
    }

    fn place(tile: Tile) -> (Tile, Rect) {
        (tile, tile.rect(display().room, (0.0, 0.0)))
    }

    fn run(f: &mut Frame, zone: Option<(Tile, Rect)>, seconds: f32) {
        (0..(seconds / FRAME).round() as i32).for_each(|_| {
            f.step(zone, FRAME);
        });
    }

    #[test]
    fn the_frame_waits_shows_in_its_place_and_fades() {
        let mut f = Frame::default();
        run(&mut f, Some(place(Tile::BottomLeft)), 0.18);
        assert_eq!((f.solid(), f.take()), (0.0, None), "too quick to be meant");
        run(&mut f, Some(place(Tile::BottomLeft)), 0.21);
        // Scene "Слева внизу": dim, brighter, distinct and full within an eighth of a second, always in the same place.
        for (t, solid) in [(0.042, 0.33), (0.083, 0.67), (0.125, 1.0)] {
            let mut f = Frame { solid: Some(Ramp::at(0.0)), shown: Some(Tile::BottomLeft), glide: f.glide, waiting: None };
            run(&mut f, Some(place(Tile::BottomLeft)), t);
            assert!((f.solid() - solid).abs() < 0.08, "at {t}: {}", f.solid());
            let away = edges_of(f.rect().unwrap()).into_iter().zip(edges_of(place(Tile::BottomLeft).1)).map(|(a, b)| (a - b).abs());
            assert!(away.fold(0.0, f32::max) < 0.01);
        }
        run(&mut f, Some(place(Tile::BottomLeft)), 0.2);
        // Away from the edge it pales, and coming back at once brings it back without waiting.
        run(&mut f, None, 0.05);
        assert!(f.solid() > 0.5 && f.shown.is_none());
        run(&mut f, Some(place(Tile::BottomLeft)), 0.1);
        assert_eq!((f.solid(), f.shown), (1.0, Some(Tile::BottomLeft)));
        run(&mut f, None, 0.17);
        assert_eq!((f.solid(), f.rect()), (0.0, None));
        assert!(!f.step(None, FRAME), "then nothing is to be drawn any more");
    }

    #[test]
    fn from_an_edge_into_its_corner_the_frame_only_shrinks() {
        let mut f = Frame::default();
        run(&mut f, Some(place(Tile::Right)), 0.5);
        run(&mut f, Some(place(Tile::TopRight)), 0.05);
        let r = f.rect().unwrap();
        assert!(f.solid() == 1.0 && r.x == place(Tile::Right).1.x);
        assert!(r.h < place(Tile::Right).1.h - 100.0 && r.h > place(Tile::TopRight).1.h + 100.0, "{r:?}");
        run(&mut f, Some(place(Tile::TopRight)), 0.4);
        assert!((f.rect().unwrap().h - place(Tile::TopRight).1.h).abs() < 0.6);
        assert_eq!(f.take(), Some(place(Tile::TopRight)));
        assert_eq!((f.solid(), f.rect()), (0.0, None), "it is gone at once");
    }

    #[test]
    fn a_window_gets_into_its_place_as_on_a_mac() {
        // Scene "Верхний правый угол", the left and the lower edge of Safari: seconds since the first picture without the
        // frame. The button was let go up to 42 ms before the first of them.
        let (from, to) = (Rect::new(483.0, 10.0, 418.0, 386.0), Rect::new(418.0, 10.0, 418.0, 231.0));
        for (t, x, bottom) in [(0.028, 466.0, 356.0), (0.070, 433.0, 276.0), (0.111, 428.0, 265.0), (0.153, 421.0, 247.0), (0.195, 419.0, 243.0), (0.236, 418.0, 241.0)] {
            let mut g = Glide::new(from, to);
            (0..(t * 1000.0) as i32).for_each(|_| {
                g.step(0.001);
            });
            let r = g.rect();
            assert!((r.x - x).abs() / 65.0 < 0.12 && (r.bottom() - bottom).abs() / 155.0 < 0.12, "at {t}: {r:?}");
        }
    }

    #[test]
    fn a_window_that_leaves_its_place_grows_around_the_pointer() {
        // Scene "Safari выходит из правой четверти": the height grows from 231 to 386.
        let tile = Rect::new(418.0, 10.0, 418.0, 231.0);
        let mut r = Release::new(tile, (600.0, 386.0), (780.0, 20.0));
        assert_eq!(r.rect((780.0, 20.0)), tile);
        for (t, h) in [(0.050f32, 337.0f32), (0.092, 361.0), (0.134, 374.0), (0.176, 381.0)] {
            let mut r = r;
            (0..(t * 1000.0) as i32).for_each(|_| {
                r.step(0.001);
            });
            assert!((r.rect((0.0, 0.0)).h - h).abs() / 155.0 < 0.20, "at {t}: {}", r.rect((0.0, 0.0)).h);
        }
        (0..400).for_each(|_| {
            r.step(0.001);
        });
        let end = r.rect((500.0, 100.0));
        assert!((end.w - 600.0).abs() < 0.6 && (end.y - 90.0).abs() < 0.1);
        assert!(((500.0 - end.x) / end.w - (780.0 - 418.0) / 418.0).abs() < 0.001, "the pointer keeps its part of the title");
    }

    #[test]
    fn the_frame_lets_everything_behind_be_read() {
        let frame = Rect::new(100.0, 50.0, 400.0, 300.0);
        let win = window(frame, 1.5);
        let mut c = Canvas::new(win.w as i32, win.h as i32);
        paint(&mut c, frame, 1.5);
        let at = |x: f32, y: f32| c.px[((y - win.y) as i32 * c.w + (x - win.x) as i32) as usize];
        assert!((20..40).contains(&at(300.0, 200.0)[3]), "{:?}", at(300.0, 200.0));
        assert!((0..8).any(|i| at(100.0 + i as f32, 200.0)[3] > 180), "a line at the edge");
        assert!(at(101.0, 51.0)[3] < 90, "the corners are round");
        // Drawn out or drawn as it is, it is the same.
        let mut whole = Canvas::new(c.w, c.h);
        draw(&mut whole, frame.shift(-win.x, -win.y), 1.5);
        let most = c.px.iter().zip(&whole.px).flat_map(|(a, b)| (0..4).map(move |i| a[i].abs_diff(b[i]))).max();
        assert!(most.unwrap() <= 1, "{most:?}");
    }
}
