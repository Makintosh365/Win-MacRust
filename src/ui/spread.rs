//! What opens over a folder in the Dock: a fan of the things in it, or a grid of them on a sheet of glass.
//!
//! The measures are from two recordings of macOS 26, "Your Mac Dock Can Do More Than Just Open Apps" (the fan, at 1:17 and
//! 1:25) and "Here's How To Replace Launchpad" (the grid, at 4:46 and 4:54). A cell is the place of an icon in the Dock.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::motion::{Ramp, Spring};
use super::side::Side;
use super::sign::Sign;
use super::stack::{Thing, fitted, is_sheet};
use super::t;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Band, Canvas, Pixels, draw_rows, Rect, Rgba, Tail, over};
use crate::gfx::glass::{Backdrop, Glass, Pane, bubble, plate};
use crate::gfx::text::{Text, Weight};

/// A thing with its picture, as soon as there is one.
#[derive(Clone)]
pub struct Card {
    pub thing: Thing,
    pub picture: Option<Arc<Bitmap>>,
}

/// What is at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Thing(usize),
    /// The button that shows the folder in the finder.
    Finder,
    Back,
    /// Glass with nothing on it.
    Sheet,
}

// ---- the fan

/// How far the first thing stands above the icon, and each one above the last, in cells.
const FIRST: f32 = 0.355;
const STEP: f32 = 1.227;
/// The row bends to the right with the square of its number, by so many cells.
const BEND: f32 = 0.0142;
/// The longer side of a picture, in cells; on the pile in the Dock it is smaller.
const CARD: f32 = 1.09;
const PILED: f32 = 0.80;
/// How long it takes to open and to close.
const OPEN: f32 = 0.19;
const CLOSE: f32 = 0.20;
/// The names: how high, the room at both ends, how far from the picture, and how wide at most, in points.
const NAME_H: f32 = 28.0;
const NAME_PAD: f32 = 13.0;
const NAME_GAP: f32 = 8.0;
const NAME_MOST: f32 = 250.0;
/// More things than this are only in the finder.
const MOST: usize = 10;

struct Leaf {
    card: Option<Card>,
    name: String,
    /// The picture and the name as they are drawn, with their sizes in points.
    face: Option<Bitmap>,
    label: Option<Bitmap>,
    wide: f32,
}

pub struct Fan {
    root: (f32, f32),
    cell: f32,
    dark: bool,
    /// From the Dock upwards; the last one is the button.
    leaves: Vec<Leaf>,
    ramp: Ramp,
    open: bool,
    pressed: Option<usize>,
    k: f32,
}

/// Room around what is drawn for its shadow, in points.
const ROOM: f32 = 12.0;

impl Fan {
    /// Over the icon in the middle of `root`; `top` is where the room for it ends.
    pub fn new(mut cards: Vec<Card>, root: (f32, f32), cell: f32, top: f32, dark: bool, text: &mut Text) -> Fan {
        let room = ((root.1 - top) / cell - FIRST - 0.6) / STEP;
        let most = (room as usize).saturating_sub(1).clamp(1, MOST);
        let more = cards.len().saturating_sub(most);
        cards.truncate(most);
        let leaf = |card: Option<Card>, name: String, text: &mut Text| {
            let wide = text.line_within(&name, 13.0, Weight::Regular, NAME_MOST).width + 2.0 * NAME_PAD;
            Leaf { card, name, face: None, label: None, wide }
        };
        let mut leaves: Vec<Leaf> = cards.into_iter().map(|c| (c.thing.name.clone(), c)).map(|(n, c)| leaf(Some(c), n, text)).collect();
        let words = if more > 0 { format!("{} {more} {}", t("Ещё", "More:"), t("в Finder", "in Finder")) } else { t("Открыть в Finder", "Open in Finder").into() };
        leaves.push(leaf(None, words, text));
        Fan { root, cell, dark, leaves, ramp: Ramp::at(0.0), open: true, pressed: None, k: 0.0 }
    }

    /// The glass of the names.
    fn glass(dark: bool) -> Glass {
        Glass { range: if dark { (0.17, 0.36) } else { (0.62, 0.99) }, body: 0.90, saturation: 3.0, shadow: 0.14, shadow_blur: 7.0, shadow_y: 2.0, bend: 8.0, depth: 6.0, ..Glass::menu(dark) }
    }

    /// The middle of a leaf when it is open by `p`, and how far it is turned.
    fn place(&self, i: usize, p: f32) -> ((f32, f32), f32) {
        let j = (i + 1) as f32;
        let (x, y) = (BEND * j * j, FIRST + STEP * j);
        ((self.root.0 + x * self.cell * p, self.root.1 - y * self.cell * p), (2.0 * BEND * j / STEP).atan() * p)
    }

    pub fn window(&self) -> Rect {
        let half = CARD * 0.5 * self.cell;
        let (mut l, mut r) = (self.root.0 - half, self.root.0 + half);
        for (i, leaf) in self.leaves.iter().enumerate() {
            let ((x, _), a) = self.place(i, 1.0);
            l = l.min(x - (half + NAME_GAP + leaf.wide) * a.cos() - NAME_H * a.sin());
            r = r.max(x + half * 1.3);
        }
        let ((_, y), a) = self.place(self.leaves.len() - 1, 1.0);
        let widest = self.leaves.iter().map(|l| l.wide).fold(0.0, f32::max);
        let top = y - half * 1.3 - widest * a.sin() * 0.5;
        let r = Rect::new(l, top, r - l, self.root.1 + half * 1.2 - top).grow(ROOM);
        Rect::new(r.x.floor(), r.y.floor(), r.w.ceil(), r.h.ceil())
    }

    /// Makes the names ready; `behind` is a picture of the part of the screen under `window()`.
    pub fn dress(&mut self, text: &mut Text, behind: &Backdrop, k: f32) {
        self.k = k;
        let (pane, win) = (Pane::new(Fan::glass(self.dark), behind), self.window());
        let ink = if self.dark { Rgba::WHITE.alpha(0.95) } else { Rgba::BLACK.alpha(0.80) };
        let half = CARD * 0.5 * self.cell;
        for i in 0..self.leaves.len() {
            let ((x, y), a) = self.place(i, 1.0);
            let wide = self.leaves[i].wide;
            let (w, h) = (((wide + 2.0 * ROOM) * k).ceil(), ((NAME_H + 2.0 * ROOM) * k).ceil());
            let far = half + NAME_GAP + wide * 0.5;
            // It is drawn straight and turned afterwards, with the glass for the place where it ends up.
            let origin = ((x - far * a.cos() - win.x) * k - w * 0.5, (y - far * a.sin() - win.y) * k - h * 0.5);
            let mut c = Canvas::new(w as i32, h as i32);
            let r = Rect::new(ROOM * k, ROOM * k, wide * k, NAME_H * k);
            plate(&mut c, r, NAME_H * 0.5 * k, &pane, origin, k);
            let line = text.line_within(&self.leaves[i].name, 13.0 * k, Weight::Regular, NAME_MOST * k);
            text.draw_centered(&mut c, &line, r.x + NAME_PAD * k, r.cy(), ink);
            self.leaves[i].label = Some(Bitmap::from_canvas(c));
            self.dress_face(i);
        }
    }

    fn dress_face(&mut self, i: usize) {
        let k = self.k;
        let side = ((CARD * self.cell + 2.0 * ROOM) * k).ceil();
        let mut c = Canvas::new(side as i32, side as i32);
        match &self.leaves[i].card {
            Some(Card { picture: Some(b), .. }) => {
                let r = fitted(b, CARD * self.cell * k);
                let r = r.shift((side - r.w) * 0.5, (side - r.h) * 0.5);
                if is_sheet(b) {
                    c.shadow(r, 3.0 * k, 6.0 * k, 2.0 * k, 0.22);
                }
                c.image(r, b, 1.0, 0.0);
            }
            Some(_) => {}
            None => {
                let r = Rect::new(ROOM * k, ROOM * k, side - 2.0 * ROOM * k, side - 2.0 * ROOM * k);
                let (glass, ink) = if self.dark { (Rgba::hex(0x3c3c40), Rgba::WHITE) } else { (Rgba::hex(0xe9e9ec), Rgba::BLACK) };
                c.shadow(r, r.w * 0.5, 6.0 * k, 2.0 * k, 0.20);
                c.fill(r, r.w * 0.5, glass.alpha(0.88));
                c.stroke(r, r.w * 0.5, k, ink.alpha(0.14));
                Sign::Leave.draw(&mut c, r.cx(), r.cy(), r.w / 46.0, ink.alpha(0.62));
            }
        }
        self.leaves[i].face = Some(Bitmap::from_canvas(c));
    }

    pub fn set_picture(&mut self, path: &Path, b: &Arc<Bitmap>) -> bool {
        let Some(i) = self.leaves.iter().position(|l| l.card.as_ref().is_some_and(|c| c.thing.path == path)) else { return false };
        if let Some(c) = &mut self.leaves[i].card {
            c.picture = Some(b.clone());
        }
        if self.k > 0.0 {
            self.dress_face(i);
        }
        true
    }

    pub fn thing(&self, i: usize) -> Option<&Thing> {
        self.leaves.get(i)?.card.as_ref().map(|c| &c.thing)
    }

    /// The things whose pictures have not come yet.
    pub fn missing(&self) -> Vec<PathBuf> {
        self.leaves.iter().filter_map(|l| l.card.as_ref()).filter(|c| c.picture.is_none()).map(|c| c.thing.path.clone()).collect()
    }

    /// How far it is open, from 0 to 1.
    pub fn part(&self) -> f32 {
        self.ramp.value()
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.ramp.step(self.open, if self.open { OPEN } else { CLOSE }, dt)
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn gone(&self) -> bool {
        !self.open && self.ramp.even() == 0.0
    }

    /// Darkens what the button of the mouse is down on. Returns whether that changed anything.
    pub fn press(&mut self, hit: Option<Hit>) -> bool {
        let next = match hit {
            Some(Hit::Thing(i)) => Some(i),
            Some(Hit::Finder) => Some(self.leaves.len() - 1),
            _ => None,
        };
        std::mem::replace(&mut self.pressed, next) != next
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let half = CARD * 0.5 * self.cell;
        let i = (0..self.leaves.len()).find(|&i| {
            let (m, a) = self.place(i, 1.0);
            let ((dx, dy), (sin, cos)) = ((x - m.0, y - m.1), a.sin_cos());
            let (px, py) = (dx * cos + dy * sin, dy * cos - dx * sin);
            px.abs() <= half && py.abs() <= half || px < 0.0 && px >= -(half + NAME_GAP + self.leaves[i].wide) && py.abs() <= NAME_H * 0.5
        })?;
        Some(if i + 1 == self.leaves.len() { Hit::Finder } else { Hit::Thing(i) })
    }

    /// Draws it on a canvas that covers `window()`. It is high and narrow, so every core gets a piece of its height.
    pub fn paint(&self, c: &mut Canvas) {
        let h = c.h;
        draw_rows(&mut c.px, c.w, 4, |i| h * i / 4, |band, y| {
            band.clear();
            self.paint_band(band, y);
        });
    }

    /// The part of it that begins at row top.
    fn paint_band(&self, c: &mut Canvas<impl Pixels>, top: i32) {
        let (win, k, p) = (self.window(), self.k, self.part());
        let half = CARD * 0.5 * self.cell;
        // The nearer ones lie in front of those above them.
        for (i, leaf) in self.leaves.iter().enumerate().rev() {
            let ((x, y), a) = self.place(i, p);
            let at = ((x - win.x) * k, (y - win.y) * k - top as f32);
            // A name reaches as far up or down as its slant takes it.
            let reach = (half * 1.5 + ROOM + (half + NAME_GAP + leaf.wide) * a.sin().abs()) * k;
            if at.1 + reach < 0.0 || at.1 - reach > c.h as f32 {
                continue;
            }
            let words = ((p - 0.12) / 0.88).clamp(0.0, 1.0);
            if let Some(b) = leaf.label.as_ref().filter(|_| words > 0.0) {
                let (scale, l) = (0.35 + 0.65 * p, b.full());
                let far = (half + (NAME_GAP + leaf.wide * 0.5) * scale) * k;
                c.turned((at.0 - far * a.cos(), at.1 - far * a.sin()), (l.w as f32 * scale, l.h as f32 * scale), a, b, words.powf(1.4), 0.0);
            }
            if let Some(b) = &leaf.face {
                let scale = (PILED + (CARD - PILED) * p) / CARD;
                let solid = if leaf.card.is_none() { (p / 0.2).min(1.0) } else { 1.0 };
                let side = b.full().w as f32 * scale;
                c.turned(at, (side, side), a, b, solid, if self.pressed == Some(i) { 0.35 } else { 0.0 });
            }
            // Between the picture and its name the click must not fall through.
            if self.open {
                c.catch_clicks(Rect::new(at.0 - (half + NAME_GAP + leaf.wide) * k, at.1 - NAME_H * 0.5 * k, (half + NAME_GAP + leaf.wide) * k, NAME_H * k));
            }
        }
    }
}

// ---- the grid

/// From one thing to the next, and the room on both sides, in points.
const PITCH: (f32, f32) = (123.0, 122.5);
const SIDE: f32 = 16.0;
/// From the upper edge to the middle of the title, of the first pictures and of their names, and what is left below the
/// last names.
const TITLE_Y: f32 = 17.0;
const PICTURE_Y: f32 = 84.0;
const NAME_Y: f32 = 140.0;
const BELOW: f32 = 24.0;
const RADIUS: f32 = 24.0;
/// How far the sheet stands above the Dock, tail and all.
const ABOVE: f32 = 18.0;
const TAIL: (f32, f32) = (14.0, 10.0);
/// Pictures of folders have more air in them than those of programs and photographs.
const FOLDER: f32 = 96.0;
const PICTURE: f32 = 86.0;
const RING: f32 = 62.0;
/// Room around the sheet for its shadow.
const MARGIN: f32 = 34.0;
/// The spring of its growth, in radians a second, and how large a sheet is at first that comes out of another one.
const GROW: f32 = 28.0;
const WITHIN: f32 = 0.35;
/// How long the sheet takes to fade that another one takes the place of.
const YIELD: f32 = 0.12;
/// Where the names scroll away under the title.
const HEAD: f32 = 34.0;
/// A folder may hold hundreds of things. A sheet as large as the display could not be drawn in time, and nobody looks
/// for anything on it: from here on it scrolls, and half a row shows that there is more.
const WIDEST: usize = 8;
const TALLEST: f32 = 5.5;
/// How many things can be in sight at most.
pub const IN_SIGHT: usize = WIDEST * (TALLEST as usize + 1);
/// The part of a place that a picture and its name take up, above and below the middle of the picture.
const CELL: (f32, f32) = (52.0, 68.0);

pub struct Grid {
    title: String,
    /// Whether it came out of another one.
    pub inner: bool,
    cards: Vec<Card>,
    columns: usize,
    pub rect: Rect,
    tail: f32,
    /// Whether it points at its icon with that.
    points: bool,
    /// It grows out of this point, from this part of its size.
    root: (f32, f32),
    from: f32,
    grown: Spring,
    open: bool,
    /// While another sheet takes its place it only fades.
    fading: Option<Ramp>,
    dark: bool,
    scroll: f32,
    goal: f32,
    pressed: Option<Hit>,
    pane: Option<Pane>,
    /// The glass and the title, which stay while the rest scrolls.
    ground: Option<Canvas>,
    /// The things with their names, each as it is laid on the sheet.
    cells: HashMap<usize, Canvas>,
    /// All of it as it was drawn last, and whether that is still right.
    sheet: Option<Canvas>,
    stale: bool,
    /// The same with smaller copies, for the way.
    whole: Option<Bitmap>,
}

impl Grid {
    /// Over the icon in the middle of `root`, above the Dock, which begins at `ground`; `top` is where the room ends.
    #[allow(clippy::too_many_arguments)]
    pub fn new(title: String, cards: Vec<Card>, root: (f32, f32), ground: f32, top: f32, width: f32, inner: bool, dark: bool) -> Grid {
        let n = cards.len() + 1;
        let widest = (((width - 20.0 - 2.0 * SIDE) / PITCH.0) as usize).max(1);
        let columns = n.min(((n as f32).sqrt().ceil() as usize).max(4)).min(widest).min(WIDEST);
        let rows = n.div_ceil(columns) as f32;
        let whole = NAME_Y + (rows - 1.0) * PITCH.1 + BELOW;
        let room = (ground - ABOVE - top - 8.0).min(NAME_Y + (TALLEST - 1.0) * PITCH.1 + BELOW);
        let (w, h) = (columns as f32 * PITCH.0 + 2.0 * SIDE, whole.min(room));
        let x = (root.0 - w * 0.5).clamp(10.0, (width - w - 10.0).max(10.0)).round();
        let rect = Rect::new(x, (ground - ABOVE - h).round(), w, h);
        let tail = root.0.clamp(rect.x + RADIUS + TAIL.0, rect.right() - RADIUS - TAIL.0);
        Grid { title, inner, cards, columns, rect, tail, points: true, root, from: 0.0, grown: Spring::at(0.0), open: true, fading: None, dark, scroll: 0.0, goal: 0.0, pressed: None, pane: None, ground: None, cells: HashMap::new(), sheet: None, stale: true, whole: None }
    }

    /// The same next to a Dock at the side: `free` is what that leaves of the display. The sheet stands beside the icon,
    /// as names do there, and has no tail either.
    #[allow(clippy::too_many_arguments)]
    pub fn beside(title: String, cards: Vec<Card>, root: (f32, f32), side: Side, free: (f32, f32, f32, f32), top: f32, inner: bool, dark: bool) -> Grid {
        let mut g = Grid::new(title, cards, root, free.3, top, free.2 - free.0, inner, dark);
        g.rect.x = if side == Side::Left { free.0 + ABOVE } else { free.2 - ABOVE - g.rect.w }.round();
        let low = (free.3 - 12.0 - g.rect.h).max(top);
        g.rect.y = (root.1 - g.rect.h * 0.5).clamp(top, low).round();
        g.points = false;
        g
    }

    /// Lets it grow out of a place on another sheet, or appear where it is when that lay on top of it.
    pub fn grow_from(&mut self, place: Option<(f32, f32)>) {
        (self.root, self.from) = (place.unwrap_or((self.rect.cx(), self.rect.cy())), if place.is_some() { WITHIN } else { 1.0 });
    }

    fn most(&self) -> f32 {
        let rows = (self.cards.len() + 1).div_ceil(self.columns) as f32;
        (NAME_Y + (rows - 1.0) * PITCH.1 + BELOW - self.rect.h).max(0.0)
    }

    pub fn window(&self) -> Rect {
        let r = self.rect.grow(MARGIN);
        // On its way it may reach down to the icon.
        let low = r.bottom().max(self.root.1 + 10.0);
        // Next to a Dock at the side that is to the left or to the right.
        let (left, right) = if self.points { (r.x, r.right()) } else { (r.x.min(self.root.0 - 10.0), r.right().max(self.root.0 + 10.0)) };
        Rect::new(left.floor(), r.y.floor(), (right - left).ceil() + 1.0, (low - r.y.floor()).ceil())
    }

    /// Takes the glass for it; `behind` is a picture of the part of the screen under `window()`.
    pub fn dress(&mut self, behind: &Backdrop) {
        self.pane = Some(Pane::new(Glass::menu(self.dark), behind));
        (self.ground, self.stale) = (None, true);
    }

    /// Returns whether it has to be drawn again for that. On its way the sheet stays as it is: dozens of pictures come then,
    /// and each would hold it up.
    pub fn set_picture(&mut self, path: &Path, b: &Arc<Bitmap>) -> bool {
        let Some((i, c)) = self.cards.iter_mut().enumerate().find(|(_, c)| c.thing.path == path) else { return false };
        if c.picture.as_ref().is_some_and(|p| Arc::ptr_eq(p, b)) {
            return false;
        }
        c.picture = Some(b.clone());
        self.cells.remove(&i);
        self.stale = true;
        self.is_still()
    }

    pub fn thing(&self, i: usize) -> Option<&Thing> {
        self.cards.get(i).map(|c| &c.thing)
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The things in sight, and a row more, whose pictures have not come yet.
    pub fn missing(&self) -> Vec<PathBuf> {
        let first = ((self.goal / PITCH.1) as usize).saturating_sub(1) * self.columns;
        let n = ((self.rect.h / PITCH.1) as usize + 3) * self.columns;
        self.cards.iter().skip(first).take(n).filter(|c| c.picture.is_none()).map(|c| c.thing.path.clone()).collect()
    }

    /// Where the picture of a thing is.
    pub fn place_of(&self, path: &Path) -> Option<(f32, f32)> {
        self.cards.iter().position(|c| c.thing.path == path).map(|i| self.middle(i))
    }

    fn is_still(&self) -> bool {
        self.open && self.fading.is_none() && self.grown.value == 1.0
    }

    pub fn part(&self) -> f32 {
        self.grown.value.clamp(0.0, 1.0)
    }

    /// Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32) -> bool {
        let before = self.grown.value;
        self.grown.step(if self.open { 1.0 } else { 0.0 }, 2.0 * std::f32::consts::PI / GROW, dt);
        // Also with the very last step, after which it is drawn as it stays.
        let mut moved = self.grown.value != before;
        if let Some(f) = &mut self.fading {
            moved |= f.step(false, YIELD, dt);
        }
        if (self.scroll - self.goal).abs() > 0.2 {
            self.scroll += (self.goal - self.scroll) * (1.0 - (-dt * 24.0).exp());
            (moved, self.stale) = (true, true);
        } else if self.scroll != self.goal {
            (self.scroll, moved, self.stale) = (self.goal, true, true);
        }
        moved
    }

    /// Goes back to where it came from, or to a place on another sheet.
    pub fn close(&mut self, into: Option<(f32, f32)>) {
        self.open = false;
        if let Some(p) = into {
            (self.root, self.from) = (p, WITHIN);
        }
    }

    /// Fades where it is, because another one has come out of it.
    pub fn give_way(&mut self) {
        self.fading = Some(Ramp::at(1.0));
    }

    pub fn gone(&self) -> bool {
        !self.open && self.grown.value < 0.06 || self.fading.is_some_and(|f| f.even() == 0.0)
    }

    pub fn wheel(&mut self, notches: f32) {
        self.goal = (self.goal - notches * PITCH.1 * 0.8).clamp(0.0, self.most());
        self.pressed = None;
    }

    pub fn press(&mut self, hit: Option<Hit>) -> bool {
        let changed = std::mem::replace(&mut self.pressed, hit) != hit;
        self.stale |= changed;
        changed
    }

    fn back(&self) -> Rect {
        Rect::new(self.rect.x + 14.0, self.rect.y + 7.0, 22.0, 20.0)
    }

    /// The middle of a place, on the screen.
    pub fn middle(&self, i: usize) -> (f32, f32) {
        let (x, y) = (i % self.columns, i / self.columns);
        (self.rect.x + SIDE + PITCH.0 * (x as f32 + 0.5), self.rect.y + PICTURE_Y + PITCH.1 * y as f32 - self.scroll)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if !self.rect.contains(x, y) {
            return None;
        }
        if self.inner && self.back().grow(5.0).contains(x, y) {
            return Some(Hit::Back);
        }
        if y < self.rect.y + HEAD {
            return Some(Hit::Sheet);
        }
        let i = (0..=self.cards.len()).find(|&i| {
            let m = self.middle(i);
            (x - m.0).abs() < PITCH.0 * 0.45 && y > m.1 - 48.0 && y < m.1 + NAME_Y - PICTURE_Y + 10.0
        });
        Some(i.map_or(Hit::Sheet, |i| if i == self.cards.len() { Hit::Finder } else { Hit::Thing(i) }))
    }

    /// The rows of a canvas at `origin` on which there is anything of it now: the first one, and where they end.
    pub fn rows(&self, origin: (f32, f32), k: f32) -> (i32, i32) {
        let (win, scale) = (self.window(), self.scale());
        let at = |y: f32| (self.root.1 + (y - self.root.1) * scale - origin.1) * k;
        let (a, b) = if self.is_still() { (win.y - origin.1, win.bottom() - origin.1) } else { (at(win.y) / k, at(win.bottom()) / k) };
        ((a * k).floor() as i32 - 1, (b * k).ceil() as i32 + 1)
    }

    fn scale(&self) -> f32 {
        self.from + (1.0 - self.from) * self.part()
    }

    /// Draws it on a canvas whose corner is at `origin` on the screen, in points.
    pub fn paint(&mut self, c: &mut Canvas, text: &mut Text, origin: (f32, f32), k: f32) {
        let (win, still) = (self.window(), self.is_still());
        if self.sheet.is_none() || self.stale && still {
            self.draw_sheet(text, k);
        }
        let Some(sheet) = &self.sheet else { return };
        if still {
            self.whole = None;
            return lay(c, sheet, (((win.x - origin.0) * k).round() as i32, ((win.y - origin.1) * k).round() as i32));
        }
        let b = self.whole.get_or_insert_with(|| Bitmap::from_canvas(Canvas { w: sheet.w, h: sheet.h, px: sheet.px.clone() }));
        let v = self.grown.value.clamp(0.0, 1.0);
        let scale = self.from + (1.0 - self.from) * v;
        let l = b.full();
        let (w, h) = (l.w as f32 * scale, l.h as f32 * scale);
        let at = |root: f32, corner: f32, origin: f32| (root + (corner - root) * scale - origin) * k;
        let solid = v.powf(1.2) * self.fading.map_or(1.0, |f| f.value());
        let to = Rect::new(at(self.root.0, win.x, origin.0), at(self.root.1, win.y, origin.1), w, h);
        in_rows(c, (to.y.floor() as i32, to.bottom().ceil() as i32), |band, top| band.image(to.shift(0.0, -top as f32), b, solid, 0.0));
    }

    /// The sheet itself while it is open and nothing moves it: it need not be copied anywhere to be shown.
    pub fn at_rest(&mut self, text: &mut Text, k: f32) -> Option<&Canvas> {
        if !self.is_still() {
            return None;
        }
        if self.stale || self.sheet.is_none() {
            self.draw_sheet(text, k);
        }
        self.whole = None;
        self.sheet.as_ref()
    }

    fn ink(&self) -> Rgba {
        if self.dark { Rgba::WHITE.alpha(0.94) } else { Rgba::BLACK.alpha(0.82) }
    }

    /// The whole sheet at its full size, on a canvas as large as its window.
    fn draw_sheet(&mut self, text: &mut Text, k: f32) {
        self.stale = false;
        let old = self.sheet.take();
        let win = self.window();
        if self.ground.is_none() {
            let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            self.paint_ground(&mut c, text, k);
            self.ground = Some(c);
        }
        let ink = self.ink();
        let seen: Vec<usize> = (0..=self.cards.len()).filter(|i| self.is_in_sight(*i)).collect();
        // Those far away would only take room.
        self.cells.retain(|i, _| seen.first().is_some_and(|f| i + 4 * IN_SIGHT > *f) && seen.last().is_some_and(|l| *i < l + 4 * IN_SIGHT));
        for &i in &seen {
            if !self.cells.contains_key(&i) {
                let cell = self.paint_cell(i, text, k, ink, 0.0);
                self.cells.insert(i, cell);
            }
        }
        // Where every one of them belongs. The one that is held down looks different, and only for a moment.
        let held = seen.iter().copied().find(|i| self.pressed == Some(self.hit_of(*i))).map(|i| (i, self.paint_cell(i, text, k, ink, 0.35)));
        let laid: Vec<(&Canvas, i32, i32)> = seen
            .iter()
            .filter_map(|i| {
                let cell = held.as_ref().filter(|h| h.0 == *i).map(|h| &h.1).or_else(|| self.cells.get(i))?;
                let (x, y) = self.middle(*i);
                Some((cell, ((x - win.x) * k).round() as i32 - cell.w / 2, ((y - CELL.0 - win.y) * k).round() as i32))
            })
            .collect();
        // What is scrolled away ends below the title and above the lower edge.
        let most = self.most();
        let view = if most > 0.0 { ((self.rect.y + HEAD - win.y) * k, (self.rect.bottom() - 5.0 - win.y) * k) } else { (0.0, f32::MAX) };
        let Some(ground) = &self.ground else { return };
        // The old one is drawn over: new memory for millions of pixels takes longer than all the rest.
        let mut c = old.filter(|c| (c.w, c.h) == (ground.w, ground.h)).unwrap_or_else(|| Canvas::new(ground.w, ground.h));
        in_bands(&mut c, |band, top| {
            let from = (top * ground.w) as usize;
            let n = band.px.len();
            band.px.copy_from_slice(&ground.px[from..from + n]);
            for (cell, x, y) in &laid {
                lay_between(band, cell, (*x, y - top), (view.0 as i32 - top, (view.1 as i32).saturating_sub(top)));
            }
        });
        let px = |r: Rect| r.shift(-win.x, -win.y).scale(k);
        if self.inner {
            let r = px(self.back());
            c.fill(r, 6.0 * k, ink.alpha(if self.pressed == Some(Hit::Back) { 0.22 } else { 0.10 }));
            Sign::Back.draw(&mut c, r.cx() - 0.5 * k, r.cy(), 0.72 * k, ink);
        }
        if most > 0.0 {
            let high = self.rect.h - HEAD - 5.0;
            let track = high - 16.0;
            let size = (track * high / (high + most)).max(30.0);
            let bar = Rect::new(self.rect.right() - 10.0, self.rect.y + HEAD + 8.0 + (track - size) * self.scroll / most, 6.0, size);
            c.fill(px(bar), 3.0 * k, ink.alpha(0.30));
        }
        self.sheet = Some(c);
    }

    fn paint_ground(&self, c: &mut Canvas, text: &mut Text, k: f32) {
        let Some(pane) = &self.pane else { return };
        let win = self.window();
        let sheet = self.rect.shift(-win.x, -win.y).scale(k);
        let tail = self.points.then(|| Tail { x: self.tail, half: TAIL.0, depth: TAIL.1 }.shift(-win.x).scale(k));
        in_bands(c, |band, top| bubble(band, sheet.shift(0.0, -top as f32), RADIUS * k, tail, pane, (0.0, top as f32), k));
        let line = text.line_within(&self.title, 14.0 * k, Weight::Regular, sheet.w - 110.0 * k);
        text.draw_centered(c, &line, sheet.cx() - line.width * 0.5, sheet.y + TITLE_Y * k, self.ink());
    }

    fn is_in_sight(&self, i: usize) -> bool {
        let y = self.middle(i).1;
        y + CELL.1 > self.rect.y && y - CELL.0 < self.rect.bottom()
    }

    /// The last place is the button that leads into the finder.
    fn hit_of(&self, i: usize) -> Hit {
        if i < self.cards.len() { Hit::Thing(i) } else { Hit::Finder }
    }

    /// One thing with its name.
    fn paint_cell(&self, i: usize, text: &mut Text, k: f32, ink: Rgba, shade: f32) -> Canvas {
        let mut c = Canvas::new((PITCH.0 * k) as i32 / 2 * 2, ((CELL.0 + CELL.1) * k) as i32);
        let (x, y) = (c.w as f32 * 0.5, CELL.0 * k);
        let card = self.cards.get(i);
        match card {
            Some(Card { picture: Some(b), thing }) => {
                let r = fitted(b, if thing.folder { FOLDER } else { PICTURE } * k);
                c.image(Rect::new((x - r.w * 0.5).round(), (y - r.h * 0.5).round(), r.w, r.h), b, 1.0, shade);
            }
            Some(_) => dashes(&mut c, Rect::new(x - 43.0 * k, y - 43.0 * k, 86.0 * k, 86.0 * k), k, ink.alpha(0.70)),
            None => {
                let r = Rect::new(x - RING * 0.5 * k, y - RING * 0.5 * k, RING * k, RING * k);
                let ink = ink.alpha(0.66 + shade);
                c.stroke(r, r.w * 0.5, 2.2 * k, ink);
                Sign::Leave.draw(&mut c, x, y, 1.3 * k, ink);
            }
        }
        let name = card.map_or(t("Открыть в Finder", "Open in Finder"), |c| &c.thing.name);
        let line = text.line_within(name, 13.0 * k, Weight::Regular, (PITCH.0 - 9.0) * k);
        text.draw_centered(&mut c, &line, x - line.width * 0.5, y + (NAME_Y - PICTURE_Y) * k, ink);
        c
    }
}

/// Lets several processors draw a canvas, each some rows of it. `draw` gets what is there already and the first row.
fn in_bands(c: &mut Canvas, draw: impl Fn(&mut Band<'_>, i32) + Sync) {
    let all = (0, c.h);
    in_rows(c, all, draw);
}

/// The same for some rows only.
fn in_rows(c: &mut Canvas, (first, end): (i32, i32), draw: impl Fn(&mut Band<'_>, i32) + Sync) {
    let (first, end, w) = (first.clamp(0, c.h), end.clamp(0, c.h), c.w);
    if end <= first { return; }
    let parts = (1 + w * (end - first) / 80_000).min(8);
    let rows = (end - first + parts - 1) / parts;
    draw_rows(&mut c.px[(first * w) as usize..(end * w) as usize], w, parts, |i| rows * i, |band, y| draw(band, first + y));
}

fn lay(c: &mut Canvas, picture: &Canvas, at: (i32, i32)) {
    lay_between(c, picture, at, (0, i32::MAX));
}

/// Lays a canvas on another one with its corner at a whole pixel, but nothing above or below these rows.
fn lay_between(c: &mut Canvas<impl Pixels>, picture: &Canvas, (x, y): (i32, i32), (from, to): (i32, i32)) {
    let (left, right) = (x.max(0), (x + picture.w).min(c.w));
    if left >= right {
        return;
    }
    for row in y.max(from).max(0)..(y + picture.h).min(to).min(c.h) {
        let start = ((row - y) * picture.w + left - x) as usize;
        let line = &picture.px[start..start + (right - left) as usize];
        for (d, s) in c.row(row)[left as usize..right as usize].iter_mut().zip(line) {
            match s[3] {
                0 => {}
                255 => *d = *s,
                _ => over(d, s[0] as f32, s[1] as f32, s[2] as f32, s[3] as f32),
            }
        }
    }
}

/// The empty place of a picture that has not come yet.
fn dashes(c: &mut Canvas, r: Rect, k: f32, color: Rgba) {
    let (long, line) = (4.6 * k, 1.8 * k);
    let n = (r.w / (long * 1.55)).round().max(1.0);
    let pitch = (r.w - long) / n;
    for i in 0..=n as i32 {
        let d = i as f32 * pitch;
        for y in [r.y, r.bottom() - line] {
            c.fill(Rect::new(r.x + d, y, long, line), 0.0, color);
        }
        for x in [r.x, r.right() - line] {
            c.fill(Rect::new(x, r.y + d, line, long), 0.0, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str) -> Card {
        let picture = Some(Arc::new(Bitmap::new(60, 40, vec![[60, 120, 200, 255]; 2400])));
        Card { thing: Thing { path: format!("C:\\{name}").into(), name: name.into(), folder: false }, picture }
    }

    fn cards(n: usize) -> Vec<Card> {
        (0..n).map(|i| card(&format!("файл {i}.jpg"))).collect()
    }

    fn fan(n: usize) -> Fan {
        Fan::new(cards(n), (849.0, 682.0), 35.3, 40.0, false, &mut Text::new())
    }

    #[test]
    fn the_fan_stands_where_it_does_on_a_mac() {
        // Norway Trip at 1:20,8, measured on a picture on which a cell of the Dock is 35.3 wide.
        let f = fan(5);
        for (i, x, y) in [(0, 852.0, 626.0), (1, 852.0, 583.0), (2, 855.0, 540.0), (3, 858.0, 496.0), (4, 863.0, 453.0), (5, 869.0, 409.0)] {
            let (m, _) = f.place(i, 1.0);
            assert!((m.0 - x).abs() < 3.0 && (m.1 - y).abs() < 2.0, "{i}: {m:?}");
        }
        // The names of the fifth thing and of the button slant by 6.75 and 7.5 degrees.
        assert!((f.place(4, 1.0).1.to_degrees() - 6.75).abs() < 0.3 && (f.place(5, 1.0).1.to_degrees() - 7.5).abs() < 0.7);
    }

    #[test]
    fn next_to_a_dock_at_the_side_the_grid_stands_beside_it() {
        for (side, free, root) in [(Side::Left, (75.0, 0.0, 1440.0, 900.0), (40.0, 700.0)), (Side::Right, (0.0, 0.0, 1365.0, 900.0), (1400.0, 60.0))] {
            for n in [3, 30] {
                let mut g = Grid::beside("Папка".into(), cards(n), root, side, free, 34.0, false, false);
                let r = g.rect;
                assert!(r.x >= free.0 + ABOVE - 1.0 && r.right() <= free.2 - ABOVE + 1.0 && r.y >= 34.0 && r.bottom() <= 890.0, "{side:?} {n}: {r:?}");
                let gap = if side == Side::Left { r.x - free.0 } else { free.2 - r.right() };
                assert!((gap - ABOVE).abs() < 1.0);
                // It grows out of the icon: its window reaches there.
                assert!(g.window().contains(root.0, root.1), "{:?}", g.window());
                g.step(1.0);
                assert_eq!(g.hit(g.middle(0).0, g.middle(0).1), Some(Hit::Thing(0)));
            }
        }
    }

    #[test]
    fn the_fan_opens_and_closes_as_on_a_mac() {
        // How far the button is from the icon, as a part of its way: 1:17,692 and every 33 ms from there, and 1:25,327.
        let run = |f: &mut Fan, t: f32| (0..(t * 1000.0).round() as i32).for_each(|_| {
            f.step(0.001);
        });
        for (t, part) in [(0.049, 0.167), (0.083, 0.39), (0.117, 0.62), (0.150, 0.937), (0.183, 1.0)] {
            let mut f = fan(5);
            run(&mut f, t);
            assert!((f.part() - part).abs() < 0.07, "open at {t}: {}", f.part());
        }
        for (t, part) in [(0.017, 0.956), (0.050, 0.833), (0.084, 0.75), (0.117, 0.48), (0.184, 0.03)] {
            let mut f = fan(5);
            run(&mut f, 0.3);
            f.close();
            run(&mut f, t);
            assert!((f.part() - part).abs() < 0.14, "closed at {t}: {}", f.part());
            run(&mut f, 0.21);
            assert!(f.gone());
        }
    }

    #[test]
    fn too_many_things_are_only_counted() {
        let f = fan(40);
        assert_eq!((f.leaves.len(), f.leaves.last().unwrap().name.as_str()), (11, if t("ru", "en") == "ru" { "Ещё 30 в Finder" } else { "More: 30 in Finder" }));
        // On a low screen there is room for fewer.
        let low = Fan::new(cards(40), (400.0, 400.0), 56.0, 40.0, false, &mut Text::new());
        assert!((3..6).contains(&low.leaves.len()) && low.place(low.leaves.len() - 1, 1.0).0.1 > 40.0);
    }

    #[test]
    fn a_click_finds_the_picture_and_its_name() {
        let f = fan(5);
        let (m, a) = f.place(3, 1.0);
        assert_eq!(f.hit(m.0, m.1), Some(Hit::Thing(3)));
        assert_eq!(f.hit(m.0 - 70.0 * a.cos(), m.1 - 70.0 * a.sin()), Some(Hit::Thing(3)));
        let b = f.place(5, 1.0).0;
        assert_eq!((f.hit(b.0, b.1), f.hit(b.0 + 60.0, b.1)), (Some(Hit::Finder), None));
        assert_eq!(f.thing(3).unwrap().name, "файл 3.jpg");
    }

    fn grid(n: usize) -> Grid {
        Grid::new("Launchpad".into(), cards(n), (1100.0, 850.0), 820.0, 40.0, 1440.0, false, false)
    }

    #[test]
    fn the_grid_is_as_large_as_on_a_mac() {
        // 4:48,316: seven folders and the button, in points.
        let g = grid(7);
        assert!((g.rect.w - 524.0).abs() < 1.0 && (g.rect.h - 287.0).abs() < 1.0, "{:?}", g.rect);
        assert_eq!((g.columns, grid(6).columns, grid(1).columns, grid(15).columns, grid(29).columns), (4, 4, 2, 4, 6));
        // It stays on the screen, and its tail still points at the icon.
        let edge = Grid::new(String::new(), cards(7), (1380.0, 850.0), 820.0, 40.0, 1440.0, false, false);
        assert!(edge.rect.right() <= 1430.0 && (edge.tail - 1380.0).abs() < 1.0);
    }

    #[test]
    fn the_grid_grows_as_on_a_mac() {
        // The width in every picture from 4:46,307 on, as a part of the last one.
        for (t, part) in [(0.039, 0.309), (0.073, 0.59), (0.106, 0.778), (0.139, 0.89), (0.173, 0.958), (0.206, 0.989)] {
            let mut g = grid(7);
            (0..(t * 1000.0) as i32).for_each(|_| {
                g.step(0.001);
            });
            assert!((g.part() - part).abs() < 0.03, "at {t}: {}", g.part());
        }
    }

    #[test]
    fn a_long_grid_scrolls_and_never_too_far() {
        let mut g = grid(200);
        assert!(g.rect.y >= 40.0 && g.most() > 0.0);
        let first = g.middle(0);
        g.wheel(-3.0);
        (0..200).for_each(|_| {
            g.step(0.01);
        });
        assert!(g.middle(0).1 < first.1 - 200.0);
        assert_ne!(g.hit(first.0, first.1), Some(Hit::Thing(0)));
        g.wheel(-500.0);
        (0..400).for_each(|_| {
            g.step(0.01);
        });
        assert_eq!(g.scroll, g.most());
        assert!(g.middle(200).1 < g.rect.bottom());
    }

    #[test]
    fn a_full_folder_stays_small_enough_to_be_drawn_in_time() {
        let g = Grid::new("Загрузки".into(), cards(500), (1900.0, 1390.0), 1348.0, 32.0, 2560.0, false, true);
        assert!(g.columns == WIDEST && g.rect.h < 840.0 && g.most() > 0.0, "{:?}", g.rect);
        assert!((0..500).filter(|i| g.is_in_sight(*i)).count() <= IN_SIGHT);
    }

    #[test]
    fn only_the_rows_it_says_are_drawn() {
        let (mut text, k) = (Text::new(), 1.5);
        let mut g = grid(40);
        g.dress(&Backdrop::flat([140, 112, 115]));
        let win = g.window();
        for (dt, close) in [(0.01, false), (0.03, false), (0.05, false), (3.0, false), (0.03, true), (0.06, true)] {
            if close {
                g.close(None);
            }
            g.step(dt);
            let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            g.paint(&mut c, &mut text, (win.x, win.y), k);
            let (first, end) = g.rows((win.x, win.y), k);
            let there: Vec<i32> = (0..c.h).filter(|y| c.row(*y).iter().any(|p| p[3] > 0)).collect();
            assert!(there.iter().all(|y| (first..end).contains(y)), "{dt} {close}: {first}..{end}, drawn {:?}..{:?}", there.first(), there.last());
        }
    }

    #[test]
    fn pictures_that_come_on_the_way_wait_until_the_sheet_is_open() {
        let (mut text, k) = (Text::new(), 1.0);
        let mut g = grid(7);
        g.dress(&Backdrop::flat([140, 112, 115]));
        let win = g.window();
        let mut paint = |g: &mut Grid| {
            let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            g.paint(&mut c, &mut text, (win.x, win.y), k);
            c
        };
        g.step(0.05);
        paint(&mut g);
        let red = Arc::new(Bitmap::new(60, 60, vec![[0, 0, 255, 255]; 3600]));
        assert!(!g.set_picture(Path::new("C:\\файл 2.jpg"), &red), "nobody waits for it");
        assert!(paint(&mut g).px.iter().all(|p| *p != [0, 0, 255, 255]));
        while g.step(0.02) {}
        // The very last step still asks for a picture: with that it is there.
        let c = paint(&mut g);
        let (x, y) = g.middle(2);
        assert_eq!(c.px[(y - win.y) as usize * c.w as usize + (x - win.x) as usize], [0, 0, 255, 255]);
        assert!(!g.set_picture(Path::new("C:\\файл 2.jpg"), &red), "it has that one already");
    }

    #[test]
    fn the_fan_is_the_same_in_pieces() {
        let (mut text, k) = (Text::new(), 1.5);
        let mut f = Fan::new(cards(7), (849.0, 782.0), 56.0, 40.0, false, &mut text);
        let win = f.window();
        f.dress(&mut text, &Backdrop::flat([140, 112, 115]), k);
        for t in [0.1, 1.0] {
            f.step(t);
            let new = || Canvas::new((win.w * k) as i32, (win.h * k) as i32);
            let (mut whole, mut parts) = (new(), new());
            f.paint_band(&mut whole, 0);
            f.paint(&mut parts);
            let most = whole.px.iter().zip(&parts.px).flat_map(|(a, b)| (0..4).map(move |i| a[i].abs_diff(b[i]))).max();
            assert!(most.unwrap() <= 1, "{most:?}");
        }
    }

    #[test]
    fn both_are_drawn_within_their_windows() {
        let (mut text, k) = (Text::new(), 1.5);
        let mut f = Fan::new(cards(7), (849.0, 782.0), 56.0, 40.0, false, &mut text);
        let win = f.window();
        f.dress(&mut text, &Backdrop::flat([140, 112, 115]), k);
        f.step(1.0);
        let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        f.paint(&mut c);
        let clear = |c: &Canvas| (0..c.w).all(|x| c.px[x as usize][3] < 12) && (0..c.h).all(|y| c.px[(y * c.w) as usize][3] < 12 && c.px[(y * c.w + c.w - 1) as usize][3] < 12);
        assert!(clear(&c) && c.px.iter().any(|p| p[3] == 255));
        let mut g = grid(7);
        let win = g.window();
        g.dress(&Backdrop::flat([140, 112, 115]));
        let mut c = Canvas::new((win.w * k) as i32, (win.h * k) as i32);
        (0..8).for_each(|_| {
            g.step(0.01);
        });
        g.paint(&mut c, &mut text, (win.x, win.y), k);
        assert!(clear(&c) && c.px.iter().any(|p| p[3] > 60));
        g.step(3.0);
        c.clear();
        g.paint(&mut c, &mut text, (win.x, win.y), k);
        assert!(g.is_still() && clear(&c) && c.px.iter().any(|p| p[3] == 255));
    }

    /// `cargo test --profile quick --lib -- --ignored --nocapture how_long_a_full_folder_takes`
    #[test]
    #[ignore = "measures time"]
    fn how_long_a_full_folder_takes() {
        use std::time::Instant;
        let k = 1.5;
        let mut text = Text::new();
        let icon = Arc::new(Bitmap::from_canvas({
            let mut c = Canvas::new(144, 144);
            c.fill(Rect::new(20.0, 8.0, 104.0, 128.0), 8.0, Rgba::hex(0x4080d0));
            c
        }));
        let ms = |t: Instant| t.elapsed().as_secs_f32() * 1000.0;
        for n in [30, 500] {
            let cards = (0..n).map(|i| Card { thing: Thing { name: format!("Документ {i}.pdf"), folder: false, path: format!("C:/x/{i}.pdf").into() }, picture: (i % 2 == 0).then(|| icon.clone()) }).collect();
            let t = Instant::now();
            let mut g = Grid::new("Загрузки".into(), cards, (1900.0, 1390.0), 1348.0, 32.0, 2560.0, false, true);
            let win = g.window();
            let (w, h) = ((win.w * k).ceil() as usize, (win.h * k).ceil() as usize);
            let made = ms(t);
            let shot = vec![[90, 60, 40, 255]; w * h];
            let t = Instant::now();
            g.dress(&Backdrop::new(w, h, &shot, 14.0 * k));
            println!("{n} things: {} columns, {w} x {h} pixels, made in {made:.1} ms, glass in {:.1} ms", g.columns, ms(t));
            let mut c = Canvas::new(w as i32, h as i32);
            let mut all = Vec::new();
            for i in 0..12 {
                g.step(1.0 / 144.0);
                if i == 6 {
                    g.set_picture(std::path::Path::new("C:/x/1.pdf"), &icon);
                }
                let t = Instant::now();
                c.clear();
                g.paint(&mut c, &mut text, (win.x, win.y), k);
                all.push(format!("{:.1}", ms(t)));
            }
            println!("  on its way, a picture comes with the seventh: {}", all.join(" "));
            while g.step(0.05) {}
            let t = Instant::now();
            c.clear();
            g.paint(&mut c, &mut text, (win.x, win.y), k);
            println!("  come to rest: {:.1}", ms(t));
            let mut all = Vec::new();
            for _ in 0..4 {
                g.wheel(-0.3);
                g.step(1.0 / 144.0);
                let t = Instant::now();
                c.clear();
                g.paint(&mut c, &mut text, (win.x, win.y), k);
                all.push(format!("{:.1}", ms(t)));
            }
            println!("  scrolling: {}", all.join(" "));
            let mut all = Vec::new();
            for _ in 0..6 {
                g.wheel(-0.3);
                g.step(1.0 / 144.0);
                let t = Instant::now();
                assert!(g.at_rest(&mut text, k).is_some());
                all.push(format!("{:.1}", ms(t)));
            }
            println!("  scrolling without a copy: {}", all.join(" "));
        }
    }
}
