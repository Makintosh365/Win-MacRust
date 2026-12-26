//! The Dock: where every icon is at any moment, and how it is drawn.
//!
//! All places are worked out for a row along the lower edge, also when the Dock stands at a side (`side::Turn`). What is
//! handed out and taken in is on the display; private functions speak of the row.

use std::sync::Arc;

use super::motion::{Ramp, Spring};
use super::side::{Side, Turn};
use super::sign::Sign;
use super::stack::{Load, paint_load};
use crate::gfx::bitmap::{BODY, Bitmap};
use crate::gfx::canvas::{Canvas, Pixels, Rect, Rgba, Tail};
use crate::gfx::glass::{Backdrop, Glass, Pane, bubble, plate};
use crate::gfx::text::{Text, Weight};

/// Room between the plate and the bottom of the screen.
pub const GAP: f32 = 6.0;
/// Room around the icons on the plate.
const PAD: f32 = 5.0;
const DOT_ROOM: f32 = 3.0;
const SEPARATOR: f32 = 15.0;
/// At the side the icons stand in the middle of the plate, with this much room all around, and the line takes up this
/// part of a cell (scenes 94 and 199 to 202).
const SIDE_PAD: f32 = 6.5;
const SIDE_LINE: f32 = 0.455;
/// So much of their growth is left to them when there is no room at all.
const LEAST: f32 = 0.35;
/// Between these the size of an icon can be chosen, as on a Mac. Below the second one all else shrinks with the icons.
pub const SIZES: (f32, f32) = (16.0, 128.0);
const TINY: f32 = 30.0;
/// How quickly the enlargement follows when it is turned on or off.
const FOLLOW: f32 = 0.2;
/// The name over an icon: a bubble with a tail that points at the icon and stays this far above it.
const LABEL_H: f32 = 25.5;
const LABEL_TAIL: f32 = 6.6;
const LABEL_GAP: f32 = 8.0;
/// Half of the width of the tail where it leaves the bubble.
const LABEL_ROOT: f32 = 12.0;
/// How long the name takes to come and to go. From one icon to the next it changes at once.
const NAMED: f32 = 0.08;
const UNNAMED: f32 = 0.25;
/// How quickly the icons swell and shrink again: both ways are alike on a Mac.
const SWELL: f32 = 0.21;
/// One hop of a starting app, in seconds, and how high it goes, as a part of the icon's cell.
const HOP: f64 = 0.66;
const LEAP: f32 = 0.33;
/// How long the others take to make room for a new icon and to close the gap of an old one, and how long an icon
/// takes to become solid or to dissolve.
const ARRIVE: f32 = 0.34;
const LEAVE: f32 = 0.45;
const CLEAR: f32 = 0.45;
/// How much darker an icon is while it is pressed or its menu is open.
const PRESSED: f32 = 0.56;
/// The counter: its size and how far its middle lies inside the corner of the icon, as parts of the rounded square.
const BADGE: f32 = 0.485;
const BADGE_IN: (f32, f32) = (0.136, 0.118);
/// An icon that is dragged along the row changes places with a neighbour once its middle is this far past the middle of
/// that one, as a part of a cell, and the neighbour takes this long to get there.
const PAST: f32 = 0.27;
const YIELD: f32 = 0.25;
/// How long the row takes to close behind an icon that is dragged out of it, and to open again.
const CLOSE: f32 = 0.285;
/// How long an icon has to be outside before it says that it would be removed, how long those words take to appear, and
/// how long it all takes to fade when it is let go.
const DOUBT: f32 = 0.5;
const WARN: f32 = 0.13;
const FADE: f32 = 0.23;
/// How long an icon that is let go takes to its place next to it; from further away it takes longer.
const LAND: f32 = 0.17;
/// Something from another window means the icon under it only over the middle of its cell, this part of it; nearer to the
/// edges it wants to go in between.
const MIDDLE: f32 = 0.6;
/// What was let go in the row grows out of the middle of its place, from this part of its size and within this time.
const SEED: f32 = 0.45;
const GROW: f32 = 0.167;
/// The key of the place that is kept free for it.
const FREE: &str = "\0";
/// An app that never shows a window stops hopping after this long.
const PATIENCE: f64 = HOP * 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    App,
    /// A single minimized window. It appears once the row has made room for it.
    Miniature,
    Separator,
}

/// What may be done with an icon by dragging it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// It has its place.
    Fixed,
    /// It is kept in the Dock: it can change places with others of its kind and be thrown out.
    Kept,
    /// It is only there because the app runs: among those that are kept it becomes one of them.
    Running,
    /// A folder or a file next to the bin: it can change places with others there and be thrown out.
    Shelf,
}

impl Grip {
    /// Whether it stays in the Dock until the user takes it out.
    fn is_kept(self) -> bool {
        matches!(self, Grip::Kept | Grip::Shelf)
    }
}

/// What came of dragging an icon.
#[derive(Clone, Debug, PartialEq)]
pub enum Dropped {
    /// The icons that can be moved, in their new order.
    Moved(Vec<String>),
    Removed(String),
    Nothing,
}

/// Something that is carried over the Dock from another window. It has no icon here yet, and Windows shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guest {
    /// What stands over the place that is kept free for it: among the programs, and among the folders next to the bin.
    /// Without a name it has no place there.
    pub program: Option<String>,
    pub file: Option<String>,
    /// The icons that would take it, by their keys.
    pub takers: Vec<String>,
}

impl Guest {
    fn name(&self, part: Grip) -> Option<&String> {
        if part == Grip::Shelf { self.file.as_ref() } else { self.program.as_ref() }
    }
}

/// Where a guest would go now.
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    Nowhere,
    /// Into what this icon stands for.
    On(String),
    /// Into the row, after so many of those that are kept there: programs (`Grip::Kept`) or folders (`Grip::Shelf`).
    Among(Grip, usize),
}

/// The guest while it is over the Dock.
struct Visit {
    guest: Guest,
    spot: Spot,
    out: bool,
}

/// What the Dock is asked to show.
#[derive(Clone)]
pub struct Tile {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub icon: Option<Arc<Bitmap>>,
    pub running: bool,
    /// The number in the red circle; none at 0.
    pub count: u32,
    pub grip: Grip,
}

/// A window above the Trash and its application badge. A small neutral frame stands for
/// windows which were already minimized or whose image Windows did not make available.
pub fn miniature(window: Option<&Bitmap>, badge: Option<&Bitmap>) -> Bitmap {
    let (w, h) = window.map_or((154.0, 105.0), |b| {
        let l = b.full();
        let k = 158.0 / l.w.max(l.h).max(1) as f32;
        ((l.w as f32 * k).max(10.0), (l.h as f32 * k).max(10.0))
    });
    let r = Rect::new(92.0 - w * 0.5, 90.0 - h * 0.5, w, h);
    let radius = 10.0_f32.min(w.min(h) * 0.5);
    let mut c = Canvas::new(192, 192);
    if let Some(b) = window {
        c.image(r, b, 1.0, 0.0);
        crate::gfx::bitmap::clip(&mut c, r, radius);
    } else {
        c.gradient(r, radius, Rgba::hex(0x505664), Rgba::hex(0x262b35));
        c.stroke(Rect::new(r.x + 4.0, r.y + 20.0, w - 8.0, h - 24.0), 6.0, 1.0, Rgba::WHITE.alpha(0.19));
        for n in 0..3 {
            c.fill(Rect::new(r.x + 8.0 + 10.0 * n as f32, r.y + 7.0, 6.0, 6.0), 3.0, Rgba::WHITE.alpha(0.7));
        }
    }
    c.stroke(r, radius, 2.0, Rgba::BLACK.alpha(0.35));
    if let Some(icon) = badge {
        c.image(Rect::new(r.right() - 53.0, r.bottom() - 50.0, 74.0, 74.0), icon, 1.0, 0.0);
    }
    Bitmap::from_canvas(c)
}

struct Slot {
    tile: Tile,
    /// 0 while it is not there yet or already gone, 1 at its full size.
    presence: Ramp,
    /// 0 while nothing can be seen of it, 1 when it is solid.
    solid: Ramp,
    leaving: bool,
    /// When the hopping began, and when it is to end.
    hop: Option<(f64, f64)>,
    /// How far it still is from its place after it had to make way, at the beginning of that, and how far that has got.
    aside: f32,
    back: Ramp,
    /// 0 when it was just let go in its place, 1 at its full size there.
    grown: Ramp,
    /// What a folder looked like before something came into it: the new picture grows over that.
    was: Option<Arc<Bitmap>>,
}

impl Slot {
    fn new(tile: Tile, there: Ramp, hop: Option<(f64, f64)>) -> Slot {
        Slot { tile, presence: there, solid: there, leaving: false, hop, aside: 0.0, back: Ramp::at(1.0), grown: Ramp::at(1.0), was: None }
    }

    /// Whether it is only a place without an icon.
    fn is_free(&self) -> bool {
        self.tile.key.starts_with(FREE)
    }

    fn aside(&self) -> f32 {
        self.aside * (1.0 - self.back.value())
    }
}

/// An icon in the hand of the user, and on its way after it was let go.
struct Carried {
    key: String,
    /// Where the pointer has it, from its middle, as a part of its size.
    hold: (f32, f32),
    pointer: (f32, f32),
    /// Its size when it was taken: under the pointer icons are larger.
    grown: f32,
    out: bool,
    away: f32,
    warning: Ramp,
    /// The order to go back to.
    before: Vec<String>,
    end: Option<End>,
}

enum End {
    /// On its way to its place: from where, for how long, and how long it takes.
    Landing((f32, f32), f32, f32),
    Fading(f32),
}

/// The glass of the Dock in front of what is behind it now.
#[derive(Clone)]
pub struct Panes {
    pub plate: Arc<Pane>,
    pub label: Arc<Pane>,
}

impl Panes {
    pub fn new(behind: &Backdrop, dark: bool) -> Panes {
        Panes { plate: Arc::new(Panes::plate(behind, dark)), label: Arc::new(Panes::label(behind, dark)) }
    }

    /// The glass under the icons.
    pub fn plate(behind: &Backdrop, dark: bool) -> Pane {
        Pane::new(Glass::dock(dark), behind)
    }

    /// The glass of the names.
    pub fn label(behind: &Backdrop, dark: bool) -> Pane {
        Pane::new(Glass { shadow: 0.20, shadow_blur: 9.0, shadow_y: 3.0, ..Glass::menu(dark) }, behind)
    }
}

/// The line between the programs and the folders in the hand of the user.
struct Pull {
    /// Where it was taken, and the size of the icons then.
    from: f32,
    size: f32,
    /// The size the user wanted before, which a row that is too long does not have, and whether another one was asked for
    /// with more than a hand that is not quite still.
    wanted: f32,
    meant: bool,
}

/// The line has to be pulled this far before that means another size.
const MEANT: f32 = 2.0;

pub struct Dock {
    /// Side of an icon at rest and under the pointer, as they are now.
    pub size: f32,
    pub zoomed: f32,
    /// The same as the user wants them: a row that is too long for the display has smaller ones.
    wanted: f32,
    swollen: f32,
    /// The size under the pointer before that was changed, and how far it has got since.
    before: f32,
    follow: Ramp,
    pub dark: bool,
    slots: Vec<Slot>,
    zoom: Spring,
    label: Ramp,
    cursor: f32,
    hover: Option<usize>,
    pressed: Option<String>,
    /// The folder whose fan or grid is open: a chevron stands in its place.
    opened: Option<String>,
    /// While a menu of the Dock is open the icons stay as they are and no name is shown.
    pub held: bool,
    turn: Turn,
    time: f64,
    carried: Option<Carried>,
    visit: Option<Visit>,
    /// What is on its way into folders, by their keys.
    loads: Vec<(String, Load)>,
    pull: Option<Pull>,
}

impl Dock {
    pub fn new(size: f32, zoomed: f32, screen: (f32, f32)) -> Dock {
        Dock {
            size,
            zoomed: zoomed.max(size),
            wanted: size,
            swollen: zoomed.max(size),
            before: 0.0,
            follow: Ramp::at(1.0),
            dark: false,
            slots: Vec::new(),
            zoom: Spring::at(0.0),
            label: Ramp::at(0.0),
            cursor: 0.0,
            hover: None,
            pressed: None,
            opened: None,
            held: false,
            turn: Turn { side: Side::Bottom, screen, top: 0.0 },
            time: 0.0,
            carried: None,
            visit: None,
            loads: Vec::new(),
            pull: None,
        }
    }

    /// Shows a bar under the icon of a folder, or none any more.
    pub fn set_load(&mut self, key: &str, load: Option<Load>) {
        self.loads.retain(|l| l.0 != key);
        self.loads.extend(load.map(|l| (key.to_string(), l)));
    }

    /// Lets an icon hop once: something has arrived in its folder.
    pub fn hop_once(&mut self, key: &str) {
        let now = self.time;
        if let Some(s) = self.slots.iter_mut().find(|s| s.tile.key == key) {
            s.hop.get_or_insert((now, now + HOP));
        }
    }

    pub fn set_screen(&mut self, screen: (f32, f32)) {
        self.turn.screen = screen;
        self.fit();
    }

    /// Puts the Dock at an edge. One at the side stands below the menu bar, which ends at `top`.
    pub fn set_side(&mut self, side: Side, top: f32) {
        (self.turn.side, self.turn.top) = (side, if side.is_upright() { top } else { 0.0 });
        self.fit();
    }

    pub fn side(&self) -> Side {
        self.turn.side
    }

    /// The size of the icons as the user wants them, at rest and under the pointer. The second one follows softly.
    pub fn set_sizes(&mut self, size: f32, zoomed: f32) {
        self.wanted = size.clamp(SIZES.0, SIZES.1);
        if self.swollen != zoomed {
            (self.swollen, self.before, self.follow) = (zoomed, self.zoomed, Ramp::at(0.0));
        }
        self.fit();
    }

    /// The largest icons with which the row has room on the display.
    fn most(&self) -> f32 {
        let (mut icons, mut rest) = (0.0, 2.0 * (GAP + self.pads().0));
        for s in &self.slots {
            match s.tile.kind {
                Kind::Separator if self.turn.side.is_upright() => icons += SIDE_LINE * s.presence.value(),
                Kind::Separator => rest += SEPARATOR * s.presence.value(),
                Kind::App | Kind::Miniature => icons += s.presence.value(),
            }
        }
        (self.turn.room().0 - rest) / f32::max(icons, 1.0)
    }

    fn fit(&mut self) {
        self.size = self.wanted.min(self.most()).max(SIZES.0 * 0.5);
        self.zoomed = self.zoomed.max(self.size);
    }

    /// How large icons get under the pointer once that has settled.
    fn goal(&self) -> f32 {
        self.swollen.max(self.size)
    }

    /// The room at the ends of the row and below the icons.
    fn pads(&self) -> (f32, f32) {
        if self.turn.side.is_upright() { (SIDE_PAD, SIDE_PAD) } else { (PAD, PAD + DOT_ROOM) }
    }

    /// Where the first icon begins and on which line all of them stand.
    fn start(&self) -> (f32, f32) {
        let (r, p) = (self.base(), self.pads());
        (r.x + self.tiny(p.0), r.bottom() - self.tiny(p.1))
    }

    /// Lengths that shrink with very small icons.
    fn tiny(&self, length: f32) -> f32 {
        length * (self.size / TINY).min(1.0)
    }

    /// Whether the line between the programs and the folders is at a point. It can be pulled there, and has a menu.
    pub fn is_line(&self, at: (f32, f32)) -> bool {
        let (x, y) = self.turn.lay(at);
        self.covers_row(x, y) && self.cells().iter().zip(&self.slots).any(|(c, s)| s.tile.kind == Kind::Separator && x >= c.x && x < c.right())
    }

    /// Where that line is, as wide as its cell.
    pub fn line(&self) -> Option<Rect> {
        self.cells().into_iter().zip(&self.slots).find(|(_, s)| s.tile.kind == Kind::Separator).map(|(c, _)| self.turn.stand_rect(c))
    }

    /// The height, or at a side the column, at which the Dock begins as seen from the windows.
    pub fn brink(&self) -> f32 {
        let r = self.rest();
        match self.turn.side {
            Side::Left => r.right(),
            Side::Bottom => r.y,
            Side::Right => r.x,
        }
    }

    /// Where something goes that moves so far towards the edge of the display.
    pub fn towards_edge(&self, by: f32) -> (f32, f32) {
        match self.turn.side {
            Side::Left => (-by, 0.0),
            Side::Bottom => (0.0, by),
            Side::Right => (by, 0.0),
        }
    }

    /// Takes the line in the hand: from now on the size of the icons follows the pointer.
    pub fn take_line(&mut self, at: (f32, f32)) {
        self.pull = Some(Pull { from: self.turn.lay(at).1, size: self.size, wanted: self.wanted, meant: false });
    }

    pub fn is_pulled(&self) -> bool {
        self.pull.is_some()
    }

    /// The edge of the plate goes with the pointer, away from the edge of the display and back.
    pub fn pull_line(&mut self, at: (f32, f32)) {
        let y = self.turn.lay(at).1;
        let Some(p) = &mut self.pull else { return };
        p.meant |= (p.from - y).abs() > MEANT;
        self.wanted = (p.size + p.from - y).clamp(SIZES.0, SIZES.1).min(self.most());
        self.fit();
    }

    /// Lets go of the line. Returns the size that was chosen.
    pub fn let_line_go(&mut self) -> Option<f32> {
        let p = self.pull.take()?;
        if !p.meant {
            self.wanted = p.wanted;
            self.fit();
        }
        Some(self.wanted)
    }

    /// Takes over a new list. New icons grow in and missing ones shrink away.
    pub fn set_tiles(&mut self, tiles: Vec<Tile>) {
        let places = self.middles();
        let first = self.slots.is_empty();
        let mut old: Vec<Option<Slot>> = std::mem::take(&mut self.slots).into_iter().map(Some).collect();
        let keys: Vec<String> = old.iter().flatten().map(|s| s.tile.key.clone()).collect();
        let mut next: Vec<Slot> = Vec::new();
        for tile in tiles {
            let known = keys.iter().position(|k| *k == tile.key).and_then(|i| old[i].take());
            next.push(match known {
                Some(s) => {
                    // The first window ends the hopping, once the icon is back on the ground.
                    let hop = s.hop.map(|(from, to)| {
                        let landing = from + ((self.time - from) / HOP).ceil() * HOP;
                        (from, if tile.running && !s.tile.running { to.min(landing) } else { to })
                    });
                    let old = s.tile.icon.as_ref().filter(|o| (tile.grip == Grip::Shelf || tile.kind == Kind::Miniature) && tile.icon.as_ref().is_some_and(|n| !Arc::ptr_eq(n, o)));
                    let (was, grown) = old.map_or((s.was.clone(), s.grown), |o| (Some(o.clone()), Ramp::at(0.0)));
                    Slot { tile, leaving: false, hop, was, grown, ..s }
                }
                None => {
                    let there = Ramp::at(if first { 1.0 } else { 0.0 });
                    // An app that was started from somewhere else hops once into its new place.
                    let hop = (!first && tile.running).then_some((self.time, self.time + HOP));
                    Slot::new(tile, there, hop)
                }
            });
        }
        // Icons on their way out keep their place next to the one they followed.
        for (i, slot) in old.into_iter().enumerate() {
            if let Some(s) = slot {
                let before = keys[..i].iter().rev().find_map(|k| next.iter().position(|n| n.tile.key == *k));
                next.insert(before.map_or(0, |b| b + 1), Slot { leaving: true, hop: None, ..s });
            }
        }
        self.slots = next;
        self.fit();
        self.hover = None;
        self.make_way(&places);
        // What was thrown out but still runs goes back to the others that run.
        if let Some(c) = &mut self.carried
            && matches!(c.end, Some(End::Fading(_)))
            && self.slots.iter().any(|s| s.tile.key == c.key && !s.leaving)
        {
            c.end = None;
            self.land();
        }
    }

    /// The middle of every slot without a pointer on the Dock: where it is, and where it will be once all have made way.
    fn middles(&self) -> Vec<(String, f32, f32)> {
        let mut x = self.start().0;
        let middle = |s: &Slot| {
            let w = self.width_of(s);
            x += w;
            (s.tile.key.clone(), x - w * 0.5 + s.aside(), x - w * 0.5)
        };
        self.slots.iter().map(middle).collect()
    }

    /// Lets the icons that have another place now glide there from where they were. The others go on as before.
    fn make_way(&mut self, before: &[(String, f32, f32)]) {
        for ((key, _, goal), s) in self.middles().into_iter().zip(&mut self.slots) {
            if let Some((_, was, _)) = before.iter().find(|b| b.0 == key).filter(|b| (b.2 - goal).abs() > 0.01) {
                (s.aside, s.back) = (was - goal, Ramp::at(0.0));
            }
        }
    }

    /// The numbers of the slots among which an icon can be moved.
    fn range(&self, key: &str) -> Option<std::ops::Range<usize>> {
        let grip = self.slots.iter().find(|s| s.tile.key == key && !s.leaving)?.tile.grip;
        let fits = |g: Grip| if grip == Grip::Shelf { g == grip } else { g == Grip::Kept || g == Grip::Running && grip == Grip::Running };
        let from = self.slots.iter().position(|s| fits(s.tile.grip)).filter(|_| grip != Grip::Fixed)?;
        let to = self.slots.iter().rposition(|s| fits(s.tile.grip))?;
        Some(from..to + 1)
    }

    /// Takes an icon in the hand. `false` when it has to stay where it is.
    pub fn lift(&mut self, key: &str, pointer: (f32, f32)) -> bool {
        let pointer = self.turn.lay(pointer);
        let Some(i) = self.range(key).and_then(|r| r.into_iter().find(|&i| self.slots[i].tile.key == key)) else { return false };
        let r = self.place(&self.cells()[i], &self.slots[i]);
        let hold = ((pointer.0 - r.cx()) / r.w.max(1.0), (pointer.1 - r.cy()) / r.w.max(1.0));
        let before = self.slots.iter().filter(|s| !s.leaving).map(|s| s.tile.key.clone()).collect();
        self.carried = Some(Carried { key: key.into(), hold, pointer, grown: r.w, out: false, away: 0.0, warning: Ramp::at(0.0), before, end: None });
        self.slots[i].hop = None;
        self.pressed = None;
        true
    }

    /// Whether an icon is in the hand; one that is on its way back is not any more.
    pub fn carries(&self) -> bool {
        self.carried.as_ref().is_some_and(|c| c.end.is_none())
    }

    /// Follows the pointer with the icon: along the row the others make way for it.
    pub fn carry(&mut self, pointer: (f32, f32)) {
        let (plate, size, pointer) = (self.base(), self.size, self.turn.lay(pointer));
        let Some(c) = self.carried.as_mut().filter(|c| c.end.is_none()) else { return };
        c.pointer = pointer;
        // A little further out than in, so that nothing trembles at the edge.
        let edge = plate.y - if c.out { 2.0 } else { 10.0 };
        let was = std::mem::replace(&mut c.out, pointer.1 < edge || pointer.0 < plate.x - size || pointer.0 > plate.right() + size);
        if c.out {
            return;
        }
        let key = c.key.clone();
        let middle = self.held_at().cx();
        let Some(range) = self.range(&key) else { return };
        let Some(mut at) = self.slots.iter().position(|s| s.tile.key == key) else { return };
        let places = self.middles();
        let past = if was { 0.0 } else { PAST * size };
        loop {
            let m = self.middles();
            let next = if at > range.start && middle < m[at - 1].2 - past {
                at - 1
            } else if at + 1 < range.end && middle > m[at + 1].2 + past {
                at + 1
            } else {
                break;
            };
            self.slots.swap(at, next);
            at = next;
        }
        if places.iter().zip(&self.slots).any(|(p, s)| p.0 != s.tile.key) {
            self.make_way(&places);
        }
    }

    /// Lets go of the icon. With `cancel` everything goes back to how it was.
    pub fn drop(&mut self, cancel: bool) -> Dropped {
        let kept = |d: &Dock, key: &str| d.slots.iter().any(|s| s.tile.key == key && s.tile.grip.is_kept());
        let Some(c) = self.carried.as_ref().filter(|c| c.end.is_none()) else { return Dropped::Nothing };
        let (key, before) = (c.key.clone(), c.before.clone());
        if c.out && c.warning.even() > 0.0 && !cancel && kept(self, &key) {
            self.carried.iter_mut().for_each(|c| c.end = Some(End::Fading(0.0)));
            return Dropped::Removed(key);
        }
        if c.out || cancel {
            let places = self.middles();
            self.slots.sort_by_key(|s| before.iter().position(|b| *b == s.tile.key).unwrap_or(usize::MAX));
            self.make_way(&places);
        }
        self.land();
        let now: Vec<String> = self.slots.iter().filter(|s| !s.leaving).map(|s| s.tile.key.clone()).collect();
        if now == before { Dropped::Nothing } else { Dropped::Moved(self.slots.iter().filter(|s| !s.leaving && s.tile.grip != Grip::Fixed).map(|s| s.tile.key.clone()).collect()) }
    }

    fn land(&mut self) {
        let from = self.held_at();
        let to = self.home();
        let Some(c) = &mut self.carried else { return };
        let far = to.map_or(0.0, |t| (t.cx() - from.cx()).hypot(t.cy() - from.cy()));
        (c.out, c.end) = (false, Some(End::Landing((from.cx(), from.cy()), 0.0, LAND + (far * 0.0004).min(0.18))));
    }

    /// The place of the icon in the hand, once it is let go.
    fn home(&self) -> Option<Rect> {
        let c = self.carried.as_ref()?;
        let i = self.slots.iter().position(|s| s.tile.key == c.key && !s.leaving)?;
        let (cell, there) = (self.cells()[i], self.slots[i].presence.value());
        // The room for it may still be opening.
        let w = if there > 0.01 { cell.w / there } else { self.size };
        Some(Rect::new(cell.cx() - w * 0.5, cell.bottom() - w, w, w))
    }

    /// Where the icon in the hand is.
    fn held_at(&self) -> Rect {
        let Some(c) = &self.carried else { return Rect::new(0.0, 0.0, 0.0, 0.0) };
        let w = self.size + (c.grown - self.size).max(0.0) * self.zoom.value.clamp(0.0, 1.0);
        let mut middle = (c.pointer.0 - c.hold.0 * w, c.pointer.1 - c.hold.1 * w);
        if let (Some(End::Landing(from, t, time)), Some(home)) = (&c.end, self.home()) {
            let left = (1.0 - t / time).max(0.0).powi(2);
            middle = (home.cx() + (from.0 - home.cx()) * left, home.cy() + (from.1 - home.cy()) * left);
        }
        Rect::new(middle.0 - w * 0.5, middle.1 - w * 0.5, w, w)
    }

    /// The part of the screen for the picture of the icon in the hand.
    pub fn carried_window(&self) -> Option<Rect> {
        self.carried.as_ref()?;
        let r = self.turn.stand_rect(self.held_at());
        let (side, up) = (70.0, LABEL_GAP + LABEL_TAIL + LABEL_H + 16.0);
        let wide = side + LABEL_GAP + LABEL_TAIL + 14.0;
        let (x, y, w, h) = match self.turn.side {
            Side::Bottom => (r.x - side, r.y - up, r.w + 2.0 * side + 1.0, r.h + up + 14.0),
            // The words stand next to it, where names do.
            Side::Left => (r.x - 14.0, r.y - 14.0, r.w + wide + side, r.h + 28.0),
            Side::Right => (r.x - wide - side, r.y - 14.0, r.w + wide + side + 14.0, r.h + 28.0),
        };
        Some(Rect::new(x.floor(), y.floor(), w.ceil(), h.ceil()))
    }

    /// Draws the icon in the hand on a canvas that covers `carried_window()`; `words` is what stands over it when it
    /// would be removed.
    pub fn paint_carried(&self, c: &mut Canvas, text: &mut Text, label: &Pane, words: &str, k: f32) {
        c.clear();
        let (Some(h), Some(win)) = (&self.carried, self.carried_window()) else { return };
        let Some(s) = self.slots.iter().find(|s| s.tile.key == h.key) else { return };
        let origin = ((win.x * k).round(), (win.y * k).round());
        let solid = if let Some(End::Fading(t)) = h.end { 1.0 - (t / FADE).clamp(0.0, 1.0) } else { 1.0 };
        let r = self.turn.stand_rect(self.held_at());
        let area = r.scale(k).shift(-origin.0, -origin.1);
        if let Some(icon) = &s.tile.icon {
            c.image(area, icon, solid, 0.0);
        }
        if s.tile.count > 0 {
            paint_badge(c, text, area, s.tile.count, solid);
        }
        if h.warning.even() > 0.0 {
            self.paint_label(c, text, label, k, origin, &r, words, h.warning.value() * solid);
        }
    }

    /// Something is carried over the Dock from another window, or more is known about it now.
    pub fn welcome(&mut self, guest: Guest) {
        let (spot, out) = self.visit.take().map_or((Spot::Nowhere, true), |v| (v.spot, v.out));
        self.visit = Some(Visit { guest, spot, out });
    }

    pub fn has_guest(&self) -> bool {
        self.visit.is_some()
    }

    /// Where the guest would go if it was let go now.
    pub fn spot(&self) -> Spot {
        self.visit.as_ref().map_or(Spot::Nowhere, |v| v.spot.clone())
    }

    /// Follows the pointer with the guest: the row makes room for it.
    pub fn guide(&mut self, pointer: (f32, f32)) {
        let (plate, pointer) = (self.base(), self.turn.lay(pointer));
        let Some(mut v) = self.visit.take() else { return };
        // As with an icon in the hand nothing trembles at the edge.
        let edge = plate.y - if v.out { 2.0 } else { 10.0 };
        v.out = pointer.1 < edge || pointer.0 < plate.x || pointer.0 >= plate.right();
        v.spot = self.make_room(&v.guest, (!v.out).then_some(pointer.0));
        self.visit = Some(v);
    }

    /// The guest has gone, or an icon has taken it.
    pub fn dismiss(&mut self) {
        if let Some(v) = self.visit.take() {
            self.make_room(&v.guest, None);
        }
    }

    /// The guest stays in the place that is free for it, from now on with this key. Should there be an icon with that
    /// key already, it has moved there, and its old place closes.
    pub fn keep(&mut self, key: &str) {
        self.visit = None;
        let Some(free) = self.slots.iter().position(|s| s.tile.key == FREE && !s.leaving) else { return };
        if let Some(old) = self.slots.iter_mut().find(|s| s.tile.key == key) {
            let left = Tile { key: format!("{FREE}{key}"), name: String::new(), icon: None, running: false, count: 0, ..old.tile };
            let tile = std::mem::replace(&mut old.tile, left);
            old.leaving = true;
            self.slots[free].tile = tile;
        }
        let s = &mut self.slots[free];
        s.tile.key = key.into();
        s.grown = Ramp::at(0.0);
    }

    /// The slot at a place in the row, once all have made way, and how far into it that is, as a part of it.
    fn slot_at(&self, x: f32) -> Option<(usize, f32)> {
        let last = self.slots.len().checked_sub(1)?;
        let mut from = self.start().0;
        for (i, s) in self.slots.iter().enumerate() {
            let w = self.width_of(s);
            if x < from + w || i == last {
                return Some((i, ((x - from) / w.max(0.01)).clamp(0.0, 1.0)));
            }
            from += w;
        }
        None
    }

    /// The numbers a new slot can have in a part of the row: from before the first icon that is kept there to after the
    /// last one.
    fn room(&self, part: Grip) -> (usize, usize) {
        let line = self.slots.iter().position(|s| s.tile.kind == Kind::Separator).unwrap_or(self.slots.len());
        let from = if part == Grip::Shelf { (line + 1).min(self.slots.len()) } else { self.slots[..line].iter().position(|s| s.tile.grip != Grip::Fixed).unwrap_or(line) };
        (from, from + self.slots[from..].iter().take_while(|s| s.tile.grip == part).count())
    }

    /// Finds out what the guest is over, and keeps a place free where it would go into the row. While it is over an icon
    /// that takes it, a place that is open stays so: were it to close, that icon would slide away from under the pointer.
    fn make_room(&mut self, guest: &Guest, x: Option<f32>) -> Spot {
        let under = x.and_then(|x| self.slot_at(x));
        let places = self.middles();
        // Without the free place the others are easier to count.
        let was = self.slots.iter().position(|s| s.tile.key == FREE);
        let mut free = was.map(|g| self.slots.remove(g));
        let open = was.filter(|_| free.as_ref().is_some_and(|s| !s.leaving));
        let line = self.slots.iter().position(|s| s.tile.kind == Kind::Separator).unwrap_or(self.slots.len());
        let part_of = |place: usize| if place <= line { Grip::Kept } else { Grip::Shelf };
        // Where the free place is to be, and what that means.
        let (mut goal, mut spot) = (None, Spot::Nowhere);
        match under {
            Some((i, _)) if Some(i) == was => goal = Some((part_of(i), i)).filter(|g| guest.name(g.0).is_some()),
            Some((i, into)) => {
                let i = i - was.is_some_and(|g| g < i) as usize;
                let part = if i > line || i == line && guest.file.is_some() { Grip::Shelf } else { Grip::Kept };
                let room = guest.name(part).map(|_| self.room(part));
                let key = &self.slots[i].tile.key;
                let takes = guest.takers.contains(key) && !self.slots[i].leaving;
                // A place that is open already follows late, as neighbours do that make way for an icon in the hand.
                let middle = match open.filter(|_| !takes) {
                    Some(g) if g <= i => 0.5 + PAST,
                    Some(_) => 0.5 - PAST,
                    None => 0.5,
                };
                let next = i + (into > middle) as usize;
                if takes && ((into - 0.5).abs() < MIDDLE * 0.5 || room.is_none_or(|r| next < r.0 || next > r.1)) {
                    spot = Spot::On(key.clone());
                    // It comes along to the near side of this icon, which stands still then.
                    goal = open.map(|g| {
                        let (own, near) = (part_of(g), i + (g > i) as usize);
                        let r = self.room(own);
                        (own, near.clamp(r.0, r.1))
                    });
                } else {
                    goal = room.map(|r| (part, next.clamp(r.0, r.1)));
                }
            }
            None => {}
        }
        if let (Some((part, at)), Spot::Nowhere) = (goal, &spot) {
            let from = self.room(part).0;
            spot = Spot::Among(part, self.slots[from.min(at)..at].iter().filter(|s| !s.leaving && s.tile.grip == part).count());
        }
        if let Some((part, _)) = goal {
            let s = free.get_or_insert_with(|| {
                let tile = Tile { key: FREE.into(), name: String::new(), kind: Kind::App, icon: None, running: false, count: 0, grip: Grip::Fixed };
                Slot { solid: Ramp::at(1.0), ..Slot::new(tile, Ramp::at(0.0), None) }
            });
            s.leaving = false;
            s.tile.name = guest.name(part).cloned().unwrap_or_default();
        }
        if let Some(mut s) = free {
            s.leaving |= goal.is_none();
            let at = goal.map_or(was, |g| Some(g.1)).unwrap_or(0);
            self.slots.insert(at, s);
            if was.is_some_and(|w| w != at) {
                self.make_way(&places);
            }
        }
        spot
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn launch(&mut self, key: &str) {
        let now = self.time;
        if let Some(s) = self.slots.iter_mut().find(|s| s.tile.key == key) {
            s.hop.get_or_insert((now, now + PATIENCE));
        }
    }

    fn width_of(&self, s: &Slot) -> f32 {
        let full = match s.tile.kind {
            Kind::App | Kind::Miniature => self.size,
            Kind::Separator if self.turn.side.is_upright() => self.size * SIDE_LINE,
            Kind::Separator => self.tiny(SEPARATOR),
        };
        full * s.presence.value()
    }

    /// How far the plate reaches from its lower edge.
    fn depth(&self) -> f32 {
        self.size + self.tiny(2.0 * PAD + DOT_ROOM)
    }

    /// The plate as it is without a pointer on it.
    pub fn rest(&self) -> Rect {
        self.turn.stand_rect(self.base())
    }

    fn base(&self) -> Rect {
        let w = self.slots.iter().map(|s| self.width_of(s)).sum::<f32>() + self.tiny(2.0 * self.pads().0);
        let (room, h) = (self.turn.room(), self.depth());
        Rect::new((room.0 - w) * 0.5, room.1 - GAP - h, w, h)
    }

    /// How deep the strip is at the edge of the screen that belongs to the Dock.
    pub fn reserved(&self) -> f32 {
        self.depth() + 2.0 * GAP
    }

    /// The part of the display that the Dock leaves free, menu bar or not: left, upper, right and lower end.
    pub fn leaves(&self) -> (f32, f32, f32, f32) {
        let (r, (w, h)) = (self.rest(), self.turn.screen);
        match self.turn.side {
            Side::Bottom => (0.0, 0.0, w, r.y),
            Side::Left => (r.right(), 0.0, w, h),
            Side::Right => (0.0, 0.0, r.x, h),
        }
    }

    /// The room that the plate can take up with a pointer on it.
    pub fn reach(&self) -> Rect {
        let r = self.base();
        let side = self.spread();
        self.turn.stand_rect(Rect::new(r.x - side, r.y, r.w + 2.0 * side, r.h))
    }

    /// The part of the screen that the glass of the plate can show, with a blur of so many points, and where names
    /// appear.
    pub fn looks_at(&self, blur: f32) -> (Rect, Rect) {
        let (win, plate) = (self.zone(), self.turn.lay_rect(self.reach()));
        let top = plate.y - 2.0 * blur;
        let seen = Rect::new(plate.x - 2.0 * blur, top, plate.w + 4.0 * blur, win.bottom() - top);
        let names = Rect::new(win.x, win.y, win.w, plate.y - 24.0 - win.y);
        (self.turn.stand_rect(seen), self.turn.stand_rect(names))
    }

    /// Whether a name is on the screen.
    pub fn is_named(&self) -> bool {
        self.label.even() > 0.0
    }

    /// How far the Dock reaches from the edge of the screen right now.
    pub fn rises(&self) -> f32 {
        self.reserved() + (self.zoomed - self.size) * self.zoom.value
    }

    /// Where a point of the resting Dock is while the icons around the pointer are enlarged. The pointer's own place
    /// never moves, so the icon under it stays under it.
    fn moved(&self, x: f32) -> f32 {
        let reach = self.size * 2.9;
        let quarter = std::f32::consts::FRAC_PI_2 / reach;
        let push = self.push(self.zoomed) * self.zoom.value;
        let d = x - self.cursor;
        self.cursor + d + push * (quarter * d.clamp(-reach, reach)).sin()
    }

    /// The largest amount by which one end of the plate moves outwards.
    fn spread(&self) -> f32 {
        self.push(self.largest())
    }

    /// The same for icons that get so large. At a side the ends of the row have less room: there the icons grow less
    /// before the row runs under the menu bar.
    fn push(&self, zoomed: f32) -> f32 {
        let quarter = std::f32::consts::FRAC_PI_2 / (self.size * 2.9);
        let push = (zoomed - self.size) * 0.5 / (quarter * self.size * 0.5).sin();
        if !self.turn.side.is_upright() {
            return push;
        }
        let room = (self.turn.room().0 - self.base().w) * 0.5 - 2.0;
        push.min(room.max(push * LEAST))
    }

    fn plate(&self) -> Rect {
        let r = self.base();
        let (a, b) = (self.moved(r.x), self.moved(r.right()));
        Rect::new(a, r.y, b - a, r.h)
    }

    /// The cells of all slots, standing on a common ground line.
    fn cells(&self) -> Vec<Rect> {
        let (mut x, ground) = self.start();
        self.slots
            .iter()
            .map(|s| {
                let w = self.width_of(s);
                let (a, b) = (self.moved(x + s.aside()), self.moved(x + s.aside() + w));
                x += w;
                let h = if s.tile.kind == Kind::Separator { self.size } else { b - a };
                Rect::new(a, ground - h, b - a, h)
            })
            .collect()
    }

    /// Where the icon of a slot is drawn: a cell stands on the ground, but an icon grows out of the middle of its place
    /// and shrinks back into it, and one that starts is in the air.
    fn place(&self, cell: &Rect, s: &Slot) -> Rect {
        let there = s.presence.value();
        let whole = if there > 0.01 { cell.w / there } else { self.size };
        let hop = s.hop.map_or(0.0, |(from, _)| {
            let p = ((self.time - from) / HOP).fract() as f32;
            4.0 * p * (1.0 - p) * self.size * LEAP * there
        });
        cell.shift(0.0, (cell.h - whole) * 0.5 - hop)
    }

    /// The same for its picture, which grows after it was let go there.
    fn drawn(&self, cell: &Rect, s: &Slot) -> Rect {
        let r = self.place(cell, s);
        r.grow(r.w * (1.0 - SEED) * (s.grown.value() - 1.0) * 0.5)
    }

    /// The part of the screen the Dock's window has to cover.
    pub fn window(&self) -> Rect {
        self.turn.stand_rect(self.zone())
    }

    fn zone(&self) -> Rect {
        let (r, room) = (self.base(), self.turn.room());
        let side = self.spread() + 60.0;
        // A name stands above its icon, or next to it: then it takes as much room as it is long.
        let name = if self.turn.side.is_upright() { self.longest() } else { LABEL_H };
        let up = (self.largest() - self.size) + self.size * LEAP + LABEL_GAP + LABEL_TAIL + name + 14.0;
        let x = (r.x - side).max(0.0).floor();
        let y = (r.y - up).max(0.0).floor();
        Rect::new(x, y, ((r.right() + side).min(room.0) - x).ceil(), room.1 - y)
    }

    /// The largest an icon can be now or in a moment.
    fn largest(&self) -> f32 {
        self.zoomed.max(self.goal())
    }

    /// Room for the longest name, guessed from its number of letters: what is longer is cut. In steps, so that the window
    /// of the Dock does not change with every program.
    fn longest(&self) -> f32 {
        let all = self.slots.iter().map(|s| s.tile.name.chars().count()).max().unwrap_or(0);
        ((all as f32 * 9.0 + 30.0) / 60.0).ceil().clamp(2.0, 6.0) * 60.0
    }

    /// Whether the pointer is on the Dock, icons that stand out of the plate and the strip below it included.
    pub fn covers(&self, x: f32, y: f32) -> bool {
        let (x, y) = self.turn.lay((x, y));
        self.covers_row(x, y)
    }

    /// Whether it is over the plate and not over an icon that stands out of it.
    pub fn is_on_plate(&self, at: (f32, f32)) -> bool {
        self.turn.lay(at).1 >= self.base().y
    }

    fn covers_row(&self, x: f32, y: f32) -> bool {
        let r = self.base();
        x >= r.x && x < r.right() && y < self.turn.room().1 + 2.0 && (y >= r.y || self.zoom.value > 0.01 && self.cells().iter().any(|c| x >= c.x && x < c.right() && y >= c.y))
    }

    /// The icon at a point: its number and where it is.
    pub fn hit(&self, x: f32, y: f32) -> Option<(&Tile, Rect)> {
        let (x, y) = self.turn.lay((x, y));
        if !self.covers_row(x, y) {
            return None;
        }
        self.cells().into_iter().zip(&self.slots).find(|(c, s)| x >= c.x && x < c.right() && s.tile.kind != Kind::Separator && !s.leaving).map(|(c, s)| (&s.tile, self.turn.stand_rect(c)))
    }

    /// Where an icon is when no pointer is on the Dock.
    pub fn icon_at_rest(&self, key: &str) -> Option<Rect> {
        let (_, _, x) = self.middles().into_iter().zip(&self.slots).find(|(m, s)| m.0 == key && !s.leaving)?.0;
        Some(self.turn.stand_rect(Rect::new(x - self.size * 0.5, self.start().1 - self.size, self.size, self.size)))
    }

    /// Compute the magnified row once for all animation targets, even on a Dock with many applications.
    pub fn icon_places(&self) -> impl Iterator<Item = (&Tile, Rect)> {
        self.cells().into_iter().zip(&self.slots).filter(|(_, s)| !s.leaving).map(|(r, s)| (&s.tile, self.turn.stand_rect(r)))
    }

    pub fn icon(&self, key: &str) -> Option<Rect> {
        self.icon_places().find(|(t, _)| t.key == key).map(|(_, r)| r)
    }

    /// Darkens an icon, or none. Returns whether that is new.
    pub fn press(&mut self, key: Option<&str>) -> bool {
        let new = self.pressed.as_deref() != key;
        self.pressed = key.map(str::to_string);
        new
    }

    /// Shows a chevron instead of this icon, or all icons again.
    pub fn set_opened(&mut self, key: Option<&str>) {
        self.opened = key.map(str::to_string);
    }

    pub fn opened(&self) -> Option<&str> {
        self.opened.as_deref()
    }

    /// Moves everything on by `dt` seconds. Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32, pointer: Option<(f32, f32)>) -> bool {
        self.time += dt as f64;
        let mut busy = false;
        if self.follow.step(true, FOLLOW, dt) || self.zoomed != self.goal() {
            self.zoomed = (self.before + (self.goal() - self.before) * self.follow.value()).max(self.size);
            busy = self.zoom.value > 0.0;
        }
        if self.pull.is_some() {
            busy |= std::mem::replace(&mut self.label, Ramp::at(0.0)).even() > 0.0 || self.hover.take().is_some();
            busy |= self.zoom.step(0.0, SWELL, dt);
        } else if self.carried.is_some() {
            // The others keep still while one is moved, and only that one is named, when it is to go.
            busy |= std::mem::replace(&mut self.label, Ramp::at(0.0)).even() > 0.0 || self.hover.take().is_some();
            busy |= self.zoom.step(0.0, SWELL, dt) | self.step_carried(dt);
        } else if let Some(v) = &self.visit {
            // As one of its own: nothing swells, and what is named is where the guest would go.
            let named = match &v.spot {
                Spot::Nowhere => None,
                Spot::On(key) => self.slots.iter().position(|s| s.tile.key == *key),
                Spot::Among(..) => self.slots.iter().position(|s| s.tile.key == FREE),
            };
            if named.is_some() {
                busy |= self.hover != named;
                self.hover = named;
            }
            busy |= self.zoom.step(0.0, SWELL, dt) | self.label.step(named.is_some(), if named.is_some() { NAMED } else { UNNAMED }, dt);
        } else if !self.held {
            let on = pointer.map(|p| self.turn.lay(p)).filter(|p| self.covers_row(p.0, p.1));
            if let Some((x, _)) = on {
                busy |= self.cursor != x;
                self.cursor = x;
                self.hover = self.cells().iter().zip(&self.slots).position(|(c, s)| x >= c.x && x < c.right() && s.tile.kind != Kind::Separator);
            }
            busy |= self.zoom.step(if on.is_some() { 1.0 } else { 0.0 }, SWELL, dt);
            // Between two groups of icons there is no name, but the next one is there at once.
            if on.is_none() || self.hover.is_some() {
                busy |= self.label.step(on.is_some(), if on.is_some() { NAMED } else { UNNAMED }, dt);
            }
        } else {
            busy |= self.label.step(false, 0.001, dt);
        }
        let now = self.time;
        for s in &mut self.slots {
            match self.carried.as_ref().filter(|c| c.key == s.tile.key) {
                Some(c) => {
                    let there = !c.out && !matches!(c.end, Some(End::Fading(_)));
                    busy |= s.presence.step(there, CLOSE, dt);
                    s.solid = Ramp::at(1.0);
                }
                None if s.is_free() => busy |= s.presence.step(!s.leaving, CLOSE, dt),
                None if s.tile.kind == Kind::Miniature => {
                    // Scene 199: the gap opens first, then the dark rectangle becomes visible.
                    busy |= s.presence.step(!s.leaving, 0.17, dt);
                    busy |= s.solid.step(!s.leaving && s.presence.even() >= 0.95, 0.12, dt);
                }
                None => busy |= s.presence.step(!s.leaving, if s.leaving { LEAVE } else { ARRIVE }, dt) | s.solid.step(!s.leaving, CLEAR, dt),
            }
            busy |= s.back.step(true, YIELD, dt);
            // Its picture may still be on the way.
            busy |= s.tile.icon.is_some() && s.grown.step(true, GROW, dt);
            s.was = s.was.take().filter(|_| s.grown.even() < 1.0);
            if s.hop.is_some_and(|h| now >= h.1) {
                s.hop = None;
            }
            busy |= s.hop.is_some();
        }
        self.slots.retain(|s| !s.leaving || s.presence.even() > 0.0);
        self.fit();
        self.hover = self.hover.filter(|&h| h < self.slots.len());
        busy
    }

    /// Moves the icon in the hand on. Returns whether it is back in the row or gone.
    fn step_carried(&mut self, dt: f32) -> bool {
        let Some(c) = &mut self.carried else { return false };
        let gone = match &mut c.end {
            None => {
                c.away = if c.out { c.away + dt } else { 0.0 };
                let kept = self.slots.iter().any(|s| s.tile.key == c.key && s.tile.grip.is_kept());
                if c.out {
                    c.warning.step(kept && c.away > DOUBT, WARN, dt);
                } else {
                    c.warning.step(false, WARN, dt);
                }
                false
            }
            Some(End::Landing(_, t, time)) => {
                *t += dt;
                c.warning.step(false, WARN, dt);
                *t >= *time
            }
            Some(End::Fading(t)) => {
                *t += dt;
                *t >= FADE
            }
        };
        if gone {
            self.carried = None;
        }
        gone
    }

    /// Whether a slot is empty because its icon is in the hand.
    fn is_empty_place(&self, s: &Slot) -> bool {
        self.carried.as_ref().is_some_and(|c| c.key == s.tile.key)
    }

    /// Draws the Dock on a canvas that covers `window()` at `k` pixels per point.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, panes: &Panes, k: f32) {
        let win = self.window();
        let origin = ((win.x * k).round(), (win.y * k).round());
        let cells = self.cells();
        // A display with 144 frames a second leaves 7 ms for each: too little for one thread on a slower computer. The
        // plate is most of the work, so its rows are shared out; the first part has the tops of the icons too.
        // One at the side is as high as the display, and gets one thread more.
        let (w, h) = (c.w, c.h);
        let side = self.turn.side.is_upright();
        let top = ((self.plate().y * k - origin.1) as i32).clamp(0, h);
        let cut = |i: i32| {
            if side {
                h * i / 5
            } else {
                // Leave less glass to the first worker, which also paints the tops of the icons.
                top + ((h - top) as f32 * (i as f32 - 0.4) / 3.6).round() as i32
            }
        };
        let parts = if w * h < 64_000 { 1 } else if side { 5 } else { 4 };
        crate::gfx::canvas::draw_rows(&mut c.px, w, parts, cut, |band, y| {
            band.clear();
            self.paint_band(band, &cells, panes, k, (origin.0, origin.1 + y as f32));
        });
        for (cell, s) in cells.iter().zip(&self.slots).filter(|(_, s)| s.tile.count > 0 && !self.is_empty_place(s)) {
            paint_badge(c, text, self.turn.stand_rect(self.place(cell, s)).scale(k).shift(-origin.0, -origin.1), s.tile.count, s.solid.even());
        }
        if let Some(h) = self.hover.filter(|_| self.label.even() > 0.0) {
            let (cell, s) = (&cells[h], &self.slots[h]);
            // Over a place that is only opening the name is as high as it will be over the icon.
            let r = if s.is_free() { Rect::new(cell.x, cell.bottom() - self.size, cell.w, self.size) } else { self.place(cell, s) };
            self.paint_label(c, text, &panes.label, k, origin, &self.turn.stand_rect(r), &s.tile.name, self.label.value());
        }
    }

    /// Draws all but the name on some rows of the Dock; `origin` is the corner of the canvas on the screen.
    fn paint_band(&self, c: &mut Canvas<impl Pixels>, cells: &[Rect], panes: &Panes, k: f32, origin: (f32, f32)) {
        let px = |r: Rect| self.turn.stand_rect(r).scale(k).shift(-origin.0, -origin.1);
        let whole = self.plate();
        plate(c, px(whole), whole.h * 0.31 * k, &panes.plate, origin, k);
        let ink = if self.dark { Rgba::WHITE } else { Rgba::BLACK };
        for (cell, s) in cells.iter().zip(&self.slots).filter(|(_, s)| !self.is_empty_place(s)) {
            let there = s.solid.even();
            if s.tile.kind == Kind::Separator {
                let line = (1.0 * k).round().max(1.0);
                let end = self.tiny(11.0);
                let r = px(Rect::new(cell.cx(), whole.y + end, 0.0, whole.h - 2.0 * end));
                let r = if self.turn.side.is_upright() { Rect::new(r.x, r.y.round() - line * 0.5, r.w, line) } else { Rect::new(r.x.round() - line * 0.5, r.y, line, r.h) };
                c.fill(r, 0.0, ink.alpha(0.20 * there));
                continue;
            }
            if self.opened.as_deref() == Some(&s.tile.key) {
                let r = self.place(cell, s);
                let area = px(r.grow(-r.w * 0.03));
                c.fill(area, area.w * 0.26, Rgba::WHITE.alpha(0.26 * there));
                let sign = match self.turn.side {
                    Side::Left => Sign::Back,
                    Side::Bottom => Sign::Down,
                    Side::Right => Sign::Forward,
                };
                let large = if self.turn.side.is_upright() { 38.0 } else { 26.0 };
                sign.draw(c, area.cx(), area.cy(), k * r.w / large, ink.alpha(0.80 * there));
            } else if let Some(icon) = &s.tile.icon {
                let takes = matches!(&self.visit, Some(Visit { spot: Spot::On(key), .. }) if *key == s.tile.key);
                let shade = if takes || self.pressed.as_deref() == Some(&s.tile.key) { PRESSED } else { 0.0 };
                // The old one only goes once the new one hides it, or the glass would shine through both.
                let new = s.was.as_ref().map_or(1.0, |was| {
                    let v = 2.0 * s.grown.value();
                    c.image(px(self.place(cell, s)), was, there * (2.0 - v).min(1.0), shade);
                    v.min(1.0)
                });
                c.image(px(self.drawn(cell, s)), icon, there * new, shade);
            }
            if let Some((_, load)) = self.loads.iter().find(|l| l.0 == s.tile.key) {
                paint_load(c, px(*cell), *load, k);
            }
            // The dot is there before a new icon is, and gone before an old one starts to go.
            if s.tile.running && !s.leaving {
                let d = self.tiny(4.0);
                let dot = Rect::new(cell.cx() - d * 0.5, whole.bottom() - d - self.tiny(2.6), d, d);
                c.fill(px(dot), d * 0.5 * k, ink.alpha(if self.dark { 0.88 } else { 0.72 }));
            }
        }
        // The pointer may rest on the strip under the plate too: the bottom of the screen is easy to hit.
        c.catch_clicks(px(Rect::new(whole.x, whole.y, whole.w, whole.h + GAP + 2.0)));
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_label(&self, c: &mut Canvas, text: &mut Text, pane: &Pane, k: f32, origin: (f32, f32), icon: &Rect, name: &str, solid: f32) {
        let upright = self.turn.side.is_upright();
        let most = if upright { self.longest() - 26.0 } else { 320.0 };
        let line = text.line_within(name, 13.6 * k, Weight::Regular, most * k);
        // Never so short that the tail would begin in the round ends.
        let w = (line.width / k + 26.0).max(2.0 * LABEL_ROOT + LABEL_H + 1.0);
        let across = self.turn.screen.0;
        // An icon in the hand can be on another display.
        let here = (0.0..across).contains(&icon.cx());
        let far = LABEL_GAP + LABEL_TAIL;
        let r = match self.turn.side {
            Side::Bottom => {
                let x = if here { (icon.cx() - w * 0.5).clamp(6.0, (across - w - 6.0).max(6.0)) } else { icon.cx() - w * 0.5 };
                Rect::new(x, icon.y - far - LABEL_H, w, LABEL_H)
            }
            Side::Left => Rect::new(icon.right() + far, icon.cy() - LABEL_H * 0.5, w, LABEL_H),
            Side::Right => Rect::new(icon.x - far - w, icon.cy() - LABEL_H * 0.5, w, LABEL_H),
        };
        let end = LABEL_H * 0.5 + LABEL_ROOT;
        // Next to a Dock at the side names do not point at anything.
        let tail = (!upright).then(|| Tail { x: icon.cx().clamp(r.x + end, r.right() - end), half: LABEL_ROOT, depth: LABEL_TAIL });
        let area = r.scale(k).shift(-origin.0, -origin.1);
        // Drawn on its own and then faded in as one piece.
        let room = 24.0 * k;
        let part = area.grow(room);
        let (px, py) = (part.x.floor(), part.y.floor());
        let mut layer = Canvas::new(part.w.ceil() as i32 + 2, part.h.ceil() as i32 + 2);
        let local = area.shift(-px, -py);
        let tail = tail.map(|t| t.scale(k).shift(-origin.0 - px));
        bubble(&mut layer, local, LABEL_H * 0.5 * k, tail, pane, (origin.0 + px, origin.1 + py), k);
        let ink = if self.dark { Rgba::WHITE.alpha(0.95) } else { Rgba::BLACK.alpha(0.86) };
        text.draw_centered(&mut layer, &line, local.cx() - line.width * 0.5, local.cy(), ink);
        layer.fade(solid);
        for y in 0..layer.h {
            let ty = y + py as i32;
            if ty < 0 || ty >= c.h {
                continue;
            }
            let (from, width) = (&layer.px[(y * layer.w) as usize..((y + 1) * layer.w) as usize], c.w);
            let row = c.row(ty);
            for (x, s) in from.iter().enumerate() {
                let tx = x as i32 + px as i32;
                if s[3] > 0 && tx >= 0 && tx < width {
                    crate::gfx::canvas::over(&mut row[tx as usize], s[0] as f32, s[1] as f32, s[2] as f32, s[3] as f32);
                }
            }
        }
    }
}

/// Draws the counter of an app over the upper right corner of its icon, which is given in pixels of the canvas. It grows
/// with the icon.
fn paint_badge(c: &mut Canvas, text: &mut Text, icon: Rect, count: u32, solid: f32) {
    let body = icon.grow(icon.w * (BODY - 1.0) * 0.5);
    let d = body.w * BADGE;
    // Text of any size in between would fill the store of letters while the icons swell.
    let size = (d * 0.49 * 4.0).round() * 0.25;
    if size < 4.0 {
        return;
    }
    let line = text.line(&count.to_string(), size, Weight::Medium);
    let w = d.max(line.width + d * 0.36);
    let mid = (body.right() - body.w * BADGE_IN.0, body.y + body.w * (BADGE_IN.1 - 0.009));
    c.fill(Rect::new(mid.0 - w * 0.5, mid.1 - d * 0.5, w, d), d * 0.5, Rgba::hex(0xf43930).alpha(solid));
    text.draw_centered(c, &line, mid.0 - line.width * 0.5, mid.1, Rgba::WHITE.alpha(solid));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(key: &str) -> Tile {
        Tile { key: key.into(), name: key.into(), kind: if key == "|" { Kind::Separator } else { Kind::App }, icon: None, running: false, count: 0, grip: Grip::Fixed }
    }

    fn dock(keys: &str) -> Dock {
        let mut d = Dock::new(56.0, 104.0, (1440.0, 900.0));
        d.set_tiles(keys.split(' ').map(tile).collect());
        d
    }

    #[test]
    fn what_comes_into_a_folder_grows_over_what_was_there() {
        // As an icon that is put into the row: from less than half of its size within 167 ms ("Вставка").
        let picture = |v: u8| Some(Arc::new(Bitmap::new(8, 8, vec![[v, v, v, 255]; 64])));
        let of = |v: u8| vec![tile("a"), Tile { icon: picture(v), grip: Grip::Shelf, ..tile("f") }];
        let mut d = Dock::new(56.0, 104.0, (1440.0, 900.0));
        d.set_tiles(of(10));
        assert!(d.slots[1].was.is_none(), "nothing grows when the Dock appears");
        settle(&mut d, None);
        let same = d.slots.iter().map(|s| s.tile.clone()).collect();
        d.set_tiles(same);
        assert!(d.slots[1].was.is_none() && d.slots[1].grown.even() == 1.0, "nor without anything new");
        d.set_tiles(of(200));
        let (cell, slot) = (d.cells()[1], &d.slots[1]);
        assert!((d.drawn(&cell, slot).w / cell.w - SEED).abs() < 0.01 && slot.was.is_some());
        assert!(d.step(0.1, None) && !{ d.step(0.1, None); d.step(0.001, None) });
        assert!(d.slots[1].was.is_none());
        // One hop, and it is on the ground again.
        d.hop_once("f");
        let highest = (0..60).map(|_| { d.step(0.01, None); d.place(&d.cells()[1], &d.slots[1]).y }).fold(f32::MAX, f32::min);
        assert!(d.cells()[1].y - highest > 15.0);
        settle(&mut d, None);
        assert!(d.slots[1].hop.is_none());
    }

    fn settle(d: &mut Dock, p: Option<(f32, f32)>) {
        (0..200).for_each(|_| {
            d.step(1.0 / 60.0, p);
        });
    }

    #[test]
    fn the_icon_under_the_pointer_gets_the_full_size_and_stays_under_it() {
        let mut d = dock("a b c d e f g | t");
        let c = d.cells()[3];
        settle(&mut d, Some((c.cx(), c.cy())));
        let big = d.cells()[3];
        assert!((big.w - 104.0).abs() < 0.1, "{}", big.w);
        assert!((big.cx() - c.cx()).abs() < 0.1);
        assert_eq!(d.hit(c.cx(), c.cy()).unwrap().0.key, "d");
        // away from the pointer the icons keep their size
        assert!((d.cells()[0].w - 56.0).abs() < 3.0, "{}", d.cells()[0].w);
    }

    #[test]
    fn icons_touch_and_never_swap_places() {
        let mut d = dock("a b c d e f g h i j | t");
        for x in (300..1140).step_by(7) {
            settle(&mut d, Some((x as f32, 880.0)));
            let cells = d.cells();
            for w in cells.windows(2) {
                assert!((w[0].right() - w[1].x).abs() < 0.01 && w[1].w > 0.0);
            }
        }
    }

    #[test]
    fn the_window_is_large_enough_for_everything() {
        let mut d = dock("a b c d e f g h i j k l | t");
        let (win, r) = (d.window(), d.rest());
        for x in [r.x + 1.0, r.cx(), r.right() - 1.0] {
            settle(&mut d, Some((x, r.cy())));
            let p = d.plate();
            assert!(p.x > win.x + 20.0 && p.right() < win.right() - 20.0);
            assert!(d.cells().iter().all(|c| c.y - d.size * LEAP - LABEL_GAP - LABEL_TAIL - LABEL_H > win.y + 10.0));
        }
        assert_eq!(d.window(), win, "it does not change while the pointer moves");
    }

    #[test]
    fn it_calms_down_when_the_pointer_leaves() {
        let mut d = dock("a b c");
        settle(&mut d, Some((720.0, 870.0)));
        settle(&mut d, None);
        assert!(!d.step(1.0 / 60.0, None));
        assert_eq!(d.plate(), d.rest());
    }

    #[test]
    fn the_parts_drawn_side_by_side_fit_together() {
        let mut d = dock("a b c d | t");
        let icon = Arc::new(Bitmap::new(64, 64, (0..64 * 64).map(|i| [(i % 251) as u8, 90, 160, 255]).collect()));
        d.slots.iter_mut().for_each(|s| s.tile.icon = Some(icon.clone()));
        settle(&mut d, Some((700.0, 870.0)));
        let behind = Backdrop::new(144, 90, &(0..144 * 90).map(|i| [(i % 200) as u8, (i / 90) as u8, 120, 255]).collect::<Vec<_>>(), 3.0).enlarged(15.0);
        let (panes, k) = (Panes::new(&behind, false), 1.5);
        let win = d.window();
        let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        // Anything left over from the last picture has to go.
        c.px.fill([9; 4]);
        d.hover = None;
        d.paint(&mut c, &mut Text::new(), &panes, k);
        let mut whole = Canvas::new(c.w, c.h);
        d.paint_band(&mut whole, &d.cells(), &panes, k, ((win.x * k).round(), (win.y * k).round()));
        let off = c.px.iter().zip(&whole.px).map(|(a, b)| (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap()).max().unwrap();
        assert!(off <= 1, "{off}");
        assert!(whole.px.iter().any(|p| p[3] == 255));
    }

    fn at_side(side: Side, keys: &str) -> Dock {
        let mut d = dock(keys);
        d.set_side(side, 28.0);
        d
    }

    #[test]
    fn at_the_side_it_stands_as_on_a_mac() {
        // Scene 94, where a cell is 132 pixels and two of them are a point: the plate from the edge of the display, the
        // rounded square of an icon in it, the dot, and the line between two icons that are 192 pixels apart.
        let unit = 56.0 / 132.0;
        let d = at_side(Side::Left, "a b c d | t");
        let (r, a) = (d.rest(), d.icon_at_rest("a").unwrap());
        assert!((r.w - 163.0 * unit).abs() < 0.5, "{r:?}");
        let body = a.grow(a.w * (BODY - 1.0) * 0.5);
        assert!((body.x - r.x - (r.right() - body.right())).abs() < 0.01 && (a.y - r.y - 16.0 * unit).abs() < 0.5, "{body:?} in {r:?}");
        let (last, bin) = (d.icon_at_rest("d").unwrap(), d.icon_at_rest("t").unwrap());
        assert!((bin.cy() - last.cy() - 192.0 * unit).abs() < 0.5 && (d.line().unwrap().cy() - last.cy() - 96.0 * unit).abs() < 0.5);
        // In the middle of what the menu bar leaves, and the same at the other edge.
        assert!((r.cy() - (28.0 + 900.0) * 0.5).abs() < 0.01 && r.x == GAP);
        let right = at_side(Side::Right, "a b c d | t").rest();
        assert_eq!((right.right(), right.y, right.h), (1440.0 - GAP, r.y, r.h));
        assert_eq!((d.leaves(), at_side(Side::Right, "a").leaves().2), ((r.right(), 0.0, 1440.0, 900.0), right.x));
    }

    #[test]
    fn a_hidden_one_comes_out_of_the_side_as_on_a_mac() {
        // The chapter "Левый Dock": how much of a green icon is seen, whose far side comes to rest at 94 pixels, in frames
        // of a sixtieth from the first one with a trace of the Dock.
        let seen = [(1, 11.0), (2, 18.0), (3, 33.0), (4, 48.0), (5, 61.0), (6, 73.0), (7, 79.0), (8, 87.0), (9, 92.0), (10, 94.0)];
        let d = at_side(Side::Left, "phone");
        // The green of it ends a little before its cell does.
        let far = d.icon("phone").map(|c| c.right() - c.w * (1.0 - BODY) * 0.5).unwrap();
        let mut drawer = crate::ui::motion::Drawer::new(0.16, 0.185);
        drawer.step(true, 1.0);
        drawer.step(false, 0.6 / 60.0);
        for (frame, green) in seen {
            drawer.step(false, 1.0 / 60.0);
            let is = 94.0 * (far - drawer.offset() * d.rises()) / far;
            assert!((is - green).abs() < 7.0, "frame {frame}: {is} and not {green}");
        }
    }

    #[test]
    fn at_the_side_everything_works_as_below() {
        for side in [Side::Left, Side::Right] {
            let mut d = at_side(side, "a b c d e f g | t");
            let at = d.icon_at_rest("d").unwrap();
            assert_eq!(d.hit(at.cx(), at.cy()).unwrap().0.key, "d");
            settle(&mut d, Some((at.cx(), at.cy())));
            let big = d.icon("d").unwrap();
            assert!((big.h - 104.0).abs() < 0.1 && (big.cy() - at.cy()).abs() < 0.1, "{big:?}");
            // It grows away from the edge, and the strip at the edge itself belongs to it too.
            let (edge, inner) = if side == Side::Left { (0.0, big.right() - 3.0) } else { (1439.5, big.x + 3.0) };
            assert!(d.covers(edge, at.cy()) && d.covers(inner, at.cy()) && d.hit(inner, at.cy()).is_some());
            assert!(!d.is_on_plate((inner, at.cy())) && !d.covers(720.0, at.cy()));
            let (win, plate) = (d.window(), d.turn.stand_rect(d.plate()));
            assert!(win.y >= 28.0 && win.bottom() <= 900.0 && plate.y > win.y && plate.bottom() < win.bottom(), "{plate:?} in {win:?}");
            // Hopping and making way: away from the edge, and along it.
            settle(&mut d, None);
            d.launch("a");
            run(&mut d, HOP as f32 * 0.5, None);
            let (up, rest) = (d.turn.stand_rect(d.place(&d.cells()[0], &d.slots[0])), d.icon_at_rest("a").unwrap());
            assert!((up.cx() - rest.cx()).abs() > 15.0 && (up.cx() < rest.cx()) == (side == Side::Right) && (up.cy() - rest.cy()).abs() < 0.1);
            // An icon is carried down the row and out of it.
            d.slots.iter_mut().filter(|s| s.tile.kind == Kind::App).for_each(|s| s.tile.grip = Grip::Kept);
            let from = (at.cx(), at.cy());
            assert!(d.lift("d", from));
            d.carry((from.0, from.1 + 75.0));
            assert_eq!(order(&d), "a b c e d f g | t");
            let away = if side == Side::Left { 200.0 } else { -200.0 };
            d.carry((from.0 + away, from.1));
            run(&mut d, 0.8, None);
            let (held, win) = (d.turn.stand_rect(d.held_at()), d.carried_window().unwrap());
            assert!((held.cx() - from.0 - away).abs() < 0.1 && win.contains(held.x, held.y) && win.contains(held.right(), held.bottom()));
            assert_eq!(d.drop(false), Dropped::Removed("d".into()));
        }
    }

    #[test]
    fn guests_find_their_place_at_the_side() {
        let mut d = with_folders("Finder Apps mail", "docs pics");
        d.set_side(Side::Left, 28.0);
        d.welcome(file());
        let r = d.icon_at_rest("docs").unwrap();
        let low = (r.cx(), r.y + r.h * 0.95);
        assert_eq!(guide(&mut d, low, 0.4), Spot::Among(Grip::Shelf, 1));
        let r = d.icon_at_rest("docs").unwrap();
        assert_eq!(guide(&mut d, (r.cx(), r.cy()), 0.4), Spot::On("docs".into()));
        d.guide((r.cx() + 300.0, r.cy()));
        assert_eq!(d.spot(), Spot::Nowhere);
    }

    #[test]
    fn a_row_that_is_too_long_gets_smaller_icons() {
        let keys = |n: usize| (0..n).map(|i| format!("p{i}")).chain(["|".into(), "t".into()]).collect::<Vec<_>>().join(" ");
        let few = at_side(Side::Left, &keys(8));
        assert_eq!(few.size, 56.0);
        for (side, n) in [(Side::Left, 24), (Side::Bottom, 40)] {
            let mut d = at_side(side, &keys(n));
            let (r, room) = (d.base(), d.turn.room().0);
            assert!(d.size < 56.0 && r.x >= GAP - 0.01 && r.right() <= room - GAP + 0.01, "{side:?}: {r:?} of {room}");
            // As soon as there is room again they grow back.
            d.set_tiles(keys(8).split(' ').map(tile).collect());
            settle(&mut d, None);
            assert_eq!(d.size, 56.0);
        }
        // At the side a pointer never drives the row out of its room, as long as there is some.
        let mut d = at_side(Side::Left, &keys(11));
        for y in (60..880).step_by(40) {
            settle(&mut d, Some((30.0, y as f32)));
            let p = d.plate();
            assert!(p.x >= 0.0 && p.right() <= 872.0, "{p:?}");
        }
    }

    #[test]
    fn the_line_pulls_the_size_as_on_a_mac() {
        let mut d = dock("a b c d e f | t");
        let line = d.line().unwrap();
        let at = (line.cx(), line.cy());
        assert!(d.is_line(at) && !d.is_line((d.icon_at_rest("a").unwrap().cx(), at.1)) && !d.is_line((at.0, 500.0)));
        d.take_line(at);
        let (before, first) = (d.rest(), d.icon_at_rest("a").unwrap());
        // The chapter "Размер панели": the first icon from 25 to 8 pixels, and its distance from the middle of the
        // display, from 410 - 79 to 410 - 302, shrinks as much.
        d.pull_line((at.0 + 40.0, at.1 + 56.0 * (1.0 - 8.0 / 25.0)));
        let (after, small) = (d.rest(), d.icon_at_rest("a").unwrap());
        assert!((d.size - 17.9).abs() < 0.1 && (after.cx() - before.cx()).abs() < 0.01, "both ends come to the middle");
        let part = (720.0 - small.cx()) / (720.0 - first.cx());
        assert!((part - 108.0 / 331.0).abs() < 0.02, "{part}");
        assert!((small.w / d.icon_at_rest("b").map(|b| b.cx() - small.cx()).unwrap() - 1.0).abs() < 0.01);
        // Back again and beyond: the upper edge goes with the pointer.
        d.pull_line((at.0, at.1 - 20.0));
        assert!((d.rest().y - (before.y - 20.0)).abs() < 0.01 && d.size == 76.0);
        d.pull_line((at.0, at.1 - 600.0));
        let full = d.rest();
        assert!(d.size == SIZES.1 || full.x >= GAP - 0.01, "{full:?}");
        d.pull_line((at.0, 5000.0));
        assert_eq!((d.size, d.let_line_go(), d.let_line_go()), (SIZES.0, Some(SIZES.0), None));
        // A row that is too long has smaller icons than the user wants. A click on the line, with a hand that is not quite
        // still, is no other wish: with fewer icons they are large again.
        let keys = |n: usize| (0..n).map(|i| format!("p{i}")).chain(["|".into(), "t".into()]).collect::<Vec<_>>().join(" ");
        let mut d = dock(&keys(40));
        let line = d.line().unwrap();
        assert!(d.size < 40.0);
        d.take_line((line.cx(), line.cy()));
        d.pull_line((line.cx() + 9.0, line.cy() - 1.0));
        assert_eq!(d.let_line_go(), Some(56.0));
        // At a side it is pulled away from that.
        let mut d = at_side(Side::Right, "a b | t");
        d.take_line((1400.0, 500.0));
        d.pull_line((1390.0, 700.0));
        assert_eq!(d.size, 66.0);
    }

    #[test]
    fn turning_the_enlargement_off_is_no_jump() {
        let mut d = dock("a b c d");
        let p = Some((d.icon_at_rest("b").unwrap().cx(), 870.0));
        settle(&mut d, p);
        d.set_sizes(56.0, 0.0);
        let mut before = d.cells()[1].w;
        for _ in 0..144 {
            assert!(d.step(1.0 / 144.0, p) || d.cells()[1].w == 56.0);
            let now = d.cells()[1].w;
            assert!(before - now < 4.0 && now <= before, "{before} {now}");
            before = now;
        }
        assert_eq!((before, d.goal()), (56.0, 56.0));
        d.set_sizes(56.0, 104.0);
        settle(&mut d, p);
        assert!((d.cells()[1].w - 104.0).abs() < 0.1);
    }

    #[test]
    fn the_parts_fit_together_at_the_side_too() {
        for side in [Side::Left, Side::Right] {
            let mut d = at_side(side, "a b c d | t");
            let icon = Arc::new(Bitmap::new(64, 64, (0..64 * 64).map(|i| [(i % 251) as u8, 90, 160, 255]).collect()));
            d.slots.iter_mut().for_each(|s| s.tile.icon = Some(icon.clone()));
            let r = d.icon_at_rest("b").unwrap();
            settle(&mut d, Some((r.cx(), r.cy())));
            let (panes, k) = (Panes::new(&Backdrop::flat([90, 120, 200]), false), 1.5);
            let win = d.window();
            let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
            c.px.fill([9; 4]);
            d.hover = None;
            d.paint(&mut c, &mut Text::new(), &panes, k);
            let mut whole = Canvas::new(c.w, c.h);
            d.paint_band(&mut whole, &d.cells(), &panes, k, ((win.x * k).round(), (win.y * k).round()));
            let off = c.px.iter().zip(&whole.px).map(|(a, b)| (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap()).max().unwrap();
            assert!(off <= 1, "{side:?}: {off}");
            // The name lies next to the icon, inside of the window.
            d.hover = Some(1);
            let bare = c.px.clone();
            d.paint(&mut c, &mut Text::new(), &panes, k);
            let icon = d.icon("b").unwrap();
            let new: Vec<(f32, f32)> = (0..c.px.len()).filter(|i| c.px[*i] != bare[*i]).map(|i| (win.x + (i as i32 % c.w) as f32 / k, win.y + (i as i32 / c.w) as f32 / k)).collect();
            assert!(!new.is_empty() && new.iter().all(|p| (p.1 - icon.cy()).abs() < 40.0 && (p.0 > icon.cx()) == (side == Side::Left)), "{side:?}");
        }
    }

    #[test]
    fn a_resting_pointer_needs_no_new_picture() {
        let mut d = dock("a b c");
        settle(&mut d, Some((720.0, 870.0)));
        assert!(!d.step(1.0 / 60.0, Some((720.0, 870.0))));
        assert!(d.step(1.0 / 60.0, Some((721.0, 870.0))), "the icons follow it");
        assert!(d.step(1.0 / 60.0, None), "and go back when it leaves");
    }

    #[test]
    fn a_minimized_window_appears_after_the_gap_and_cannot_be_dragged_among_the_pins() {
        for side in Side::ALL {
            let mut d = dock("a b | t");
            d.set_side(side, 32.0);
            let mut tiles = "a b | mini t".split(' ').map(tile).collect::<Vec<_>>();
            let badge = Bitmap::new(8, 8, vec![[20, 200, 30, 255]; 64]);
            let window = Bitmap::new(160, 90, vec![[100, 50, 20, 255]; 160 * 90]);
            let picture = miniature(Some(&window), Some(&badge));
            let l = picture.full();
            assert_eq!(l.px[90 * l.w + 92], [100, 50, 20, 255]);
            assert_eq!(l.px[125 * l.w + 160], [20, 200, 30, 255]);
            assert_eq!(l.px[0][3], 0);
            tiles[3].kind = Kind::Miniature;
            tiles[3].icon = Some(Arc::new(picture));
            d.set_tiles(tiles);
            for _ in 0..6 {
                assert!(d.step(0.01, None));
            }
            assert!(d.slots[3].presence.even() > 0.0 && d.slots[3].solid.even() == 0.0);
            settle(&mut d, None);
            assert_eq!(d.slots[3].solid.even(), 1.0);
            let r = d.icon("mini").unwrap();
            assert_eq!(d.hit(r.cx(), r.cy()).unwrap().0.key, "mini");
            assert!(!d.lift("mini", (r.cx(), r.cy())));
            let t = d.icon("t").unwrap();
            assert!(if side.is_upright() { r.cy() < t.cy() } else { r.cx() < t.cx() });
        }
    }

    #[test]
    fn icons_grow_in_and_shrink_away_in_their_place() {
        let mut d = dock("a b | t");
        d.set_tiles("a b new | t".split(' ').map(tile).collect());
        assert_eq!(d.cells()[2].w, 0.0);
        assert!(d.slots[2].hop.is_none(), "it was only added, not started");
        settle(&mut d, None);
        assert!((d.cells()[2].w - 56.0).abs() < 0.1);
        d.set_tiles("a b | t".split(' ').map(tile).collect());
        assert_eq!(d.slots.iter().map(|s| s.tile.key.as_str()).collect::<Vec<_>>(), ["a", "b", "new", "|", "t"]);
        settle(&mut d, None);
        assert_eq!(d.slots.len(), 4);
    }

    /// Runs a Dock for `t` seconds at 240 frames a second.
    fn run(d: &mut Dock, t: f32, p: Option<(f32, f32)>) {
        (0..(t * 240.0).round() as i32).for_each(|_| {
            d.step(1.0 / 240.0, p);
        });
    }

    #[test]
    fn a_hop_is_the_one_of_a_mac() {
        // Seconds since the start and the height as a part of the highest: scenes 167 and 168, macOS 26.1. The recording
        // skips the start itself, which is taken from where the curve has to begin.
        let seen = [(0.097, 0.50), (0.139, 0.64), (0.205, 0.86), (0.305, 1.0), (0.464, 0.79), (0.539, 0.57), (0.605, 0.36), (0.639, 0.14)];
        for (t, part) in seen {
            let mut d = dock("a b");
            d.launch("a");
            let rest = d.cells()[0].y;
            run(&mut d, t, None);
            let up = (rest - d.place(&d.cells()[0], &d.slots[0]).y) / (d.size * LEAP);
            assert!((up - part).abs() < 0.07, "at {t}: {up} and not {part}");
        }
    }

    #[test]
    fn others_make_room_as_on_a_mac() {
        // The part of the room that is there: scenes 197 (macOS 26.2) and 173 (26.4).
        let arriving = [(0.075, 0.13), (0.125, 0.31), (0.175, 0.50), (0.217, 0.69), (0.267, 0.85), (0.30, 0.97)];
        let leaving = [(0.08, 0.10), (0.13, 0.235), (0.197, 0.43), (0.23, 0.53), (0.28, 0.67), (0.33, 0.80), (0.38, 0.94)];
        let mut started = tile("new");
        started.running = true;
        for (t, part) in arriving {
            let mut d = dock("a | t");
            d.set_tiles(vec![tile("a"), started.clone(), tile("|"), tile("t")]);
            run(&mut d, t, None);
            assert!((d.cells()[1].w / d.size - part).abs() < 0.06, "at {t}: {} and not {part}", d.cells()[1].w / d.size);
        }
        for (t, part) in leaving {
            let mut d = dock("a new | t");
            d.set_tiles(vec![tile("a"), tile("|"), tile("t")]);
            run(&mut d, t, None);
            assert!((1.0 - d.cells()[1].w / d.size - part).abs() < 0.06, "at {t}: {} and not {part}", 1.0 - d.cells()[1].w / d.size);
        }
    }

    #[test]
    fn a_new_app_hops_once_out_of_the_middle_of_its_place() {
        let mut d = dock("a | t");
        let mut new = tile("new");
        new.running = true;
        d.set_tiles(vec![tile("a"), new, tile("|"), tile("t")]);
        run(&mut d, 0.1, None);
        let (small, ground) = (d.place(&d.cells()[1], &d.slots[1]), d.cells()[0].bottom());
        assert!(small.w < d.size * 0.4 && small.cy() < ground - d.size * 0.5, "{small:?}");
        assert!(d.slots[1].solid.even() < 0.3);
        run(&mut d, 0.5, None);
        assert!(d.slots[1].hop.is_some());
        run(&mut d, 0.1, None);
        assert!(d.slots[1].hop.is_none(), "once is enough");
        assert_eq!(d.place(&d.cells()[1], &d.slots[1]).bottom(), ground);
    }

    #[test]
    fn a_name_rides_with_its_icon_and_fades_as_on_a_mac() {
        let mut d = dock("a b | t");
        // Where the slots are at rest: a point of the Dock under the pointer never moves.
        let on = [0, 2].map(|i| Some((d.cells()[i].cx(), 870.0)));
        let (a, gap) = (on[0], on[1]);
        run(&mut d, 0.5, a);
        d.launch("a");
        run(&mut d, 0.3, a);
        assert!(d.label.value() == 1.0 && d.hover == Some(0), "the name stays while the icon hops");
        run(&mut d, 0.1, gap);
        assert!(d.hover.is_none(), "no name over the line");
        assert_eq!(d.label.value(), 1.0, "but the next one is there at once");
        run(&mut d, 0.1, a);
        // Scene 169: the bubble fades evenly within a quarter of a second.
        for (t, left) in [(0.067, 0.83), (0.10, 0.60), (0.15, 0.34), (0.20, 0.135)] {
            let mut d = dock("a b | t");
            run(&mut d, 0.5, a);
            run(&mut d, t, None);
            assert!((d.label.value() - left).abs() < 0.06, "at {t}: {}", d.label.value());
        }
        d.held = true;
        assert!(d.step(1.0 / 144.0, a) && d.label.value() == 0.0, "a menu takes its place at once");
    }

    #[test]
    fn a_counter_sits_on_the_corner_and_grows_with_the_icon() {
        let red = |side: f32, count: u32| {
            let mut c = Canvas::new(400, 400);
            paint_badge(&mut c, &mut Text::new(), Rect::new(100.0, 100.0, side, side), count, 1.0);
            let all: Vec<(i32, i32)> = (0..400 * 400).map(|i| (i % 400, i / 400)).filter(|&(x, y)| c.px[(y * 400 + x) as usize][3] > 128).collect();
            let span = |f: fn(&(i32, i32)) -> i32| (all.iter().map(f).min().unwrap() as f32, all.iter().map(f).max().unwrap() as f32 + 1.0);
            (span(|p| p.0), span(|p| p.1))
        };
        // Measured on scenes 189 and 193: 0.48 of the rounded square, a tenth of it over the edge.
        let (x, y) = red(200.0, 4);
        let body = Rect::new(100.0, 100.0, 200.0, 200.0).grow(-14.0);
        assert!(((x.1 - x.0) / body.w - 0.485).abs() < 0.02 && ((y.1 - y.0) / body.w - 0.485).abs() < 0.02);
        assert!(((x.1 - body.right()) / body.w - 0.105).abs() < 0.02, "{}", (x.1 - body.right()) / body.w);
        assert!(((body.y - y.0) / body.w - 0.13).abs() < 0.025, "{}", (body.y - y.0) / body.w);
        let small = red(100.0, 4).0;
        assert!(((x.1 - x.0) / (small.1 - small.0) - 2.0).abs() < 0.1);
        let long = red(200.0, 157);
        assert!(long.0.1 - long.0.0 > long.1.1 - long.1.0 + 5.0, "a long number makes it wider");
    }

    /// A Dock with two icons that have their place, four that are kept and two that only run; its cells are as wide as
    /// those in the recordings, 30 pixels.
    fn row(keys: &str) -> Dock {
        let mut d = Dock::new(30.0, 30.0, (1440.0, 900.0));
        d.set_tiles(tiles_of(keys));
        d
    }

    /// Capital letters stand for icons with a place of their own, a star for one that only runs.
    fn tiles_of(keys: &str) -> Vec<Tile> {
        let grip = |k: &str| if k.starts_with('*') { Grip::Running } else if k.starts_with(char::is_lowercase) { Grip::Kept } else { Grip::Fixed };
        keys.split(' ').map(|k| Tile { grip: grip(k), ..tile(k) }).collect()
    }

    fn middle(d: &Dock, key: &str) -> f32 {
        d.middles().into_iter().find(|m| m.0 == key).unwrap().1
    }

    fn order(d: &Dock) -> String {
        d.slots.iter().filter(|s| !s.leaving).map(|s| s.tile.key.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// Takes the icon in its middle.
    fn take(d: &mut Dock, key: &str) -> (f32, f32) {
        let at = (middle(d, key), d.rest().bottom() - PAD - DOT_ROOM - d.size * 0.5);
        assert!(d.lift(key, at));
        at
    }

    #[test]
    fn neighbours_make_way_as_on_a_mac() {
        // Scene "Calculator проходит над тремя соседями", macOS 26: milliseconds and the middles of the calculator in the
        // hand, of the calendar and of the photos.
        let seen = [
            (1559, 278, 201, 231), (1626, 268, 201, 231), (1692, 257, 201, 231), (1759, 246, 201, 231), (1826, 232, 201, 231), (1859, 226, 201, 231), (1892, 217, 201, 232), (1926, 209, 201, 236),
            (1959, 201, 201, 242), (1992, 195, 201, 247), (2026, 193, 203, 253), (2059, 192, 205, 256), (2092, 192, 210, 259), (2126, 193, 216, 261), (2159, 193, 221, 261), (2192, 193, 226, 261), (2226, 193, 229, 261), (2259, 193, 231, 261),
        ];
        let mut d = row("Finder Apps mail cal photo face calc book | T");
        let shift = middle(&d, "cal") - 201.0;
        let at = take(&mut d, "calc");
        for w in seen.windows(2) {
            let ((t0, x0, ..), (t1, x1, cal, photo)) = (w[0], w[1]);
            let n = (t1 - t0) / 4;
            for i in 1..=n {
                d.carry((x0 as f32 + (x1 - x0) as f32 * i as f32 / n as f32 + shift, at.1));
                d.step((t1 - t0) as f32 / 1000.0 / n as f32, None);
            }
            for (key, x) in [("cal", cal), ("photo", photo)] {
                let is = middle(&d, key) - shift;
                assert!((is - x as f32).abs() < 4.5, "{key} at {t1}: {is} and not {x}");
            }
        }
        assert_eq!(order(&d), "Finder Apps mail calc cal photo face book | T");
        assert_eq!(d.drop(false), Dropped::Moved("mail calc cal photo face book".split(' ').map(String::from).collect()));
        assert!(!d.carries());
        run(&mut d, 0.4, None);
        assert!(d.carried.is_none(), "it is back in the row");
    }

    #[test]
    fn the_row_closes_behind_an_icon_as_on_a_mac() {
        // Scene "Удаление из Dock": seconds since the icon has left and the distance of its neighbours in pixels.
        let seen = [(0.033, 58.0), (0.066, 55.0), (0.10, 50.0), (0.133, 45.0), (0.166, 40.0), (0.20, 35.0), (0.233, 34.0), (0.266, 31.0), (0.30, 30.0)];
        for (t, wide) in seen {
            let mut d = row("Finder Apps cal calc photo | T");
            let at = take(&mut d, "calc");
            d.carry((at.0, at.1 - 60.0));
            run(&mut d, t, None);
            let is = middle(&d, "photo") - middle(&d, "cal");
            assert!((is - wide).abs() < 3.0, "at {t}: {is} and not {wide}");
        }
    }

    #[test]
    fn an_icon_is_removed_only_after_the_warning() {
        let mut d = row("Finder Apps a b c *x | T");
        let at = take(&mut d, "b");
        d.carry((at.0, at.1 - 200.0));
        run(&mut d, 0.4, None);
        assert_eq!(d.drop(false), Dropped::Nothing, "too quick to be meant");
        run(&mut d, 0.6, None);
        assert_eq!((order(&d).as_str(), d.carried.is_none()), ("Finder Apps a b c *x | T", true));
        assert_eq!(middle(&d, "b"), at.0, "it is where it was");

        take(&mut d, "b");
        d.carry((at.0, at.1 - 200.0));
        run(&mut d, 0.8, None);
        assert_eq!(d.carried.as_ref().unwrap().warning.value(), 1.0);
        assert_eq!(d.drop(false), Dropped::Removed("b".into()));
        d.set_tiles(tiles_of("Finder Apps a c *x | T"));
        run(&mut d, 0.3, None);
        assert_eq!((order(&d).as_str(), d.slots.len(), d.carried.is_none()), ("Finder Apps a c *x | T", 7, true));
    }

    #[test]
    fn what_still_runs_goes_back_to_the_others_that_run() {
        let mut d = row("Finder Apps a b *x | T");
        let at = take(&mut d, "a");
        d.carry((at.0, at.1 - 200.0));
        run(&mut d, 0.8, None);
        assert_eq!(d.drop(false), Dropped::Removed("a".into()));
        let mut tiles = tiles_of("Finder Apps b *x a | T");
        tiles[4].grip = Grip::Running;
        d.set_tiles(tiles);
        run(&mut d, 0.05, None);
        let r = d.held_at();
        assert!(r.cy() > at.1 - 200.0 && d.carried_window().is_some(), "it flies: {r:?}");
        run(&mut d, 0.6, None);
        assert!(d.carried.is_none() && order(&d) == "Finder Apps b *x a | T");
        assert!((d.cells()[4].w - d.size).abs() < 0.1);
    }

    #[test]
    fn some_icons_cannot_be_moved_and_none_leaves_its_part() {
        let mut d = row("Finder Apps a b *x *y | T");
        for key in ["Finder", "Apps", "|", "T", "nobody"] {
            assert!(!d.lift(key, (700.0, 880.0)), "{key}");
        }
        // One that is kept stays among those, however far it is pulled.
        let at = take(&mut d, "a");
        d.carry((at.0 + 110.0, at.1));
        assert_eq!(order(&d), "Finder Apps b a *x *y | T");
        d.carry((at.0 - 60.0, at.1));
        assert_eq!(order(&d), "Finder Apps a b *x *y | T");
        assert_eq!(d.drop(false), Dropped::Nothing);
        run(&mut d, 0.5, None);
        // One that only runs can go among them, but it cannot be thrown out.
        let at = take(&mut d, "*y");
        d.carry((at.0 - 75.0, at.1));
        assert_eq!(order(&d), "Finder Apps a *y b *x | T");
        d.carry((at.0 - 75.0, at.1 - 200.0));
        run(&mut d, 1.0, None);
        assert_eq!((d.carried.as_ref().unwrap().warning.even(), d.drop(false)), (0.0, Dropped::Nothing));
        assert_eq!(order(&d), "Finder Apps a b *x *y | T");
    }

    #[test]
    fn a_drag_can_be_called_off_and_an_icon_can_come_back_elsewhere() {
        let mut d = row("Finder Apps a b c e | T");
        let at = take(&mut d, "e");
        d.carry((at.0 - 80.0, at.1));
        assert_eq!(order(&d), "Finder Apps a e b c | T");
        assert_eq!((d.drop(true), order(&d).as_str()), (Dropped::Nothing, "Finder Apps a b c e | T"));
        run(&mut d, 0.5, None);
        // Out over the top and in again further left.
        take(&mut d, "e");
        d.carry((at.0, at.1 - 90.0));
        run(&mut d, 0.5, None);
        let a = middle(&d, "a");
        d.carry((a - 12.0, at.1));
        run(&mut d, 0.4, None);
        assert_eq!(order(&d), "Finder Apps e a b c | T");
        assert!((middle(&d, "b") - middle(&d, "a") - 30.0).abs() < 0.1 && (middle(&d, "a") - middle(&d, "Apps") - 60.0).abs() < 0.1, "there is room for it");
        assert_eq!(d.drop(false), Dropped::Moved("e a b c".split(' ').map(String::from).collect()));
    }

    #[test]
    fn an_icon_that_is_let_go_glides_into_its_place() {
        // The same recording: seconds since the button was let go and what is left of the way of nine pixels.
        let seen = [(0.027, 0.78), (0.060, 0.45), (0.094, 0.22), (0.127, 0.11), (0.17, 0.0)];
        for (t, left) in seen {
            let mut d = row("Finder Apps a b c | T");
            let at = take(&mut d, "b");
            d.carry((at.0 + 7.0, at.1));
            d.drop(false);
            run(&mut d, t, None);
            let is = if d.carried.is_some() { (d.held_at().cx() - at.0) / 7.0 } else { 0.0 };
            assert!((is - left).abs() < 0.10, "at {t}: {is} and not {left}");
        }
    }

    #[test]
    fn a_large_icon_stays_under_the_pointer_when_it_is_taken() {
        let mut d = dock("a b c d");
        d.slots.iter_mut().for_each(|s| s.tile.grip = Grip::Kept);
        let c = d.cells()[1];
        let p = (c.cx() + 8.0, 850.0);
        settle(&mut d, Some(p));
        let before = d.place(&d.cells()[1], &d.slots[1]);
        assert!(d.lift("b", p));
        let taken = d.held_at();
        assert!((taken.x - before.x).abs() < 0.5 && (taken.y - before.y).abs() < 0.5 && (taken.w - before.w).abs() < 0.5, "{taken:?} {before:?}");
        run(&mut d, 0.5, None);
        let r = d.held_at();
        assert!((r.w - d.size).abs() < 0.5 && r.contains(p.0, p.1), "it shrinks around the pointer: {r:?}");
    }

    #[test]
    fn a_starting_app_hops_until_its_window_shows() {
        let mut d = dock("a b");
        d.launch("a");
        assert!(d.step(0.1, None) && d.step(3.0, None));
        let mut running = tile("a");
        running.running = true;
        d.set_tiles(vec![running, tile("b")]);
        (0..60).for_each(|_| {
            d.step(1.0 / 60.0, None);
        });
        assert!(d.slots[0].hop.is_none(), "it lands within one hop");
        d.launch("b");
        d.step(14.0, None);
        assert!(d.slots[1].hop.is_none(), "nothing hops for ever");
    }

    /// The row of `row`, with folders between the line and the bin.
    fn with_folders(programs: &str, folders: &str) -> Dock {
        let mut d = Dock::new(30.0, 60.0, (1440.0, 900.0));
        let mut all = tiles_of(programs);
        all.push(tile("|"));
        all.extend(folders.split(' ').filter(|f| !f.is_empty()).map(|f| Tile { grip: Grip::Shelf, ..tile(f) }));
        all.push(tile("T"));
        d.set_tiles(all);
        d
    }

    /// A file that programs open, that goes into the folder `docs` and into the bin.
    fn file() -> Guest {
        Guest { file: Some("Файл".into()), program: None, takers: ["mail", "cal", "*x", "docs", "T"].map(String::from).into() }
    }

    fn program() -> Guest {
        Guest { file: None, program: Some("Программа".into()), takers: ["docs", "T"].map(String::from).into() }
    }

    const Y: f32 = 875.0;

    /// The place `part` of the way into the cell of an icon as it is at rest.
    fn into(d: &Dock, key: &str, part: f32) -> (f32, f32) {
        let m = d.middles().into_iter().find(|m| m.0 == key).unwrap().2;
        (m + (part - 0.5) * d.size, Y)
    }

    fn guide(d: &mut Dock, p: (f32, f32), t: f32) -> Spot {
        for _ in 0..(t * 240.0).round() as i32 {
            d.guide(p);
            d.step(1.0 / 240.0, Some(p));
        }
        d.spot()
    }

    fn cells_of(d: &Dock) -> String {
        d.slots.iter().filter(|s| !s.leaving).map(|s| if s.is_free() { "_" } else { &s.tile.key }).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_row_opens_by_a_cell_for_something_from_a_window() {
        let mut d = with_folders("Finder Apps mail", "docs pics");
        d.welcome(file());
        let p = into(&d, "docs", 0.95);
        let (a, b) = (middle(&d, "docs"), middle(&d, "pics"));
        assert_eq!(guide(&mut d, p, 0.05), Spot::Among(Grip::Shelf, 1));
        let half = middle(&d, "pics") - middle(&d, "docs");
        assert!(half > 30.0 && half < 40.0, "it takes its time: {half}");
        guide(&mut d, p, CLOSE);
        assert_eq!(cells_of(&d), "Finder Apps mail | docs _ pics T");
        // Measured: from 30 to 60 pixels, to the left and to the right alike.
        assert!((middle(&d, "docs") - (a - 15.0)).abs() < 0.1 && (middle(&d, "pics") - (b + 15.0)).abs() < 0.1);
        assert!(d.zoom.value == 0.0 && d.slots[d.hover.unwrap()].tile.name == "Файл" && d.label.value() == 1.0, "nothing swells, and its name is over the place");
        // It leaves over the top.
        d.guide((p.0, 700.0));
        assert_eq!(d.spot(), Spot::Nowhere);
        run(&mut d, CLOSE + 0.01, None);
        assert_eq!((d.slots.len(), middle(&d, "docs")), (7, a));
    }

    #[test]
    fn the_free_place_goes_with_the_pointer() {
        let mut d = with_folders("Finder Apps mail", "a b c e");
        d.welcome(file());
        let mut p = into(&d, "a", 0.3);
        assert_eq!(guide(&mut d, p, 0.4), Spot::Among(Grip::Shelf, 0));
        // The next one makes way once the pointer is well past its middle, and not before.
        p = into(&d, "a", 0.5 + PAST - 0.02);
        assert_eq!(guide(&mut d, p, 0.4), Spot::Among(Grip::Shelf, 0));
        p = into(&d, "a", 0.5 + PAST + 0.02);
        assert_eq!(guide(&mut d, p, 0.01), Spot::Among(Grip::Shelf, 1));
        let start = middle(&d, "a");
        guide(&mut d, p, YIELD);
        assert!(start - middle(&d, "a") > 28.0, "it glides");
        // Nothing goes after the bin or before the line.
        p = (d.rest().right() - 1.0, Y);
        assert_eq!(guide(&mut d, p, 0.4), Spot::On("T".into()));
        p = into(&d, "|", 0.4);
        assert_eq!(guide(&mut d, p, 0.4), Spot::Among(Grip::Shelf, 0));
        assert_eq!(cells_of(&d), "Finder Apps mail | _ a b c e T");
    }

    #[test]
    fn the_middle_of_an_icon_is_the_icon_and_its_edges_are_not() {
        let spot = |guest: Guest, key: &str, part: f32| {
            let mut d = with_folders("Finder Apps mail cal *x", "pic docs more");
            d.welcome(guest);
            let p = into(&d, key, part);
            guide(&mut d, p, 0.5)
        };
        let on = |key: &str| Spot::On(key.into());
        assert_eq!([0.1, 0.25, 0.75, 0.9].map(|part| spot(file(), "docs", part)), [Spot::Among(Grip::Shelf, 1), on("docs"), on("docs"), Spot::Among(Grip::Shelf, 2)]);
        // A picture takes nothing: all of it means beside it.
        assert_eq!([0.45, 0.55].map(|part| spot(file(), "pic", part)), [Spot::Among(Grip::Shelf, 0), Spot::Among(Grip::Shelf, 1)]);
        // Files have no place among the programs, and programs none among the files.
        assert_eq!([("mail", 0.02), ("*x", 0.98)].map(|(key, part)| spot(file(), key, part)), [on("mail"), on("*x")]);
        assert_eq!([("Finder", 0.5), ("Apps", 0.9)].map(|(key, part)| spot(file(), key, part)), [Spot::Nowhere, Spot::Nowhere]);
        assert_eq!([("docs", 0.02), ("docs", 0.98), ("pic", 0.5), ("T", 0.02)].map(|(key, part)| spot(program(), key, part)), [on("docs"), on("docs"), Spot::Nowhere, on("T")]);
        assert_eq!([("mail", 0.4), ("mail", 0.6), ("cal", 0.6)].map(|(key, part)| spot(program(), key, part)), [0, 1, 2].map(|n| Spot::Among(Grip::Kept, n)));
        // Next to those that are kept it is the nearest place among them.
        assert_eq!([("Finder", 0.5), ("*x", 0.7), ("|", 0.5)].map(|(key, part)| spot(program(), key, part)), [0, 2, 2].map(|n| Spot::Among(Grip::Kept, n)));
        // Both at once can go everywhere.
        let both = Guest { file: file().file, ..program() };
        assert_eq!([("mail", 0.4), ("pic", 0.6), ("docs", 0.5)].map(|(key, part)| spot(both.clone(), key, part)), [Spot::Among(Grip::Kept, 0), Spot::Among(Grip::Shelf, 1), on("docs")]);
        assert_eq!(spot(Guest::default(), "docs", 0.5), Spot::Nowhere);
    }

    #[test]
    fn there_is_a_place_even_when_nothing_is_kept() {
        for (guest, key, row) in [(file(), "|", "Finder Apps | _ T"), (program(), "Apps", "Finder Apps _ | T")] {
            let mut d = with_folders("Finder Apps", "");
            d.welcome(guest);
            let p = into(&d, key, 0.6);
            assert!(matches!(guide(&mut d, p, 0.4), Spot::Among(_, 0)));
            assert_eq!(cells_of(&d), row);
        }
    }

    #[test]
    fn nothing_trembles_under_a_resting_pointer() {
        // Wherever the pointer stops, coming from either side or from above, there is one answer, and it stays.
        for guest in [file(), program(), Guest { file: file().file, ..program() }] {
            for (way, start) in [(1.0, 0.0), (-1.0, 400.0), (0.0, 0.0)] {
                for stop in (0..400).step_by(3) {
                    let mut d = with_folders("Finder Apps mail cal *x", "docs pic more");
                    d.welcome(guest.clone());
                    let left = d.rest().x - 60.0;
                    let mut x = if way == 0.0 { stop as f32 } else { start };
                    while (stop as f32 - x) * way > 0.0 {
                        x += way * 4.0;
                        d.guide((left + x, Y));
                        d.step(1.0 / 144.0, None);
                    }
                    let p = (left + x, Y);
                    let first = guide(&mut d, p, 0.6);
                    for _ in 0..60 {
                        d.guide(p);
                        assert!(!d.step(1.0 / 144.0, None), "it rests at {stop}, {way}");
                        assert_eq!(d.spot(), first);
                    }
                    // What is dark is really what lies under the pointer, and so is the free place.
                    let cell = |i: usize| (d.cells()[i].x - 0.1..d.cells()[i].right() + PAD + 0.1).contains(&p.0);
                    match &first {
                        Spot::On(key) => assert!(cell(d.slots.iter().position(|s| s.tile.key == *key).unwrap()), "{stop}, {way}: {key}"),
                        _ => assert!(d.slots.iter().filter(|s| s.is_free()).count() <= 1),
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_let_go_grows_out_of_the_middle_of_its_place() {
        let mut d = with_folders("Finder Apps mail", "docs pics");
        d.welcome(file());
        let p = into(&d, "docs", 0.95);
        guide(&mut d, p, 0.4);
        let place = d.cells()[5];
        d.keep("new");
        assert!(!d.has_guest());
        let icon = Arc::new(Bitmap::new(16, 16, vec![[90, 90, 90, 255]; 256]));
        let mut tiles: Vec<Tile> = d.slots.iter().map(|s| s.tile.clone()).collect();
        d.set_tiles(tiles.clone());
        run(&mut d, 0.3, None);
        assert_eq!(d.slots[5].grown.even(), 0.0, "it waits for its picture");
        (tiles[5].icon, tiles[5].grip) = (Some(icon), Grip::Shelf);
        d.set_tiles(tiles);
        let first = d.drawn(&d.cells()[5], &d.slots[5]);
        assert!((first.w / d.size - 0.45).abs() < 0.01 && (first.cx() - place.cx()).abs() < 0.1 && (first.cy() - place.cy()).abs() < 0.1, "{first:?} {place:?}");
        run(&mut d, 0.08, None);
        let w = d.drawn(&d.cells()[5], &d.slots[5]).w / d.size;
        assert!(w > 0.6 && w < 0.85, "{w}");
        run(&mut d, 0.1, None);
        assert_eq!((d.drawn(&d.cells()[5], &d.slots[5]), order(&d).as_str()), (place, "Finder Apps mail | docs new pics T"));
    }

    #[test]
    fn what_is_in_the_dock_already_moves() {
        let mut d = with_folders("Finder Apps mail", "a b c");
        d.welcome(file());
        let p = into(&d, "c", 0.9);
        assert_eq!(guide(&mut d, p, 0.4), Spot::Among(Grip::Shelf, 3));
        let (b, end) = (middle(&d, "b"), middle(&d, FREE));
        d.keep("a");
        assert_eq!((middle(&d, "a"), middle(&d, "b")), (end, b), "nothing jumps");
        d.set_tiles(with_folders("Finder Apps mail", "b c a").slots.iter().map(|s| s.tile.clone()).collect());
        assert_eq!((middle(&d, "a"), middle(&d, "b"), d.slots.len()), (end, b, 9));
        run(&mut d, CLOSE + 0.01, None);
        assert_eq!((order(&d).as_str(), d.slots.len()), ("Finder Apps mail | b c a T", 8));
    }

    #[test]
    fn a_guest_that_an_icon_takes_leaves_no_trace() {
        let mut d = with_folders("Finder Apps mail", "docs pic");
        d.welcome(file());
        let p = into(&d, "docs", 0.05);
        guide(&mut d, p, 0.4);
        let p = into(&d, "docs", 0.5);
        assert_eq!(guide(&mut d, p, 0.4), Spot::On("docs".into()));
        assert_eq!(cells_of(&d), "Finder Apps mail | _ docs pic T", "the folder stays where it is");
        d.dismiss();
        run(&mut d, 0.4, None);
        assert_eq!((d.slots.len(), d.has_guest(), d.spot()), (7, false, Spot::Nowhere));
    }
}
