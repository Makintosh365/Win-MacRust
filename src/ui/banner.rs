//! A note in the upper right corner: a timer has gone off, something was made. It comes in from the side, waits, and goes
//! back there. There is none in the description: how it looks and how quickly it comes is chosen after Control Center.

use super::deeds::tiles::Face;
use super::motion::{Ramp, Spring};
use super::sign::Sign;
use crate::gfx::bitmap::BODY;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};

const WIDTH: f32 = 344.0;
const RADIUS: f32 = 22.0;
/// From the edge of the screen, and between two of them.
const EDGE: f32 = 12.0;
const GAP: f32 = 8.0;
const ICON: f32 = 36.0;
const TEXT_X: f32 = 60.0;
const ROW: f32 = 17.0;
const LINES: usize = 3;
/// Room around it for the shadow.
const ROOM: f32 = 26.0;
const COME: f32 = 0.34;
const GO: f32 = 0.24;
/// So long it is there if nobody has to know, in seconds.
const PATIENCE: f32 = 5.0;
/// Glass as that of a menu, blurred by so much.
pub const BLUR: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Body,
    Close,
}

pub struct Card {
    face: Face,
    title: String,
    lines: Vec<String>,
    /// It waits for a click, as something that must not be missed.
    stays: bool,
    dark: bool,
    /// Its right end when it is there, and where its upper edge is.
    right: f32,
    y: Spring,
    goal: f32,
    side: Ramp,
    age: f32,
    leaving: bool,
    hover: Option<Hit>,
    dirty: bool,
}

/// Breaks a text into lines of a width; what is too much for the last one is left out there.
fn wrap(what: &str, width: f32, text: &mut Text) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut words = what.split_whitespace().peekable();
    while words.peek().is_some() && lines.len() < LINES {
        let mut line = String::new();
        while let Some(w) = words.peek() {
            let longer = if line.is_empty() { w.to_string() } else { format!("{line} {w}") };
            // The last line takes all there is: it ends with three points where it has to.
            if !line.is_empty() && lines.len() + 1 < LINES && text.line(&longer, 13.0, Weight::Regular).width > width {
                break;
            }
            line = longer;
            words.next();
        }
        lines.push(line);
    }
    lines
}

impl Card {
    /// `top` is where the room for it begins, `right` where the screen ends.
    #[allow(clippy::too_many_arguments)]
    pub fn new(face: Face, title: String, words: &str, stays: bool, dark: bool, right: f32, top: f32, text: &mut Text) -> Card {
        let lines = wrap(words, WIDTH - TEXT_X - 18.0, text);
        Card { face, title, lines, stays, dark, right: right - EDGE, y: Spring::at(top), goal: top, side: Ramp::at(0.0), age: 0.0, leaving: false, hover: None, dirty: true }
    }

    pub fn high(&self) -> f32 {
        (32.0 + ROW * self.lines.len() as f32).max(62.0)
    }

    /// Where the next one below it begins.
    pub fn below(&self) -> f32 {
        self.goal + self.high() + GAP
    }

    pub fn move_to(&mut self, y: f32) {
        self.goal = y;
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// The part of the screen for its window now.
    pub fn window(&self) -> Rect {
        let away = (1.0 - self.side.value()) * (WIDTH + EDGE + ROOM);
        Rect::new(self.right - WIDTH + away - ROOM, self.y.value - ROOM, WIDTH + 2.0 * ROOM, self.high() + 2.0 * ROOM)
    }

    /// The same once it has come: its glass shows what is there.
    pub fn home(&self) -> Rect {
        Rect::new(self.right - WIDTH - ROOM, self.goal - ROOM, WIDTH + 2.0 * ROOM, self.high() + 2.0 * ROOM)
    }

    fn close_button() -> Rect {
        Rect::new(ROOM - 5.0, ROOM - 5.0, 20.0, 20.0)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let win = self.window();
        let (x, y) = (x - win.x, y - win.y);
        if Card::close_button().contains(x, y) {
            return Some(Hit::Close);
        }
        Rect::new(ROOM, ROOM, WIDTH, self.high()).contains(x, y).then_some(Hit::Body)
    }

    pub fn point(&mut self, at: (f32, f32)) {
        let hit = self.hit(at.0, at.1).filter(|_| !self.leaving);
        self.dirty |= hit != self.hover;
        self.hover = hit;
    }

    pub fn go(&mut self) {
        self.leaving = true;
    }

    /// Whether it has gone, and nothing of it is left.
    pub fn gone(&self) -> bool {
        self.leaving && self.side.even() == 0.0
    }

    /// Whether it does something by itself soon. One that waits for a click costs nothing.
    pub fn is_busy(&self) -> bool {
        self.leaving || self.side.even() < 1.0 || !self.stays || self.hover.is_some() || self.y.value != self.goal
    }

    /// Moves it on. The first answer says whether it has to be drawn again, the second one whether it is somewhere else.
    pub fn step(&mut self, dt: f32) -> (bool, bool) {
        let mut moved = self.side.step(!self.leaving, if self.leaving { GO } else { COME }, dt);
        if self.y.value != self.goal {
            self.y.step(self.goal, 0.3, dt);
            // A spring calls it a day much closer than anybody can see.
            if (self.y.value - self.goal).abs() < 0.2 {
                self.y = Spring::at(self.goal);
            }
            moved = true;
        }
        // Nobody loses what he is reading.
        self.age = if self.hover.is_some() { self.age.min(PATIENCE - 1.5) } else { self.age + dt };
        self.leaving |= !self.stays && self.age > PATIENCE;
        (std::mem::take(&mut self.dirty), moved)
    }

    pub fn pane(&self, behind: &Backdrop) -> Pane {
        Pane::new(Glass::menu(self.dark), behind)
    }

    /// Draws it on a canvas as large as its window.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, pane: &Pane, k: f32) {
        c.clear();
        let r = Rect::new(ROOM, ROOM, WIDTH, self.high());
        plate(c, r.scale(k), RADIUS * k, pane, (0.0, 0.0), k);
        let ink = if self.dark { Rgba::WHITE } else { Rgba::BLACK };
        let side = (ICON / BODY * k).round();
        let (x, y) = ((r.x + 12.0 + ICON * 0.5) * k, r.cy() * k);
        c.image(Rect::new((x - side * 0.5).round(), (y - side * 0.5).round(), side, side), &self.face.picture(side as i32, false), 1.0, 0.0);
        let block = 17.0 + ROW * self.lines.len() as f32;
        let mut y = r.cy() - block * 0.5 + 8.5;
        let max = (WIDTH - TEXT_X - 16.0) * k;
        let title = text.line_within(&self.title, 13.5 * k, Weight::SemiBold, max);
        text.draw_centered(c, &title, (r.x + TEXT_X) * k, y * k, ink.alpha(0.90));
        for l in &self.lines {
            y += ROW;
            let l = text.line_within(l, 13.0 * k, Weight::Regular, max);
            text.draw_centered(c, &l, (r.x + TEXT_X) * k, y * k, ink.alpha(0.72));
        }
        if self.hover.is_some() {
            let b = Card::close_button();
            let ground = if self.dark { Rgba::hex(0x5a5a5e) } else { Rgba::hex(0xf4f4f6) };
            c.shadow(b.scale(k), b.w * 0.5 * k, 3.0 * k, k, 0.25);
            c.fill(b.scale(k), b.w * 0.5 * k, if self.hover == Some(Hit::Close) { ground.mix(ink, 0.12) } else { ground });
            Sign::Shut.draw(c, b.cx() * k, b.cy() * k, k, ink.alpha(0.75));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::deeds::Deed;

    fn card(words: &str, stays: bool) -> Card {
        Card::new(Face::Deed(Deed::Timer, false), "Таймер".into(), words, stays, false, 1440.0, 40.0, &mut Text::new())
    }

    fn run(c: &mut Card, steps: usize) {
        (0..steps).for_each(|_| {
            c.step(0.01);
        });
    }

    #[test]
    fn it_comes_from_the_side_and_goes_when_nobody_cares() {
        let mut c = card("10 минут прошло", false);
        assert!(c.window().x >= 1440.0 - ROOM, "nothing of it can be seen at first");
        run(&mut c, 100);
        assert_eq!(c.window(), c.home());
        assert!(c.window().right() - ROOM == 1440.0 - EDGE && c.is_busy());
        // Under the pointer it stays.
        c.point((1300.0, 60.0));
        run(&mut c, 900);
        assert!(!c.is_leaving());
        c.point((100.0, 60.0));
        run(&mut c, 500);
        assert!(c.gone());
    }

    #[test]
    fn a_timer_waits_for_a_click_and_costs_nothing_meanwhile() {
        let mut c = card("10 минут прошло", true);
        run(&mut c, 3000);
        assert!(!c.is_leaving() && !c.is_busy());
        assert_eq!(c.step(0.01), (false, false));
        let w = c.window();
        assert_eq!((c.hit(w.x + ROOM + 1.0, w.y + ROOM + 1.0), c.hit(w.cx(), w.cy()), c.hit(w.x + 2.0, w.y + 2.0)), (Some(Hit::Close), Some(Hit::Body), None));
        c.go();
        run(&mut c, 40);
        assert!(c.gone());
    }

    #[test]
    fn a_long_text_gets_three_lines_and_no_more() {
        let c = card(&"слово ".repeat(100), true);
        assert_eq!((c.lines.len(), c.high()), (3, 83.0));
        assert_eq!((card("", true).high(), card("коротко", true).high()), (62.0, 62.0));
        let (mut text, k) = (Text::new(), 1.5);
        let win = c.window();
        let mut canvas = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        c.paint(&mut canvas, &mut text, &c.pane(&Backdrop::flat([120, 120, 120])), k);
        assert!(canvas.row(0).iter().all(|p| p[3] < 12) && canvas.px[((canvas.h / 2) * canvas.w + canvas.w / 2) as usize][3] == 255);
    }
}
