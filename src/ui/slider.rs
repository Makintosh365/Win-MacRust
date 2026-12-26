//! The slider of macOS 26. At rest a white knob hides the track; as soon as it is held it turns to glass, grows, and what
//! is filled of the track shows through it.
//!
//! All of it is taken from a recording of an `NSSlider` with two pixels to a point (scenes 218 to 223): the knob is 40 by
//! 32 of them and 48 by 40 while it is held, the track is 12 high. In Control Center (scene 110) both are smaller.

use crate::gfx::canvas::{Canvas, Rect, Rgba, Shape};

/// How long the knob takes to turn to glass, quickly at first, and to turn back, evenly.
const GRASP: f32 = 0.15;
const LOOSEN: f32 = 0.12;
/// While it is glass it is larger. That comes a little later than the glass and goes a little sooner.
const LAG: f32 = 1.55;

/// The sizes of a slider, in points.
#[derive(Clone, Copy, Debug)]
pub struct Form {
    /// The height of the track, and the knob at rest and while it is held.
    pub track: f32,
    pub knob: (f32, f32),
    pub held: (f32, f32),
}

/// The one in windows, and the one in Control Center.
pub const WINDOW: Form = Form { track: 6.0, knob: (20.0, 16.0), held: (24.0, 20.0) };
pub const CONTROL: Form = Form { track: 4.0, knob: (17.9, 14.0), held: (21.9, 16.7) };

impl Form {
    /// The middle of the knob on a track from `a` to `b`. At rest it never sticks out at the ends.
    pub fn middle(&self, (a, b): (f32, f32), value: f32) -> f32 {
        a + self.knob.0 * 0.5 + (b - a - self.knob.0).max(0.0) * value.clamp(0.0, 1.0)
    }

    /// The value with which the middle of the knob is at `x`.
    pub fn value(&self, (a, b): (f32, f32), x: f32) -> f32 {
        ((x - a - self.knob.0 * 0.5) / (b - a - self.knob.0).max(1.0)).clamp(0.0, 1.0)
    }

    /// How far from the middle of the knob it was taken, for a press at `x`. Next to the knob that is nothing: there it
    /// comes to the pointer.
    pub fn taken(&self, track: (f32, f32), value: f32, x: f32) -> f32 {
        let off = x - self.middle(track, value);
        if off.abs() <= self.knob.0 * 0.5 { off } else { 0.0 }
    }
}

/// How much of a knob is glass, from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grip {
    glass: f32,
}

impl Grip {
    /// White, as it is when nobody touches it.
    pub const STILL: Grip = Grip { glass: 0.0 };

    /// Returns whether it changed.
    pub fn step(&mut self, held: bool, dt: f32) -> bool {
        let before = self.glass;
        self.glass = if held {
            let phase = (1.0 - (1.0 - before).max(0.0).sqrt() + dt / GRASP).min(1.0);
            1.0 - (1.0 - phase) * (1.0 - phase)
        } else {
            (before - dt / LOOSEN).max(0.0)
        };
        self.glass != before
    }

    pub fn glass(&self) -> f32 {
        self.glass
    }

    fn size(&self, f: &Form) -> (f32, f32) {
        let part = self.glass.powf(LAG);
        (f.knob.0 + (f.held.0 - f.knob.0) * part, f.knob.1 + (f.held.1 - f.knob.1) * part)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Colours {
    /// The track, and the part of it that is filled.
    pub groove: Rgba,
    pub fill: Rgba,
}

/// Draws a slider. `ends` and `y` are the ends and the middle of its track in pixels, `there` is how much of the knob can
/// be seen: in Control Center it is only there while the pointer is.
#[allow(clippy::too_many_arguments)]
pub fn paint(c: &mut Canvas, form: &Form, ends: (f32, f32), y: f32, value: f32, grip: Grip, there: f32, colours: Colours, k: f32) {
    let (a, b) = ends;
    let (h, value) = (form.track * k, value.clamp(0.0, 1.0));
    let track = |to: f32| Rect::new(a, y - h * 0.5, to - a, h);
    c.fill(track(b), h * 0.5, colours.groove);
    // The end of what is filled lies under the middle of the knob, but at both ends of the track it reaches those.
    let end = a + (b - a) * value;
    if end - a > 0.5 {
        c.fill(track(end), (h * 0.5).min((end - a) * 0.5), colours.fill);
    }
    if there <= 0.01 {
        return;
    }
    let points = Form { knob: (form.knob.0 * k, form.knob.1 * k), ..*form };
    let ((w, high), x) = (grip.size(form), points.middle(ends, value));
    let knob = Rect::new(x - w * k * 0.5, y - high * k * 0.5, w * k, high * k);
    lens(c, knob, grip.glass, there, k);
}

/// The knob itself: white at rest, and a lens over what is on the canvas already while it is held.
fn lens(c: &mut Canvas, r: Rect, glass: f32, there: f32, k: f32) {
    // The corners are not quite as round as half of the height would make them.
    let radius = r.h * 0.5;
    // Raised by the finger it throws its shadow further.
    c.shadow(r, radius, (2.2 + 5.0 * glass) * k, (0.6 + 3.2 * glass) * k, (0.09 + 0.03 * glass) * there);
    if glass <= 0.0 {
        return c.fill(r, radius, Rgba::WHITE.alpha(there));
    }
    let shape = Shape::new(r, radius);
    let (x0, y0, x1, y1) = c.span(r.grow(1.0));
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if w == 0 || h == 0 {
        return;
    }
    let under: Vec<[u8; 4]> = (y0..y1).flat_map(|y| c.row(y)[x0 as usize..x1 as usize].to_vec()).collect();
    let sample = |x: f32, y: f32| -> [f32; 4] {
        let (u, v) = ((x - x0 as f32 - 0.5).clamp(0.0, (w - 1) as f32), (y - y0 as f32 - 0.5).clamp(0.0, (h - 1) as f32));
        let (u0, v0) = (u as usize, v as usize);
        let (u1, v1) = ((u0 + 1).min(w - 1), (v0 + 1).min(h - 1));
        let (fu, fv) = (u - u0 as f32, v - v0 as f32);
        std::array::from_fn(|i| {
            let at = |u: usize, v: usize| under[v * w + u][i] as f32;
            let (p, q) = (at(u0, v0) + (at(u1, v0) - at(u0, v0)) * fu, at(u0, v1) + (at(u1, v1) - at(u0, v1)) * fu);
            p + (q - p) * fv
        })
    };
    // Towards its edge the glass shows what lies further inside: that carries the colour of the track around the outline.
    let (depth, bend) = (3.0 * k, r.h * 0.5);
    let line = (0.6 * k).max(1.0);
    for y in y0..y1 {
        for x in x0..x1 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (d, nx, ny) = shape.at(px, py);
            let cover = (0.5 - d).clamp(0.0, 1.0) * there;
            if cover <= 0.0 {
                continue;
            }
            let t = (1.0 + d / depth).clamp(0.0, 1.0);
            let push = bend * t * t * t * glass;
            let seen = sample(px - nx * push, py - ny * push);
            // A thin line where the light goes past: pale on the lower right, dark on the upper left.
            let ring = (1.0 + (d + 0.5) / line).clamp(0.0, 1.0) * glass;
            let facing = -(nx * 0.55 + ny * 0.835);
            let (light, shade) = (0.10 + 0.50 * ring * (-facing).max(0.0), 0.34 * ring * facing.max(0.0));
            let white = 1.0 - glass + light * glass;
            let old = under[(y - y0) as usize * w + (x - x0) as usize];
            c.row(y)[x as usize] = std::array::from_fn(|i| {
                let solid = if i == 3 { seen[3] + (255.0 - seen[3]) * white } else { (seen[i] * (1.0 - shade)) * (1.0 - white) + 255.0 * white };
                (old[i] as f32 + (solid - old[i] as f32) * cover + 0.5) as u8
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: Colours = Colours { groove: Rgba(0.87, 0.87, 0.87, 1.0), fill: Rgba(0.0, 0.42, 1.0, 1.0) };

    fn run(g: &mut Grip, held: bool, seconds: f32) {
        (0..(seconds * 1000.0).round() as usize).for_each(|_| {
            g.step(held, 0.001);
        });
    }

    /// The recorded slider at its own size: 400 pixels of track from the tenth one on, on white.
    fn drawn(value: f32, grip: Grip) -> Canvas {
        let mut c = Canvas::new(420, 80);
        c.px.fill([255; 4]);
        paint(&mut c, &WINDOW, (10.0, 410.0), 40.0, value, grip, 1.0, BLUE, 2.0);
        c
    }

    #[test]
    fn it_turns_to_glass_and_back_as_on_the_recording() {
        // How much of the blue under the knob was seen, by its red: frames 29 to 37, and 81 to 88 after it was let go.
        let (mut g, mut now) = (Grip::default(), 0.0);
        for (at, seen) in [(0.025, 0.308), (0.042, 0.504), (0.058, 0.66), (0.075, 0.705), (0.092, 0.835), (0.108, 0.90), (0.125, 0.98), (0.142, 1.0)] {
            run(&mut g, true, at - now);
            now = at;
            assert!((g.glass() - seen).abs() < 0.05, "at {at}: {}, seen {seen}", g.glass());
        }
        run(&mut g, true, 0.1);
        now = 0.0;
        for (at, seen) in [(0.017, 0.83), (0.034, 0.69), (0.050, 0.513), (0.075, 0.357), (0.092, 0.228), (0.109, 0.076), (0.125, 0.009)] {
            run(&mut g, false, at - now);
            now = at;
            assert!((g.glass() - seen).abs() < 0.08, "after {at}: {}, seen {seen}", g.glass());
        }
        assert!(!g.step(false, 0.01), "it rests");
    }

    #[test]
    fn it_grows_as_on_the_recording() {
        // How far its left edge had gone out, of the four pixels that it goes, in frames 30 to 38 and 81 to 87.
        let part = |g: &Grip| (g.size(&WINDOW).0 - 20.0) / 4.0;
        let (mut g, mut now) = (Grip::default(), 0.0);
        for (at, seen) in [(0.025, 0.25), (0.042, 0.41), (0.075, 0.57), (0.092, 0.72), (0.108, 0.87), (0.125, 0.92), (0.158, 0.98)] {
            run(&mut g, true, at - now);
            now = at;
            assert!((part(&g) - seen).abs() < 0.12, "at {at}: {}, seen {seen}", part(&g));
        }
        now = 0.0;
        for (at, seen) in [(0.017, 0.77), (0.034, 0.55), (0.050, 0.32), (0.075, 0.27), (0.092, 0.18), (0.109, 0.05)] {
            run(&mut g, false, at - now);
            now = at;
            assert!((part(&g) - seen).abs() < 0.12, "after {at}: {}, seen {seen}", part(&g));
        }
    }

    #[test]
    fn a_change_of_mind_is_no_jump() {
        let mut g = Grip::default();
        run(&mut g, true, 0.06);
        let here = g.glass();
        g.step(false, 0.001);
        g.step(true, 0.001);
        assert!((g.glass() - here).abs() < 0.02);
    }

    #[test]
    fn white_hides_the_track_and_glass_shows_it() {
        // In frame 20 the blue ends at the knob, in frame 39 it goes on to its middle and is still blue there.
        let at = |c: &Canvas, x: usize| c.px[40 * 420 + x];
        let white = drawn(0.5, Grip::default());
        assert!(at(&white, 200)[2] == 255 && at(&white, 188)[2] < 40 && at(&white, 232)[0] < 230, "{:?}", at(&white, 200));
        let glass = drawn(0.5, Grip { glass: 1.0 });
        let [b, _, r, _] = at(&glass, 200);
        assert!(r < 60 && b > 220, "red was 31 of 255 there: {:?}", at(&glass, 200));
        assert!(at(&glass, 222)[2].abs_diff(at(&glass, 222)[0]) < 12, "right of the middle it is grey");
        // The blue goes round the upper left of the outline.
        let edge = (0..24).map(|i| glass.px[(22 + i / 4) as usize * 420 + (190 + i % 8) as usize]).map(|p| p[0] as i32 - p[2] as i32).max().unwrap();
        assert!(edge > 90, "{edge}");
    }

    #[test]
    fn at_the_ends_it_stays_on_its_track() {
        // Frame 360: at rest the right edge of the knob is that of the track. Held (340) it goes 5 of 400 pixels further.
        let right = WINDOW.middle((0.0, 200.0), 1.0) + 10.0;
        assert_eq!(right, 200.0);
        let (w, _) = Grip { glass: 1.0 }.size(&WINDOW);
        assert!((WINDOW.middle((0.0, 200.0), 1.0) + w * 0.5 - 202.5).abs() < 0.6);
        for v in [0.0, 0.3, 1.0] {
            assert!((WINDOW.value((7.0, 207.0), WINDOW.middle((7.0, 207.0), v)) - v).abs() < 1e-5);
        }
        assert_eq!((WINDOW.value((0.0, 200.0), -50.0), WINDOW.value((0.0, 200.0), 500.0)), (0.0, 1.0));
    }

    #[test]
    fn it_is_taken_where_it_is_touched() {
        let track = (0.0, 200.0);
        let middle = WINDOW.middle(track, 0.5);
        assert_eq!(WINDOW.taken(track, 0.5, middle + 6.0), 6.0);
        assert_eq!(WINDOW.taken(track, 0.5, middle + 30.0), 0.0, "next to it the knob comes to the pointer");
    }

    #[test]
    fn nothing_is_drawn_outside_of_a_small_canvas() {
        let mut c = Canvas::new(20, 10);
        paint(&mut c, &CONTROL, (-30.0, 40.0), 4.0, 0.9, Grip { glass: 1.0 }, 1.0, BLUE, 2.0);
        paint(&mut c, &CONTROL, (100.0, 140.0), 40.0, 0.1, Grip { glass: 0.4 }, 0.5, BLUE, 2.0);
    }
}
