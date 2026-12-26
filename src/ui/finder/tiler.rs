//! The menu under the green button: small pictures of the places a window can go to, and full screen.
//!
//! Its measures come from scenes 95 and 96, with two pixels to a point. They show it in dark colours only, and no
//! picture there is lit: how that looks is told in words ("window8": a blue cell with rounded corners, the picture in
//! white).

use super::super::full::{Choice, Group, Tile};
use super::super::motion::Spring;
use super::super::sign::Sign;
use super::super::split::Side;
use super::super::t;
use crate::gfx::canvas::{Canvas, Rect, Rgba, Tail};
use crate::gfx::glass::{Backdrop, Glass, Pane, bubble};
use crate::gfx::text::{Text, Weight};

/// How long the pointer rests on the green button before the menu is there. In scene 95 between 0.75 and 0.87 s pass.
pub const LINGER: f32 = 0.8;
/// How long the pointer may be neither on the button nor on the menu, on its way from one to the other.
const GRACE: f32 = 0.25;
/// Radians a second of the spring by which it fades: all that is left after a fifth of a second is a trace.
const FADE: f32 = 31.0;

const SIZE: (f32, f32) = (227.5, 190.0);
const RADIUS: f32 = 14.0;
/// How far the sheet is below the button, with its tail in between, and where on the sheet that is.
const BELOW: f32 = 15.5;
const TAIL: Tail = Tail { x: 26.5, half: 14.0, depth: -10.0 };
/// The left end of the headings and lines, and the middles of the rows.
const SIDE: f32 = 16.7;
const HEADS: [f32; 2] = [19.0, 98.2];
const LINES: [f32; 2] = [78.2, 157.0];
const ROWS: [f32; 2] = [50.7, 129.7];
const LAST: f32 = 174.8;
/// The middle of the first picture, from one to the next, and the size of one.
const FIRST: f32 = 35.4;
const STEP: f32 = 51.5;
const PICTURE: (f32, f32) = (24.8, 19.8);
/// The thickness of its outline, and how far inside of that the windows on it are.
const STROKE: f32 = 1.8;
const INNER: f32 = 3.2;
/// The cell that lights up behind a picture.
const CELL: (f32, f32) = (44.0, 34.0);
/// Room around the sheet for its shadow.
const MARGIN: f32 = 34.0;
/// The second sheet, to the right of the row for full screen: how wide it is, its rows and the room above and below them.
/// "window2" shows it only in a small picture; its rows are those of the first sheet.
const MORE: f32 = 176.0;
const ROW: f32 = 24.0;
const PAD: f32 = 5.0;
/// How long the pointer is on the row before that sheet comes, as in other menus.
const BRANCH: f32 = 0.1;
const SIDES: [Choice; 3] = [Choice::Full, Choice::Split(Side::Left), Choice::Split(Side::Right)];

const CHOICES: [Choice; 8] = [
    Choice::Tile(Tile::Left),
    Choice::Tile(Tile::Right),
    Choice::Tile(Tile::Top),
    Choice::Tile(Tile::Bottom),
    Choice::Tile(Tile::Fill),
    Choice::Group(Group::Halves),
    Choice::Group(Group::Three),
    Choice::Group(Group::Quarters),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Cell(usize),
    /// The row for full screen, and one on the sheet next to it.
    Last,
    More(usize),
}

pub struct Tiler {
    /// The sheet and the button on the display, in points.
    pub rect: Rect,
    button: Rect,
    pub dark: bool,
    tail: f32,
    lit: Option<Spot>,
    /// The second sheet, if there is one, how long its row has been lit, and whether it is there.
    more: Option<Rect>,
    waited: f32,
    open: bool,
    away: f32,
    light: Spring,
    going: bool,
}

impl Tiler {
    /// For a button at a place of the display.
    pub fn new(button: Rect, screen: (f32, f32), dark: bool) -> Tiler {
        let x = (button.cx() - TAIL.x).clamp(6.0, (screen.0 - SIZE.0 - 6.0).max(6.0));
        let rect = Rect::new(x, button.bottom() + BELOW, SIZE.0, SIZE.1);
        let end = RADIUS + TAIL.half;
        let tail = button.cx().clamp(rect.x + end * 0.9, rect.right() - end);
        Tiler { rect, button, dark, tail, lit: None, more: None, waited: 0.0, open: false, away: 0.0, light: Spring::at(1.0), going: false }
    }

    /// The same with a second sheet for the halves of the display.
    pub fn with_sides(mut self, screen: (f32, f32)) -> Tiler {
        let (row, h) = (self.last(), 2.0 * PAD + SIDES.len() as f32 * ROW);
        let right = self.rect.right() - 3.0;
        let x = if right + MORE + 6.0 <= screen.0 { right } else { self.rect.x + 3.0 - MORE };
        self.more = Some(Rect::new(x, (row.y - PAD).min(screen.1 - h - 6.0), MORE, h));
        self
    }

    /// The part of the display its window has to cover.
    pub fn window(&self) -> Rect {
        self.more.map_or(self.rect, |m| self.rect.union(m)).grow(MARGIN)
    }

    fn picture(&self, i: usize) -> Rect {
        let (x, y) = (self.rect.x + FIRST + (i % 4) as f32 * STEP, self.rect.y + ROWS[i / 4]);
        Rect::new(x - PICTURE.0 * 0.5, y - PICTURE.1 * 0.5, PICTURE.0, PICTURE.1)
    }

    fn cell(&self, i: usize) -> Rect {
        let p = self.picture(i);
        Rect::new(p.cx() - CELL.0 * 0.5, p.cy() - CELL.1 * 0.5, CELL.0, CELL.1)
    }

    fn last(&self) -> Rect {
        Rect::new(self.rect.x + 6.0, self.rect.y + LAST - 12.0, self.rect.w - 12.0, 24.0)
    }

    fn row(&self, i: usize) -> Rect {
        let m = self.more.unwrap_or_default();
        Rect::new(m.x + PAD, m.y + PAD + i as f32 * ROW, m.w - 2.0 * PAD, ROW)
    }

    /// Lights what is under the pointer. Returns whether that is something else than before.
    pub fn point(&mut self, x: f32, y: f32) -> bool {
        if self.going {
            return false;
        }
        let on_more = self.open && self.more.is_some_and(|m| m.contains(x, y));
        let more = || (0..SIDES.len()).find(|i| self.row(*i).contains(x, y)).map(Spot::More);
        let sheet = || (0..CHOICES.len()).find(|i| self.cell(*i).contains(x, y)).map(Spot::Cell).or(self.last().contains(x, y).then_some(Spot::Last));
        let at = if on_more { more() } else { sheet() };
        let was = (self.lit, self.open);
        self.lit = at;
        // It goes only for something else on the first sheet: the way to it may lead past both.
        self.open &= !matches!(at, Some(Spot::Cell(_)));
        was != (self.lit, self.open)
    }

    pub fn choice(&self) -> Option<Choice> {
        self.lit.map(|s| match s {
            Spot::Cell(i) => CHOICES[i],
            Spot::Last => Choice::Full,
            Spot::More(i) => SIDES[i],
        })
    }

    /// Whether the pointer is on the sheet, on the button, or on the tail between them.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        let neck = Rect::new(self.button.x - 6.0, self.button.y, self.button.w + 12.0, self.rect.y - self.button.y);
        self.rect.contains(x, y) || neck.contains(x, y) || self.open && self.more.is_some_and(|m| m.contains(x, y))
    }

    pub fn close(&mut self) {
        self.going = true;
    }

    pub fn is_closing(&self) -> bool {
        self.going
    }

    pub fn gone(&self) -> bool {
        self.going && self.light.value < 0.02
    }

    /// Moves it on. It is there at once, as a whole; without the pointer it goes after a moment. Returns whether it has
    /// to be drawn again.
    pub fn step(&mut self, held: bool, dt: f32) -> bool {
        self.away = if held { 0.0 } else { self.away + dt };
        self.going |= self.away > GRACE;
        if self.going {
            self.light.step(0.0, 2.0 * std::f32::consts::PI / FADE, dt);
            return true;
        }
        self.waited = if self.lit == Some(Spot::Last) { self.waited + dt } else { 0.0 };
        let comes = self.more.is_some() && !self.open && self.waited >= BRANCH;
        self.open |= comes;
        comes
    }

    /// The glass for `paint`; `behind` is a picture of just the part of the display under `window()`.
    pub fn pane(&self, behind: &Backdrop) -> Pane {
        Pane::new(Glass::menu(self.dark), behind)
    }

    /// Draws it on a canvas that covers `window()`.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, pane: &Pane, k: f32) {
        c.clear();
        let win = self.window();
        let px = |r: Rect| r.shift(-win.x, -win.y).scale(k);
        let sheet = px(self.rect);
        bubble(c, sheet, RADIUS * k, Some(Tail { x: self.tail - win.x, ..TAIL }.scale(k)), pane, (0.0, 0.0), k);
        let ink = if self.dark { Rgba::WHITE.alpha(0.86) } else { Rgba::BLACK.alpha(0.84) };
        let mut say = |c: &mut Canvas, s: &str, size: f32, weight: Weight, x: f32, y: f32, color: Rgba| {
            let line = text.line_within(s, size * k, weight, (SIZE.0 - x - SIDE) * k);
            text.draw_centered(c, &line, sheet.x + x * k, sheet.y + y * k, color);
        };
        let faint = if self.dark { Rgba::WHITE.alpha(0.30) } else { Rgba::BLACK.alpha(0.42) };
        say(c, t("Перемещение и размер", "Move & Resize"), 11.0, Weight::SemiBold, SIDE, HEADS[0], faint);
        say(c, t("Заполнение и раскладка", "Fill & Arrange"), 11.0, Weight::SemiBold, SIDE, HEADS[1], faint);
        for y in LINES {
            let line = (k * 0.5).round().max(1.0);
            c.fill(Rect::new(sheet.x + SIDE * k, (sheet.y + y * k).round(), sheet.w - 2.0 * SIDE * k, line), 0.0, if self.dark { Rgba::WHITE.alpha(0.12) } else { Rgba::BLACK.alpha(0.10) });
        }
        let blue = Rgba::hex(if self.dark { 0x0a7aff } else { 0x0a78f5 });
        for (i, choice) in CHOICES.iter().enumerate() {
            let lit = self.lit == Some(Spot::Cell(i));
            if lit {
                c.fill(px(self.cell(i)), 9.0 * k, blue);
            }
            paint_picture(c, px(self.picture(i)), *choice, if lit { Rgba::WHITE } else { ink }, k);
        }
        let row = px(self.last());
        let lit = self.lit == Some(Spot::Last);
        if lit {
            c.fill(row, 8.0 * k, blue);
        } else if self.open {
            // It keeps the way to the other sheet.
            c.fill(row, 8.0 * k, if self.dark { Rgba::WHITE.alpha(0.13) } else { Rgba::BLACK.alpha(0.10) });
        }
        let plain = ink;
        let ink = if lit { Rgba::WHITE } else { ink };
        if self.more.is_some() {
            Sign::Opens.draw(c, row.right() - 11.0 * k, row.cy(), k, ink);
        }
        Sign::Split.draw(c, sheet.x + 23.4 * k, row.cy(), k, ink);
        say(c, t("Во весь экран", "Full Screen"), 13.0, Weight::Regular, 37.5, LAST, ink);
        if let Some(m) = self.more.filter(|_| self.open) {
            let sheet = px(m);
            bubble(c, sheet, 11.0 * k, None, pane, (0.0, 0.0), k);
            let words = [t("Весь экран", "Entire Screen"), t("Слева на экране", "Left of Screen"), t("Справа на экране", "Right of Screen")];
            for (i, (word, tile)) in words.into_iter().zip([Tile::Fill, Tile::Left, Tile::Right]).enumerate() {
                let (row, lit) = (px(self.row(i)), self.lit == Some(Spot::More(i)));
                if lit {
                    c.fill(row, 7.0 * k, blue);
                }
                let ink = if lit { Rgba::WHITE } else { plain };
                let picture = Rect::new(row.x + 8.0 * k, row.cy() - 6.5 * k, 16.5 * k, 13.0 * k);
                paint_small(c, picture, tile, ink, k);
                let line = text.line_within(word, 13.0 * k, Weight::Regular, row.w - 40.0 * k);
                text.draw_centered(c, &line, row.x + 32.0 * k, row.cy(), ink);
            }
        }
        c.fade(self.light.value);
    }
}

/// A display with the windows on it. In a group the one that is asked for is bright, the others are pale; when all are
/// the same, so are they (the last picture of scene 95).
fn paint_picture(c: &mut Canvas, r: Rect, choice: Choice, ink: Rgba, k: f32) {
    let (tiles, even): (&[Tile], bool) = match &choice {
        Choice::Tile(t) => (std::slice::from_ref(t), true),
        Choice::Group(g) => (g.tiles(), *g == Group::Quarters),
        Choice::Full | Choice::Split(_) => return,
    };
    c.stroke(r, 3.6 * k, STROKE * k, ink.alpha(if even { 1.0 } else { 0.42 }));
    let room = r.grow(-INNER * k);
    // Between windows there is a gap of half a point on both sides, but none in the middle when there is only one.
    let gap = if tiles.len() > 1 { 0.45 * k } else { 0.0 };
    for (i, tile) in tiles.iter().enumerate() {
        let part = place(*tile, room);
        let (x0, y0) = (if part.x > room.x { part.x + gap } else { part.x }, if part.y > room.y { part.y + gap } else { part.y });
        let (x1, y1) = (if part.right() < room.right() { part.right() - gap } else { part.right() }, if part.bottom() < room.bottom() { part.bottom() - gap } else { part.bottom() });
        c.fill(Rect::new(x0, y0, x1 - x0, y1 - y0), 0.8 * k, ink.alpha(if i == 0 || even { 1.0 } else { 0.26 }));
    }
}

/// The same in the size of a sign, for a row.
fn paint_small(c: &mut Canvas, r: Rect, tile: Tile, ink: Rgba, k: f32) {
    c.stroke(r, 2.8 * k, 1.3 * k, ink);
    c.fill(place(tile, r.grow(-2.6 * k)), 0.8 * k, ink);
}

/// The place of a tile in a picture. `Tile::rect` keeps to whole numbers, which are far too large steps here.
fn place(tile: Tile, room: Rect) -> Rect {
    let fine = 4096.0;
    tile.rect(room.scale(fine), (0.0, 0.0)).scale(1.0 / fine)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiler() -> Tiler {
        Tiler::new(Rect::new(265.0, 121.0, 12.0, 12.0), (1512.0, 982.0), true)
    }

    #[test]
    fn it_stands_where_it_does_on_the_frames() {
        // Frame 89, in points: the button has its middle at 410, and the sheet reaches from 383.5 to 610.8.
        let m = Tiler::new(Rect::new(404.0, 122.0, 12.0, 11.8), (1512.0, 982.0), true);
        assert!((m.rect.x - 383.5).abs() < 0.6 && (m.rect.right() - 610.8).abs() < 0.6, "{:?}", m.rect);
        assert!((m.rect.y - 149.3).abs() < 0.6 && (m.rect.h - 190.0).abs() < 1.0, "{:?}", m.rect);
        // It never leaves the display, and its tail never leaves the sheet.
        for x in [0.0, 1490.0] {
            let m = Tiler::new(Rect::new(x, 20.0, 14.0, 14.0), (1512.0, 982.0), true);
            assert!(m.rect.x >= 6.0 && m.rect.right() <= 1506.0);
            assert!(m.tail - TAIL.half >= m.rect.x && m.tail + TAIL.half <= m.rect.right());
        }
    }

    #[test]
    fn it_fades_as_on_the_frames() {
        // What was left of the bright pictures in scene 96, by the time since the first of its frames.
        let mut m = tiler();
        m.close();
        let mut t = 0.009;
        for (at, left) in [(0.041, 0.737), (0.075, 0.375), (0.108, 0.198), (0.175, 0.037)] {
            while t < at {
                m.step(true, 0.0005);
                t += 0.0005;
            }
            assert!((m.light.value - left).abs() < 0.03, "{at}: {} and not {left}", m.light.value);
            assert!(!m.gone());
        }
        (0..60).for_each(|_| {
            m.step(true, 0.001);
        });
        assert!(m.gone(), "the window can begin to move");
    }

    #[test]
    fn every_place_can_be_chosen() {
        let mut m = tiler();
        for (i, want) in CHOICES.iter().enumerate() {
            let r = m.picture(i);
            assert!(m.point(r.cx(), r.cy()) && m.choice() == Some(*want));
            assert!(!m.point(r.x, r.y), "the same cell");
        }
        let r = m.last();
        assert!(m.point(r.cx(), r.cy()) && m.choice() == Some(Choice::Full));
        m.point(m.rect.x + 2.0, m.rect.y + 2.0);
        assert_eq!(m.choice(), None);
        // The cells do not touch each other or the lines between the groups.
        for i in 0..7 {
            assert!(i % 4 == 3 || m.cell(i).right() < m.cell(i + 1).x);
            assert!(m.cell(i).bottom() < m.rect.y + LINES[i / 4]);
        }
    }

    #[test]
    fn it_waits_for_the_pointer_and_goes_without_it() {
        let mut m = tiler();
        assert!(m.holds(m.button.cx(), m.button.cy()) && m.holds(m.button.cx(), m.rect.y - 3.0) && m.holds(m.rect.cx(), m.rect.cy()));
        assert!(!m.holds(m.rect.right() + 9.0, m.rect.cy()));
        (0..20).for_each(|_| assert!(!m.step(false, 0.01)));
        assert!(!m.step(true, 0.01), "back in time");
        (0..30).for_each(|_| {
            m.step(false, 0.01);
        });
        assert!(m.is_closing());
        let before = m.choice();
        m.point(m.picture(0).cx(), m.picture(0).cy());
        assert_eq!(m.choice(), before, "nothing lights up any more");
    }

    #[test]
    fn the_halves_are_on_a_sheet_of_their_own() {
        let screen = (1512.0, 982.0);
        let mut m = tiler().with_sides(screen);
        let (row, more) = (m.last(), m.more.unwrap());
        assert!((m.row(0).cy() - row.cy()).abs() < 0.01 && more.x > row.right() - 10.0, "next to its row: {more:?}");
        assert!(m.window().right() >= more.right() + 30.0 && !m.holds(more.cx(), more.cy()));
        let inside = |m: &mut Tiler, i| {
            let r = m.row(i);
            m.point(r.cx(), r.cy());
            m.choice()
        };
        assert_eq!(inside(&mut m, 1), None, "it is not there yet");
        m.point(row.cx(), row.cy());
        assert!(!m.step(true, 0.09) && !m.open && m.step(true, 0.02) && m.open);
        assert_eq!(m.choice(), Some(Choice::Full), "a click on the row still means all of the display");
        // On the way down to the last row the pointer leaves the first sheet.
        m.point(row.right() - 4.0, m.rect.bottom() + 1.0);
        assert!(m.open);
        assert_eq!([0, 1, 2].map(|i| inside(&mut m, i)), [Some(Choice::Full), Some(Choice::Split(Side::Left)), Some(Choice::Split(Side::Right))]);
        assert!(m.holds(more.cx(), more.cy()));
        let r = m.cell(4);
        m.point(r.cx(), r.cy());
        assert!(!m.open && m.choice() == Some(Choice::Tile(Tile::Fill)));
        // At the right end of a display it goes to the other side, and at the lower one up.
        let m = Tiler::new(Rect::new(1400.0, 780.0, 14.0, 14.0), screen, true).with_sides(screen);
        assert!(m.more.unwrap().right() < m.rect.x + 10.0 && m.more.unwrap().bottom() < 980.0);
        assert!(tiler().more.is_none());
    }

    #[test]
    fn the_pictures_have_their_windows_where_they_belong() {
        let k = 4.0;
        let of = |choice: Choice| {
            let mut c = Canvas::new(120, 100);
            paint_picture(&mut c, Rect::new(4.0, 4.0, PICTURE.0 * k, PICTURE.1 * k), choice, Rgba::WHITE, k);
            c
        };
        let at = |c: &Canvas, x: f32, y: f32| c.px[(4.0 + PICTURE.1 * k * y) as usize * 120 + (4.0 + PICTURE.0 * k * x) as usize][3];
        let left = of(Choice::Tile(Tile::Left));
        assert_eq!((at(&left, 0.3, 0.5), at(&left, 0.7, 0.5)), (255, 0));
        let low = of(Choice::Tile(Tile::Bottom));
        assert_eq!((at(&low, 0.5, 0.3), at(&low, 0.5, 0.7)), (0, 255));
        let three = of(Choice::Group(Group::Three));
        assert!(at(&three, 0.3, 0.5) == 255 && (40..90).contains(&at(&three, 0.7, 0.3)) && (40..90).contains(&at(&three, 0.7, 0.7)));
        assert_eq!(at(&three, 0.7, 0.5), 0, "a gap between the quarters");
        assert!(at(&of(Choice::Group(Group::Quarters)), 0.7, 0.7) == 255);
    }
}
