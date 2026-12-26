//! Mission Control: every window of the display at a glance, and the desktops in a strip along the top.
//!
//! Sizes and times come from frames of macOS 26 (scenes 115 to 126, 132 and 133): two windows that part and meet again on a
//! screen of 1440 by 900 points, the strip on one of 1024 by 768. The tests hold both against the frames.
//!
//! Windows that fill the display, and two that share it, have pictures of their own in the strip, as if they were desktops.

use std::sync::Arc;

use super::glyph::Glyph;
use super::motion::Ramp;
use super::sign::Sign;
use super::t;
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};

/// How long the windows take to part and to return.
const OPEN: f32 = 0.30;
const CLOSE: f32 = 0.26;
/// The strip comes with the windows but leaves before them, and this is how long it takes to unfold.
const LEAVE: f32 = 0.19;
const UNFOLD: f32 = 0.235;

/// Room between two windows, at the sides, under the strip and above the Dock.
const GAP: f32 = 12.0;
const SIDE: f32 = 18.0;
const UNDER_STRIP: f32 = 39.0;
const OVER_DOCK: f32 = 14.0;

/// The strip with only names in it, and with pictures.
const FOLDED: f32 = 40.0;
const UNFOLDED: f32 = 146.0;
/// How far the shadow of the strip reaches down.
const SHADE: f32 = 32.0;
const PICTURE: f32 = 90.0;
const BETWEEN: f32 = 32.0;
/// From the middle of a name to the picture above it.
const UNDER_PICTURE: f32 = 14.0;
const NAME: f32 = 13.5;
const SMALL_NAME: f32 = 12.0;
const NAME_PAD: f32 = 10.0;
const NAME_GAP: f32 = 15.5;
/// The plus: its middle from the right end of the strip, and its size.
const PLUS: f32 = 34.0;
const PLUS_SIZE: f32 = 32.0;

/// The frame around the window under the pointer: how far out it reaches, and how wide it is.
const RING_OUT: f32 = 6.5;
const RING: f32 = 5.0;
const RING_RADIUS: f32 = 10.0;
const BLUE: u32 = 0x2d86f0;

const CAPTION: f32 = 26.0;
const CAPTION_TEXT: f32 = 13.5;
const CAPTION_PAD: f32 = 14.5;
const CAPTION_ICON: f32 = 18.0;
/// Room around the caption for its shadow.
const CAPTION_ROOM: f32 = 10.0;

/// A picture of the strip in the hand (scenes 121 to 123). The next one makes way when the middle of the one in the hand
/// is nearer to its own than this part of a step, which takes it so long.
const GIVES: f32 = 0.26;
const GIVE: f32 = 0.257;
/// How long it takes from the hand into its place, and how solid it is meanwhile.
const DROP: f32 = 0.23;
const SOLID: f32 = 0.818;
/// What is left of the light of a picture while the button is down on it.
const PRESSED: f32 = 0.33;
/// The cross at the corner of a picture.
const CROSS: f32 = 22.0;
/// How far the pointer moves with the button down before something is in the hand.
const PULL: f32 = 4.0;
/// How long the program that filled the display takes to fade when the overview opens over it, and to come back (scenes
/// 132 and 133).
const VEIL: f32 = 0.166;
/// A window in the hand gets as small as it is on the pictures while it is over the strip. That is on no recording.
const SHRINK: f32 = 0.2;

pub struct Window {
    pub id: isize,
    /// Where it really is.
    pub home: Rect,
    pub title: String,
    pub icon: Option<Arc<Bitmap>>,
}

/// A window on the small picture of a desktop. The rectangle is a part of the screen, from 0 to 1.
#[derive(Clone)]
pub struct Sheet {
    pub window: isize,
    pub rect: Rect,
    pub icon: Option<Arc<Bitmap>>,
}

/// What a picture in the strip stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Desktop,
    /// A window that fills the display.
    Full,
    /// Two in Split View.
    Pair,
}

#[derive(Clone, Default)]
pub struct Desk {
    /// Without one it is called by its number.
    pub name: Option<String>,
    pub kind: Kind,
    /// The one in front first.
    pub sheets: Vec<Sheet>,
    /// Stays the same wherever it goes.
    pub key: u32,
}

/// What can be done with the desktops besides going to one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Can {
    /// They can be removed, moved, and given windows.
    pub change: bool,
}

/// Pictures in the strip are meant by their key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Window(isize),
    /// Another desktop or full screen.
    Go(u32),
    NewDesk,
    Remove(u32),
    /// It has a new place in the strip already.
    Moved(u32),
    /// A window was dropped on a desktop.
    Send(isize, u32),
    /// Nothing was hit: everything goes back.
    Close,
    /// A click that means nothing.
    Nothing,
}

/// Something that lies on the strip and is alive: the caller has pictures of it. In points, with the part that may be seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    pub what: Image,
    pub rect: Rect,
    pub clip: Rect,
    pub solid: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Image {
    /// The picture on the desktop.
    Paper(u32),
    Window(u32, isize),
    /// Black, over a picture on which the button is down.
    Shade(u32),
    /// A window that is carried.
    Carried(isize),
}

/// Something of the strip on its way to its place: where it came from, and how far it is.
#[derive(Clone, Copy, Debug)]
struct Shift {
    from: (f32, f32),
    way: Ramp,
    time: f32,
}

impl Default for Shift {
    fn default() -> Shift {
        Shift { from: (0.0, 0.0), way: Ramp::at(1.0), time: GIVE }
    }
}

impl Shift {
    fn now(&self) -> (f32, f32) {
        let left = 1.0 - self.way.value();
        (self.from.0 * left, self.from.1 * left)
    }

    fn is_over(&self) -> bool {
        self.way.even() >= 1.0
    }
}

/// What the pointer holds.
#[derive(Clone, Copy, Debug)]
enum Hand {
    /// The picture of a desktop: which one, and where on it.
    Desk(u32, (f32, f32)),
    /// A window: which part of its width and height is under the pointer, and how small it is already.
    Window(isize, (f32, f32), Ramp),
}

struct Placed {
    window: Window,
    /// Its place in the overview, and the one it moves to when the strip unfolds.
    rest: Rect,
    tight: Rect,
}

pub struct Mission {
    /// The one in front first.
    windows: Vec<Placed>,
    desks: Vec<Desk>,
    /// The key of the one that is shown.
    current: u32,
    /// What they are called now, and how wide that is at `NAME` points.
    labels: Vec<String>,
    names: Vec<f32>,
    shifts: Vec<Shift>,
    keys: u32,
    can: Can,
    /// The windows on the pictures are not drawn here: the caller lays live ones on them.
    live: bool,
    hand: Option<Hand>,
    /// Where the button went down.
    down: (f32, f32),
    /// A window that was let go somewhere returns from there.
    returning: Option<(isize, Rect, Ramp)>,
    /// How much there is of the program over which this has opened, and whether it comes back.
    veil: Option<Ramp>,
    returns: bool,
    /// Only the strip leaves.
    departs: bool,
    /// The picture that has the cross.
    crossed: Option<u32>,
    screen: (f32, f32),
    /// What stays at the top of the screen; the strip begins below it.
    top: f32,
    open: Ramp,
    strip: Ramp,
    unfold: Ramp,
    closing: bool,
    unfolding: bool,
    pointer: Option<(f32, f32)>,
    lit: Option<isize>,
    pressed: Option<Act>,
    /// The strip has to be drawn again.
    stale: bool,
}

/// What a step has changed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moved {
    pub windows: bool,
    pub strip: bool,
    pub lit: bool,
}

/// The windows start at once and slow down a little at the end: between an even pace and a soft one. Both ways of the
/// windows and the way of the strip fit that to within five hundredths.
fn pace(r: &Ramp) -> f32 {
    (r.even() + r.value()) * 0.5
}

pub(super) fn between(a: Rect, b: Rect, t: f32) -> Rect {
    let l = |a: f32, b: f32| a + (b - a) * t;
    Rect::new(l(a.x, b.x), l(a.y, b.y), l(a.w, b.w), l(a.h, b.h))
}

impl Mission {
    /// For the windows of a screen, the one in front first. `top` is what stays above the strip, `bottom` where the Dock
    /// begins.
    pub fn new(windows: Vec<Window>, screen: (f32, f32), top: f32, bottom: f32) -> Mission {
        Mission::between(windows, screen, (0.0, top, screen.0, bottom))
    }

    /// The same with a Dock at a side: left, upper, right and lower end of what is left for the windows.
    pub fn between(windows: Vec<Window>, screen: (f32, f32), (left, top, right, bottom): (f32, f32, f32, f32)) -> Mission {
        let area = |strip: f32| {
            let y = top + strip + UNDER_STRIP;
            Rect::new(left + SIDE, y, (right - left - 2.0 * SIDE).max(100.0), (bottom - OVER_DOCK - y).max(80.0))
        };
        let (wide, tight) = (area(FOLDED), area(UNFOLDED));
        // Which window lies on which must not matter: the same windows always get the same places.
        let mut order: Vec<usize> = (0..windows.len()).collect();
        order.sort_by_key(|&i| windows[i].id);
        let homes: Vec<Rect> = order.iter().map(|&i| windows[i].home).collect();
        let rests = arrange(&homes, Rect::new(0.0, top, screen.0, bottom - top), wide);
        let tights = squeeze(&rests, wide, tight);
        let mut places: Vec<(usize, Rect, Rect)> = order.iter().zip(rests.iter().zip(&tights)).map(|(&i, (r, t))| (i, *r, *t)).collect();
        places.sort_by_key(|p| p.0);
        let windows = windows.into_iter().zip(places).map(|(window, (_, rest, tight))| Placed { window, rest, tight }).collect();
        Mission {
            windows,
            desks: Vec::new(),
            current: 0,
            labels: Vec::new(),
            names: Vec::new(),
            shifts: Vec::new(),
            keys: 0,
            can: Can::default(),
            live: false,
            hand: None,
            down: (0.0, 0.0),
            returning: None,
            veil: None,
            returns: false,
            departs: false,
            crossed: None,
            screen,
            top,
            open: Ramp::at(0.0),
            strip: Ramp::at(0.0),
            unfold: Ramp::at(0.0),
            closing: false,
            unfolding: false,
            pointer: None,
            lit: None,
            pressed: None,
            stale: true,
        }
    }

    /// Over a program that fills the display: everything is in its place at once, and that program fades away over it.
    pub fn over_full(mut self) -> Mission {
        (self.open, self.strip, self.veil) = (Ramp::at(1.0), Ramp::at(1.0), Some(Ramp::at(1.0)));
        self
    }

    /// Whether that program is on its way back.
    pub fn returns(&self) -> bool {
        self.closing && self.returns
    }

    /// How much there still is of it.
    pub fn veil(&self) -> f32 {
        self.veil.map_or(0.0, |v| v.even())
    }

    pub fn set_live(&mut self) {
        self.live = true;
    }

    /// What is in the strip, from left to right, and which one of these is shown.
    pub fn set_desks(&mut self, mut desks: Vec<Desk>, current: usize, can: Can, text: &mut Text) {
        for d in &mut desks {
            self.keys += 1;
            d.key = self.keys;
        }
        self.current = desks.get(current).map_or(0, |d| d.key);
        self.shifts = vec![Shift::default(); desks.len()];
        (self.desks, self.can, self.hand) = (desks, can, self.hand.filter(|h| matches!(h, Hand::Window(..))));
        self.rename(text);
    }

    /// Desktops without a name are called by their number, which changes with their place.
    fn rename(&mut self, text: &mut Text) {
        let many = self.desks.iter().filter(|d| d.kind == Kind::Desktop).count() > 1;
        let mut number = 0;
        self.labels = self
            .desks
            .iter()
            .map(|d| {
                number += usize::from(d.kind == Kind::Desktop);
                let own = t("Рабочий стол", "Desktop");
                d.name.clone().unwrap_or_else(|| if many { format!("{own} {number}") } else { own.to_string() })
            })
            .collect();
        self.names = self.labels.iter().map(|l| text.line(l, NAME, Weight::Medium).width).collect();
        self.stale = true;
    }

    /// Changes what is in the strip; what was there before moves to its new place.
    fn rearrange(&mut self, text: &mut Text, change: impl FnOnce(&mut Vec<Desk>)) {
        let before: Vec<(u32, f32)> = (0..self.desks.len()).map(|i| (self.desks[i].key, self.picture_at(i).x)).collect();
        change(&mut self.desks);
        self.shifts = vec![Shift::default(); self.desks.len()];
        self.rename(text);
        for i in 0..self.desks.len() {
            if let Some((_, x)) = before.iter().find(|b| b.0 == self.desks[i].key) {
                let by = x - self.picture_at(i).x;
                if by.abs() > 0.1 {
                    self.shifts[i] = Shift { from: (by, 0.0), way: Ramp::at(0.0), time: GIVE };
                }
            }
        }
    }

    /// One more desktop, behind the last one.
    pub fn add_desk(&mut self, mut desk: Desk, text: &mut Text) -> u32 {
        self.keys += 1;
        desk.key = self.keys;
        self.rearrange(text, |all| {
            let at = all.iter().rposition(|d| d.kind == Kind::Desktop).map_or(0, |i| i + 1);
            // What fills the display stays next to the desktop it is on.
            let at = at + all[at..].iter().take_while(|d| d.kind != Kind::Desktop).count();
            all.insert(at, desk);
        });
        self.keys
    }

    /// Takes one away. Its windows are on `heir` from now on.
    pub fn remove_desk(&mut self, key: u32, heir: Option<u32>, text: &mut Text) {
        let sheets = self.desks.iter().find(|d| d.key == key && d.kind == Kind::Desktop).map_or(Vec::new(), |d| d.sheets.clone());
        if let Some(h) = self.desks.iter_mut().find(|d| Some(d.key) == heir) {
            h.sheets.extend(sheets);
        }
        if let (true, Some(h)) = (self.current == key, heir) {
            self.current = h;
        }
        self.rearrange(text, |all| all.retain(|d| d.key != key));
    }

    pub fn desks(&self) -> &[Desk] {
        &self.desks
    }

    /// The key of the one that is shown.
    pub fn current(&self) -> u32 {
        self.current
    }

    /// A window that is on another desktop from now on.
    pub fn send(&mut self, id: isize, key: u32) {
        let Some(i) = self.windows.iter().position(|w| w.window.id == id) else { return };
        let w = self.windows.remove(i).window;
        let part = Rect::new(w.home.x / self.screen.0, w.home.y / self.screen.1, w.home.w / self.screen.0, w.home.h / self.screen.1);
        for d in &mut self.desks {
            d.sheets.retain(|s| s.window != id);
            if d.key == key {
                d.sheets.insert(0, Sheet { window: id, rect: part, icon: w.icon.clone() });
            }
        }
        (self.hand, self.returning, self.stale) = (None, None, true);
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// The one in front first.
    pub fn windows(&self) -> impl Iterator<Item = &Window> {
        self.windows.iter().map(|w| &w.window)
    }

    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Everything is back where it was.
    pub fn gone(&self) -> bool {
        self.closing && if self.returns { self.veil() >= 1.0 } else { self.open.even() <= 0.0 && self.strip.even() <= 0.0 }
    }

    /// Everything returns to its place. A chosen window is on top of the others from now on.
    pub fn close(&mut self, chosen: Option<isize>) {
        if let Some(i) = chosen.and_then(|id| self.windows.iter().position(|w| w.window.id == id)) {
            let w = self.windows.remove(i);
            self.windows.insert(0, w);
        }
        self.closing = true;
        // The program that filled the display covers everything again, unless one of the windows was wanted.
        self.returns = self.veil.is_some() && self.chosen_none(chosen);
        self.unfolding = false;
        (self.pressed, self.hand, self.returning) = (None, None, None);
    }

    fn chosen_none(&self, chosen: Option<isize>) -> bool {
        chosen.is_none_or(|id| !self.windows.iter().any(|w| w.window.id == id))
    }

    /// Asked for again while it closes: it turns round where it is.
    pub fn reopen(&mut self) {
        (self.closing, self.returns, self.departs) = (false, false, false);
    }

    /// The display goes to another desktop: the strip leaves, everything else stays as it is.
    pub fn depart(&mut self) {
        (self.closing, self.departs) = (true, true);
        (self.pressed, self.hand, self.returning, self.pointer) = (None, None, None, None);
    }

    /// A window is gone. The others stay where they are.
    pub fn remove(&mut self, id: isize) {
        self.windows.retain(|w| w.window.id != id);
    }

    /// Where the window really is may have changed while it was in the overview.
    pub fn set_home(&mut self, id: isize, home: Rect) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.window.id == id) {
            w.window.home = home;
        }
    }

    /// Moves everything on.
    pub fn step(&mut self, dt: f32) -> Moved {
        let opened = self.open.even() >= 1.0;
        let on = !self.closing;
        let stay = on || self.returns;
        let mut windows = self.open.step(stay || self.departs, if on { OPEN } else { CLOSE }, dt);
        let slid = self.strip.step(stay, if on { OPEN } else { LEAVE }, dt);
        if let Some(v) = &mut self.veil {
            windows |= v.step(self.returns, VEIL, dt);
        }
        // On its way out the strip stays as it is.
        let unfolded = on && self.unfold.step(self.unfolding, UNFOLD, dt);
        windows |= self.carry(dt);
        let lit = self.look();
        let shifted = self.shifts.iter_mut().fold(false, |any, s| any | s.way.step(true, s.time, dt));
        let strip = slid || unfolded || shifted || std::mem::take(&mut self.stale);
        Moved { windows: windows || unfolded || opened != (self.open.even() >= 1.0), strip, lit }
    }

    /// The pointer, or `None` while it is over something else.
    pub fn point(&mut self, at: Option<(f32, f32)>) {
        self.pointer = at;
    }

    /// Moves what is in the hand. Returns whether that is a window.
    fn carry(&mut self, dt: f32) -> bool {
        let over = self.pointer.is_some_and(|p| p.1 < self.strip_bottom());
        let mut moves = false;
        if let Some((_, _, way)) = &mut self.returning {
            moves = true;
            if !way.step(true, DROP, dt) {
                self.returning = None;
            }
        }
        match &mut self.hand {
            Some(Hand::Window(_, _, small)) => {
                small.step(over, SHRINK, dt);
                self.stale |= over;
                moves = true;
            }
            Some(Hand::Desk(..)) => self.stale = true,
            None => {}
        }
        moves
    }

    /// Where a window that is carried is.
    fn carried_at(&self, w: &Placed, grip: (f32, f32), small: f32) -> Rect {
        let (rest, home) = (between(w.rest, w.tight, self.unfold.value()), w.window.home);
        let k = self.picture_size().0 / self.screen.0;
        let (pw, ph) = (rest.w + (home.w * k - rest.w) * small, rest.h + (home.h * k - rest.h) * small);
        let p = self.pointer.unwrap_or(self.down);
        Rect::new(p.0 - pw * grip.0, p.1 - ph * grip.1, pw, ph)
    }

    /// The picture on which the window in the hand would be dropped.
    fn target(&self) -> Option<usize> {
        let (Some(Hand::Window(..)), Some(p)) = (self.hand, self.pointer) else { return None };
        (0..self.desks.len()).find(|&i| self.desks[i].kind == Kind::Desktop && self.desks[i].key != self.current && self.unfold.even() >= 1.0 && self.picture_at(i).grow(6.0).contains(p.0, p.1))
    }

    /// Follows the pointer with the button down. What it was pressed on goes into the hand once it has moved a little.
    fn pull(&mut self, at: (f32, f32)) {
        let far = (at.0 - self.down.0).abs().max((at.1 - self.down.1).abs()) > PULL;
        match self.pressed {
            Some(Act::Window(id)) if far && self.can.change && self.desks.len() > 1 => {
                if let Some(w) = self.windows.iter().find(|w| w.window.id == id) {
                    let r = self.place(w);
                    let grip = ((self.down.0 - r.x) / r.w.max(1.0), (self.down.1 - r.y) / r.h.max(1.0));
                    (self.hand, self.pressed) = (Some(Hand::Window(id, grip, Ramp::at(0.0))), None);
                }
            }
            Some(Act::Go(key)) if far && self.can.change && self.unfold.even() >= 1.0 => {
                if let Some(i) = self.desks.iter().position(|d| d.key == key && d.kind == Kind::Desktop) {
                    let r = self.picture_at(i);
                    (self.hand, self.pressed, self.stale) = (Some(Hand::Desk(key, (self.down.0 - r.x, self.down.1 - r.y))), None, true);
                }
            }
            _ => {}
        }
        // The neighbours of a picture make way for it one after the other.
        while let Some(Hand::Desk(key, grip)) = self.hand {
            let Some(i) = self.desks.iter().position(|d| d.key == key) else { return self.hand = None };
            let (w, _, step) = self.picture_size();
            let (middle, near) = (at.0 - grip.0 + w * 0.5, GIVES * step);
            let slot = |i: usize| self.slot(i).0;
            let to = if i > 0 && middle < slot(i - 1) + near { i - 1 } else if i + 1 < self.desks.len() && middle > slot(i + 1) - near { i + 1 } else { return };
            // The other one goes from where it is now to the place that is free.
            let from = self.picture_at(to).x + w * 0.5 - slot(i);
            self.desks.swap(i, to);
            self.labels.swap(i, to);
            self.names.swap(i, to);
            self.shifts[to] = Shift::default();
            self.shifts[i] = Shift { from: (from, 0.0), way: Ramp::at(0.0), time: GIVE };
        }
    }

    /// Finds what the pointer is over. Returns whether another window is lit than before.
    fn look(&mut self) -> bool {
        let settled = !self.closing && self.open.even() >= 1.0;
        if let Some(p) = self.pointer.filter(|_| settled) {
            self.pull(p);
        }
        let at = self.pointer.filter(|_| settled);
        // Once unfolded the strip stays so: the windows must not move back and forth under the pointer.
        self.unfolding |= at.is_some_and(|p| p.1 < self.strip_bottom());
        let lit = at.filter(|_| self.hand.is_none() && self.returning.is_none()).and_then(|p| self.window_at(p));
        // The cross comes and goes with the pointer; while it stays nothing has to be drawn.
        let cross = self.cross().map(|c| c.0);
        self.stale |= std::mem::replace(&mut self.crossed, cross) != cross;
        std::mem::replace(&mut self.lit, lit) != lit
    }

    fn window_at(&self, (x, y): (f32, f32)) -> Option<isize> {
        (y >= self.strip_bottom()).then(|| self.windows.iter().find(|w| self.place(w).contains(x, y)).map(|w| w.window.id))?
    }

    fn place(&self, w: &Placed) -> Rect {
        let there = between(w.window.home, between(w.rest, w.tight, self.unfold.value()), pace(&self.open));
        match (self.hand, &self.returning) {
            (Some(Hand::Window(id, grip, small)), _) if id == w.window.id => self.carried_at(w, grip, small.value()),
            (_, Some((id, from, way))) if *id == w.window.id => between(*from, there, way.value()),
            _ => there,
        }
    }

    /// The window in the hand, or on its way back from there: it lies above everything, the strip too.
    pub fn carried(&self) -> Option<isize> {
        match (self.hand, &self.returning) {
            (Some(Hand::Window(id, ..)), _) => Some(id),
            (_, Some((id, ..))) => Some(*id),
            _ => None,
        }
    }

    /// Where every window is now, the one in front first.
    pub fn places(&self) -> impl Iterator<Item = (isize, Rect)> {
        self.windows.iter().map(|w| (w.window.id, self.place(w)))
    }

    /// The window under the pointer and where it is.
    pub fn lit(&self) -> Option<(&Window, Rect)> {
        self.windows.iter().find(|w| Some(w.window.id) == self.lit).map(|w| (&w.window, self.place(w)))
    }

    fn hit(&self, at: (f32, f32)) -> Act {
        if at.1 < self.strip_bottom() {
            let near = |(x, y): (f32, f32), r: f32| (at.0 - x).abs() < r && (at.1 - y).abs() < r;
            if let Some((key, _)) = self.cross().filter(|c| near(c.1, CROSS * 0.5 + 1.0)) {
                return Act::Remove(key);
            }
            if near(self.plus(), PLUS_SIZE * 0.7) {
                return Act::NewDesk;
            }
            // A click between the desktops does nothing.
            let on = (0..self.desks.len()).find(|&i| self.desk_reacts(i).contains(at.0, at.1));
            return on.map_or(Act::Nothing, |i| Act::Go(self.desks[i].key));
        }
        self.window_at(at).map_or(Act::Close, Act::Window)
    }

    pub fn press(&mut self, at: (f32, f32)) {
        self.down = at;
        self.pressed = (!self.closing).then(|| self.hit(at));
        self.stale |= matches!(self.pressed, Some(Act::Go(_)));
    }

    /// What a click has chosen, if it was let go where it began, or what was done with something in the hand.
    pub fn release(&mut self, at: (f32, f32), text: &mut Text) -> Option<Act> {
        self.stale = true;
        self.pointer = self.pointer.map(|_| at);
        match self.hand {
            Some(Hand::Desk(key, grip)) => {
                self.hand = None;
                let i = self.desks.iter().position(|d| d.key == key)?;
                let r = self.slot_rect(i);
                self.shifts[i] = Shift { from: (at.0 - grip.0 - r.x, at.1 - grip.1 - r.y), way: Ramp::at(0.0), time: DROP };
                // The numbers are right again as soon as it is let go (scene 123).
                self.rename(text);
                return Some(Act::Moved(key));
            }
            Some(Hand::Window(id, grip, small)) => {
                let target = self.target().map(|i| self.desks[i].key);
                let from = self.windows.iter().find(|w| w.window.id == id).map(|w| self.carried_at(w, grip, small.value()));
                self.hand = None;
                self.returning = from.map(|from| (id, from, Ramp::at(0.0)));
                return target.map(|key| Act::Send(id, key));
            }
            None => {}
        }
        let pressed = self.pressed.take()?;
        if self.hit(at) != pressed || pressed == Act::Nothing {
            return None;
        }
        // The one that is shown is already there.
        Some(if pressed == Act::Go(self.current) { Act::Close } else { pressed })
    }

    // The strip.

    fn strip_height(&self) -> f32 {
        FOLDED + (UNFOLDED - FOLDED) * self.unfold.value()
    }

    /// The lower edge of the strip, wherever it is now.
    pub fn strip_bottom(&self) -> f32 {
        (self.top + self.strip_height()) * pace(&self.strip)
    }

    /// How high a canvas for the strip and its shadow has to be, and how much of it there is to see now.
    pub fn strip_room(&self) -> f32 {
        self.top + UNFOLDED + SHADE
    }

    pub fn strip_seen(&self) -> f32 {
        let end = self.strip_bottom();
        if end > 0.0 { end + SHADE } else { 0.0 }
    }

    /// Middle of the plus.
    fn plus(&self) -> (f32, f32) {
        (self.screen.0 - PLUS, self.strip_bottom() - self.strip_height() * 0.5)
    }

    /// The picture of a desktop and how large the room for each is, all of them together in the middle of the screen.
    fn picture_size(&self) -> (f32, f32, f32) {
        let n = self.desks.len().max(1) as f32;
        let w = PICTURE * self.screen.0 / self.screen.1;
        let room = self.screen.0 - 2.0 * (PLUS + PLUS_SIZE);
        let k = (room / (n * (w + BETWEEN) - BETWEEN)).min(1.0);
        (w * k, PICTURE * k, (w + BETWEEN) * k)
    }

    /// Where the middle of a picture belongs, wherever it is now.
    fn slot(&self, i: usize) -> (f32, f32) {
        let r = self.slot_rect(i);
        (r.cx(), r.cy())
    }

    fn slot_rect(&self, i: usize) -> Rect {
        let ((x, y), (w, h, _)) = (self.name_at(i), self.picture_size());
        Rect::new(x - w * 0.5, y - UNDER_PICTURE - h, w, h)
    }

    /// Where the middle of a name belongs.
    fn name_at(&self, i: usize) -> (f32, f32) {
        let u = self.unfold.value();
        let (n, half) = (self.desks.len() as f32, self.screen.0 * 0.5);
        let (pitch, pads) = (self.picture_size().2, 2.0 * NAME_PAD + NAME_GAP);
        let whole: f32 = self.names.iter().map(|w| w + pads).sum::<f32>() - NAME_GAP;
        // Too many names for the screen move together and are cut.
        let k = ((self.screen.0 - 2.0 * (PLUS + PLUS_SIZE)) / whole.max(1.0)).min(1.0);
        let before: f32 = self.names[..i].iter().map(|w| w + pads).sum();
        let folded = half + (before + self.names[i] * 0.5 + NAME_PAD - whole * 0.5) * k;
        let unfolded = half + (i as f32 - (n - 1.0) * 0.5) * pitch;
        let up = FOLDED * 0.5 + (UNFOLDED - PICTURE - 28.0 - UNDER_PICTURE - FOLDED * 0.5) * u;
        (folded + (unfolded - folded) * u, self.strip_bottom() - up)
    }

    /// Where a picture is now.
    fn picture_at(&self, i: usize) -> Rect {
        let slot = self.slot_rect(i);
        if let (Some(Hand::Desk(key, grip)), Some(p)) = (self.hand, self.pointer)
            && key == self.desks[i].key
        {
            // It keeps to the height of the others, more or less.
            return Rect { x: p.0 - grip.0, y: slot.y + (p.1 - grip.1 - slot.y).clamp(-14.0, 14.0), ..slot };
        }
        let (dx, dy) = self.shifts.get(i).map_or((0.0, 0.0), Shift::now);
        slot.shift(dx, dy.clamp(-14.0, 14.0))
    }

    fn is_held(&self, i: usize) -> bool {
        matches!(self.hand, Some(Hand::Desk(key, _)) if key == self.desks[i].key)
    }

    fn desk_reacts(&self, i: usize) -> Rect {
        let ((x, y), w) = (self.name_at(i), self.names[i] + 2.0 * NAME_PAD);
        let name = Rect::new(x - w * 0.5, y - 12.0, w, 24.0);
        if self.unfold.value() < 0.5 {
            return name;
        }
        let p = self.picture_at(i);
        Rect::new(p.x, p.y, p.w, name.bottom() - p.y)
    }

    /// The cross on the picture under the pointer, with the key of that and its middle: the upper left corner (scene 121).
    /// A single desktop stays, and so does a window that only its program can bring out of full screen.
    pub fn cross(&self) -> Option<(u32, (f32, f32))> {
        let p = self.pointer.filter(|_| !self.closing && self.hand.is_none() && self.unfold.even() >= 1.0)?;
        let many = self.desks.iter().filter(|d| d.kind == Kind::Desktop).count() > 1;
        let may = |k: Kind| k == Kind::Pair || k == Kind::Desktop && many && self.can.change;
        (0..self.desks.len()).filter(|&i| may(self.desks[i].kind) && self.shifts[i].is_over()).find_map(|i| {
            let r = self.picture_at(i);
            let corner = (r.x - 0.5, r.y - 0.5);
            let on = r.contains(p.0, p.1) || (p.0 - corner.0).hypot(p.1 - corner.1) < CROSS * 0.5 + 1.0;
            on.then_some((self.desks[i].key, corner))
        })
    }

    /// What is alive on the strip, the lowest first: the windows on the pictures, with what belongs under and over them.
    pub fn lives(&self) -> Vec<Live> {
        let mut all = Vec::new();
        let shown = (self.unfold.value() * 1.15).min(1.0);
        let seen = Rect::new(0.0, self.top, self.screen.0, (self.strip_bottom() - self.top).max(0.0));
        if shown > 0.0 && seen.h > 0.0 {
            // The one in the hand, and then the one that comes from there, lie above the others.
            let mut order: Vec<usize> = (0..self.desks.len()).collect();
            order.sort_by_key(|&i| (self.is_held(i), self.shifts[i].time == DROP && !self.shifts[i].is_over()));
            for i in order {
                let (d, r) = (&self.desks[i], self.picture_at(i));
                let loose = self.is_held(i) || self.shifts[i].time == DROP && !self.shifts[i].is_over();
                let solid = if loose { SOLID } else { shown };
                let clip = cut(r, seen);
                if loose {
                    all.push(Live { what: Image::Paper(d.key), rect: r, clip, solid });
                }
                for s in d.sheets.iter().rev() {
                    let w = Rect::new(r.x + s.rect.x * r.w, r.y + s.rect.y * r.h, s.rect.w * r.w, s.rect.h * r.h);
                    all.push(Live { what: Image::Window(d.key, s.window), rect: w, clip: cut(w, clip), solid });
                }
                if self.pressed == Some(Act::Go(d.key)) && self.unfold.even() >= 1.0 {
                    all.push(Live { what: Image::Shade(d.key), rect: r, clip, solid: 1.0 - PRESSED });
                }
            }
        }
        if let Some((w, id)) = self.carried().and_then(|id| Some((self.windows.iter().find(|w| w.window.id == id)?, id))) {
            let whole = Rect::new(0.0, 0.0, self.screen.0, self.screen.1);
            all.push(Live { what: Image::Carried(id), rect: self.place(w), clip: cut(self.place(w), whole), solid: 1.0 });
        }
        all.retain(|l| l.clip.w > 0.0 && l.clip.h > 0.0);
        all
    }

    /// The glass of the unfolded strip. It is the same wherever the strip ends, so it is made once and then only copied.
    pub fn sheet(&self, behind: &Backdrop, k: f32) -> Canvas {
        // As on the frames: it evens out the brightness by a third and hardly touches the colours.
        let glass = Glass { bend: 0.0, depth: 1.0, saturation: 1.1, range: (0.61, 0.61), body: 0.32, limit: 1.0, rim: 0.0, shadow: 0.0, shadow_blur: 0.0, shadow_y: 0.0 };
        let (w, h) = ((self.screen.0 * k).round() as i32, ((self.top + UNFOLDED) * k).ceil() as i32);
        let mut c = Canvas::new(w, h);
        plate(&mut c, Rect::new(-9.0, -9.0, w as f32 + 18.0, h as f32 + 18.0), 0.0, &Pane::new(glass, behind), (0.0, 0.0), k);
        c
    }

    /// Draws the strip on a canvas whose corner is the corner of the screen, as far down as it can be seen. `paper` is
    /// the picture on the desktop.
    pub fn paint_strip(&self, c: &mut Canvas, text: &mut Text, sheet: &Canvas, paper: Option<&Bitmap>, k: f32) {
        let end = ((self.strip_bottom() * k).round() as i32).clamp(0, sheet.h.min(c.h));
        let w = c.w.min(sheet.w) as usize;
        for y in 0..end {
            let from = y as usize * sheet.w as usize;
            c.row(y)[..w].copy_from_slice(&sheet.px[from..from + w]);
        }
        let shade = SHADE * k;
        for y in end..((self.strip_seen() * k).ceil() as i32 + 1).min(c.h) {
            let a = (0.21 * (1.0 - (y - end) as f32 / shade)).max(0.0) * 255.0;
            c.row(y).fill([0, 0, 0, a as u8]);
        }
        if end == 0 {
            return;
        }
        let line = k.round().max(1.0);
        let (top, bottom) = (self.strip_bottom() - self.strip_height() - self.top, self.strip_bottom() * k);
        for y in [(top * k).round(), bottom.round() - line].into_iter().skip(usize::from(self.top > 0.0)) {
            c.fill(Rect::new(-2.0, y, c.w as f32 + 4.0, line), 0.0, Rgba::WHITE.alpha(0.17));
        }
        // The signs are read against the glass, whatever the colours of Windows are.
        let ink = if brightness(sheet) < 0.42 { Rgba::WHITE.alpha(0.92) } else { Rgba::BLACK.alpha(0.86) };
        let u = self.unfold.value();
        let shown = (u * 1.15).min(1.0);
        // The one in the hand lies on the others.
        let held = (0..self.desks.len()).find(|&i| self.is_held(i));
        for i in (0..self.desks.len()).filter(|i| Some(*i) != held).chain(held) {
            let (x, y) = self.name_at(i);
            let now = self.desks[i].key == self.current;
            if now && u < 1.0 {
                let pill = Rect::new(x - self.names[i] * 0.5 - NAME_PAD, y - 12.0, self.names[i] + 2.0 * NAME_PAD, 24.0);
                c.fill(pill.scale(k), 5.0 * k, Rgba::BLACK.alpha(0.19 * (1.0 - u)));
            }
            if shown > 0.0 {
                self.paint_picture(c, i, paper, shown, now, k);
            }
            // One in the hand has no name, and one that makes way takes its name along.
            if self.is_held(i) || self.shifts[i].time == DROP && self.shifts[i].from.0.abs() > 1.0 && !self.shifts[i].is_over() {
                continue;
            }
            let x = x + self.shifts[i].now().0 * u;
            // The name gets smaller on its way. Letters are drawn for a few sizes only.
            let size = ((NAME + (SMALL_NAME - NAME) * u) * 2.0).round() * 0.5;
            let room = if u > 0.0 { self.picture_size().2 - 8.0 } else { f32::MAX };
            let name = text.line_within(&self.labels[i], size * k, Weight::Medium, (room * k).max(20.0));
            text.draw_centered(c, &name, x * k - name.width * 0.5, y * k, ink);
        }
        let (x, y) = self.plus();
        let circle = Rect::new(x - PLUS_SIZE * 0.5, y - PLUS_SIZE * 0.5, PLUS_SIZE, PLUS_SIZE).scale(k);
        c.fill(circle, circle.w, Rgba::WHITE.alpha(0.13));
        c.stroke(circle, circle.w, k.max(1.0), Rgba::WHITE.alpha(0.42));
        Glyph::Plus.draw(c, x * k, y * k, k, ink);
        // The menu bar stays: on its way everything comes out from under it instead of showing through its words.
        for y in 0..((self.top * k) as i32).min(end - line as i32) {
            let from = y as usize * sheet.w as usize;
            c.row(y)[..w].copy_from_slice(&sheet.px[from..from + w]);
        }
    }

    fn paint_picture(&self, c: &mut Canvas, i: usize, paper: Option<&Bitmap>, shown: f32, now: bool, k: f32) {
        let r = self.picture_at(i);
        let px = r.scale(k);
        let loose = self.is_held(i) || self.shifts[i].time == DROP && !self.shifts[i].is_over();
        c.shadow(px, 1.0, 5.0 * k, 1.5 * k, 0.28 * shown);
        // Whatever is above the others is laid there by the caller, if there is one.
        if !(loose && self.live) {
            match paper.filter(|_| self.desks[i].kind == Kind::Desktop) {
                Some(p) => c.image(px, p, shown, 0.0),
                None if self.desks[i].kind == Kind::Desktop => c.fill(px, 0.0, Rgba::hex(0x5a6470).alpha(shown)),
                None => c.fill(px, 0.0, Rgba::BLACK.alpha(shown)),
            }
        }
        for s in self.desks[i].sheets.iter().rev().filter(|_| !self.live) {
            let s_px = Rect::new(r.x + s.rect.x * r.w, r.y + s.rect.y * r.h, s.rect.w * r.w, s.rect.h * r.h).scale(k);
            if s_px.w < 2.0 || s_px.h < 2.0 {
                continue;
            }
            c.shadow(s_px, 2.0 * k, 3.0 * k, 1.0 * k, 0.35 * shown);
            c.gradient(s_px, 2.0 * k, Rgba::hex(0xf4f4f6).alpha(shown), Rgba::hex(0xdcdde2).alpha(shown));
            let side = (22.0 * k).min(s_px.w * 0.7).min(s_px.h * 0.7);
            if let Some(icon) = &s.icon {
                c.image(Rect::new(s_px.cx() - side * 0.5, s_px.cy() - side * 0.5, side, side), icon, shown, 0.0);
            }
        }
        if !self.live && self.pressed == Some(Act::Go(self.desks[i].key)) {
            c.fill(px, 0.0, Rgba::BLACK.alpha((1.0 - PRESSED) * shown));
        }
        if now {
            c.stroke(r.grow(4.0).scale(k), 5.0 * k, 4.0 * k, Rgba::hex(BLUE).alpha(shown));
        } else if self.target() == Some(i) {
            c.stroke(r.grow(4.0).scale(k), 5.0 * k, 4.0 * k, Rgba::WHITE.alpha(0.75));
        }
    }

    // The frame and the caption.

    /// The caption of the lit window, or the words that there is none, and the room it needs with its shadow.
    pub fn caption(&self, text: &mut Text) -> Option<Caption> {
        if self.windows.is_empty() {
            let there = !self.closing && self.open.even() >= 1.0;
            let middle = (self.screen.0 * 0.5, self.screen.1 * 0.5);
            return there.then(|| Caption::new(t("Нет доступных окон", "No Available Windows"), None, middle, f32::MAX, text));
        }
        let (w, r) = self.lit()?;
        Some(Caption::new(&w.title, w.icon.clone(), (r.cx(), r.cy()), (r.w - 24.0).max(150.0), text))
    }
}

/// What two rectangles have in common.
fn cut(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(x, y, (a.right().min(b.right()) - x).max(0.0), (a.bottom().min(b.bottom()) - y).max(0.0))
}

/// Room for the cross and its shadow around its middle.
pub const CROSS_ROOM: f32 = CROSS * 0.5 + 5.0;

/// The white button with the cross, in the middle of a canvas of twice `CROSS_ROOM`.
pub fn paint_cross(c: &mut Canvas, k: f32) {
    c.clear();
    let (m, d) = (c.w as f32 * 0.5, CROSS * k);
    let r = Rect::new(m - d * 0.5, m - d * 0.5, d, d);
    c.shadow(r, d * 0.5, 3.5 * k, 1.0 * k, 0.32);
    c.fill(r, d * 0.5, Rgba::hex(0xfefefe));
    Sign::Close.draw(c, m, m, k * 0.82, Rgba::hex(0x5f5f5f));
}

/// How far apart two desktops are while one makes way for the other (scenes 125 and 126): 65 points of 1798.
const APART: f32 = 65.0;
/// How long that takes. Both recordings lie within six hundredths of an even start and end.
const SLIDE: f32 = 0.48;

/// The way to another desktop: everything on this one leaves to one side, and the next one comes from the other.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    way: Ramp,
    width: f32,
    /// The new one comes from the right.
    right: bool,
}

impl Slide {
    /// For a display of so many points.
    pub fn new(width: f32, right: bool) -> Slide {
        Slide { way: Ramp::at(0.0), width, right }
    }

    /// Returns whether it goes on.
    pub fn step(&mut self, dt: f32) -> bool {
        self.way.step(true, SLIDE, dt);
        self.way.even() < 1.0
    }

    /// The part of its way that lies behind it.
    pub fn part(&self) -> f32 {
        self.way.value()
    }

    /// How far to the right the old one and the new one are now.
    pub fn places(&self) -> (f32, f32) {
        let (whole, sign) = (self.width + APART, if self.right { -1.0 } else { 1.0 });
        let gone = sign * whole * self.way.value();
        (gone, gone - sign * whole)
    }
}

/// How bright a sheet of glass is, from 0 to 1.
fn brightness(c: &Canvas) -> f32 {
    let (mut sum, mut n) = (0u32, 0u32);
    for p in c.px.iter().step_by(1009) {
        sum += p[0] as u32 * 29 + p[1] as u32 * 150 + p[2] as u32 * 77;
        n += 256 * 255;
    }
    sum as f32 / n.max(1) as f32
}

/// A small plate with the name of a window. It lies in the middle of the window, not at the pointer.
pub struct Caption {
    text: String,
    icon: Option<Arc<Bitmap>>,
    plate: Rect,
}

impl Caption {
    pub(super) fn new(words: &str, icon: Option<Arc<Bitmap>>, middle: (f32, f32), widest: f32, text: &mut Text) -> Caption {
        let own = 2.0 * CAPTION_PAD + if icon.is_some() { CAPTION_ICON + 3.0 } else { 0.0 };
        let w = (text.line(words, CAPTION_TEXT, Weight::Medium).width + own).min(widest).ceil();
        Caption { text: words.to_string(), icon, plate: Rect::new(middle.0 - w * 0.5, middle.1 - CAPTION * 0.5, w, CAPTION) }
    }

    /// What has to be shown of the screen for it.
    pub fn window(&self) -> Rect {
        self.plate.grow(CAPTION_ROOM)
    }

    pub fn paint(&self, c: &mut Canvas, text: &mut Text, dark: bool, k: f32) {
        c.clear();
        let win = self.window();
        let r = self.plate.shift(-win.x, -win.y).scale(k);
        c.shadow(r, r.h * 0.5, 6.0 * k, 2.0 * k, 0.22);
        let (fill, ink) = if dark { (Rgba::hex(0x2c2c30).alpha(0.86), Rgba::WHITE.alpha(0.94)) } else { (Rgba::hex(0xf6f6f9).alpha(0.80), Rgba::BLACK.alpha(0.86)) };
        c.fill(r, r.h * 0.5, fill);
        c.stroke(r, r.h * 0.5, k.max(1.0), Rgba::WHITE.alpha(if dark { 0.22 } else { 0.55 }));
        let mut x = r.x + CAPTION_PAD * k;
        if let Some(icon) = &self.icon {
            let side = CAPTION_ICON * k;
            c.image(Rect::new((x - 5.0 * k).round(), (r.cy() - side * 0.5).round(), side, side), icon, 1.0, 0.0);
            x += (CAPTION_ICON + 3.0) * k;
        }
        let line = text.line_within(&self.text, CAPTION_TEXT * k, Weight::Medium, r.right() - (CAPTION_PAD - 1.0) * k - x);
        text.draw_centered(c, &line, x, r.cy(), ink);
    }
}

/// The four sides of the blue frame around a window, all in whole pixels: four narrow pictures instead of one as large
/// as the window.
pub fn ring(window: Rect, k: f32) -> [Rect; 4] {
    let r = window.grow((RING_OUT * k).ceil());
    let (x, y) = (r.x.floor(), r.y.floor());
    let (w, h) = ((r.right().ceil() - x).max(4.0), (r.bottom().ceil() - y).max(4.0));
    let deep = ((RING_RADIUS + 4.0) * k).ceil().min((w * 0.5).floor()).min((h * 0.5).floor());
    let side = ((RING + 1.0) * k).ceil().min(deep);
    [
        Rect::new(x, y, w, deep),
        Rect::new(x, y + h - deep, w, deep),
        Rect::new(x, y + deep, side, h - 2.0 * deep),
        Rect::new(x + w - side, y + deep, side, h - 2.0 * deep),
    ]
}

/// Draws one of these sides on a canvas of its size.
pub fn paint_ring(c: &mut Canvas, part: Rect, window: Rect, k: f32) {
    c.clear();
    c.stroke(window.grow(RING_OUT * k).shift(-part.x, -part.y), RING_RADIUS * k, RING * k, Rgba::hex(BLUE));
}

// Where the windows go.

/// Finds a place in `area` for every window, all of them at the same scale and as large as possible, but never larger
/// than they are. `from` is the part of the screen in which they lie now: that tells which one belongs where.
pub(super) fn arrange(homes: &[Rect], from: Rect, area: Rect) -> Vec<Rect> {
    if homes.is_empty() {
        return Vec::new();
    }
    let turn = |r: &Rect| Rect::new(r.y, r.x, r.h, r.w);
    let (mut scale, mut best) = rows(homes, area);
    // The same with columns: a tall window next to a pile of small ones.
    let turned: Vec<Rect> = homes.iter().map(turn).collect();
    let (s, places) = rows(&turned, turn(&area));
    if s > scale * 1.02 {
        (scale, best) = (s, places.iter().map(turn).collect());
    }
    // Rows leave holes where windows differ in height. From where they are and from where the rows have put them, windows
    // may find more room by pushing each other away.
    let middle = |r: &Rect| (r.cx(), r.cy());
    let onto = |(x, y): (f32, f32)| (area.x + (x - from.x) / from.w * area.w, area.y + (y - from.y) / from.h * area.h);
    let starts: [Vec<(f32, f32)>; 2] = [homes.iter().map(|h| onto(middle(h))).collect(), best.iter().map(middle).collect()];
    for start in starts {
        let mut s = 1.0;
        while s > scale * 1.01 && scale < 1.0 || s >= 1.0 && scale >= 1.0 {
            if let Some(found) = settle(homes, &start, s, area) {
                (scale, best) = (s, found);
                break;
            }
            s *= 0.97;
        }
        // At their own size nothing can get better: the first start is the one that moves them least.
        if scale >= 1.0 {
            break;
        }
    }
    best
}

fn sized(home: &Rect, (cx, cy): (f32, f32), s: f32) -> Rect {
    Rect::new(cx - home.w * s * 0.5, cy - home.h * s * 0.5, home.w * s, home.h * s)
}

/// Lets windows push each other apart until none touches another. `None` when they do not come to rest.
fn settle(homes: &[Rect], start: &[(f32, f32)], s: f32, area: Rect) -> Option<Vec<Rect>> {
    let mut at = start.to_vec();
    let hold = |p: &mut (f32, f32), h: &Rect| {
        let (w, h) = (h.w * s * 0.5, h.h * s * 0.5);
        *p = (p.0.min(area.right() - w).max(area.x + w), p.1.min(area.bottom() - h).max(area.y + h));
    };
    if homes.iter().any(|h| h.w * s > area.w + 0.5 || h.h * s > area.h + 0.5) {
        return None;
    }
    at.iter_mut().zip(homes).for_each(|(p, h)| hold(p, h));
    for _ in 0..60 {
        let mut apart = true;
        for i in 0..at.len() {
            for j in i + 1..at.len() {
                let (dx, dy) = (at[j].0 - at[i].0, at[j].1 - at[i].1);
                let x = (homes[i].w + homes[j].w) * s * 0.5 + GAP - dx.abs();
                let y = (homes[i].h + homes[j].h) * s * 0.5 + GAP - dy.abs();
                if x <= 0.1 || y <= 0.1 {
                    continue;
                }
                apart = false;
                // The shorter way out, half of it for each, and a little more so that it comes to an end.
                let push = |d: f32, by: f32| if d < 0.0 { -by * 0.51 } else { by * 0.51 };
                let by = if x < y { (push(dx, x), 0.0) } else { (0.0, push(dy, y)) };
                at[i] = (at[i].0 - by.0, at[i].1 - by.1);
                at[j] = (at[j].0 + by.0, at[j].1 + by.1);
                hold(&mut at[i], &homes[i]);
                hold(&mut at[j], &homes[j]);
            }
        }
        if apart {
            return Some(homes.iter().zip(at).map(|(h, p)| sized(h, p, s)).collect());
        }
    }
    None
}

/// Puts the windows in rows, the upper ones in the first and from left to right in each, and tells the scale at which
/// they fit.
fn rows(homes: &[Rect], area: Rect) -> (f32, Vec<Rect>) {
    let n = homes.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| homes[a].cy().total_cmp(&homes[b].cy()).then(homes[a].cx().total_cmp(&homes[b].cx())));
    // The width of the windows from one to another in this order.
    let mut sum = vec![0.0f32; n + 1];
    for (i, &w) in order.iter().enumerate() {
        sum[i + 1] = sum[i] + homes[w].w;
    }
    let (mut best, mut cuts) = (0.0f32, vec![0, n]);
    // `widest[i]`: the widest row when the first `i` windows are in as many rows as there have been turns.
    let mut widest: Vec<f32> = sum.clone();
    let mut last = vec![vec![0usize; n + 1]];
    for count in 1..=n {
        if count > 1 {
            let (mut next, mut from) = (vec![f32::MAX; n + 1], vec![0; n + 1]);
            for i in count..=n {
                for j in count - 1..i {
                    let w = widest[j].max(sum[i] - sum[j]);
                    if w < next[i] - 0.5 {
                        (next[i], from[i]) = (w, j);
                    }
                }
            }
            widest = next;
            last.push(from);
        }
        let mut parts = vec![n];
        for row in last.iter().rev() {
            parts.push(row[parts[parts.len() - 1]]);
        }
        parts.reverse();
        let mut s = 1.0f32;
        let mut high = 0.0;
        for p in parts.windows(2) {
            let w = sum[p[1]] - sum[p[0]];
            s = s.min((area.w - GAP * (p[1] - p[0] - 1) as f32) / w.max(1.0));
            high += order[p[0]..p[1]].iter().map(|&i| homes[i].h).fold(0.0, f32::max);
        }
        s = s.min((area.h - GAP * (count - 1) as f32) / f32::max(high, 1.0));
        if s > best * 1.001 {
            (best, cuts) = (s, parts);
        }
    }
    let s = best.max(0.02);
    let mut places = vec![Rect::default(); n];
    let count = cuts.len() - 1;
    let heights: Vec<f32> = cuts.windows(2).map(|p| order[p[0]..p[1]].iter().map(|&i| homes[i].h * s).fold(0.0, f32::max)).collect();
    // What is left of the height goes between the rows.
    let free = area.h - heights.iter().sum::<f32>();
    let mut y = area.y;
    for (r, p) in cuts.windows(2).enumerate() {
        let mut row = order[p[0]..p[1]].to_vec();
        row.sort_by(|&a, &b| homes[a].cx().total_cmp(&homes[b].cx()));
        let wants: Vec<(f32, f32)> = row.iter().map(|&i| (homes[i].cx(), homes[i].w * s)).collect();
        // Two windows side by side go into opposite corners, as on the frames: the left one up unless it is clearly the
        // lower one.
        let lower = row.len() > 1 && homes[row[0]].cy() - homes[row[1]].cy() > area.h * 0.1;
        for (at, (&i, x)) in row.iter().zip(line_up(&wants, area.x, area.right())).enumerate() {
            let h = homes[i].h * s;
            let spare = if count == 1 { area.h - h } else { heights[r] - h };
            let down = match () {
                _ if count == 1 && row.len() == 1 => ((homes[i].cy() - h * 0.5 - area.y) / spare.max(1.0)).clamp(0.0, 1.0),
                _ if count == 1 => f32::from((at % 2 == 1) != lower),
                _ if r == 0 => 0.0,
                _ if r == count - 1 => 1.0,
                _ => 0.5,
            };
            places[i] = Rect::new(x, y + spare * down, homes[i].w * s, h);
        }
        y += heights[r] + free / (count - 1).max(1) as f32;
    }
    (s, places)
}

/// Places things of a line, given as the middle they want and their length, next to each other: each as near to where it
/// wants to be as the others let it. Returns where they begin.
fn line_up(wants: &[(f32, f32)], from: f32, to: f32) -> Vec<f32> {
    // Without their lengths and gaps they only have to stay in order: neighbours that want past each other share a place.
    let mut before = 0.0;
    let mut offsets = Vec::with_capacity(wants.len());
    let mut groups: Vec<(f32, usize)> = Vec::new();
    for (middle, length) in wants {
        offsets.push(before);
        groups.push((middle - length * 0.5 - before, 1));
        before += length + GAP;
        while let [.., (a, n), (b, m)] = groups[..]
            && a > b
        {
            groups.truncate(groups.len() - 2);
            groups.push(((a * n as f32 + b * m as f32) / (n + m) as f32, n + m));
        }
    }
    let end = (to - (before - GAP)).max(from);
    let places = groups.iter().flat_map(|&(p, n)| std::iter::repeat_n(p.clamp(from, end), n));
    places.zip(offsets).map(|(p, o)| p + o).collect()
}

/// The same places in a lower area, with the windows no smaller than they have to be.
fn squeeze(places: &[Rect], from: Rect, to: Rect) -> Vec<Rect> {
    let least = (to.h / from.h).min(1.0);
    let at = |k: f32| -> Vec<Rect> {
        let put = |r: &Rect| {
            let (w, h) = (r.w * k, r.h * k);
            let x = to.x + (r.cx() - from.x) / from.w * to.w - w * 0.5;
            let y = to.y + (r.cy() - from.y) / from.h * to.h - h * 0.5;
            Rect::new(x.min(to.right() - w).max(to.x), y.min(to.bottom() - h).max(to.y), w, h)
        };
        places.iter().map(put).collect()
    };
    let apart = |all: &[Rect]| all.iter().enumerate().all(|(i, a)| all[i + 1..].iter().all(|b| clear(a, b, GAP * 0.8))) && all.iter().all(|r| r.h <= to.h + 0.1);
    (0..12).map(|i| at(1.0 - (1.0 - least) * i as f32 / 12.0)).find(|p| apart(p)).unwrap_or_else(|| at(least))
}

/// Whether two rectangles are at least so far from each other.
fn clear(a: &Rect, b: &Rect, room: f32) -> bool {
    a.right() + room <= b.x + 0.2 || b.right() + room <= a.x + 0.2 || a.bottom() + room <= b.y + 0.2 || b.bottom() + room <= a.y + 0.2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: isize, x: f32, y: f32, w: f32, h: f32) -> Window {
        Window { id, home: Rect::new(x, y, w, h), title: format!("Окно {id}"), icon: None }
    }

    /// The two windows of scene 115, on a screen of 1440 by 900 points with the Dock from 834 on.
    fn scene() -> Mission {
        Mission::new(vec![window(1, 87.3, 30.0, 1263.4, 802.5), window(2, 95.0, 185.9, 918.1, 534.1)], (1440.0, 900.0), 0.0, 834.0)
    }

    impl Mission {
        fn release_at(&mut self, at: (f32, f32)) -> Option<Act> {
            self.release(at, &mut Text::new())
        }
    }

    fn at(m: &Mission, id: isize) -> Rect {
        m.places().find(|p| p.0 == id).unwrap().1
    }

    /// Lets time pass in steps of a frame.
    fn run(m: &mut Mission, seconds: f32) {
        (0..(seconds * 1000.0).round() as i32).for_each(|_| {
            m.step(0.001);
        });
    }

    fn desks(m: &mut Mission, n: usize) {
        // The words of the recordings, whatever the language is.
        m.set_desks((1..=n).map(|i| Desk { name: Some(format!("Desktop {i}")), ..Desk::default() }).collect(), 0, Can { change: true }, &mut Text::new());
    }

    #[test]
    fn two_windows_go_where_they_went_on_the_mac() {
        let mut m = scene();
        run(&mut m, 0.5);
        for (id, seen) in [(1, [616.2, 308.1, 1421.8, 820.0]), (2, [18.1, 79.1, 604.0, 420.0])] {
            let r = at(&m, id);
            for (got, seen) in [r.x, r.y, r.right(), r.bottom()].into_iter().zip(seen) {
                assert!((got - seen).abs() < 2.0, "window {id}: {got} and not {seen}");
            }
        }
    }

    #[test]
    fn the_windows_part_and_meet_at_the_pace_of_the_mac() {
        // Seconds and the part of the way, the middle of up to seven edges per frame, which differ by less than 0.015.
        // The recordings have a frame every 33 ms: the movement began somewhere before the first one that shows it.
        let parting = [(0.033, 0.160), (0.133, 0.554), (0.200, 0.792), (0.300, 0.998)]; // scene 115
        let slower = [(0.033, 0.083), (0.137, 0.356), (0.271, 0.858), (0.371, 0.998)]; // scene 118
        let meeting = [(0.0, 0.012), (0.1035, 0.456), (0.170, 0.745), (0.270, 1.0)]; // scene 117
        for (name, seen, began, back) in [("115", parting, -0.022, false), ("118", slower, 0.014, false), ("117", meeting, -0.014, true)] {
            for (t, part) in seen {
                let mut m = scene();
                if back {
                    run(&mut m, 0.5);
                    m.close(Some(2));
                }
                let (home, rest) = (m.windows[0].window.home, m.windows[0].rest);
                run(&mut m, t - began);
                let id = m.windows[0].window.id;
                let way = (at(&m, id).y - home.y) / (rest.y - home.y);
                let way = if back { 1.0 - way } else { way };
                assert!((way - part).abs() < 0.05, "scene {name} at {t}: {way} and not {part}");
            }
        }
    }

    #[test]
    fn the_strip_comes_with_the_windows_and_leaves_before_them() {
        // The lower edge as a part of its height, from scenes 115 and 124.
        for (t, part) in [(0.033, 0.167), (0.133, 0.563), (0.200, 0.792), (0.300, 1.0)] {
            let mut m = scene();
            run(&mut m, t + 0.022);
            assert!((m.strip_bottom() / FOLDED - part).abs() < 0.05, "in at {t}: {}", m.strip_bottom());
        }
        for (t, part) in [(0.050, 0.16), (0.083, 0.346), (0.133, 0.68), (0.167, 0.863), (0.233, 1.0)] {
            let mut m = scene();
            run(&mut m, 0.4);
            m.point(Some((700.0, 10.0)));
            run(&mut m, 0.5);
            assert_eq!(m.strip_bottom(), UNFOLDED);
            m.close(None);
            run(&mut m, t - 0.012);
            assert!((1.0 - m.strip_bottom() / UNFOLDED - part).abs() < 0.05, "out at {t}: {}", m.strip_bottom());
        }
    }

    #[test]
    fn the_strip_unfolds_like_the_macs() {
        // Scene 120: five desktops on a screen of 1024 by 768 points, the lower edge and how far apart the names are.
        let seen = [(0.0, 45.0, 102.0), (0.05, 67.0, 113.2), (0.1167, 114.0, 136.0), (0.1667, 139.0, 148.7), (0.2167, 146.0, 152.0)];
        for (t, bottom, pitch) in seen {
            let mut m = Mission::new(Vec::new(), (1024.0, 768.0), 0.0, 710.0);
            desks(&mut m, 5);
            run(&mut m, 0.4);
            assert!((m.strip_bottom() - FOLDED).abs() < 0.01 && (m.name_at(3).0 - m.name_at(2).0 - 99.5).abs() < 2.0, "{:?}", m.name_at(3));
            m.point(Some((511.0, 39.0)));
            m.step(0.0);
            run(&mut m, t + 0.030);
            assert!((m.strip_bottom() - bottom).abs() < 0.05 * (UNFOLDED - FOLDED), "at {t}: {} and not {bottom}", m.strip_bottom());
            assert!((m.name_at(3).0 - m.name_at(2).0 - pitch).abs() < 3.0, "at {t}: {:?}", m.name_at(3));
        }
        let mut m = Mission::new(Vec::new(), (1024.0, 768.0), 0.0, 710.0);
        desks(&mut m, 5);
        run(&mut m, 0.4);
        m.point(Some((511.0, 39.0)));
        run(&mut m, 0.5);
        // The pictures at rest, from the same recording.
        for (i, x) in [148.0, 300.0, 452.0, 604.0, 756.0].into_iter().enumerate() {
            let p = m.picture_at(i);
            assert!((p.x - x).abs() < 1.0 && (p.y - 28.0).abs() < 1.0 && (p.w - 120.0).abs() < 0.5 && (p.h - 90.0).abs() < 0.5, "{p:?}");
        }
        assert_eq!(m.plus(), (990.0, 73.0));
    }

    #[test]
    fn nothing_overlaps_and_nothing_grows() {
        // Made-up desktops of every kind, always the same ones.
        let mut seed = 7u32;
        let mut dice = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        for turn in 0..300 {
            let n = 1 + dice(if turn % 10 == 0 { 30 } else { 9 }) as usize;
            let all: Vec<Window> = (0..n)
                .map(|i| match dice(3) {
                    0 => window(i as isize, 0.0, 26.0, 2560.0, 1330.0),
                    1 => window(i as isize, dice(1500) as f32, dice(700) as f32, 300.0 + dice(900) as f32, 200.0 + dice(600) as f32),
                    _ => window(i as isize, dice(2300) as f32, dice(1200) as f32, 120.0 + dice(300) as f32, 60.0 + dice(200) as f32),
                })
                .collect();
            let mut m = Mission::new(all, (2560.0, 1440.0), 26.0, 1366.0);
            for (tight, top) in [(false, 105.0), (true, 211.0)] {
                let places: Vec<Rect> = m.windows.iter().map(|w| if tight { w.tight } else { w.rest }).collect();
                let scale = places[0].w / m.windows[0].window.home.w;
                assert!(scale > 0.02 && scale < 1.001, "{scale}");
                for (i, r) in places.iter().enumerate() {
                    let home = m.windows[i].window.home;
                    assert!((r.w / home.w - scale).abs() < 1e-3 && (r.h / home.h - scale).abs() < 1e-3, "one scale for all");
                    assert!(r.x > 17.0 && r.right() < 2543.0 && r.y > top - 1.0 && r.bottom() < 1353.0, "turn {turn}: {r:?}");
                    for o in &places[i + 1..] {
                        assert!(clear(r, o, GAP * 0.7), "turn {turn} of {n} windows: {r:?} {o:?}");
                    }
                }
            }
            m.close(None);
        }
    }

    #[test]
    fn windows_use_the_room_there_is() {
        let scale = |all: Vec<Window>| {
            let m = Mission::new(all, (2560.0, 1440.0), 26.0, 1366.0);
            m.windows[0].rest.w / m.windows[0].window.home.w
        };
        let full = |i| window(i, 0.0, 26.0, 2560.0, 1330.0);
        assert!((scale(vec![full(1)]) - 0.94).abs() < 0.02, "{}", scale(vec![full(1)]));
        assert!((scale((0..4).map(full).collect()) - 0.465).abs() < 0.02, "two by two: {}", scale((0..4).map(full).collect()));
        // A tall window with three small ones beside it, which rows alone cannot do.
        let beside = vec![window(1, 100.0, 100.0, 1500.0, 1200.0), window(2, 1700.0, 100.0, 800.0, 390.0), window(3, 1700.0, 500.0, 800.0, 390.0), window(4, 1700.0, 900.0, 800.0, 390.0)];
        assert!(scale(beside) > 0.95);
        // Small windows that are apart stay as large as they are.
        assert_eq!(scale(vec![window(1, 200.0, 200.0, 600.0, 400.0), window(2, 1500.0, 700.0, 600.0, 400.0)]), 1.0);
    }

    #[test]
    fn windows_keep_their_side_whatever_lies_on_top() {
        let all = |ids: [isize; 3]| {
            let home = |id| match id {
                1 => window(1, 40.0, 60.0, 900.0, 700.0),
                2 => window(2, 1500.0, 80.0, 900.0, 700.0),
                _ => window(3, 800.0, 600.0, 900.0, 700.0),
            };
            Mission::new(ids.into_iter().map(home).collect(), (2560.0, 1440.0), 26.0, 1366.0)
        };
        let (mut a, mut b) = (all([1, 2, 3]), all([3, 1, 2]));
        run(&mut a, 0.4);
        run(&mut b, 0.4);
        for id in 1..=3 {
            assert_eq!(at(&a, id), at(&b, id));
        }
        assert!(at(&a, 1).cx() < at(&a, 3).cx() && at(&a, 3).cx() < at(&a, 2).cx() && at(&a, 3).cy() > at(&a, 1).cy());
    }

    #[test]
    fn a_change_of_mind_is_no_jump() {
        let mut m = scene();
        run(&mut m, 0.15);
        let there = at(&m, 1);
        m.close(None);
        m.step(0.001);
        assert!((at(&m, 1).y - there.y).abs() < 3.0, "{:?} {there:?}", at(&m, 1));
        run(&mut m, 0.05);
        let there = at(&m, 1);
        m.reopen();
        m.step(0.001);
        assert!((at(&m, 1).y - there.y).abs() < 3.0);
        run(&mut m, 0.5);
        assert_eq!(at(&m, 1), m.windows[0].rest);
        assert!(!m.gone());
        m.close(None);
        run(&mut m, 0.3);
        assert!(m.gone() && at(&m, 1) == m.windows[0].window.home, "everything is where it was");
    }

    #[test]
    fn the_window_under_the_pointer_lights_up_at_once() {
        let mut m = scene();
        m.point(Some((300.0, 200.0)));
        run(&mut m, 0.2);
        assert!(m.lit().is_none(), "not while they move");
        run(&mut m, 0.2);
        assert_eq!(m.lit().unwrap().0.id, 2);
        m.point(Some((1000.0, 500.0)));
        assert!(m.step(0.001).lit);
        let (w, r) = m.lit().unwrap();
        assert_eq!(w.id, 1);
        let c = m.caption(&mut Text::new()).unwrap();
        assert!((c.plate.cx() - r.cx()).abs() < 0.6 && (c.plate.cy() - r.cy()).abs() < 0.6, "in the middle of the window");
        m.point(Some((800.0, 200.0)));
        assert!(m.step(0.001).lit && m.lit().is_none());
        m.point(Some((1000.0, 500.0)));
        m.step(0.001);
        m.close(None);
        assert!(m.step(0.001).lit && m.lit().is_none(), "gone before the windows move");
    }

    #[test]
    fn a_click_chooses_a_window_and_brings_it_to_the_top() {
        let mut m = scene();
        run(&mut m, 0.4);
        m.press((300.0, 200.0));
        assert_eq!(m.release_at((310.0, 210.0)), Some(Act::Window(2)));
        assert_eq!(m.places().next().unwrap().0, 1);
        m.close(Some(2));
        assert_eq!(m.places().next().unwrap().0, 2);
        assert!(m.closing());
        m.press((300.0, 200.0));
        assert_eq!(m.release_at((300.0, 200.0)), None, "too late for another one");
        let mut m = scene();
        run(&mut m, 0.4);
        m.press((800.0, 200.0));
        assert_eq!(m.release_at((300.0, 200.0)), None, "let go somewhere else");
        m.press((800.0, 200.0));
        assert_eq!(m.release_at((800.0, 200.0)), Some(Act::Close));
    }

    #[test]
    fn the_desktops_can_be_clicked_where_they_are_seen() {
        let mut m = scene();
        desks(&mut m, 3);
        run(&mut m, 0.4);
        m.point(Some((700.0, 20.0)));
        run(&mut m, 0.4);
        for (i, act) in [(0, Act::Close), (1, Act::Go(2)), (2, Act::Go(3))] {
            let p = m.picture_at(i);
            assert!(p.y > 0.0 && p.bottom() < UNFOLDED);
            m.press((p.cx(), p.cy()));
            assert_eq!(m.release_at((p.cx(), p.cy())), Some(act));
        }
        let (x, y) = m.plus();
        m.press((x, y));
        assert_eq!(m.release_at((x + 3.0, y)), Some(Act::NewDesk));
        m.press((40.0, 60.0));
        assert_eq!(m.release_at((40.0, 60.0)), None, "nothing between them");
        assert!(m.windows.iter().all(|w| at(&m, w.window.id).y >= UNFOLDED + 38.0), "the windows make way");
    }

    /// Five desktops on a screen of 1024 by 768 points, unfolded: scenes 121 to 123.
    fn five() -> Mission {
        let mut m = Mission::new(Vec::new(), (1024.0, 768.0), 0.0, 710.0);
        desks(&mut m, 5);
        run(&mut m, 0.4);
        m.point(Some((511.0, 39.0)));
        run(&mut m, 0.5);
        m
    }

    /// Where the picture is now that was the so manieth one at first.
    fn seen(m: &Mission, key: u32) -> f32 {
        m.picture_at(m.desks.iter().position(|d| d.key == key).unwrap()).x
    }

    #[test]
    fn a_picture_in_the_hand_passes_the_others_as_on_the_mac() {
        // The left edge of the picture in the hand at the time since the first of these frames, and where the four others
        // were then (scene 122, frames 174 to 257).
        let frames = [
            (0.0, 638.0, [148.0, 300.0, 452.0, 604.0]),
            (0.184, 571.0, [148.0, 300.0, 452.0, 737.0]),
            (0.517, 438.0, [148.0, 300.0, 533.0, 756.0]),
            (0.967, 268.0, [148.0, 420.0, 604.0, 756.0]),
            (1.184, 187.0, [148.0, 452.0, 604.0, 756.0]),
            (1.450, 98.0, [298.0, 452.0, 604.0, 756.0]),
        ];
        let mut m = five();
        let grip = (60.0, 45.0);
        m.point(Some((816.0, 73.0)));
        m.press((816.0, 73.0));
        // It was pulled there within the half second before.
        for i in 0..100 {
            m.point(Some((816.0 - 118.0 * i as f32 / 100.0, 73.0)));
            m.step(0.003);
        }
        assert!(m.is_held(m.desks.iter().position(|d| d.key == 5).unwrap()) && m.cross().is_none());
        let mut t = 0.0f32;
        for (i, (at, x, others)) in frames.into_iter().enumerate() {
            let (from, since) = if i == 0 { (x, at) } else { (frames[i - 1].1, frames[i - 1].0) };
            while t < at {
                t += 0.001;
                m.point(Some((from + (x - from) * ((t - since) / (at - since)).min(1.0) + grip.0, 73.0)));
                m.step(0.001);
            }
            m.point(Some((x + grip.0, 73.0)));
            m.step(0.0);
            assert!((seen(&m, 5) - x).abs() < 0.6);
            for (key, want) in (1..).zip(others) {
                let got = seen(&m, key);
                assert!((got - want).abs() < 0.07 * 152.0, "at {at}: desktop {key} at {got} and not {want}");
            }
        }
        assert_eq!(m.desks.iter().map(|d| d.key).collect::<Vec<_>>(), [5, 1, 2, 3, 4]);
        // Let go it returns into the row (scene 123): seconds between the frames, and its left edge.
        assert_eq!(m.release_at((98.0 + grip.0, 73.0)), Some(Act::Moved(5)));
        while seen(&m, 5) < 115.0 {
            m.step(0.001);
        }
        run(&mut m, 0.083);
        assert!((seen(&m, 5) - 141.0).abs() < 3.0, "{}", seen(&m, 5));
        run(&mut m, 0.117);
        assert_eq!(seen(&m, 5), 148.0);
        assert_eq!(m.current(), 1, "the one that is shown stays the same");
        assert_eq!(m.picture_at(1).x, 300.0);
    }

    #[test]
    fn desktops_are_counted_anew_when_one_is_let_go() {
        let mut m = five();
        let text = &mut Text::new();
        let plain = vec![Desk::default(), Desk { name: Some("Проект".into()), ..Desk::default() }, Desk { name: Some("Плеер".into()), kind: Kind::Full, ..Desk::default() }, Desk::default()];
        m.set_desks(plain, 0, Can { change: true }, text);
        let own = |n: u32| format!("{} {n}", t("Рабочий стол", "Desktop"));
        assert_eq!(m.labels, [own(1), "Проект".into(), "Плеер".into(), own(3)]);
        m.point(Some((500.0, 60.0)));
        run(&mut m, 0.3);
        let last = m.desks[3].key;
        let from = (m.picture_at(3).cx(), m.picture_at(3).cy());
        m.press(from);
        for i in 0..200 {
            m.point(Some((from.0 + (m.slot(0).0 - from.0) * i as f32 / 199.0, from.1)));
            m.step(0.003);
        }
        assert_eq!(m.labels[0], own(3), "its number is still the old one, and is not seen");
        let end = m.pointer.unwrap();
        assert_eq!(m.release_at(end), Some(Act::Moved(last)));
        assert_eq!(m.labels, [own(1), own(2), "Проект".into(), "Плеер".into()]);
        // What fills the display cannot be moved.
        let full = m.picture_at(3);
        run(&mut m, 0.3);
        m.press((full.cx(), full.cy()));
        m.point(Some((full.cx() - 90.0, full.cy())));
        run(&mut m, 0.1);
        assert!(m.hand.is_none() && m.release_at((full.cx() - 90.0, full.cy())).is_none());
        // One more comes behind the last desktop and what belongs to it, and one goes.
        let new = m.add_desk(Desk::default(), text);
        assert_eq!((m.desks.last().unwrap().key, m.labels.last().unwrap()), (new, &own(4)));
        run(&mut m, 0.3);
        let before = m.picture_at(0).x;
        m.remove_desk(m.desks[0].key, Some(m.desks[1].key), text);
        assert_eq!(m.labels, [own(1), "Проект".into(), "Плеер".into(), own(3)]);
        run(&mut m, 0.3);
        assert!(m.picture_at(0).x > before);
        assert_eq!(m.picture_at(0), m.slot_rect(0));
    }

    #[test]
    fn the_cross_is_at_the_corner_of_the_picture_under_the_pointer() {
        let mut m = five();
        assert!(m.cross().is_some_and(|c| c.0 == 3), "the pointer is on the third one");
        m.point(Some((815.0, 80.0)));
        m.step(0.001);
        // Frame 150: its middle is at 755.5 and 27.5.
        assert_eq!(m.cross(), Some((5, (755.5, 27.5))));
        assert!(!m.step(0.001).strip, "at rest nothing is drawn");
        m.press((752.0, 30.0));
        m.point(Some((752.0, 30.0)));
        assert_eq!(m.release_at((753.0, 31.0)), Some(Act::Remove(5)));
        let mut one = five();
        desks(&mut one, 1);
        one.point(Some((512.0, 73.0)));
        one.step(0.001);
        assert_eq!(one.cross(), None, "the last one stays");
        // The button is white, its cross grey.
        let side = (2.0 * CROSS_ROOM) as i32;
        let mut c = Canvas::new(side, side);
        paint_cross(&mut c, 1.0);
        let see = |x: f32, y: f32| c.px[((CROSS_ROOM + y) as i32 * side + (CROSS_ROOM + x) as i32) as usize];
        assert!(see(8.0, 0.0)[0] > 250 && see(0.0, 0.0)[0] < 150 && see(12.5, -12.5)[3] < 60);
    }

    #[test]
    fn a_window_can_be_carried_to_another_desktop() {
        let mut m = scene();
        desks(&mut m, 3);
        run(&mut m, 0.4);
        let r = at(&m, 2);
        let from = (r.x + r.w * 0.25, r.cy());
        m.point(Some(from));
        m.press(from);
        m.point(Some((from.0 + 3.0, from.1)));
        m.step(0.001);
        assert!(m.carried().is_none(), "a hand that trembles carries nothing");
        m.point(Some((from.0 + 40.0, from.1 - 60.0)));
        run(&mut m, 0.05);
        assert_eq!(m.carried(), Some(2));
        let there = at(&m, 2);
        assert!((there.x - r.x - 40.0).abs() < 1.0 && (there.w - r.w).abs() < 0.5, "{there:?} {r:?}");
        // At the strip that unfolds, and the window gets as small as on the pictures.
        m.point(Some((720.0, 20.0)));
        run(&mut m, 0.6);
        let p = m.picture_at(2);
        m.point(Some((p.cx(), p.cy())));
        run(&mut m, 0.3);
        assert!((at(&m, 2).w - 918.1 * p.w / 1440.0).abs() < 0.5 && m.target() == Some(2));
        assert_eq!(m.lives().last().unwrap().what, Image::Carried(2), "above everything");
        assert_eq!(m.release_at((p.cx(), p.cy())), Some(Act::Send(2, 3)));
        m.send(2, 3);
        assert!(m.windows.len() == 1 && m.desks[2].sheets[0].window == 2 && m.carried().is_none());
        assert!(m.lives().iter().any(|l| l.what == Image::Window(3, 2)));
        // Let go on the desktop it is on already, it returns.
        let r = at(&m, 1);
        m.point(Some((r.cx(), r.cy())));
        m.press((r.cx(), r.cy()));
        let p = m.picture_at(0);
        m.point(Some((p.cx(), p.cy())));
        run(&mut m, 0.3);
        assert_eq!(m.release_at((p.cx(), p.cy())), None);
        run(&mut m, 0.3);
        assert_eq!(at(&m, 1), r);
        // Without the shell nothing can be carried.
        m.set_desks(vec![Desk::default(), Desk::default()], 0, Can::default(), &mut Text::new());
        m.point(Some((r.cx(), r.cy())));
        m.press((r.cx(), r.cy()));
        m.point(Some((r.cx() + 90.0, r.cy())));
        run(&mut m, 0.1);
        assert!(m.carried().is_none() && at(&m, 1) == r);
    }

    #[test]
    fn a_program_that_fills_the_display_fades_and_comes_back() {
        // How much of it was left: scenes 132 and 133.
        for (t, left) in [(0.025, 0.775), (0.058, 0.583), (0.108, 0.28), (0.233, 0.0)] {
            let mut m = scene().over_full();
            assert_eq!((m.veil(), at(&m, 1)), (1.0, m.windows[0].rest), "everything is in its place already");
            run(&mut m, t + 0.012);
            assert!((m.veil() - left).abs() < 0.04, "in at {t}: {}", m.veil());
        }
        for (t, back) in [(0.083, 0.421), (0.150, 0.843), (0.325, 1.0)] {
            let mut m = scene().over_full();
            run(&mut m, 0.5);
            m.close(None);
            run(&mut m, t - 0.0145);
            assert!((m.veil() - back).abs() < 0.04, "out at {t}: {}", m.veil());
            assert_eq!(at(&m, 1), m.windows[0].rest, "the windows stay where they are");
            assert_eq!(m.gone(), m.veil() >= 1.0);
        }
        // With a window that was chosen it does not come back.
        let mut m = scene().over_full();
        run(&mut m, 0.5);
        m.close(Some(2));
        run(&mut m, 0.4);
        assert!(m.gone() && m.veil() == 0.0 && at(&m, 2) == m.windows[0].window.home);
    }

    #[test]
    fn the_other_desktop_comes_from_the_side() {
        // Scene 125, on a display of 1798 points: where the one that comes begins, as far as it is seen.
        for (t, x) in [(0.107, 1805.0), (0.250, 921.0), (0.357, 291.0), (0.464, 82.0), (0.678, 0.0)] {
            let mut s = Slide::new(1798.0, true);
            let went = (0..((t - 0.02) * 1000.0) as i32).fold(true, |_, _| s.step(0.001));
            let (old, new) = s.places();
            assert!((new - x).abs() < 0.07 * 1863.0, "at {t}: {new} and not {x}");
            assert!((new - old - 1863.0).abs() < 0.1, "the gap stays");
            assert_eq!(went, t < 0.5);
        }
        // Scene 126, back again: where the one that leaves begins.
        for (t, x) in [(0.0, 13.0), (0.071, 290.0), (0.179, 666.0), (0.250, 1157.0), (0.429, 1833.0)] {
            let mut s = Slide::new(1798.0, false);
            (0..((t + 0.03) * 1000.0) as i32).for_each(|_| {
                s.step(0.001);
            });
            assert!((s.places().0 - x).abs() < 0.07 * 1863.0, "at {t}: {:?} and not {x}", s.places());
        }
    }

    #[test]
    fn what_is_alive_ends_where_the_strip_does() {
        let mut m = scene();
        let sheet = |window, x| Sheet { window, rect: Rect::new(x, 0.1, 0.5, 0.5), icon: None };
        m.top = 26.0;
        m.set_desks(vec![Desk { sheets: vec![sheet(7, -0.2), sheet(8, 0.3)], ..Desk::default() }, Desk::default()], 0, Can { change: true }, &mut Text::new());
        run(&mut m, 0.4);
        assert!(m.lives().is_empty(), "names only");
        m.point(Some((700.0, 40.0)));
        run(&mut m, 0.05);
        for l in m.lives() {
            assert!(l.clip.y >= 26.0 && l.clip.bottom() <= m.strip_bottom() + 0.01 && l.solid < 1.0);
        }
        run(&mut m, 0.4);
        let all = m.lives();
        assert_eq!(all.iter().map(|l| l.what).collect::<Vec<_>>(), [Image::Window(1, 8), Image::Window(1, 7)], "the lower one first");
        let p = m.picture_at(0);
        assert!(all[1].rect.x < p.x && all[1].clip.x == p.x && all[1].clip.w < all[1].rect.w, "nothing beside the picture");
        m.press((m.picture_at(1).cx(), m.picture_at(1).cy()));
        assert!(m.lives().iter().any(|l| l.what == Image::Shade(2) && (l.solid - 0.67).abs() < 0.01));
    }

    #[test]
    fn many_desktops_still_fit() {
        for n in [1, 9, 20, 40] {
            let mut m = scene();
            desks(&mut m, n);
            run(&mut m, 0.4);
            for unfolded in [false, true] {
                if unfolded {
                    m.point(Some((700.0, 5.0)));
                    run(&mut m, 0.4);
                }
                let (first, last) = (m.name_at(0).0, m.name_at(n - 1).0);
                assert!(first > 40.0 && last < 1400.0 && ((first + last) * 0.5 - 720.0).abs() < 8.0, "{n}: {first} {last}");
            }
        }
    }

    #[test]
    fn a_window_that_is_gone_leaves_the_others_alone() {
        let mut m = scene();
        run(&mut m, 0.4);
        let there = at(&m, 1);
        m.remove(2);
        m.step(0.001);
        assert_eq!(at(&m, 1), there);
        m.remove(1);
        m.step(0.001);
        assert!(m.is_empty() && m.caption(&mut Text::new()).is_some(), "it says that there are none");
    }

    #[test]
    fn the_frame_lies_around_the_window() {
        let win = Rect::new(100.0, 200.0, 640.0, 400.0);
        let k = 1.5;
        let mut whole = Canvas::new(900, 800);
        for part in ring(win, k) {
            assert!([part.x, part.y, part.w, part.h].iter().all(|v| v.fract() == 0.0));
            let mut c = Canvas::new(part.w as i32, part.h as i32);
            paint_ring(&mut c, part, win, k);
            for y in 0..c.h {
                for x in 0..c.w {
                    let p = c.px[(y * c.w + x) as usize];
                    let at = &mut whole.px[((y + part.y as i32) * 900 + x + part.x as i32) as usize];
                    assert!(p[3] == 0 || at[3] == 0, "two sides draw the same pixel");
                    if p[3] > 0 {
                        *at = p;
                    }
                }
            }
        }
        let see = |x: i32, y: i32| whole.px[(y * 900 + x) as usize][3];
        for (x, y) in [(420, 194), (420, 606), (94, 400), (746, 400)] {
            assert_eq!(see(x, y), 255, "at {x} {y}");
        }
        assert!(see(420, 201) == 0 && see(101, 400) == 0 && see(420, 598) == 0, "the window itself stays free");
        assert!(see(91, 191) == 0, "the corner is round");
    }

    #[test]
    fn the_strip_has_the_colours_of_the_frames() {
        // Behind the glass and through it, as RGB: scenes 115 and 119, measured where the picture is even.
        let seen = [([10, 26, 52], [52, 68, 96]), ([11, 31, 57], [54, 73, 103]), ([18, 39, 63], [54, 74, 101]), ([47, 117, 168], [64, 132, 183]), ([44, 114, 165], [64, 131, 179]), ([56, 128, 178], [74, 142, 189])];
        for ([r, g, b], through) in seen {
            let c = Mission::new(Vec::new(), (60.0, 40.0), 0.0, 40.0).sheet(&Backdrop::flat([b, g, r]), 1.0);
            let p = c.px[30 * 60 + 30];
            let got = [p[2], p[1], p[0]];
            assert!((0..3).all(|i| got[i].abs_diff(through[i]) <= 7), "{got:?} and not {through:?}");
            assert_eq!(p[3], 255);
        }
    }
}
