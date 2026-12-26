//! A menu: a sheet of glass with rows, one of them lit, and the sheets that open from its rows.

use std::borrow::Cow;
use std::sync::Arc;

use super::finder::Key;
use super::glyph::Glyph;
use super::motion::Spring;
use super::sign::Sign;
use super::stack::fitted;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba, Tail};
use crate::gfx::glass::{Backdrop, Glass, Pane, bubble};
use crate::gfx::text::{Text, Weight};

const ROW: f32 = 24.0;
/// A row of a list of files, with a picture in front of its name, and the side of that.
const FILE_ROW: f32 = 22.7;
pub const PICTURE: f32 = 16.0;
const SEPARATOR: f32 = 11.0;
const PAD: f32 = 6.0;
const RADIUS: f32 = 13.0;
/// A menu of the Dock points at its icon with a tail: how far that sticks out, half of its width, and how far from the
/// left end of the sheet it is.
const TAIL: f32 = 10.0;
const ROOT: f32 = 14.0;
const TAIL_AT: f32 = 27.0;
/// A chosen row goes dark and lights up again, each for this long, before the menu goes.
const BLINK: f32 = 1.0 / 30.0;
/// How long the whole menu then takes to fade, evenly.
const FADE: f32 = 0.08;

/// How a menu goes: for how long the chosen row is dark and then lit again, and how long everything takes to fade.
#[derive(Clone, Copy, Debug)]
struct Parting {
    dark: f32,
    lit: f32,
    fade: f32,
    /// Slowly at both ends, and not evenly.
    soft: bool,
}

const USUAL: Parting = Parting { dark: BLINK, lit: BLINK, fade: FADE, soft: false };
/// One that lies over the button it belongs to (scene 205).
const CHOICE: Parting = Parting { dark: 2.0 * BLINK, lit: BLINK, fade: 0.158, soft: true };
/// With signs in front of the rows: the middle of a sign and the beginning of the text, from the left end of a row.
const SIGN_AT: f32 = 17.5;
const SIGN_ROOM: f32 = 31.5;
/// How far the sheet of a branch lies over the one it belongs to, and how long its row is lit before it opens.
const OVERLAP: f32 = 3.0;
const BRANCH: f32 = 0.1;
/// The same for the menus of the Dock.
pub const DOCK_BRANCH: f32 = 0.23;
/// A row is lit for this long before anybody asks what its branch has: a pointer that only passes asks for nothing.
const ASK: f32 = 0.04;
/// With more rows than room an arrow takes this much of that end of the sheet. While the pointer is on it the rows move
/// by so many points a second.
const ARROW: f32 = 22.0;
const DRIFT: f32 = 320.0;
/// How far one notch of the wheel moves them, and how long that takes.
const NOTCH: f32 = 3.0 * FILE_ROW;
const GLIDE: f32 = 0.22;
/// Room around the sheet for its shadow.
pub const MARGIN: f32 = 34.0;

/// What is in front of the name of a file.
#[derive(Clone)]
pub enum Picture {
    /// It is still being made: its place is shown.
    Waiting,
    There(Arc<Bitmap>),
}

impl PartialEq for Picture {
    fn eq(&self, o: &Picture) -> bool {
        match (self, o) {
            (Picture::Waiting, Picture::Waiting) => true,
            (Picture::There(a), Picture::There(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(if *self == Picture::Waiting { "Waiting" } else { "There" })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item<C> {
    /// Empty for a separator.
    pub text: String,
    pub hint: Cow<'static, str>,
    pub checked: bool,
    pub command: Option<C>,
    pub sign: Option<Sign>,
    pub picture: Option<Picture>,
    /// Rows of a menu of their own, which opens next to this row.
    pub more: Vec<Item<C>>,
    /// There is such a menu, but what is in it is only found out when somebody wants to see it.
    pub later: bool,
    /// All it does is to open that menu: its command only says which one it is.
    pub leads: bool,
}

impl<C> Item<C> {
    pub fn new(text: impl Into<String>, command: C) -> Item<C> {
        Item { command: Some(command), ..Item::dead(text) }
    }
    pub fn hint(mut self, hint: impl Into<Cow<'static, str>>) -> Item<C> {
        self.hint = hint.into();
        self
    }
    pub fn checked(mut self, on: bool) -> Item<C> {
        self.checked = on;
        self
    }
    /// Only to be read: greyed out and dead.
    pub fn dead(text: impl Into<String>) -> Item<C> {
        Item { text: text.into(), hint: "".into(), checked: false, command: None, sign: None, picture: None, more: Vec::new(), later: false, leads: false }
    }
    pub fn separator() -> Item<C> {
        Item::dead("")
    }
    pub fn sign(mut self, sign: Sign) -> Item<C> {
        self.sign = Some(sign);
        self
    }
    /// With a picture in front, or only its place as long as there is none.
    pub fn picture(mut self, picture: Option<Arc<Bitmap>>) -> Item<C> {
        self.picture = Some(picture.map_or(Picture::Waiting, Picture::There));
        self
    }
    /// The same row with another kind of command.
    pub fn map<D>(self, f: impl Fn(C) -> D + Copy) -> Item<D> {
        let more = self.more.into_iter().map(|i| i.map(f)).collect();
        Item { text: self.text, hint: self.hint, checked: self.checked, command: self.command.map(f), sign: self.sign, picture: self.picture, more, later: self.later, leads: self.leads }
    }
    pub fn with(mut self, more: Vec<Item<C>>) -> Item<C> {
        self.more = more;
        self
    }
    pub fn later(mut self) -> Item<C> {
        self.later = true;
        self
    }
    /// A row for a menu that is only found out about when it is wanted, and that does nothing else.
    pub fn leading(text: impl Into<String>, command: C) -> Item<C> {
        Item { later: true, leads: true, ..Item::new(text, command) }
    }
    /// Whether another menu opens from it.
    fn opens(&self) -> bool {
        self.later || !self.more.is_empty()
    }
    fn lives(&self) -> bool {
        self.command.is_some() || self.opens()
    }
    pub fn is_separator(&self) -> bool {
        self.text.is_empty()
    }
}

pub struct Menu<C> {
    pub items: Vec<Item<C>>,
    /// The sheet on the screen, in points.
    pub rect: Rect,
    pub dark: bool,
    /// How long a row is lit before its branch opens.
    pub wait: f32,
    lit: Option<usize>,
    /// Seconds since the menu was told to go. Before zero the chosen row blinks, after that everything fades.
    going: Option<f32>,
    parting: Parting,
    indent: f32,
    tail: Option<Tail>,
    /// The row whose branch is open, and how long the lit row has been lit.
    branch: Option<usize>,
    lit_for: f32,
    /// The height of a row, and that of a sheet with room for all of them.
    row: f32,
    whole: f32,
    /// The highest and the lowest place for this sheet and its branches.
    limits: Option<(f32, f32)>,
    /// It lies on the left of the sheet it belongs to: its own branches go on that way.
    leftward: bool,
    /// How far the rows have moved up, where they are going to, and whether the pointer is on one of the arrows.
    scroll: Spring,
    goal: f32,
    push: f32,
    /// Looks other than it was last drawn.
    stale: bool,
}

impl<C: Clone> Menu<C> {
    /// Measures the items and puts the sheet with its corner at `x`, below `y`. With `up` it stands above and points at
    /// that place with a tail.
    pub fn new(items: Vec<Item<C>>, x: f32, y: f32, up: bool, screen: (f32, f32), text: &mut Text) -> Menu<C> {
        let marks = if items.iter().any(|i| i.checked) { 13.0 } else { 0.0 };
        let files = items.iter().any(|i| i.picture.is_some());
        let indent = marks + if files || items.iter().any(|i| i.sign.is_some()) { SIGN_ROOM } else { 12.0 };
        let row = if files { FILE_ROW } else { ROW };
        let mut w = 150.0f32;
        for i in &items {
            let t = text.line(&i.text, 13.0, Weight::Regular).width.min(420.0);
            let h = if i.opens() { 24.0 } else if i.hint.is_empty() { 0.0 } else { text.line(&i.hint, 13.0, Weight::Regular).width + 30.0 };
            w = w.max(t + h + indent + 14.0 + 2.0 * PAD);
        }
        let h = items.iter().map(|i| if i.is_separator() { SEPARATOR } else { row }).sum::<f32>() + 2.0 * PAD;
        let (w, h) = (w.ceil(), h.ceil());
        let left = if up { x - TAIL_AT } else { x };
        let rect = Rect::new(left.clamp(6.0, (screen.0 - w - 6.0).max(6.0)).round(), if up { y - h - TAIL } else { y }.round(), w, h);
        let tail = up.then(|| Tail { x: x.clamp(rect.x + TAIL_AT, rect.right() - TAIL_AT), half: ROOT, depth: TAIL });
        Menu {
            items,
            rect,
            dark: false,
            wait: BRANCH,
            lit: None,
            going: None,
            parting: USUAL,
            indent,
            tail,
            branch: None,
            lit_for: 0.0,
            row,
            whole: h,
            limits: None,
            leftward: false,
            scroll: Spring::at(0.0),
            goal: 0.0,
            push: 0.0,
            stale: true,
        }
    }

    /// The menu of a row that has one: on the right, or on the left where there is no room, with its first row next to it.
    pub fn beside(&self, i: usize, screen: (f32, f32), text: &mut Text) -> Option<Menu<C>> {
        let row = self.rows().nth(i)?.1;
        let mut m = Menu::new(self.items[i].more.clone(), 0.0, 0.0, false, screen, text);
        let (left, right) = (self.rect.x - m.rect.w + OVERLAP, self.rect.right() - OVERLAP);
        m.leftward = right + m.rect.w + 6.0 > screen.0 || self.leftward && left >= 6.0;
        m.rect.x = if m.leftward { left.max(6.0) } else { right };
        let (top, bottom) = self.limits.unwrap_or((6.0, screen.1 - 6.0));
        m.rect.y = row.y - PAD;
        m.keep_between(top, bottom);
        (m.dark, m.wait) = (self.dark, self.wait);
        Some(m)
    }

    /// Lies over the button it belongs to, as on scene 203: a row has the same middle as that, and both end at `right`.
    pub fn lay_over(&mut self, row: usize, right: f32, middle: f32) {
        let (x, y) = (right - self.rect.w, self.rows().nth(row).map_or(0.0, |r| middle - r.1.cy()));
        (self.rect.x, self.rect.y) = (x.round(), (self.rect.y + y).round());
        self.parting = CHOICE;
    }

    /// Keeps the sheet between two heights, and the branches that open from it too. Rows that have no room are reached by
    /// scrolling.
    pub fn keep_between(&mut self, top: f32, bottom: f32) {
        self.limits = Some((top, bottom));
        // One with a tail stays at the place it points at.
        let foot = if self.tail.is_some() { self.rect.bottom() } else { bottom };
        self.rect.h = self.rect.h.min(foot - top).max(self.whole.min(3.0 * ARROW)).floor();
        self.rect.y = if self.tail.is_some() { foot - self.rect.h } else { self.rect.y.min(foot - self.rect.h).max(top) };
    }

    /// Moves the whole sheet up as far as it takes to have it on the screen.
    pub fn keep_above(&mut self, bottom: f32) {
        self.rect.y = self.rect.y.min((bottom - self.rect.h - 6.0).max(6.0)).round();
    }

    /// The row whose branch is to be open now: the lit one after a moment, or the one it belongs to already.
    pub fn wants_branch(&self) -> Option<usize> {
        self.lit.filter(|i| !self.items[*i].more.is_empty() && (self.branch == self.lit || self.lit_for >= self.wait))
    }

    /// The lit row if nobody knows yet what its branch has.
    pub fn lacks(&self) -> Option<&C> {
        let item = &self.items[self.lit.filter(|_| self.lit_for >= ASK)?];
        item.command.as_ref().filter(|_| item.later && item.more.is_empty())
    }

    /// Tells what the branch of a row has.
    pub fn fill(&mut self, is: impl Fn(&C) -> bool, rows: &[Item<C>]) {
        for i in self.items.iter_mut().filter(|i| i.later && i.command.as_ref().is_some_and(&is)) {
            i.more = rows.to_vec();
        }
    }

    /// Forgets what the branches of all other rows have. Whoever fills them has closed them by now.
    pub fn forget_but(&mut self, is: impl Fn(&C) -> bool) {
        for i in self.items.iter_mut().filter(|i| i.leads && !i.command.as_ref().is_some_and(&is)) {
            i.more.clear();
        }
    }

    /// The rows without their picture, of those that are seen or will be soon.
    pub fn bare(&self) -> impl Iterator<Item = &C> {
        let near = self.rect.grow(self.rect.h * 0.5);
        let bare = move |(i, r): (usize, Rect)| (r.bottom() > near.y && r.y < near.bottom() && self.items[i].picture == Some(Picture::Waiting)).then_some(i);
        self.rows().filter_map(bare).filter_map(|i| self.items[i].command.as_ref())
    }

    /// Hands the pictures that there are to the rows that wait for one.
    pub fn dress(&mut self, picture: impl Fn(&C) -> Option<Arc<Bitmap>>) {
        for i in self.items.iter_mut().filter(|i| i.picture == Some(Picture::Waiting)) {
            if let Some(p) = i.command.as_ref().and_then(&picture) {
                i.picture = Some(Picture::There(p));
                self.stale = true;
            }
        }
    }

    /// Tells which branch is open. Its row stays lit, in grey while the pointer is in the branch.
    pub fn set_branch(&mut self, i: Option<usize>) {
        self.stale |= self.branch != i;
        self.branch = i;
    }

    pub fn branch(&self) -> Option<usize> {
        self.branch
    }

    pub fn is_lit(&self) -> bool {
        self.lit.is_some()
    }

    /// Lights the next row that lives, or the one before, for the arrow keys. After the last one comes the first.
    pub fn walk(&mut self, down: bool) {
        let n = self.items.len();
        let from = self.lit.unwrap_or(if down { n.wrapping_sub(1) } else { 0 });
        let step = if down { 1 } else { n.wrapping_sub(1) };
        self.lit = (1..=n).map(|i| from.wrapping_add(i.wrapping_mul(step)) % n).find(|i| self.items[*i].lives());
        (self.lit_for, self.stale) = (0.0, true);
        // It is brought to where it can be seen.
        if let Some(r) = self.lit.and_then(|i| self.rows().nth(i)).map(|r| r.1) {
            let (over, under) = (self.rect.y + ARROW - r.y, r.bottom() - self.rect.bottom() + ARROW);
            self.aim(self.scroll.value + under.max(0.0) - over.max(0.0));
        }
    }

    /// The branch of the lit row is wanted now and not after a moment.
    pub fn hurry(&mut self) {
        self.lit_for = self.wait;
    }

    /// Goes back from the branch to its row.
    pub fn light_branch(&mut self) {
        (self.lit, self.lit_for, self.stale) = (self.branch.take(), 0.0, true);
    }

    /// The pointer has gone from this sheet into its branch.
    pub fn yield_to_branch(&mut self) {
        self.stale |= self.lit.take().is_some();
    }

    /// How far the rows can move up.
    fn most(&self) -> f32 {
        self.whole - self.rect.h
    }

    fn aim(&mut self, to: f32) {
        self.goal = to.clamp(0.0, self.most().max(0.0));
    }

    /// The wheel was turned over the sheet, by notches away from the user.
    pub fn wheel(&mut self, notches: f32) {
        self.aim(self.goal - notches * NOTCH);
    }

    /// Whether there are more rows above and below what is seen.
    fn hidden(&self) -> (bool, bool) {
        (self.scroll.value > 0.5, self.scroll.value < self.most() - 0.5)
    }

    /// Between which heights rows are seen.
    fn seen(&self) -> (f32, f32) {
        let (above, below) = self.hidden();
        (self.rect.y + if above { ARROW } else { 0.0 }, self.rect.bottom() - if below { ARROW } else { 0.0 })
    }

    /// The part of the screen the menu's window has to cover.
    pub fn window(&self) -> Rect {
        self.rect.grow(MARGIN)
    }

    fn rows(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let mut y = self.rect.y + PAD - self.scroll.value;
        self.items.iter().enumerate().map(move |(i, item)| {
            let h = if item.is_separator() { SEPARATOR } else { self.row };
            y += h;
            (i, Rect::new(self.rect.x + PAD, y - h, self.rect.w - 2.0 * PAD, h))
        })
    }

    /// Lights the row under the pointer. Returns whether that changed anything.
    pub fn point(&mut self, x: f32, y: f32) -> bool {
        let (top, bottom) = self.seen();
        self.push = if !self.rect.contains(x, y) || y >= top && y < bottom { 0.0 } else if y < top { -1.0 } else { 1.0 };
        let at = self.rows().find(|(i, r)| self.push == 0.0 && r.contains(x, y) && self.items[*i].lives()).map(|(i, _)| i);
        if self.lit != at {
            (self.lit_for, self.stale) = (0.0, true);
        }
        std::mem::replace(&mut self.lit, at) != at
    }

    pub fn command(&self) -> Option<C> {
        self.lit.map(|i| &self.items[i]).filter(|i| !i.leads).and_then(|i| i.command.clone())
    }

    fn leads(&self) -> bool {
        self.lit.is_some_and(|i| self.items[i].leads)
    }

    /// Lets the menu go; the lit row blinks first if it was `chosen`.
    pub fn close(&mut self, chosen: bool) {
        self.going = Some(if chosen { -self.parting.dark - self.parting.lit } else { 0.0 });
    }
    pub fn gone(&self) -> bool {
        self.going.is_some_and(|t| t >= self.parting.fade)
    }

    /// A menu is there at once, as a whole, and moves only when it is scrolled or goes.
    pub fn step(&mut self, dt: f32) -> bool {
        self.lit_for += dt;
        self.aim(self.goal + self.push * DRIFT * dt);
        let scrolls = self.scroll.value != self.goal;
        if scrolls {
            self.scroll.step(self.goal, GLIDE, dt);
        }
        self.going.as_mut().map(|t| *t += dt).is_some() | scrolls
    }

    /// Whether it has to be drawn again although nothing moves. Asking settles it.
    pub fn is_stale(&mut self) -> bool {
        std::mem::take(&mut self.stale)
    }

    fn opacity(&self) -> f32 {
        self.going.map_or(1.0, |t| {
            let s = (t / self.parting.fade).clamp(0.0, 1.0);
            1.0 - if self.parting.soft { s * s * (3.0 - 2.0 * s) } else { s }
        })
    }

    /// Whether the chosen row is in the dark half of its blink.
    fn blinks(&self) -> bool {
        self.going.is_some_and(|t| t < -self.parting.lit)
    }

    /// The glass for `paint`; `behind` is a picture of just the part of the screen under `window()`.
    pub fn pane(&self, behind: &Backdrop) -> Pane {
        Pane::new(Glass::menu(self.dark), behind)
    }

    /// Draws the menu on a canvas that covers `window()`.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, pane: &Pane, k: f32) {
        self.paint_glass(c, pane, k);
        self.paint_rows(c, text, k);
    }

    /// Only the bare sheet. It stays the same while the menu is open, and is most of the work.
    pub fn paint_glass(&self, c: &mut Canvas, pane: &Pane, k: f32) {
        let win = self.window();
        let (rect, tail) = (self.rect.shift(-win.x, -win.y).scale(k), self.tail.map(|t| t.shift(-win.x).scale(k)));
        // A long list is as large as half a display: its rows of pixels are shared out.
        c.bands(4, |band, y| {
            let from = y as f32;
            band.clear();
            bubble(band, rect.shift(0.0, -from), RADIUS * k, tail, pane, (0.0, from), k);
        });
    }

    /// All that lies on the sheet.
    pub fn paint_rows(&self, c: &mut Canvas, text: &mut Text, k: f32) {
        let win = self.window();
        let px = |r: Rect| r.shift(-win.x, -win.y).scale(k);
        let ink = if self.dark { Rgba::WHITE.alpha(0.94) } else { Rgba::BLACK.alpha(0.86) };
        // The arrows lie on the bare glass: what the rows draw there is taken back afterwards.
        let ((above, below), (top, bottom)) = (self.hidden(), self.seen());
        let row_of = |y: f32| (((y - win.y) * k).round() as usize).min(c.h as usize) * c.w as usize;
        let (first, last) = (row_of(top), row_of(bottom));
        let bare = (above.then(|| c.px[..first].to_vec()), below.then(|| c.px[last..].to_vec()));
        for (i, row) in self.rows().filter(|(_, r)| r.bottom() > top && r.y < bottom) {
            let (item, r) = (&self.items[i], px(row));
            // On whole pixels, whatever the scale and however far the rows have moved: else the edges would be soft.
            let r = Rect::new(r.x, r.y.round(), r.w, r.bottom().round() - r.y.round());
            if item.is_separator() {
                let line = k.round().max(1.0);
                c.fill(Rect::new(r.x + 8.0 * k, r.cy().floor(), r.w - 16.0 * k, line), 0.0, ink.alpha(0.13));
                continue;
            }
            let lit = self.lit == Some(i) && !self.blinks();
            if lit {
                c.fill(r, 8.0 * k, Rgba::hex(if self.dark { 0x0a7aff } else { 0x0a78f5 }));
            } else if self.branch == Some(i) {
                c.fill(r, 8.0 * k, ink.alpha(0.16));
            }
            let color = if lit { Rgba::WHITE } else if !item.lives() { ink.alpha(0.35) } else { ink };
            if item.checked {
                Glyph::Check.draw(c, r.x + 12.5 * k, r.cy(), k, color);
            }
            if let Some(s) = item.sign {
                s.draw(c, r.x + (self.indent - SIGN_ROOM + SIGN_AT) * k, r.cy(), k, color);
            }
            if let Some(p) = &item.picture {
                let (x, side) = (r.x + (self.indent - SIGN_ROOM + SIGN_AT) * k, PICTURE * k);
                match p {
                    Picture::There(b) => {
                        let f = fitted(b, side);
                        c.image(f.shift((x - f.w * 0.5).round(), (r.cy() - f.h * 0.5).round()), b, 1.0, 0.0);
                    }
                    Picture::Waiting => {
                        let place = Rect::new((x - side * 0.5).round(), (r.cy() - side * 0.5).round(), side, side).grow(-k);
                        c.fill(place, 3.5 * k, if lit || self.dark { Rgba::WHITE.alpha(0.24) } else { Rgba::BLACK.alpha(0.09) });
                    }
                }
            }
            if item.opens() {
                Sign::Opens.draw(c, r.right() - 14.0 * k, r.cy(), k, color);
            }
            let room = r.w - (self.indent + if item.opens() { 26.0 } else { 12.0 }) * k;
            let line = text.line_within(&item.text, 13.0 * k, Weight::Regular, room);
            text.draw_centered(c, &line, r.x + self.indent * k, r.cy(), color);
            if !item.hint.is_empty() {
                let h = text.line(&item.hint, 13.0 * k, Weight::Regular);
                text.draw_centered(c, &h, r.right() - 12.0 * k - h.width, r.cy(), if lit { color } else { ink.alpha(0.42) });
            }
        }
        if let Some(px) = bare.0 {
            c.px[..first].copy_from_slice(&px);
        }
        if let Some(px) = bare.1 {
            c.px[last..].copy_from_slice(&px);
        }
        for (_, y, sign) in [(above, self.rect.y + ARROW * 0.5, Sign::Rising), (below, self.rect.bottom() - ARROW * 0.5, Sign::Falling)].into_iter().filter(|a| a.0) {
            sign.draw(c, (self.rect.cx() - win.x) * k, (y - win.y) * k, k, ink);
        }
        c.fade(self.opacity());
    }
}

/// A menu and the branches that are open, each from a row of the one before.
pub struct Chain<C> {
    pub menus: Vec<Menu<C>>,
    screen: (f32, f32),
    /// How many of them, from the first on, are still the same since `kept` was asked.
    kept: usize,
    /// Where the pointer was last, and whether it has not moved since a key was pressed: then it lights nothing.
    at: Option<(f32, f32)>,
    keyed: bool,
}

impl<C: Clone> Chain<C> {
    pub fn new(first: Menu<C>, screen: (f32, f32)) -> Chain<C> {
        Chain { menus: vec![first], screen, kept: 0, at: None, keyed: false }
    }

    pub fn kept(&mut self) -> usize {
        std::mem::replace(&mut self.kept, self.menus.len())
    }

    /// Takes away all menus from this one on.
    pub fn cut(&mut self, i: usize) {
        self.menus.truncate(i);
        self.kept = self.kept.min(i);
    }

    /// The uppermost sheet at a point.
    pub fn over(&self, at: (f32, f32)) -> Option<usize> {
        self.menus.iter().rposition(|m| m.rect.contains(at.0, at.1))
    }

    /// Lights what is under the pointer, and opens and closes branches.
    pub fn point(&mut self, at: (f32, f32), text: &mut Text) {
        self.keyed &= self.at.replace(at) == Some(at);
        if self.keyed {
            return;
        }
        let Some(i) = self.over(at) else {
            // Next to the menu nothing is lit, but an open branch stays.
            self.menus.iter_mut().for_each(|m| m.push = 0.0);
            if let Some(m) = self.menus.last_mut() {
                m.point(at.0, at.1);
            }
            return;
        };
        for m in &mut self.menus[..i] {
            m.push = 0.0;
            m.yield_to_branch();
        }
        for m in &mut self.menus[i..] {
            m.point(at.0, at.1);
        }
        self.follow_branch(i, text);
    }

    /// Opens the branch of the lit row of a sheet, and closes one that does not belong to it.
    fn follow_branch(&mut self, i: usize, text: &mut Text) {
        let m = &self.menus[i];
        let want = m.wants_branch();
        if !m.is_lit() || want == m.branch() {
            return;
        }
        self.cut(i + 1);
        self.menus[i].set_branch(want);
        if let Some(b) = want.and_then(|row| self.menus[i].beside(row, self.screen, text)) {
            self.menus.push(b);
        }
    }

    /// What the row at a point does.
    pub fn command(&self, at: (f32, f32)) -> Option<C> {
        self.over(at).and_then(|i| self.menus[i].command())
    }

    /// The arrow keys walk through the rows. Returns what was chosen with Enter.
    pub fn key(&mut self, key: Key, text: &mut Text) -> Option<C> {
        if self.going() {
            return None;
        }
        self.keyed = true;
        // The sheet with a lit row has the keyboard; without any it is the first one.
        let i = self.menus.iter().rposition(|m| m.is_lit()).unwrap_or(0);
        let m = &mut self.menus[i];
        match key {
            Key::Up | Key::Down => m.walk(key == Key::Down),
            Key::Right => {
                m.hurry();
                self.follow_branch(i, text);
                if let Some(b) = self.menus.get_mut(i + 1) {
                    b.walk(true);
                    self.menus[i].yield_to_branch();
                }
            }
            Key::Left if i > 0 => {
                self.cut(i);
                self.menus[i - 1].light_branch();
            }
            Key::Enter => {
                // A row that only leads somewhere goes there.
                if m.leads() {
                    m.hurry();
                    return None;
                }
                let c = m.command();
                if c.is_some() {
                    self.close(true);
                }
                return c;
            }
            Key::Escape => self.close(false),
            _ => {}
        }
        None
    }

    /// Tells what the branch of a row has.
    pub fn fill(&mut self, is: impl Fn(&C) -> bool, rows: &[Item<C>], text: &mut Text) {
        for i in 0..self.menus.len() {
            let m = &mut self.menus[i];
            m.fill(&is, rows);
            // Its sheet may be open already with what was known before.
            let open = m.branch().filter(|b| m.items[*b].later && m.items[*b].command.as_ref().is_some_and(&is));
            if let Some(b) = open.and_then(|b| m.beside(b, self.screen, text)) {
                self.cut(i + 1);
                return self.menus.push(b);
            }
        }
    }

    pub fn wheel(&mut self, at: (f32, f32), notches: f32) {
        if let Some(i) = self.over(at) {
            self.menus[i].wheel(notches);
        }
    }

    pub fn close(&mut self, chosen: bool) {
        self.menus.iter_mut().for_each(|m| m.close(chosen));
    }

    pub fn going(&self) -> bool {
        self.menus.iter().any(|m| m.going.is_some())
    }

    pub fn gone(&self) -> bool {
        self.menus.iter().all(|m| m.gone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_lies_over_its_button_and_goes_as_on_the_recording() {
        let rows = ["Always", "On Desktop Only", "In Full Screen Only", "Never"].iter().enumerate().map(|(i, s)| Item::new(*s, i).checked(i == 2)).collect();
        let mut m = Menu::new(rows, 0.0, 0.0, false, (1440.0, 900.0), &mut Text::new());
        m.lay_over(2, 900.0, 300.0);
        let row = m.rows().nth(2).unwrap().1;
        assert!((row.cy() - 300.0).abs() < 0.6 && (m.rect.right() - 900.0).abs() < 0.6);
        // Frames 4999 to 5008 (scene 205): the red under the chosen row is 89 while it is lit and 251 without.
        m.point(row.cx(), row.cy());
        m.close(true);
        let mut now = 0.0;
        for (at, red) in [(0.02, 246.0), (0.05, 246.0), (0.09, 89.0), (0.133, 112.0), (0.167, 158.0), (0.2, 205.0), (0.233, 236.0), (0.267, 246.0)] {
            m.step(at - now);
            now = at;
            let there = if m.blinks() { 0.0 } else { m.opacity() };
            assert!((251.0 - 162.0 * there - red).abs() < 9.0, "at {at}: {there}");
        }
        assert!(m.gone());
    }

    fn menu(up: bool) -> Menu<u8> {
        let items = vec![Item::new("Открыть", 1), Item::separator(), Item::dead("Недоступно"), Item::new("Завершить", 2).hint("⌘Q")];
        Menu::new(items, 1430.0, 100.0, up, (1440.0, 900.0), &mut Text::new())
    }

    #[test]
    fn only_living_rows_light_up() {
        let mut m = menu(false);
        let rows: Vec<Rect> = m.rows().map(|r| r.1).collect();
        let answers: Vec<Option<u8>> = rows
            .iter()
            .map(|r| {
                m.point(r.cx(), r.cy());
                m.command()
            })
            .collect();
        assert_eq!(answers, [Some(1), None, None, Some(2)]);
        assert!(m.point(0.0, 0.0) || m.command().is_none());
    }

    #[test]
    fn a_branch_that_is_open_shows_what_comes_late() {
        let (mut text, screen) = (Text::new(), (1440.0, 900.0));
        let first = Menu::new(vec![Item::new("Открыть", 1), Item::leading("Недавние", 7)], 100.0, 100.0, false, screen, &mut text);
        let mut c = Chain::new(first, screen);
        let r = c.menus[0].rows().nth(1).unwrap().1;
        let at = (r.cx(), r.cy());
        let run = |c: &mut Chain<i32>, at: (f32, f32), text: &mut Text| (0..40).for_each(|_| {
            c.point(at, text);
            c.menus.iter_mut().for_each(|m| {
                m.step(0.01);
            });
        });
        c.fill(|c| *c == 7, &[Item::dead("Пусто")], &mut text);
        run(&mut c, at, &mut text);
        assert!(c.menus.len() == 2 && c.menus[1].items[0].text == "Пусто");
        c.kept();
        // The pointer has gone into it meanwhile.
        let b = c.menus[1].rect;
        run(&mut c, (b.cx(), b.cy()), &mut text);
        c.fill(|c| *c == 7, &[Item::new("Файл", 8), Item::new("Другой файл", 9)], &mut text);
        assert_eq!((c.menus.len(), c.menus[1].items.len(), c.kept()), (2, 2, 1), "its window is made anew");
        run(&mut c, (b.cx(), b.y + 15.0), &mut text);
        assert_eq!((c.menus.len(), c.command((b.cx(), b.y + 15.0))), (2, Some(8)));
    }

    #[test]
    fn it_is_there_at_once_and_fades_evenly() {
        let mut m = menu(false);
        assert!(!m.step(0.001) && m.opacity() == 1.0);
        m.close(false);
        // What was left of the light in three frames of a recording of macOS, 1/30 s apart.
        for left in [0.57, 0.145, 0.015] {
            assert!(!m.gone() && m.step(1.0 / 30.0));
            assert!((m.opacity() - left).abs() < 0.03, "{} {left}", m.opacity());
        }
        assert!(m.gone());
    }

    #[test]
    fn a_chosen_row_blinks_before_the_menu_goes() {
        let mut m = menu(false);
        m.close(true);
        m.step(BLINK * 0.5);
        assert!(m.blinks() && m.opacity() == 1.0);
        m.step(BLINK);
        assert!(!m.blinks() && m.opacity() == 1.0);
        m.step(BLINK);
        assert!(m.opacity() < 1.0 && !m.gone());
    }

    #[test]
    fn the_arrow_keys_pass_over_dead_rows() {
        let mut m = menu(false);
        let mut walk = |down: bool| {
            m.walk(down);
            m.command()
        };
        assert_eq!([walk(true), walk(true), walk(true), walk(false)], [Some(1), Some(2), Some(1), Some(2)]);
    }

    #[test]
    fn a_branch_opens_next_to_its_row() {
        // Scenes 76 and 135: a tenth of a second after its row is lit, with the first rows side by side.
        let mut text = Text::new();
        let items = vec![Item::new("Открыть", 1), Item::dead("Сортировка").with(vec![Item::new("Имя", 7), Item::new("Тип", 8)]), Item::new("Свойства", 3).sign(Sign::Info)];
        let mut m = Menu::new(items, 300.0, 100.0, false, (1440.0, 900.0), &mut text);
        let row = m.rows().nth(1).unwrap().1;
        m.point(row.cx(), row.cy());
        m.step(BRANCH * 0.5);
        assert_eq!(m.wants_branch(), None);
        m.step(BRANCH * 0.6);
        assert_eq!((m.wants_branch(), m.command()), (Some(1), None));
        let mut b = m.beside(1, (1440.0, 900.0), &mut text).unwrap();
        let first = b.rows().next().unwrap().1;
        assert!(first.y == row.y && b.rect.x + OVERLAP == m.rect.right());
        b.point(first.cx(), first.cy());
        assert_eq!(b.command(), Some(7));
        // Without room on the right it goes to the left.
        let mut left = m.beside(1, (m.rect.right() + 20.0, 900.0), &mut text).unwrap();
        assert!(left.rect.right() <= m.rect.x + OVERLAP);
        // And so do the branches of that one, as long as there is room: they would lie on the first sheet.
        left.items[0].more = vec![Item::new("Ещё", 9)];
        assert!(left.beside(0, (1440.0, 900.0), &mut text).unwrap().rect.right() == left.rect.x + OVERLAP);
        left.rect.x = 20.0;
        assert!(left.beside(0, (1440.0, 900.0), &mut text).unwrap().rect.x == left.rect.right() - OVERLAP);
    }

    /// Rows of files, every third of them a folder.
    fn files(n: u8) -> Vec<Item<u8>> {
        (0..n).map(|i| Item::new(format!("Файл {i}"), i).picture(None)).map(|i| if i.command.unwrap() % 3 == 0 { i.later() } else { i }).collect()
    }

    fn run(m: &mut Menu<u8>, seconds: f32) {
        (0..(seconds * 100.0) as i32).for_each(|_| {
            m.step(0.01);
        });
    }

    #[test]
    fn a_list_of_files_has_room_for_their_pictures() {
        let mut text = Text::new();
        let of = |items, text: &mut Text| Menu::new(items, 700.0, 800.0, true, (1440.0, 900.0), text);
        let name = "Название, которое шире самого узкого меню.txt";
        let plain = of(vec![Item::new(name, 1)], &mut text);
        let m = of(vec![Item::new(name, 1).picture(None), Item::new("б", 2).picture(None)], &mut text);
        assert!((m.rect.w - plain.rect.w - (SIGN_ROOM - 12.0)).abs() <= 1.0);
        let folder = of(vec![Item::new(name, 1).picture(None).later()], &mut text);
        assert!((folder.rect.w - m.rect.w - 24.0).abs() <= 1.0, "and for an arrow");
        let rows: Vec<Rect> = m.rows().map(|r| r.1).collect();
        assert!((rows[1].y - rows[0].y - 22.7).abs() < 0.01 && m.rect.h == (2.0 * 22.7f32 + 2.0 * PAD).ceil());
        assert_eq!(m.rect.bottom() + TAIL, 800.0);
    }

    #[test]
    fn a_long_list_is_scrolled() {
        let mut m = Menu::new(files(100), 700.0, 800.0, true, (1440.0, 900.0), &mut Text::new());
        m.keep_between(32.0, 780.0);
        let (x, r) = (m.rect.cx(), m.rect);
        assert!(r.y >= 32.0 && r.bottom() + TAIL == 800.0, "it still points at its icon: {r:?}");
        assert_eq!((m.hidden(), m.seen()), ((false, true), (r.y, r.bottom() - ARROW)));
        // On the arrow no row is lit, but they come up, and stop when the pointer goes.
        m.point(x, r.bottom() - 5.0);
        run(&mut m, 1.0);
        assert!(m.command().is_none() && m.hidden() == (true, true));
        assert!((m.scroll.value - DRIFT).abs() < 40.0, "{}", m.scroll.value);
        m.point(x, r.cy());
        run(&mut m, 1.0);
        let there = m.scroll.value;
        run(&mut m, 1.0);
        assert!(m.scroll.value == there && m.command().is_some() && !m.step(0.01));
        // A row under the arrow is not to be had.
        m.point(x, r.y + ARROW - 1.0);
        assert_eq!(m.command(), None);
        // The wheel: three rows a notch, and never beyond the ends.
        m.point(x, r.cy());
        let lit = m.command().unwrap();
        m.wheel(-1.0);
        run(&mut m, 1.0);
        m.point(x, r.cy());
        assert_eq!(m.command(), Some(lit + 3));
        m.wheel(-500.0);
        run(&mut m, 2.0);
        assert_eq!(m.hidden(), (true, false));
        m.point(x, r.bottom() - PAD - 3.0);
        assert_eq!(m.command(), Some(99));
        m.wheel(500.0);
        run(&mut m, 2.0);
        m.point(x, r.y + PAD + 3.0);
        assert_eq!((m.command(), m.hidden()), (Some(0), (false, true)));
        // One that has room for all of its rows never moves.
        let mut short = Menu::new(files(3), 700.0, 800.0, true, (1440.0, 900.0), &mut Text::new());
        short.keep_between(32.0, 780.0);
        short.wheel(-3.0);
        assert!(short.hidden() == (false, false) && !short.step(0.01) && short.scroll.value == 0.0);
    }

    #[test]
    fn the_arrow_keys_bring_a_row_to_where_it_is_seen() {
        let mut m = Menu::new(files(60), 700.0, 300.0, false, (1440.0, 900.0), &mut Text::new());
        m.keep_between(300.0, 600.0);
        for (down, times) in [(true, 40), (false, 25), (false, 20)] {
            for _ in 0..times {
                m.walk(down);
                run(&mut m, 0.4);
                let (r, (top, bottom)) = (m.rows().nth(m.lit.unwrap()).unwrap().1, m.seen());
                assert!(r.y >= top - 0.1 && r.bottom() <= bottom + 0.1, "{:?} {r:?} {top} {bottom}", m.lit);
            }
        }
    }

    #[test]
    fn only_what_is_seen_soon_wants_a_picture() {
        let mut m = Menu::new(files(100), 700.0, 800.0, true, (1440.0, 900.0), &mut Text::new());
        m.keep_between(500.0, 780.0);
        let first: Vec<u8> = m.bare().copied().collect();
        assert!(first.len() < 25 && first[0] == 0, "{first:?}");
        let b = Arc::new(Bitmap::new(1, 1, vec![[0; 4]]));
        m.is_stale();
        m.dress(|c| (*c == 200).then(|| b.clone()));
        assert!(!m.is_stale() && m.bare().count() == first.len());
        m.dress(|c| first.contains(c).then(|| b.clone()));
        assert!(m.is_stale() && m.bare().next().is_none());
        m.wheel(-500.0);
        run(&mut m, 2.0);
        assert!(m.bare().any(|c| *c == 99));
    }

    #[test]
    fn a_folder_opens_once_it_is_known_what_it_has() {
        let (mut text, screen) = (Text::new(), (1440.0, 900.0));
        let mut m = Menu::new(files(7), 700.0, 800.0, true, screen, &mut text);
        m.wait = DOCK_BRANCH;
        m.keep_between(32.0, 780.0);
        let mut c = Chain::new(m, screen);
        assert_eq!((c.kept(), c.kept()), (0, 1), "a new sheet, and nothing new after that");
        let row = |c: &Chain<u8>, menu: usize, i: usize| {
            let r = c.menus[menu].rows().nth(i).unwrap().1;
            (r.cx(), r.cy())
        };
        let mut stay = |c: &mut Chain<u8>, at: (f32, f32), seconds: f32| {
            for _ in 0..(seconds * 100.0).round() as i32 {
                c.point(at, &mut text);
                c.menus.iter_mut().for_each(|m| {
                    m.step(0.01);
                });
            }
            c.point(at, &mut text);
        };
        // Files have nothing to ask for, and a pointer that passes a folder does not either.
        let at = row(&c, 0, 1);
        stay(&mut c, at, 0.5);
        assert_eq!(c.menus[0].lacks(), None);
        let at = row(&c, 0, 3);
        stay(&mut c, at, 0.02);
        assert_eq!(c.menus[0].lacks(), None);
        stay(&mut c, at, 0.5);
        assert_eq!((c.menus[0].lacks(), c.menus.len()), (Some(&3), 1), "it waits for the answer");
        c.menus[0].fill(|c| *c == 3, &files(4));
        stay(&mut c, at, 0.0);
        assert_eq!((c.kept(), c.menus.len(), c.menus[0].lacks()), (1, 2, None));
        assert!(c.menus[1].limits == Some((32.0, 780.0)) && c.menus[1].wait == DOCK_BRANCH);
        // Into the branch and into one of its own.
        let deeper = row(&c, 1, 0);
        c.menus[1].fill(|c| *c == 0, &[Item::dead("Пусто")]);
        stay(&mut c, deeper, 0.2);
        assert!(c.menus.len() == 2 && !c.menus[0].is_lit() && c.menus[0].branch() == Some(3));
        stay(&mut c, deeper, 0.05);
        assert_eq!((c.menus.len(), c.kept()), (3, 2));
        // Next to all of them an open branch stays. On another row it goes at once.
        stay(&mut c, (5.0, 5.0), 0.3);
        assert_eq!(c.menus.len(), 3);
        let other = row(&c, 0, 2);
        stay(&mut c, other, 0.0);
        assert_eq!((c.menus.len(), c.kept(), c.command(other)), (1, 1, Some(2)));
        // The second time nobody has to be asked.
        stay(&mut c, at, 0.2);
        assert_eq!((c.menus.len(), c.menus[0].lacks()), (1, None));
        stay(&mut c, at, 0.05);
        assert_eq!(c.menus.len(), 2);
    }

    #[test]
    fn a_row_that_only_leads_to_a_menu_cannot_be_chosen() {
        let (mut text, screen) = (Text::new(), (1440.0, 900.0));
        let items = vec![Item::leading("Параметры", 1), Item::leading("Вид", 2), Item::new("Выход", 3).hint(format!("Alt+{}", "F4"))];
        let mut c = Chain::new(Menu::new(items, 300.0, 100.0, false, screen, &mut text), screen);
        let at = |c: &Chain<u8>, i: usize| c.menus[0].rows().nth(i).map(|r| (r.1.cx(), r.1.cy())).unwrap();
        let rest = |c: &mut Chain<u8>, at: (f32, f32), text: &mut Text| {
            for _ in 0..20 {
                c.point(at, text);
                c.menus.iter_mut().for_each(|m| {
                    m.step(0.01);
                });
            }
        };
        let first = at(&c, 0);
        rest(&mut c, first, &mut text);
        assert_eq!((c.command(first), c.menus[0].lacks()), (None, Some(&1)));
        c.menus[0].fill(|c| *c == 1, &[Item::new("Шрифт", 7)]);
        rest(&mut c, first, &mut text);
        assert_eq!((c.menus.len(), c.command(first)), (2, None));
        // On to the other: what the first one had is asked for anew the next time.
        let second = at(&c, 1);
        rest(&mut c, second, &mut text);
        assert_eq!((c.menus.len(), c.menus[0].lacks()), (1, Some(&2)));
        c.menus[0].forget_but(|c| *c == 2);
        rest(&mut c, first, &mut text);
        assert_eq!(c.menus[0].lacks(), Some(&1));
        assert_eq!(c.key(Key::Enter, &mut text), None);
        assert!(!c.going());
        let last = at(&c, 2);
        rest(&mut c, last, &mut text);
        assert_eq!(c.command(last), Some(3));
    }

    #[test]
    fn a_pointer_that_rests_does_not_undo_the_arrow_keys() {
        let mut text = Text::new();
        let items = vec![Item::new("а", 1), Item::new("б", 2).with(vec![Item::new("в", 3), Item::new("г", 4)]), Item::new("д", 5)];
        let mut c = Chain::new(Menu::new(items, 300.0, 100.0, false, (1440.0, 900.0), &mut text), (1440.0, 900.0));
        let mut press = |c: &mut Chain<u8>, k: Key| {
            let chosen = c.key(k, &mut text);
            c.point((10.0, 10.0), &mut text);
            chosen
        };
        press(&mut c, Key::Down);
        assert!(!c.menus[0].is_lit(), "the pointer has just come here");
        for k in [Key::Down, Key::Down, Key::Down, Key::Up, Key::Right, Key::Down] {
            press(&mut c, k);
        }
        assert_eq!((c.menus.len(), c.menus[1].command()), (2, Some(4)));
        press(&mut c, Key::Left);
        assert_eq!((c.menus.len(), c.menus[0].command()), (1, Some(2)));
        assert_eq!((press(&mut c, Key::Enter), c.going()), (Some(2), true));
    }

    #[test]
    fn the_glass_is_the_same_in_one_piece_or_in_four() {
        let m = menu(true);
        let (win, k) = (m.window(), 1.5);
        let (w, h) = ((win.w * k) as i32, (win.h * k) as i32);
        let shot: Vec<[u8; 4]> = (0..w * h).map(|i| [(i % w) as u8, (i / w) as u8, 90, 255]).collect();
        let pane = m.pane(&Backdrop::new(w as usize, h as usize, &shot, 14.0 * k));
        let (mut whole, mut shared) = (Canvas::new(w, h), Canvas::new(w, h));
        bubble(&mut whole, m.rect.shift(-win.x, -win.y).scale(k), RADIUS * k, m.tail.map(|t| t.shift(-win.x).scale(k)), &pane, (0.0, 0.0), k);
        m.paint_glass(&mut shared, &pane, k);
        let off = whole.px.iter().zip(&shared.px).filter(|(a, b)| (0..4).any(|i| a[i].abs_diff(b[i]) > 1)).count();
        assert!(off == 0 && whole.px.iter().any(|p| p[3] == 255), "{off} pixels");
    }

    #[test]
    fn it_stays_on_the_screen() {
        let (down, above) = (menu(false).rect, menu(true));
        let up = above.rect;
        assert!(down.right() <= 1434.0 && down.y == 100.0);
        let tail = above.tail.unwrap();
        assert!(up.right() <= 1434.0 && up.bottom() + tail.depth == 100.0);
        assert!(tail.x - tail.half > up.x && tail.x + tail.half < up.right(), "the tail stays on the sheet");
    }
}
