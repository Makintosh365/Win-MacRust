//! The three buttons of a Mac over those that a window has at its right. The window belongs to some program, so its own
//! buttons are covered by a ground in the colours of its title, and each of ours lies where Windows has the one that does
//! the same: yellow, green and, in the corner, red.

use super::lights::{self, Lights};
use crate::gfx::canvas::{Canvas, Rect, Rgba};

/// From the edge of the window to the middle of the first button and from there to the next: 33, 79 and 125 of 2 pixels
/// each, at the other side (scene 138).
const FIRST: f32 = 16.5;
const STEP: f32 = 23.0;
const LIGHT: f32 = 14.0;
/// So much room all three need.
const ALL: f32 = FIRST + 2.0 * STEP + LIGHT * 0.5 + 5.0;

/// The row of the title that lends its colours: below the thin line around the window.
pub const SAMPLE: f32 = 2.0;
/// The ground begins below that row, and stays away from the round corner of the window.
const TOP: f32 = 3.4;
const SIDE: f32 = 2.0;
/// The last columns of the row may be outside of the round corner.
const ROUND: f32 = 5.0;

/// How long a window gets to appear before its buttons do, and how long those take.
pub const LATER: f32 = 0.18;
pub const APPEAR: f32 = 0.12;

/// The upper right corner of a window, as large as the buttons it has there, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub w: f32,
    pub h: f32,
}

impl Zone {
    /// `None` for what cannot be the buttons of a window.
    pub fn new(w: f32, h: f32) -> Option<Zone> {
        ((24.0..240.0).contains(&w) && (17.0..64.0).contains(&h)).then_some(Zone { w, h })
    }

    /// Where the button lies that closes, minimizes or enlarges. A window that can only be closed has only one.
    pub fn button(self, i: usize) -> Option<Rect> {
        let from_last = [0.0, 2.0, 1.0][i];
        let x = self.w - FIRST - from_last * STEP;
        (i == 0 || self.w >= ALL).then(|| Rect::new(x - LIGHT * 0.5, (self.h - LIGHT) * 0.5, LIGHT, LIGHT))
    }

    /// The button at a point of the corner.
    pub fn hit(self, x: f32, y: f32) -> Option<usize> {
        (0..3).find(|i| self.button(*i).is_some_and(|r| (x - r.cx()).hypot(y - r.cy()) <= LIGHT * 0.5 + 1.0))
    }

    /// Whether a point is among the buttons, where all of them show their signs.
    pub fn is_among(self, x: f32, y: f32) -> bool {
        x > self.w - ALL && x < self.w && y > 0.0 && y < self.h
    }

    fn ground(self) -> Rect {
        Rect::new(0.0, TOP, self.w - SIDE, self.h - TOP)
    }

    /// In whole pixels.
    pub fn size(self, k: f32) -> (i32, i32) {
        ((self.w * k).ceil() as i32, (self.h * k).ceil() as i32)
    }
}

/// How large the part of a window is in which `find` looks.
pub const SEARCH: (f32, f32) = (200.0, 52.0);

/// Many programs draw their buttons themselves and tell nobody where. This looks for them on a picture of the upper right
/// corner of a window, `w` pixels wide: a cross, a square and a line, one as far from the next as that from the last.
pub fn find(px: &[[u8; 4]], w: usize, k: f32) -> Option<Zone> {
    let (h, base) = (px.len() / w.max(1), (SAMPLE * k) as usize);
    let end = w.saturating_sub((ROUND * k) as usize);
    let differs = |x: usize, y: usize| (0..3).any(|c| px[y * w + x][c].abs_diff(px[base * w + x][c]) > 40);
    let mut seen = vec![false; px.len()];
    // Left, top, right and bottom of everything on the title, in points.
    let mut things: Vec<[f32; 4]> = Vec::new();
    for start in (base + 1) * w..h * w {
        if seen[start] || start % w >= end || !differs(start % w, start / w) {
            continue;
        }
        let (mut todo, mut b) = (vec![start], [w, h, 0, 0]);
        seen[start] = true;
        while let Some(i) = todo.pop() {
            let (x, y) = (i % w, i / w);
            b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            // Thin lines may have small gaps.
            for ny in y.saturating_sub(2).max(base + 1)..(y + 3).min(h) {
                for nx in x.saturating_sub(2)..(x + 3).min(end) {
                    if !seen[ny * w + nx] && differs(nx, ny) {
                        seen[ny * w + nx] = true;
                        todo.push(ny * w + nx);
                    }
                }
            }
        }
        things.push(b.map(|v| v as f32 / k));
    }
    let size = |t: &[f32; 4]| (t[2] - t[0], t[3] - t[1]);
    let middle = |t: &[f32; 4]| ((t[0] + t[2]) * 0.5, (t[1] + t[3]) * 0.5);
    let is_sign = |t: &[f32; 4]| (5.0..19.0).contains(&size(t).0) && (5.0..19.0).contains(&size(t).1);
    let all = w as f32 / k;
    let mut found: Vec<(f32, Zone)> = Vec::new();
    for cross in things.iter().filter(|t| is_sign(t) && middle(t).0 > all - 42.0 && (size(t).0 - size(t).1).abs() < 4.0) {
        let (cx, cy) = middle(cross);
        for square in things.iter().filter(|t| is_sign(t) && (middle(t).1 - cy).abs() < 3.0) {
            let step = cx - middle(square).0;
            let line = things.iter().find(|t| {
                let (x, y) = middle(t);
                (5.0..19.0).contains(&size(t).0) && size(t).1 < 6.0 && (cx - x - 2.0 * step).abs() < 3.0 && (y - cy).abs() < 8.0
            });
            if let Some(l) = line.filter(|_| (20.0..60.0).contains(&step))
                && let Some(z) = Zone::new(all - middle(l).0 + step * 0.5, cy * 2.0)
            {
                found.push((cy, z));
            }
        }
    }
    found.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub lights: Lights,
    /// The window has the keyboard. The others have grey buttons (scene 138).
    pub active: bool,
    /// The pointer is on them: all three have colours and signs, also those of a window that lies behind (scene 145).
    pub hot: bool,
    pub down: Option<usize>,
}

fn is_dark(row: &[[u8; 4]]) -> bool {
    let sum: f32 = row.iter().map(|p| p[0] as f32 * 0.114 + p[1] as f32 * 0.587 + p[2] as f32 * 0.299).sum();
    sum < 127.0 * row.len() as f32
}

/// So much of the title to the left of the corner is on the picture for `ground_row` too.
pub const BESIDE: f32 = 4.0;

/// The colours of the ground, from a picture of the corner and what is beside it, `w` pixels wide.
pub fn ground_row(px: &[[u8; 4]], w: usize, k: f32) -> Vec<[u8; 4]> {
    let (left, first) = ((BESIDE * k) as usize, (SAMPLE * k) as usize * w);
    let mut row = px[first + left..first + w].to_vec();
    let end = row.len().saturating_sub((ROUND * k).ceil() as usize).max(1);
    let last = row[end - 1];
    row[end..].fill(last);
    // Something may lie along the edge of the display, such as the line that says that the screen is being recorded. Then
    // the title has another colour than its uppermost row.
    let middle = |c: usize, all: &mut dyn Iterator<Item = [u8; 4]>| {
        let mut v: Vec<u8> = all.map(|p| p[c]).collect();
        v.sort_unstable();
        v[v.len() / 2]
    };
    let title = [0, 1, 2].map(|c| middle(c, &mut px.chunks_exact(w).skip((TOP * k) as usize).flat_map(|r| r[..left - 1].iter().copied())));
    let upper = [0, 1, 2].map(|c| middle(c, &mut row.iter().copied()));
    if (0..3).any(|c| title[c].abs_diff(upper[c]) > 20) {
        row.fill([title[0], title[1], title[2], 255]);
    }
    row
}

/// `row` is a row of the title right above the ground, as wide as the canvas.
pub fn paint(c: &mut Canvas, look: &Look, zone: Zone, row: &[[u8; 4]], k: f32) {
    // Nearly nothing, but it catches the mouse: nobody wants to hit a button that cannot be seen.
    c.px.fill([0, 0, 0, 1]);
    let r = zone.ground().scale(k);
    let mut ground = Canvas::new(c.w, c.h);
    ground.fill(r, 5.0 * k, Rgba::WHITE);
    for ((p, g), t) in c.px.iter_mut().zip(&ground.px).zip(row.iter().cycle()) {
        let a = g[3] as u32;
        if a > 0 {
            *p = [0, 1, 2, 3].map(|n| if n == 3 { a as u8 } else { (t[n] as u32 * a / 255) as u8 });
        }
    }
    paint_buttons(c, look, zone, row, k);
}

/// The same as a solid picture, for a picture of the window. It has to lie that far from the right edge and the upper one.
pub fn stamp(lights: Lights, zone: Zone, row: &[[u8; 4]], k: f32) -> (Canvas, i32, i32) {
    let (w, h) = zone.size(k);
    let mut c = Canvas::new(w, h);
    c.px.iter_mut().zip(row.iter().cycle()).for_each(|(p, t)| *p = [t[0], t[1], t[2], 255]);
    paint_buttons(&mut c, &Look { lights, active: true, hot: false, down: None }, zone, row, k);
    let (side, top) = ((SIDE * k).ceil() as i32, (TOP * k).ceil() as i32);
    let mut part = Canvas::new(w - side, h - top);
    for (to, from) in part.px.chunks_mut((w - side) as usize).zip(c.px.chunks(w as usize).skip(top as usize)) {
        to.copy_from_slice(&from[..(w - side) as usize]);
    }
    (part, side, top)
}

fn paint_buttons(c: &mut Canvas, look: &Look, zone: Zone, row: &[[u8; 4]], k: f32) {
    let grey = Rgba::hex(if is_dark(row) { 0x4a4a4c } else { 0xc6c6c9 });
    for i in 0..3 {
        let Some(r) = zone.button(i).map(|r| r.scale(k)) else { continue };
        let alive = look.lights.alive(i);
        c.fill(r, r.h * 0.5, if alive && (look.active || look.hot) { lights::colour(i, look.down == Some(i)) } else { grey });
        if alive && look.hot {
            lights::sign(i, look.lights.full).draw(c, r.cx(), r.cy(), k * 0.92, Rgba::BLACK.alpha(0.55));
        }
    }
}

/// How solid the buttons are this long after their window has appeared.
pub fn solid(t: f32) -> f32 {
    ((t - LATER) / APPEAR).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: Lights = Lights { close: true, minimize: true, zoom: true, full: false };
    /// What Windows has on a window of its own: 220 x 44 pixels at 150 %.
    const USUAL: Zone = Zone { w: 146.7, h: 29.3 };

    fn painted(look: Look, zone: Zone, colour: [u8; 3], k: f32) -> Canvas {
        let (w, h) = zone.size(k);
        let mut c = Canvas::new(w, h);
        paint(&mut c, &look, zone, &vec![[colour[0], colour[1], colour[2], 255]; w as usize], k);
        c
    }

    fn at(c: &Canvas, (x, y): (f32, f32), k: f32) -> [u8; 4] {
        c.px[(y * k) as usize * c.w as usize + (x * k) as usize]
    }

    /// A place in a button beside its sign.
    fn side(zone: Zone, i: usize) -> (f32, f32) {
        let r = zone.button(i).unwrap();
        (r.x + 1.8, r.cy())
    }

    #[test]
    fn they_are_as_far_from_the_edge_as_on_a_mac_and_in_the_order_of_windows() {
        let from_edge = |i: usize| USUAL.w - USUAL.button(i).unwrap().cx();
        let all = [1, 2, 0].map(from_edge);
        for (a, b) in all.iter().zip([62.5, 39.5, 16.5]) {
            assert!((a - b).abs() < 0.01, "{all:?}");
        }
        assert!((USUAL.button(0).unwrap().cy() - USUAL.h * 0.5).abs() < 0.01);
    }

    #[test]
    fn a_window_that_can_only_be_closed_has_one_button() {
        let z = Zone::new(47.0, 29.0).unwrap();
        assert!(z.button(0).is_some_and(|r| r.x > 0.0) && z.button(1).is_none() && z.button(2).is_none());
        assert_eq!((Zone::new(0.0, 29.0), Zone::new(146.0, 0.0), Zone::new(146.0, 300.0)), (None, None, None));
    }

    #[test]
    fn a_window_behind_has_grey_ones_until_the_pointer_comes() {
        let look = Look { lights: LIVE, ..Look::default() };
        let grey = painted(look, USUAL, [30; 3], 1.5);
        assert!((0..3).all(|i| at(&grey, side(USUAL, i), 1.5) == [0x4c, 0x4a, 0x4a, 255]));
        for look in [Look { hot: true, ..look }, Look { active: true, ..look }] {
            let c = painted(look, USUAL, [30; 3], 1.5);
            for i in 0..3 {
                let [b, g, r, _] = at(&c, side(USUAL, i), 1.5).map(u32::from);
                assert_eq!(r << 16 | g << 8 | b, lights::COLOURS[i]);
            }
        }
    }

    #[test]
    fn only_the_button_that_is_held_gets_dark_and_a_dead_one_shows_nothing() {
        let look = Look { lights: LIVE, active: true, hot: true, down: None };
        let paint = |l: Look| painted(l, USUAL, [240; 3], 2.0);
        let (free, held) = (paint(look), paint(Look { down: Some(0), ..look }));
        let of = |c: &Canvas, i: usize| at(c, side(USUAL, i), 2.0);
        assert!(of(&held, 0)[2] < 190 && of(&free, 0)[2] == 255);
        assert!((1..3).all(|i| of(&held, i) == of(&free, i)));
        let dead = paint(Look { lights: Lights { minimize: false, ..LIVE }, ..look });
        let r = USUAL.button(1).unwrap();
        assert_eq!(at(&dead, (r.cx(), r.cy()), 2.0), of(&dead, 1));
    }

    #[test]
    fn nothing_of_the_old_buttons_is_seen_or_can_be_hit() {
        // Also in the low title of a maximized window.
        for zone in [USUAL, Zone { h: 22.0, ..USUAL }] {
            let c = painted(Look { lights: LIVE, ..Look::default() }, zone, [10, 90, 200], 1.5);
            assert!(c.px.iter().all(|p| p[3] > 0), "the mouse goes through somewhere");
            // The signs of Windows are 10 points large and in the middle of a third each.
            for third in 0..3 {
                let cx = zone.w / 3.0 * (third as f32 + 0.5);
                for (dx, dy) in [(-5.5, -5.5), (5.5, -5.5), (-5.5, 5.5), (5.5, 5.5), (0.0, 0.0)] {
                    assert_eq!(at(&c, (cx + dx, zone.h * 0.5 + dy), 1.5)[3], 255, "{zone:?} {third}");
                }
            }
            assert_eq!(at(&c, (10.0, zone.h * 0.5), 1.5), [10, 90, 200, 255]);
        }
    }

    #[test]
    fn the_ground_never_sees_itself() {
        for k in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5] {
            let c = painted(Look { lights: LIVE, active: true, ..Look::default() }, USUAL, [200; 3], k);
            let row = (SAMPLE * k) as usize * c.w as usize;
            assert!(c.px[row..row + c.w as usize].iter().all(|p| p[3] <= 1), "at {k}");
        }
    }

    #[test]
    fn what_is_beyond_the_round_corner_is_no_colour_of_the_title() {
        let mut px = vec![[30, 30, 30, 255]; 226 * 44];
        px.chunks_mut(226).for_each(|r| r[220..].fill([250, 0, 0, 255]));
        let row = ground_row(&px, 226, 1.5);
        assert_eq!(row.len(), 220);
        assert!(row.iter().all(|p| *p == [30, 30, 30, 255]));
    }

    #[test]
    fn a_line_along_the_edge_of_the_display_is_no_title() {
        let mut px: Vec<[u8; 4]> = (0..226 * 44).map(|i| [30 + (i % 226 / 40) as u8, 30, 30, 255]).collect();
        assert_eq!(ground_row(&px, 226, 1.5)[..160], px[6..166], "its own colours, with all their shades");
        px[..226 * 5].fill([63, 97, 198, 255]);
        assert!(ground_row(&px, 226, 1.5).iter().all(|p| *p == [30, 30, 30, 255]));
    }

    #[test]
    fn what_flies_into_the_dock_has_its_buttons() {
        for k in [1.0, 1.5] {
            let row = vec![[40, 30, 20, 255]; USUAL.size(k).0 as usize];
            let (c, right, top) = stamp(LIVE, USUAL, &row, k);
            assert_eq!(c.px.len(), (c.w * c.h) as usize);
            assert!(c.px.iter().all(|p| p[3] == 255), "nothing behind it may be seen");
            assert_eq!(c.w + right, USUAL.size(k).0);
            let (x, y) = side(USUAL, 0);
            let red = c.px[((y * k) as i32 - top) as usize * c.w as usize + (x * k) as usize];
            assert_eq!([red[2], red[1], red[0]], [0xff, 0x51, 0x58]);
        }
    }

    /// The corner of a window whose signs are so far apart, with the middle of the cross so far from the edge.
    fn corner(k: f32, step: f32, edge: f32, cy: f32, ink: u8, title: u8) -> (Vec<[u8; 4]>, usize) {
        let (w, h) = ((SEARCH.0 * k) as usize, (SEARCH.1 * k) as usize);
        let mut px = vec![[title, title, title, 255]; w * h];
        let mut dot = |x: f32, y: f32| px[(y * k) as usize * w + (x * k) as usize] = [ink, ink, ink, 255];
        let cx = SEARCH.0 - edge;
        for i in 0..100 {
            let t = i as f32 / 10.0 - 5.0;
            dot(cx + t, cy + t);
            dot(cx + t, cy - t);
            [(t, -5.0), (t, 4.9), (-5.0, t), (4.9, t)].iter().for_each(|(x, y)| dot(cx - step + x, cy + y));
            dot(cx - 2.0 * step + t, cy);
        }
        (px, w)
    }

    #[test]
    fn buttons_that_a_program_draws_itself_are_found() {
        for (k, step, edge, cy, ink, title) in [(1.5, 46.0, 23.0, 14.7, 255, 32), (1.0, 46.0, 23.0, 16.0, 0, 243), (1.5, 28.0, 16.0, 11.0, 150, 30), (2.0, 46.0, 23.0, 20.0, 110, 32)] {
            let (mut px, w) = corner(k, step, edge, cy, ink, title);
            let z = find(&px, w, k).unwrap_or_else(|| panic!("nothing found at {k}, {step}"));
            assert!((z.w - (edge + 2.5 * step)).abs() < 1.5 && (z.h - 2.0 * cy).abs() < 1.5, "{z:?} at {k}, {step}, {cy}");
            // What the window shows under its title has nothing to do with it.
            let below = ((cy + 13.0) * k) as usize * w;
            px[below..].iter_mut().enumerate().for_each(|(i, p)| *p = [(i * 7 % 256) as u8, (i % w) as u8, 90, 255]);
            assert_eq!(find(&px, w, k), Some(z));
        }
    }

    #[test]
    fn other_things_in_a_title_are_no_buttons() {
        let (px, w) = corner(1.5, 46.0, 23.0, 16.0, 255, 32);
        // Without the line at the left, and with nothing at all.
        let mut two = px.clone();
        two.chunks_mut(w).for_each(|r| r[..150].fill([32, 32, 32, 255]));
        assert_eq!(find(&two, w, 1.5), None);
        assert_eq!(find(&vec![[32, 32, 32, 255]; px.len()], w, 1.5), None);
    }

    #[test]
    fn between_the_buttons_there_is_none() {
        let middle = |i: usize| USUAL.button(i).map(|r| (r.cx(), r.cy())).unwrap();
        assert_eq!([0, 1, 2].map(|i| USUAL.hit(middle(i).0, middle(i).1)), [Some(0), Some(1), Some(2)]);
        assert_eq!(USUAL.hit((middle(0).0 + middle(2).0) * 0.5, USUAL.h * 0.5), None);
        assert!(USUAL.is_among((middle(0).0 + middle(2).0) * 0.5, 10.0) && !USUAL.is_among(20.0, 10.0));
    }

    #[test]
    fn they_come_after_their_window() {
        assert_eq!((solid(0.0), solid(LATER), solid(LATER + APPEAR)), (0.0, 0.0, 1.0));
    }
}
