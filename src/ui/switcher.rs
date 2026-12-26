//! The switcher of programs: a row of icons on a sheet of glass for as long as Alt is held, and what its keys do.
//!
//! Sizes and times are those of scenes 178 to 180, a recording of macOS 26.2 with two pixels to a point.

use std::sync::Arc;

use crate::gfx::bitmap::{BODY, Bitmap};
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};

/// The place of one icon, the space between two and around them all. Frame 462: the panel is 1382 points wide for ten
/// icons that are 134 apart.
const CELL: f32 = 128.0;
const GAP: f32 = 6.0;
const EDGE: f32 = 24.0;
/// The tile of an icon in its place, and the light frame around the chosen one.
const ART: f32 = 104.0;
const FRAME: f32 = 120.0;
const FRAME_RADIUS: f32 = 33.0;
const RADIUS: f32 = 58.0;
/// From the lower edge of that frame to the middle of the name, and from there to the edge of the panel.
const NAME: f32 = 12.0;
const BELOW: f32 = 16.0;
const TEXT: f32 = 13.0;
/// Room on both sides of the panel. With more programs than fit all of it gets smaller, except for the name.
const SIDE: f32 = 28.0;
/// Room around the panel for its shadow.
const MARGIN: f32 = 40.0;
/// Keys that are let go sooner than this change programs without the panel. The recording begins later than that.
const DELAY: f32 = 0.15;
/// How long it takes to fade; it was there from one frame to the next.
const FADE: f32 = 0.175;
/// How far the panel blurs what is behind it.
pub const BLUR: f32 = 14.0;

#[derive(Clone)]
pub struct App {
    pub id: String,
    pub name: String,
    pub icon: Option<Arc<Bitmap>>,
}

/// The glass of the panel. In dark colours it follows what lies on both sides of its edge on frame 462; in light ones
/// there is no recording.
pub fn glass(dark: bool) -> Glass {
    Glass {
        bend: 20.0,
        depth: 14.0,
        saturation: 2.86,
        range: if dark { (0.141, 0.376) } else { (0.706, 0.941) },
        body: 0.85,
        limit: 1.0,
        rim: if dark { 0.34 } else { 0.85 },
        shadow: 0.16,
        shadow_blur: 20.0,
        shadow_y: 6.0,
    }
}

pub struct Switcher {
    apps: Vec<App>,
    chosen: usize,
    screen: (f32, f32),
    pub dark: bool,
    /// Seconds since the keys were pressed.
    since: f32,
    /// Seconds since it was told to go.
    going: Option<f32>,
    /// Where the pointer was: one that only happens to lie there chooses nothing.
    pointer: Option<(f32, f32)>,
    stale: bool,
}

impl Switcher {
    /// `apps` are in the order in which they were used, the last one first. `None` without any.
    pub fn new(apps: Vec<App>, chosen: usize, screen: (f32, f32)) -> Option<Switcher> {
        let last = apps.len().checked_sub(1)?;
        Some(Switcher { apps, chosen: chosen.min(last), screen, dark: true, since: 0.0, going: None, pointer: None, stale: true })
    }

    pub fn chosen(&self) -> &str {
        &self.apps[self.chosen].id
    }

    /// One further, or one back. A key that is only held down stops at the ends, one that is pressed goes on at the other.
    pub fn walk(&mut self, back: bool, held: bool) {
        let n = self.apps.len();
        let next = match (back, self.chosen) {
            (false, i) if i + 1 < n => i + 1,
            (true, i) if i > 0 => i - 1,
            (_, i) if held => i,
            (false, _) => 0,
            (true, _) => n - 1,
        };
        self.stale |= std::mem::replace(&mut self.chosen, next) != next;
    }

    /// The pointer is there. It chooses once it has moved.
    pub fn point(&mut self, at: (f32, f32)) {
        let moved = self.pointer.is_some_and(|p| (p.0 - at.0).abs().max((p.1 - at.1).abs()) > 0.5);
        if (self.pointer.is_none() || moved) && self.is_shown() {
            self.pointer = Some(at);
        }
        if let Some(i) = self.hit(at).filter(|i| moved && self.going.is_none() && *i != self.chosen) {
            (self.chosen, self.stale) = (i, true);
        }
    }

    /// The icon at a point.
    pub fn hit(&self, (x, y): (f32, f32)) -> Option<usize> {
        (0..self.apps.len()).filter(|_| self.is_shown()).find(|i| self.frame(*i).contains(x, y))
    }

    /// Chooses what was clicked. Returns whether there was anything.
    pub fn click(&mut self, at: (f32, f32)) -> bool {
        let hit = self.hit(at).filter(|_| self.going.is_none());
        self.chosen = hit.unwrap_or(self.chosen);
        self.stale |= hit.is_some();
        hit.is_some()
    }

    /// Takes away the programs that have ended. Returns whether there were any; `None` when none is left.
    pub fn keep(&mut self, runs: impl Fn(&str) -> bool) -> Option<bool> {
        let before = self.apps.len();
        let left = self.apps[..self.chosen].iter().filter(|a| runs(&a.id)).count();
        self.apps.retain(|a| runs(&a.id));
        self.chosen = left.min(self.apps.len().checked_sub(1)?);
        self.stale |= self.apps.len() != before;
        Some(self.apps.len() != before)
    }

    pub fn close(&mut self) {
        // What has not been seen yet has nothing to fade.
        self.going.get_or_insert(if self.is_shown() { 0.0 } else { FADE });
    }

    pub fn is_closing(&self) -> bool {
        self.going.is_some()
    }

    pub fn gone(&self) -> bool {
        self.going.is_some_and(|t| t >= FADE)
    }

    /// Whether the keys have been held for long enough to see it.
    pub fn is_shown(&self) -> bool {
        self.since >= DELAY
    }

    pub fn step(&mut self, dt: f32) {
        // Once it is told to go it does not appear any more.
        match &mut self.going {
            Some(t) => *t += dt,
            None => self.since += dt,
        }
    }

    /// Whether it has to be drawn again. Asking settles it.
    pub fn is_stale(&mut self) -> bool {
        std::mem::take(&mut self.stale)
    }

    pub fn opacity(&self) -> f32 {
        let left = 1.0 - (self.going.unwrap_or(0.0) / FADE).clamp(0.0, 1.0);
        if self.is_shown() { left * left } else { 0.0 }
    }

    /// How much smaller than on the recording everything is.
    fn scale(&self) -> f32 {
        let n = self.apps.len() as f32;
        ((self.screen.0 - 2.0 * SIDE) / (2.0 * EDGE + n * CELL + (n - 1.0) * GAP)).min(1.0)
    }

    pub fn rect(&self) -> Rect {
        let (n, s) = (self.apps.len() as f32, self.scale());
        let (w, h) = ((2.0 * EDGE + n * CELL + (n - 1.0) * GAP) * s, (EDGE + (CELL + FRAME) * 0.5) * s + NAME + BELOW);
        Rect::new((self.screen.0 - w) * 0.5, (self.screen.1 - h) * 0.5, w, h)
    }

    /// The middle of an icon.
    fn middle(&self, i: usize) -> (f32, f32) {
        let (r, s) = (self.rect(), self.scale());
        (r.x + (EDGE + CELL * 0.5 + i as f32 * (CELL + GAP)) * s, r.y + (EDGE + CELL * 0.5) * s)
    }

    /// The frame around an icon, whether that is chosen or not.
    fn frame(&self, i: usize) -> Rect {
        let ((x, y), d) = (self.middle(i), FRAME * self.scale());
        Rect::new(x - d * 0.5, y - d * 0.5, d, d)
    }

    /// The part of the screen that its window covers.
    pub fn window(&self) -> Rect {
        self.rect().grow(MARGIN)
    }

    /// Only the bare glass, on a canvas that covers `window()`. `behind` is a picture of the screen from `at` on, in
    /// pixels.
    pub fn paint_glass(&self, c: &mut Canvas, behind: &Backdrop, at: (f32, f32), k: f32) {
        let (win, s) = (self.window(), self.scale());
        let pane = Pane::new(glass(self.dark), behind).placed(at.0, at.1);
        let rect = self.rect().shift(-win.x, -win.y).scale(k);
        // As wide as the display when there are many programs: the rows of pixels are shared out.
        c.bands(4, |band, y| {
            let from = y as f32;
            band.clear();
            plate(band, rect.shift(0.0, -from), RADIUS * s * k, &pane, (win.x * k, win.y * k + from), k);
        });
    }

    /// The icons, the frame of the chosen one and its name.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, k: f32) {
        let (win, s) = (self.window(), self.scale());
        let ink = |a: f32| if self.dark { Rgba::WHITE.alpha(a) } else { Rgba::BLACK.alpha(a) };
        let frame = self.frame(self.chosen).shift(-win.x, -win.y).scale(k);
        c.fill(frame, FRAME_RADIUS * s * k, ink(if self.dark { 0.30 } else { 0.16 }));
        for (i, app) in self.apps.iter().enumerate() {
            let (x, y) = self.middle(i);
            let (x, y) = ((x - win.x) * k, (y - win.y) * k);
            if let Some(icon) = &app.icon {
                // The tile takes up only a part of the picture, a trace above its middle.
                let side = ART / BODY * s * k;
                c.image(Rect::new(x - side * 0.5, y - side * 0.5 + side * 2.0 / 256.0, side, side), icon, 1.0, 0.0);
            }
        }
        let (r, app) = (self.rect(), &self.apps[self.chosen]);
        let line = text.line_within(&app.name, TEXT * k, Weight::Bold, (r.w - 24.0) * k);
        let half = line.width * 0.5;
        let x = (self.middle(self.chosen).0 - win.x) * k;
        let (left, right) = ((r.x - win.x + 12.0) * k + half, (r.right() - win.x - 12.0) * k - half);
        text.draw_centered(c, &line, x.max(left).min(right.max(left)) - half, frame.bottom() + NAME * k, ink(if self.dark { 0.98 } else { 0.86 }));
    }
}

/// The programs in the order in which they were used.
#[derive(Default)]
pub struct Order(Vec<String>);

impl Order {
    /// This one is in front now.
    pub fn front(&mut self, id: &str) {
        if self.0.first().is_none_or(|f| f != id) {
            self.0.retain(|o| o != id);
            self.0.insert(0, id.into());
            self.0.truncate(200);
        }
    }

    /// Where a program comes; behind all others when it has not been in front since Orchard began.
    pub fn place(&self, id: &str) -> usize {
        self.0.iter().position(|o| o == id).unwrap_or(usize::MAX)
    }
}

// ---- the keys

/// The keys that mean something to the switcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    Tab,
    /// The one above Tab.
    Grave,
    Left,
    Right,
    Escape,
    Quit,
    Hide,
    Alt,
}

/// What is held down with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub alt: bool,
    pub shift: bool,
    pub ctrl: bool,
}

/// What the switcher is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    /// Another program: the one before or the next, and whether the key is only still held.
    Walk { back: bool, held: bool },
    Quit,
    Hide,
    /// Nothing changes, and the panel goes.
    Cancel,
    /// Alt was let go: to what is chosen.
    Go,
}

/// What the keys have done so far: whether the switcher is on, and which of its own keys went down while it was. Those
/// belong to it until they come up again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub on: bool,
    down: u8,
}

impl Keys {
    pub const NONE: Keys = Keys { on: false, down: 0 };

    /// Whether nothing is left of a round: then only Tab can mean anything.
    pub fn is_idle(self) -> bool {
        self == Keys::NONE
    }
}

/// Decides about one key, going down or up. Returns what to do, and whether nobody else is to have this key. `free` says
/// whether the switcher may come now; it is only asked when it would.
pub fn decide(keys: &mut Keys, key: Stroke, down: bool, held: Held, free: impl FnOnce() -> bool) -> (Option<Say>, bool) {
    let bit = 1u8 << key as u8;
    if key == Stroke::Alt {
        // Alt itself always goes on to the program.
        let go = !down && std::mem::take(&mut keys.on);
        return (go.then_some(Say::Go), false);
    }
    // It may have been let go where nobody hears the keys, such as on the page that asks for a password. Without it they
    // are letters that somebody types.
    keys.on &= held.alt;
    if !down {
        let ours = keys.down & bit != 0;
        keys.down &= !bit;
        return (None, ours);
    }
    let again = keys.down & bit != 0;
    if !keys.on {
        // Alt+Ctrl+Tab is another switcher of Windows, one that stays. One key that is still held after the end of a
        // round is no new one.
        if again || key != Stroke::Tab || !held.alt || held.ctrl || !free() {
            return (None, again);
        }
        keys.on = true;
    }
    keys.down |= bit;
    let say = match key {
        Stroke::Tab => Say::Walk { back: held.shift, held: again },
        Stroke::Grave | Stroke::Left => Say::Walk { back: true, held: again },
        Stroke::Right => Say::Walk { back: false, held: again },
        Stroke::Escape => {
            keys.on = false;
            Say::Cancel
        }
        // Held down, these must not end one program after the other.
        Stroke::Quit | Stroke::Hide if again => return (None, true),
        Stroke::Quit => Say::Quit,
        _ => Say::Hide,
    };
    (Some(say), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1728.0, 1117.0);

    fn apps(n: usize) -> Vec<App> {
        (0..n).map(|i| App { id: format!("app{i}"), name: format!("Программа {i}"), icon: None }).collect()
    }

    fn shown(n: usize) -> Switcher {
        let mut s = Switcher::new(apps(n), 1, SCREEN).unwrap();
        s.step(DELAY);
        s
    }

    #[test]
    fn the_panel_is_as_large_as_on_the_recording() {
        // Frame 462, in pixels from the left end and the top of the recorded part, which begins 70 below the top of the
        // display: the panel, the first and the third icon, the frame around the second one.
        let s = shown(10);
        let near = |a: f32, px: f32| assert!((a - px / 2.0).abs() < 0.8, "{a} and not {}", px / 2.0);
        let (r, top) = (s.rect(), 70.0);
        for (is, px) in [(r.x, 346.0), (r.right(), 3110.0), (r.y, 872.0 + top), (r.bottom(), 1224.0 + top)] {
            near(is, px);
        }
        for (i, px) in [(0, 418.0), (2, 954.0)] {
            near(s.middle(i).0 - ART * 0.5, px);
        }
        near(s.middle(0).1 - ART * 0.5, 944.0 + top);
        let f = s.frame(1);
        for (is, px) in [(f.x, 670.0), (f.right(), 910.0), (f.y, 928.0 + top), (f.bottom(), 1168.0 + top)] {
            near(is, px);
        }
        near(f.bottom() + NAME, 1191.0 + top);
        // How far in from both sides the outline of a corner is on its diagonal.
        for (r, radius, px) in [(r, RADIUS, 34.0), (f, FRAME_RADIUS, 19.0)] {
            let shape = crate::gfx::canvas::Shape::new(r, radius);
            let d = (0..600).map(|i| i as f32 * 0.1).find(|d| shape.at(r.x + d, r.y + d).0 <= 0.0).unwrap();
            assert!((d - px / 2.0).abs() < 1.0, "{d} and not {}", px / 2.0);
        }
    }

    #[test]
    fn the_name_is_as_long_as_on_the_recording() {
        // Frames 462 and 503; the letters are others than those of Apple.
        let mut text = Text::new();
        for (name, px) in [("Godot", 76.0), ("Brave Browser", 184.0)] {
            let w = text.line(name, TEXT, Weight::Bold).width;
            assert!((w - px / 2.0).abs() < 5.0, "{name}: {w} and not {}", px / 2.0);
        }
    }

    #[test]
    fn the_glass_has_the_colours_of_the_recording() {
        // Next to the panel and on it: the left end, the right end, and the upper edge in the middle.
        for (behind, seen) in [([36, 36, 36], [40, 40, 40]), ([24, 24, 24], [39, 39, 39]), ([53, 44, 35], [54, 45, 36])] {
            let (mut c, [r, g, b]): (_, [u8; 3]) = (Canvas::new(2000, 500), behind);
            let mut s = shown(10);
            s.dark = true;
            let win = s.window();
            s.paint_glass(&mut c, &Backdrop::flat([b, g, r]), (win.x, win.y), 1.0);
            let p = c.px[(200 * c.w + 40 + 60) as usize];
            let off = (0..3).map(|i| p[2 - i].abs_diff(seen[i])).max().unwrap();
            assert!(off <= 4, "over {behind:?} it is {p:?} and not {seen:?}");
        }
        // White letters can be read in front of a white window, and dark ones in front of a black one.
        let mean = |dark, v: u8| {
            let mut c = Canvas::new(2000, 500);
            let mut s = shown(10);
            s.dark = dark;
            s.paint_glass(&mut c, &Backdrop::flat([v; 3]), (0.0, 0.0), 1.0);
            c.px[(200 * c.w + 100) as usize][1]
        };
        assert!(mean(true, 255) < 130 && mean(false, 0) > 140);
    }

    #[test]
    fn the_frame_is_as_light_as_on_the_recording() {
        // 117, 107, 97 where the glass is 54, 45, 36.
        let mut s = shown(10);
        s.dark = true;
        let win = s.window();
        let mut c = Canvas::new(win.w.ceil() as i32, win.h.ceil() as i32);
        c.px.fill([36, 45, 54, 255]);
        s.paint(&mut c, &mut Text::new(), 1.0);
        let f = s.frame(1).shift(-win.x, -win.y);
        let p = c.px[(f.cy() as i32 * c.w + f.x as i32 + 4) as usize];
        assert!(p[2].abs_diff(117) <= 6 && p[1].abs_diff(107) <= 6 && p[0].abs_diff(97) <= 6, "{p:?}");
    }

    #[test]
    fn it_is_there_at_once_and_fades_as_on_the_recording() {
        let mut s = Switcher::new(apps(3), 1, SCREEN).unwrap();
        s.step(DELAY - 0.01);
        assert_eq!(s.opacity(), 0.0);
        s.step(0.01);
        assert_eq!(s.opacity(), 1.0, "frames 439 and 440");
        // Scene 180: what was left of the blue of an icon, from its difference to what lay behind it. Frames 626 to 630
        // hardly differ; it goes from 5.24 seconds on.
        let left = [(5.2583, 0.850), (5.275, 0.634), (5.2917, 0.509), (5.3083, 0.382), (5.325, 0.279), (5.3417, 0.176), (5.3583, 0.107), (5.375, 0.045), (5.3917, 0.015), (5.4083, 0.0)];
        s.close();
        let mut now = 5.24;
        for (at, there) in left {
            s.step(at - now);
            now = at;
            assert!((s.opacity() - there).abs() < 0.055, "at {at}: {} and not {there}", s.opacity());
        }
        s.step(0.01);
        assert!(s.gone());
    }

    #[test]
    fn quick_keys_never_show_it() {
        let mut s = Switcher::new(apps(3), 1, SCREEN).unwrap();
        s.step(0.08);
        s.close();
        assert!(s.gone() && s.chosen() == "app1");
        s.step(1.0);
        assert_eq!(s.opacity(), 0.0);
        assert!(Switcher::new(Vec::new(), 1, SCREEN).is_none());
        assert_eq!(Switcher::new(apps(1), 1, SCREEN).unwrap().chosen(), "app0");
    }

    #[test]
    fn it_walks_round_but_not_with_a_key_that_is_held() {
        let mut s = shown(3);
        let mut go = |back, held| {
            s.walk(back, held);
            s.chosen().to_string()
        };
        assert_eq!([go(false, true), go(false, true), go(false, false), go(true, true), go(true, false)], ["app2", "app2", "app0", "app0", "app2"]);
    }

    #[test]
    fn the_pointer_chooses_once_it_moves() {
        let mut s = shown(10);
        let at = |s: &Switcher, i: usize| s.middle(i);
        let (finder, brave) = (at(&s, 3), at(&s, 2));
        s.is_stale();
        s.point(finder);
        assert_eq!((s.is_stale(), s.chosen()), (false, "app1"), "it lay there before");
        s.point((finder.0 + 3.0, finder.1));
        assert_eq!((s.is_stale(), s.chosen()), (true, "app3"));
        // Scene 179: at once from one to the other, and nothing else moves.
        s.point(brave);
        assert_eq!(s.chosen(), "app2");
        s.walk(false, false);
        s.point(brave);
        assert_eq!(s.chosen(), "app3", "the keys have gone on since");
        s.point((brave.0, s.rect().bottom() + 30.0));
        assert!(s.chosen() == "app3" && !s.click((brave.0, s.rect().bottom() + 30.0)) && s.click(brave) && s.chosen() == "app2");
        // Before it is seen nothing can be clicked.
        assert!(!Switcher::new(apps(10), 1, SCREEN).unwrap().click(brave));
    }

    #[test]
    fn many_programs_make_it_smaller() {
        for n in [1, 5, 12, 13, 25, 60] {
            for screen in [(1280.0, 720.0), (1728.0, 1117.0), (2560.0, 1440.0)] {
                let s = Switcher::new(apps(n), 0, screen).unwrap();
                let r = s.rect();
                assert!(r.x >= SIDE - 0.1 && r.right() <= screen.0 - SIDE + 0.1 && r.h <= 176.1, "{n} {screen:?} {r:?}");
                assert!(s.frame(0).x > r.x && s.frame(n - 1).right() < r.right());
                assert!(r.bottom() - s.frame(0).bottom() == NAME + BELOW || (r.bottom() - s.frame(0).bottom() - NAME - BELOW).abs() < 0.01, "the name has its room");
            }
        }
    }

    #[test]
    fn a_program_that_has_ended_leaves_the_row() {
        let mut s = shown(4);
        s.walk(false, false);
        assert_eq!(s.keep(|_| true), Some(false));
        assert_eq!((s.keep(|id| id != "app0"), s.chosen()), (Some(true), "app2"), "what is chosen stays that");
        assert_eq!((s.keep(|id| id != "app2"), s.chosen()), (Some(true), "app3"), "or it is the next one");
        assert_eq!((s.keep(|id| id != "app3"), s.chosen()), (Some(true), "app1"));
        assert_eq!(s.keep(|_| false), None);
    }

    #[test]
    fn the_last_one_used_comes_first() {
        let mut o = Order::default();
        for id in ["a", "b", "c", "b", "b", "a"] {
            o.front(id);
        }
        let mut all = ["d", "c", "b", "a"];
        all.sort_by_key(|id| o.place(id));
        assert_eq!(all, ["a", "b", "c", "d"]);
    }

    const ALT: Held = Held { alt: true, shift: false, ctrl: false };
    const NEXT: Option<Say> = Some(Say::Walk { back: false, held: false });

    #[test]
    fn alt_and_tab_belong_to_the_switcher_from_the_first_to_the_last() {
        let mut k = Keys::default();
        let mut key = |s, down, held| decide(&mut k, s, down, held, || true);
        assert_eq!(key(Stroke::Alt, true, ALT), (None, false), "Alt goes on to everybody");
        assert_eq!(key(Stroke::Tab, true, ALT), (NEXT, true));
        assert_eq!(key(Stroke::Tab, true, ALT), (Some(Say::Walk { back: false, held: true }), true));
        assert_eq!(key(Stroke::Tab, false, ALT), (None, true));
        assert_eq!(key(Stroke::Tab, true, Held { shift: true, ..ALT }), (Some(Say::Walk { back: true, held: false }), true));
        assert_eq!(key(Stroke::Grave, true, ALT), (Some(Say::Walk { back: true, held: false }), true));
        assert_eq!(key(Stroke::Right, true, ALT), (NEXT, true));
        assert_eq!(key(Stroke::Hide, true, ALT), (Some(Say::Hide), true));
        assert_eq!(key(Stroke::Quit, true, ALT), (Some(Say::Quit), true));
        assert_eq!(key(Stroke::Quit, true, ALT), (None, true), "held down it ends only one");
        assert_eq!(key(Stroke::Alt, false, Held::default()), (Some(Say::Go), false));
        // What went down for the switcher comes up for it. After that the keys are what they always were.
        assert_eq!(key(Stroke::Tab, false, Held::default()), (None, true));
        assert_eq!(key(Stroke::Quit, false, Held::default()), (None, true));
        for s in [Stroke::Tab, Stroke::Grave, Stroke::Left, Stroke::Escape, Stroke::Quit, Stroke::Hide] {
            for down in [true, false] {
                let held = if s == Stroke::Tab { Held::default() } else { ALT };
                // Two of them were never let go.
                assert_eq!(key(s, down, held), (None, [Stroke::Grave, Stroke::Hide].contains(&s)), "{s:?} {down}");
            }
        }
        assert_eq!(key(Stroke::Alt, false, Held::default()), (None, false));
    }

    #[test]
    fn escape_ends_it_until_tab_is_pressed_anew() {
        let mut k = Keys::default();
        let mut key = |s, down| decide(&mut k, s, down, ALT, || true);
        assert_eq!((key(Stroke::Tab, true), key(Stroke::Escape, true)), ((NEXT, true), (Some(Say::Cancel), true)));
        // Tab is still held: that is no new round, and Windows does not hear of it either.
        assert_eq!((key(Stroke::Tab, true), key(Stroke::Tab, false), key(Stroke::Escape, false)), ((None, true), (None, true), (None, true)));
        assert_eq!(key(Stroke::Tab, true), (NEXT, true));
        assert_eq!(key(Stroke::Alt, false), (Some(Say::Go), false));
    }

    #[test]
    fn alt_that_was_let_go_unheard_takes_no_keys_from_anybody() {
        // On the page that asks for a password nobody hears the keys, and the rest of Orchard may not have looked yet.
        let mut k = Keys::default();
        assert_eq!((decide(&mut k, Stroke::Tab, true, ALT, || true), decide(&mut k, Stroke::Tab, false, ALT, || true)), ((NEXT, true), (None, true)));
        for s in [Stroke::Quit, Stroke::Hide, Stroke::Left, Stroke::Escape, Stroke::Tab] {
            for down in [true, false] {
                assert_eq!(decide(&mut k, s, down, Held::default(), || true), (None, false), "{s:?} {down}");
            }
        }
        assert!(k.is_idle());
    }

    #[test]
    fn over_a_game_everything_is_left_to_windows() {
        let mut k = Keys::default();
        assert_eq!(decide(&mut k, Stroke::Tab, true, ALT, || false), (None, false));
        assert_eq!(decide(&mut k, Stroke::Tab, false, ALT, || false), (None, false));
        assert_eq!((decide(&mut k, Stroke::Alt, false, ALT, || false), k), ((None, false), Keys::default()));
        // Nobody is asked about keys that mean nothing.
        for (s, held) in [(Stroke::Tab, Held::default()), (Stroke::Tab, Held { ctrl: true, ..ALT }), (Stroke::Quit, ALT), (Stroke::Escape, ALT)] {
            assert_eq!(decide(&mut k, s, true, held, || panic!("{s:?}")), (None, false));
        }
        // Once it is there it stays, whatever comes to the front.
        decide(&mut k, Stroke::Tab, true, ALT, || true);
        assert_eq!(decide(&mut k, Stroke::Right, true, ALT, || false), (NEXT, true));
    }
}
