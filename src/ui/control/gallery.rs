//! The gallery with all tiles, next to Control Center while that is arranged (scenes 104 to 107). It has two pages that
//! scroll each for itself: the categories on the left, the tiles on the right.
//!
//! Sizes are those of frame 328: there a tile of 63 points is 122 pixels wide.

use super::super::field::Field;
use super::super::glyph::Glyph;
use super::super::motion::{Ramp, Spring};
use super::super::sign::Sign;
use super::super::spotlight::{Held, Key};
use super::super::t;
use super::brush::Brush;
use super::face::{self, Mood};
use super::layout::{Placed, span};
use super::tiles::{ALL, Group, Kind, Mark};
use super::{BAR, RADIUS, State};
use crate::gfx::canvas::{Canvas, Rect, Rgba, over};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};

const SIZE: (f32, f32) = (736.0, 899.0);
const CORNER: f32 = 26.0;
/// How far it is from the bar, from the Dock, and from the grid where the display is narrow.
const TOP: f32 = 21.0;
const BOTTOM: f32 = 16.0;
const SIDE: f32 = 22.0;
/// Room around it for the shadow.
const MARGIN: f32 = 38.0;
/// The end of the list with the categories.
const DIVIDER: f32 = 245.6;
/// The field to search in, and the rows below it. Both begin and end in the same places.
const FIELD: Rect = Rect::new(19.6, 20.2, 205.0, 28.0);
const FIRST: f32 = 57.9;
const ROW: f32 = 46.0;
const ICON: f32 = 26.0;
/// Where the page with the tiles begins and ends.
const LEFT: f32 = 262.0;
const WIDE: f32 = 456.0;
/// Its lower edge from that of the window, and the button below.
const FOOT: f32 = 68.0;
const DONE: (f32, f32) = (60.0, 28.0);
/// The middle of the first title, and where the tiles below it begin. With all categories it is a little higher.
const TITLE: f32 = 27.8;
const HIGHER: f32 = 5.6;
const UNDER_TITLE: f32 = 28.6;
/// From a tile to the middle of its name, from one line of that to the next, and what comes after it.
const NAME: f32 = 15.2;
const LINE: f32 = 14.0;
const AFTER: f32 = 31.5;
/// From the line between two categories to the next title.
const NEXT: f32 = 20.4;

/// It comes and goes about as quickly as other windows; the pages that a search changes flow into each other (scene 107).
const FADE: f32 = 0.11;
const FLOW: f32 = 0.24;
const GLIDE: f32 = 0.22;
const NOTCH: f32 = 66.0;
const BAR_STAY: f32 = 0.65;
const BAR_GO: f32 = 0.225;
const BLINK: f32 = 0.53;
/// How long the line at the foot says that something was not possible.
const SAY: f32 = 3.0;
/// The pointer goes this far before a tile comes with it.
const START: f32 = 4.0;

/// What is offered first, as long as it is not there yet.
const FIRST_ONES: [Kind; 12] =
    [Kind::Timer, Kind::Calculator, Kind::Clock, Kind::Lock, Kind::Record, Kind::Night, Kind::Mic, Kind::Apps, Kind::Desktop, Kind::Battery, Kind::Settings, Kind::Sleep];

/// What the gallery asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Add(Placed),
    /// The tile goes with the pointer now; it lies here on the screen, as far from the pointer as when it was pressed.
    Take(Placed, Rect),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Field,
    Clear,
    Group(Option<Group>),
    Item(usize),
    Done,
}

struct Item {
    tile: Placed,
    /// On its page, like all that follows.
    rect: Rect,
    name: Vec<String>,
}

struct Title {
    name: &'static str,
    y: f32,
    /// The line above it.
    line: Option<f32>,
}

/// One of the two pages.
struct Scroll {
    at: Spring,
    goal: f32,
    /// How much of its bar is there, and for how long nothing has moved.
    light: Ramp,
    calm: f32,
}

impl Scroll {
    fn new() -> Scroll {
        Scroll { at: Spring::at(0.0), goal: 0.0, light: Ramp::at(0.0), calm: BAR_STAY }
    }

    fn wheel(&mut self, notches: f32, most: f32) {
        let to = (self.goal - notches * NOTCH).clamp(0.0, most.max(0.0));
        if to != self.goal {
            (self.goal, self.calm, self.light) = (to, 0.0, Ramp::at(1.0));
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        let moves = self.at.value != self.goal;
        if moves {
            self.at.step(self.goal, GLIDE, dt);
            self.calm = 0.0;
        } else {
            self.calm += dt;
        }
        moves | self.light.step(self.calm < BAR_STAY && self.light.even() > 0.0, BAR_GO, dt)
    }
}

pub struct Gallery {
    /// Where it is on the screen.
    rect: Rect,
    dark: bool,
    state: State,
    /// The tiles that are on the grid.
    placed: Vec<Kind>,
    field: Field,
    /// `None` shows all of them.
    group: Option<Group>,
    /// The categories that are listed: all, or those in which the search has found something.
    groups: Vec<Group>,
    items: Vec<Item>,
    titles: Vec<Title>,
    /// The height of the page with the tiles.
    height: f32,
    side: Scroll,
    main: Scroll,
    hover: Option<Spot>,
    pressed: Option<Spot>,
    from: (f32, f32),
    shown: Ramp,
    closing: bool,
    /// Seconds since the caret was shown last.
    caret: f32,
    say: f32,
    /// Grows whenever a page has other things on it, and with every search.
    pages: u32,
    searches: u32,
    dirty: bool,
}

impl Gallery {
    /// `room` are the left and the right end of what the Dock leaves of the display, and `low` the lower one. `grid` is the
    /// left end of Control Center.
    pub fn new(state: State, placed: Vec<Kind>, dark: bool, room: (f32, f32), grid: f32, low: f32, text: &mut Text) -> Gallery {
        let w = SIZE.0.min(grid - room.0 - 2.0 * SIDE).max(420.0);
        let x = ((room.0 + room.1 - w) * 0.5).min(grid - SIDE - w).max(room.0 + 6.0);
        let y = BAR + TOP;
        let h = SIZE.1.min(low - BOTTOM - y).max(320.0);
        let state = State { timer: None, ..state };
        let mut g = Gallery {
            rect: Rect::new(x.round(), y, w.round(), h.round()),
            dark,
            state,
            placed,
            field: Field::default(),
            group: None,
            groups: Vec::new(),
            items: Vec::new(),
            titles: Vec::new(),
            height: 0.0,
            side: Scroll::new(),
            main: Scroll::new(),
            hover: None,
            pressed: None,
            from: (0.0, 0.0),
            shown: Ramp::at(0.0),
            closing: false,
            caret: 0.0,
            say: 0.0,
            pages: 0,
            searches: 0,
            dirty: true,
        };
        g.fill(text);
        g
    }

    /// The part of the screen it needs, with its shadow.
    pub fn window(&self) -> Rect {
        self.rect.grow(MARGIN)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y)
    }

    pub fn set_state(&mut self, new: State) {
        // A clock that runs down would have everything drawn anew every second.
        let new = State { timer: None, ..new };
        // Only what can be seen on a tile counts: news come every second.
        let look = |s: &State| {
            let level = |v: Option<f32>| v.map(|v| (v * 50.0) as u32);
            let media = s.media.as_ref().map(|m| (&m.title, &m.artist, m.playing, m.art.is_some()));
            format!("{:?}", ((s.net, &s.wifi, s.bluetooth, &s.share, s.focus, s.dark), (s.mic, s.night, s.battery, s.saver), (level(s.sound), level(s.display), media), (s.now.hour, s.now.minute)))
        };
        if look(&new) != look(&self.state) {
            (self.pages, self.dirty) = (self.pages + 1, true);
        }
        self.state = new;
    }

    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// Takes the other colours. Its `Base` has to be made anew then.
    pub fn set_dark(&mut self, dark: bool) {
        (self.dark, self.dirty) = (dark, true);
    }

    /// Which tiles are on the grid now.
    pub fn set_placed(&mut self, placed: Vec<Kind>) {
        if placed != self.placed {
            (self.placed, self.pages, self.dirty) = (placed, self.pages + 1, true);
        }
    }

    /// Something that was asked for does not fit any more.
    pub fn refuse(&mut self) {
        (self.say, self.dirty) = (SAY, true);
    }

    // ---- what is on it

    fn offered(&self) -> impl Iterator<Item = &'static super::tiles::About> + '_ {
        ALL.iter().filter(|a| a.kind.is_there(&self.state))
    }

    /// Puts the tiles of the category, or those that were searched for, on their page.
    fn fill(&mut self, text: &mut Text) {
        let typed = self.field.text().trim().to_string();
        let searching = !typed.is_empty();
        let all: Vec<Placed> = self.offered().filter(|a| !searching || a.kind.fits(&typed)).map(|a| Placed { kind: a.kind, size: a.usual }).collect();
        let group = |p: &Placed| p.kind.about().group;
        self.groups = Group::ALL.into_iter().filter(|g| all.iter().any(|p| group(p) == *g)).collect();
        let whole = !searching && self.group.is_none();
        let mut parts: Vec<(&'static str, Vec<Placed>)> = Vec::new();
        if whole {
            let first: Vec<Placed> = FIRST_ONES.into_iter().filter(|k| !self.placed.contains(k)).filter_map(|k| all.iter().find(|p| p.kind == k).copied()).take(6).collect();
            if !first.is_empty() {
                parts.push((t("Предложения", "Suggestions"), first));
            }
        }
        let wanted = self.groups.iter().filter(|g| searching || self.group.is_none_or(|w| w == **g));
        parts.extend(wanted.map(|g| (g.name(), all.iter().copied().filter(|p| group(p) == *g).collect())));
        (self.items, self.titles) = (Vec::new(), Vec::new());
        // What the mouse holds is another tile now, or none.
        self.pressed = self.pressed.filter(|p| !matches!(p, Spot::Item(_)));
        let columns = if whole { 3 } else { 2 };
        let wide = self.wide() / columns as f32;
        let mut y = TITLE - if whole { HIGHER } else { 0.0 };
        for (n, (name, tiles)) in parts.into_iter().enumerate() {
            let line = (n > 0).then_some(y);
            if n > 0 {
                y += NEXT;
            }
            self.titles.push(Title { name, y, line });
            y += UNDER_TITLE;
            for row in tiles.chunks(columns) {
                let mut end = y;
                for (i, tile) in row.iter().enumerate() {
                    let (w, h) = tile.size.cells();
                    let (w, h) = (span(w), span(h));
                    let name = in_two(tile.kind.name(), 11.0, wide - 14.0, text);
                    end = f32::max(end, y + h + NAME + LINE * (name.len() - 1) as f32);
                    self.items.push(Item { tile: *tile, rect: Rect::new(wide * (i as f32 + 0.5) - w * 0.5, y, w, h), name });
                }
                y = end + AFTER;
            }
        }
        self.height = y;
        self.main.goal = 0.0;
        self.main.at = Spring::at(0.0);
        if searching {
            (self.side.goal, self.side.at) = (0.0, Spring::at(0.0));
        }
        (self.pages, self.dirty) = (self.pages + 1, true);
    }

    fn wide(&self) -> f32 {
        WIDE - (SIZE.0 - self.rect.w)
    }

    // ---- where things are, from the corner of the window

    /// The two parts in which the pages are seen.
    fn side_view(&self) -> Rect {
        Rect::new(0.0, FIELD.bottom() + 6.0, DIVIDER, self.rect.h - FIELD.bottom() - 6.0)
    }

    fn main_view(&self) -> Rect {
        Rect::new(DIVIDER + 1.0, 0.0, self.rect.w - DIVIDER - 1.0, self.rect.h - FOOT)
    }

    fn side_rows(&self) -> usize {
        self.groups.len() + usize::from(self.field.is_empty())
    }

    fn side_height(&self) -> f32 {
        FIRST + self.side_rows() as f32 * ROW + 14.0
    }

    fn most(&self) -> (f32, f32) {
        (self.side_height() - self.rect.h, self.height + 4.0 - self.main_view().h)
    }

    /// The category in a row. While something is searched for there is no row for all of them.
    fn row(&self, i: usize) -> Option<Option<Group>> {
        if self.field.is_empty() { if i == 0 { Some(None) } else { self.groups.get(i - 1).map(|g| Some(*g)) } } else { self.groups.get(i).map(|g| Some(*g)) }
    }

    fn done_rect(&self) -> Rect {
        Rect::new(self.rect.w - 20.0 - DONE.0 - self.more_done(), self.rect.h - 19.0 - DONE.1, DONE.0 + self.more_done(), DONE.1)
    }

    /// The word is longer in Russian.
    fn more_done(&self) -> f32 {
        if super::super::is_russian() { 14.0 } else { 0.0 }
    }

    fn clear_middle() -> (f32, f32) {
        (FIELD.right() - 16.0, FIELD.cy())
    }

    fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        let (x, y) = (x - self.rect.x, y - self.rect.y);
        if self.done_rect().contains(x, y) {
            return Some(Spot::Done);
        }
        if FIELD.contains(x, y) {
            let c = Gallery::clear_middle();
            return Some(if !self.field.is_empty() && (x - c.0).hypot(y - c.1) < 10.0 { Spot::Clear } else { Spot::Field });
        }
        if self.side_view().contains(x, y) && (FIELD.x..FIELD.right()).contains(&x) {
            let i = (y + self.side.at.value - FIRST) / ROW;
            return if i >= 0.0 { self.row(i as usize).map(Spot::Group) } else { None };
        }
        if self.main_view().contains(x, y) {
            let (x, y) = (x - LEFT, y + self.main.at.value);
            return self.items.iter().position(|i| i.rect.contains(x, y)).map(Spot::Item);
        }
        None
    }

    // ---- what the hand and the keys do

    /// Follows the pointer; `held` is the left button. A tile that is pulled out goes into the hand.
    pub fn point(&mut self, x: f32, y: f32, held: bool) -> Option<Do> {
        if let Some(Spot::Item(i)) = self.pressed
            && held
            && (x - self.from.0).hypot(y - self.from.1) > START
        {
            self.pressed = None;
            self.dirty = true;
            let item = &self.items[i];
            if self.placed.contains(&item.tile.kind) {
                return None;
            }
            let (dx, dy) = (x - self.from.0, y - self.from.1);
            return Some(Do::Take(item.tile, item.rect.shift(self.rect.x + LEFT + dx, self.rect.y - self.main.at.value + dy)));
        }
        let at = if self.closing || held && self.pressed.is_none() { None } else { self.spot(x, y) };
        // Only the button that empties the field looks different under the pointer.
        self.dirty |= (at == Some(Spot::Clear)) != (self.hover == Some(Spot::Clear));
        self.hover = at;
        None
    }

    pub fn press(&mut self, x: f32, y: f32, text: &mut Text) {
        (self.pressed, self.from, self.dirty) = (self.spot(x, y), (x, y), true);
        // A category is chosen as soon as it is pressed, as in any list.
        if let Some(Spot::Group(g)) = self.pressed {
            self.choose(g, text);
        }
    }

    fn choose(&mut self, group: Option<Group>, text: &mut Text) {
        if !self.field.is_empty() {
            self.field.set("");
            self.searches += 1;
        }
        if self.group != group || self.titles.is_empty() {
            self.group = group;
        }
        self.fill(text);
    }

    pub fn release(&mut self, x: f32, y: f32, text: &mut Text) -> Option<Do> {
        self.dirty = true;
        match self.pressed.take().filter(|p| self.spot(x, y) == Some(*p))? {
            Spot::Done => Some(Do::Done),
            Spot::Item(i) => Some(Do::Add(self.items[i].tile)),
            Spot::Clear => {
                self.field.set("");
                self.searched(text);
                None
            }
            Spot::Field | Spot::Group(_) => None,
        }
    }

    /// Notches away from the user, over one of the pages.
    pub fn wheel(&mut self, x: f32, notches: f32) {
        let (side, main) = self.most();
        if x < self.rect.x + DIVIDER { self.side.wheel(notches, side) } else { self.main.wheel(notches, main) }
        self.dirty = true;
    }

    pub fn insert(&mut self, letters: &str, text: &mut Text) {
        self.field.insert(letters);
        self.searched(text);
    }

    fn searched(&mut self, text: &mut Text) {
        self.caret = 0.0;
        self.searches += 1;
        self.fill(text);
    }

    /// What is selected in the field, for the clipboard.
    pub fn selected(&self) -> &str {
        self.field.selected()
    }

    pub fn key(&mut self, key: Key, held: Held, text: &mut Text) -> Option<Do> {
        self.caret = 0.0;
        self.dirty = true;
        let before = self.field.text().to_string();
        match key {
            Key::Left => self.field.left(held.ctrl, held.shift),
            Key::Right => self.field.right(held.ctrl, held.shift),
            Key::Home => self.field.put(0, held.shift),
            Key::End => self.field.put(usize::MAX, held.shift),
            Key::Backspace => self.field.backspace(held.ctrl),
            Key::Delete => self.field.delete(held.ctrl),
            Key::SelectAll => self.field.select_all(),
            Key::Cut => self.field.insert(""),
            Key::Up | Key::Down if self.field.is_empty() => {
                let now = (0..self.side_rows()).find(|i| self.row(*i) == Some(self.group)).unwrap_or(0);
                let to = if key == Key::Down { (now + 1).min(self.side_rows() - 1) } else { now.saturating_sub(1) };
                self.group = self.row(to).flatten();
                self.fill(text);
                // The chosen row is brought to where it can be seen.
                let (y, view) = (FIRST + to as f32 * ROW, self.side_view());
                let (low, high) = (y + ROW + 8.0 - self.rect.h, y - view.y);
                self.side.goal = self.side.goal.max(low).min(high).max(0.0);
            }
            Key::PageUp => self.main.wheel(5.0, self.most().1),
            Key::PageDown => self.main.wheel(-5.0, self.most().1),
            Key::Enter if !self.field.is_empty() => return self.items.iter().find(|i| !self.placed.contains(&i.tile.kind)).map(|i| Do::Add(i.tile)),
            Key::Escape if !self.field.is_empty() => self.field.set(""),
            Key::Enter | Key::Escape => return Some(Do::Done),
            _ => {}
        }
        if self.field.text() != before {
            self.searched(text);
        }
        None
    }

    // ---- time

    pub fn close(&mut self) {
        (self.closing, self.hover, self.pressed) = (true, None, None);
    }

    pub fn is_closing(&self) -> bool {
        self.closing
    }

    pub fn gone(&self) -> bool {
        self.closing && self.shown.even() <= 0.0
    }

    /// How solid the window is.
    pub fn opacity(&self) -> f32 {
        self.shown.value()
    }

    /// Moves everything on. Returns whether it has to be drawn again; how solid it is does not count.
    pub fn step(&mut self, dt: f32) -> bool {
        self.shown.step(!self.closing, FADE, dt);
        let was = self.caret_on();
        self.caret += dt;
        let said = self.say > 0.0;
        self.say = (self.say - dt).max(0.0);
        std::mem::take(&mut self.dirty) | self.side.step(dt) | self.main.step(dt) | (was != self.caret_on()) | (said && self.say == 0.0)
    }

    fn caret_on(&self) -> bool {
        self.caret % (2.0 * BLINK) < BLINK
    }
}

/// A name in one line or two, cut where they are about equally long.
fn in_two(s: &str, size: f32, max: f32, text: &mut Text) -> Vec<String> {
    let mut wide = |s: &str| text.line(s, size, Weight::Regular).width;
    let words: Vec<&str> = s.split(' ').collect();
    if wide(s) <= max || words.len() < 2 {
        return vec![s.into()];
    }
    let cut = |n: usize| [words[..n].join(" "), words[n..].join(" ")];
    let best = (1..words.len()).map(cut).min_by(|a, b| wide(&a[0]).max(wide(&a[1])).total_cmp(&wide(&b[0]).max(wide(&b[1]))));
    best.map_or_else(|| vec![s.into()], Vec::from)
}

/// The pictures that are kept from one frame to the next.
pub struct Base {
    /// The bare window with its shadow, on a canvas for all of it.
    glass: Canvas,
    side: Canvas,
    main: Canvas,
    pages: Option<u32>,
    /// The pages before the last search, how far they were scrolled, and how much of them is still there.
    old: Option<(Canvas, Canvas, f32, f32)>,
    searches: u32,
    /// The colour of a tile and of its edge.
    tile: (Rgba, Rgba),
}

struct Colours {
    ink: Rgba,
    soft: Rgba,
    line: Rgba,
    chosen: Rgba,
    field: Rgba,
}

impl Colours {
    fn new(dark: bool) -> Colours {
        let on = |a: f32| if dark { Rgba::WHITE.alpha(a) } else { Rgba::BLACK.alpha(a) };
        Colours { ink: on(if dark { 0.92 } else { 0.82 }), soft: on(0.50), line: on(if dark { 0.12 } else { 0.13 }), chosen: on(if dark { 0.13 } else { 0.18 }), field: if dark { Rgba::BLACK.alpha(0.34) } else { Rgba::WHITE.alpha(0.98) } }
    }
}

const DONE_BLUE: Rgba = Rgba::hex(0x0070ff);

impl Base {
    /// `behind` is what the screen shows under `window()`, blurred.
    pub fn new(g: &Gallery, behind: &Backdrop, k: f32) -> Base {
        let win = g.window();
        let (w, h) = ((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let pane = Pane::new(Glass::gallery(g.dark), behind);
        let r = g.rect.shift(-win.x, -win.y).scale(k);
        let mut glass = Canvas::new(w, h);
        glass.bands(6, |band, y| {
            let from = y as f32;
            plate(band, r.shift(0.0, -from), CORNER * k, &pane, (0.0, from), k);
        });
        let colours = Colours::new(g.dark);
        let px = (0.7 * k).round().max(1.0);
        glass.fill(Rect::new((r.x + DIVIDER * k).round(), r.y + k, px, r.h - 2.0 * k), 0.0, colours.line);
        glass.fill(Rect::new(r.x + (LEFT + 2.0) * k, (r.bottom() - FOOT * k).round(), (g.wide() - 4.0) * k, px), 0.0, colours.line);
        // The tiles scroll over the glass, so they cannot be glass themselves: they have the colour that it would have on
        // the whole, and let through what lies under each of them.
        const THICK: f32 = 0.66;
        let (under, over) = (pane.colour(), Pane::new(Glass::tile(true), pane.seen()).colour());
        let [red, green, blue] = std::array::from_fn(|i| ((over[i] - under[i] * (1.0 - THICK)) / THICK).clamp(0.0, 1.0));
        let tile = if g.dark { (Rgba::WHITE.alpha(0.13), Rgba::WHITE.alpha(0.20)) } else { (Rgba(red, green, blue, THICK), Rgba::hex(0xd2f6ff).alpha(0.42)) };
        Base { glass, side: Canvas::new(1, 1), main: Canvas::new(1, 1), pages: None, old: None, searches: g.searches, tile }
    }

    /// Lets the pages before a search fade. Returns whether they are still there.
    pub fn step(&mut self, dt: f32) -> bool {
        if let Some(o) = &mut self.old {
            o.3 -= dt / FLOW;
            if o.3 <= 0.0 {
                self.old = None;
            }
            return true;
        }
        false
    }

    /// Draws the pages anew when there is something else on them.
    fn renew(&mut self, g: &Gallery, text: &mut Text, k: f32) {
        if self.pages == Some(g.pages) {
            return;
        }
        let new = |w: f32, h: f32| Canvas::new((w * k).ceil() as i32, (h * k).ceil() as i32);
        let (side, main) = (new(DIVIDER, g.side_height()), new(g.rect.w - LEFT, g.height));
        let old = (std::mem::replace(&mut self.side, side), std::mem::replace(&mut self.main, main));
        if std::mem::replace(&mut self.searches, g.searches) != g.searches && self.pages.is_some() {
            self.old = Some((old.0, old.1, g.main.at.value, 1.0));
        }
        self.pages = Some(g.pages);
        let colours = Colours::new(g.dark);
        g.paint_side(&mut self.brush(true, text, g.dark, k), &colours);
        let tile = self.tile;
        g.paint_main(&mut self.brush(false, text, g.dark, k), &colours, tile);
    }

    fn brush<'a>(&'a mut self, side: bool, text: &'a mut Text, dark: bool, k: f32) -> Brush<'a> {
        let ink = Rgba::WHITE.alpha(0.97);
        let groove = if dark { Rgba::WHITE.alpha(0.18) } else { Rgba::BLACK.alpha(0.20) };
        Brush { c: if side { &mut self.side } else { &mut self.main }, text, k, origin: (0.0, 0.0), ink, groove, on: (Rgba::hex(0x0a84ff), Rgba::WHITE), there: 1.0 }
    }
}

impl Gallery {
    /// The categories, without the light on the chosen one.
    fn paint_side(&self, b: &mut Brush, colours: &Colours) {
        for i in 0..self.side_rows() {
            let (Some(group), y) = (self.row(i), FIRST + ROW * (i as f32 + 0.5)) else { continue };
            let x = 43.0;
            let name = match group {
                None => {
                    for (dx, dy) in [(-3.9, -3.9), (3.9, -3.9), (-3.9, 3.9), (3.9, 3.9)] {
                        b.fill(Rect::new(x + dx - 3.4, y + dy - 3.4, 6.8, 6.8), 3.4, colours.ink);
                    }
                    t("Все элементы", "All Controls")
                }
                Some(g) => {
                    let (hue, mark) = g.look();
                    let (r, hue) = (b.px(Rect::new(x - ICON * 0.5, y - ICON * 0.5, ICON, ICON)), Rgba::hex(hue));
                    b.c.gradient(r, 6.6 * b.k, hue.mix(Rgba::WHITE, 0.14), hue.mix(Rgba::BLACK, 0.06));
                    let scale = match mark {
                        Mark::Bold(Glyph::Battery(..)) => 0.70,
                        Mark::Bold(Glyph::Shot) => 0.72,
                        Mark::Thin(_) => 0.90,
                        _ => 0.92,
                    };
                    b.mark(mark, x, y, scale, Rgba::WHITE);
                    g.name()
                }
            };
            b.left(name, 13.0, Weight::Regular, 67.2, y, FIELD.right() - 72.0, colours.ink);
        }
    }

    fn paint_main(&self, b: &mut Brush, colours: &Colours, tile: (Rgba, Rgba)) {
        for s in &self.titles {
            if let Some(y) = s.line {
                let r = b.px(Rect::new(0.0, y, self.wide(), 1.0));
                b.c.fill(Rect::new(r.x, r.y.round(), r.w, (0.7 * b.k).round().max(1.0)), 0.0, colours.line);
            }
            b.left(s.name, 13.0, Weight::Bold, 1.0, s.y, self.wide(), colours.ink);
        }
        for i in &self.items {
            // What is on the grid already is still shown, but as something that is taken.
            let placed = self.placed.contains(&i.tile.kind);
            b.there = if placed { 0.36 } else { 1.0 };
            b.fill(i.rect, RADIUS, tile.0);
            b.stroke(i.rect, RADIUS, 0.7, tile.1);
            face::paint(b, &self.state, i.tile.kind, i.tile.size, i.rect, &Mood::CALM);
            b.there = 1.0;
            if placed {
                let (x, y) = (i.rect.x + 7.75, i.rect.y + 7.75);
                b.fill(Rect::new(x - 9.0, y - 9.0, 18.0, 18.0), 9.0, Rgba::hex(0x34c759));
                b.glyph(Glyph::Check, x + 0.2, y, 0.95, Rgba::WHITE);
            }
            for (n, line) in i.name.iter().enumerate() {
                b.centered(line, 11.0, Weight::Regular, i.rect.cx(), i.rect.bottom() + NAME + n as f32 * LINE, 170.0, colours.ink.alpha(if placed { 0.55 } else { 1.0 }));
            }
        }
        if self.items.is_empty() {
            b.centered(t("Ничего не найдено", "Nothing found"), 13.0, Weight::Regular, self.wide() * 0.5, 120.0, self.wide(), colours.soft);
        }
    }

    /// Draws the gallery on a canvas that covers `window()`.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, base: &mut Base, k: f32) {
        if c.px.len() != base.glass.px.len() {
            return;
        }
        base.renew(self, text, k);
        let (corner, colours) = ((MARGIN * k, MARGIN * k), Colours::new(self.dark));
        let light = self.light(k, corner, &colours);
        // Both pages at once, each row for itself: that is what a scrolled gallery consists of.
        let at = |v: f32| (v * k).round() as i32;
        let place = |view: Rect, x: f32, scroll: f32| (view.shift(MARGIN, MARGIN).scale(k), at(MARGIN + x), at(MARGIN) - at(scroll));
        let (side, main) = (place(self.side_view(), 0.0, self.side.at.value), place(self.main_view(), LEFT, self.main.at.value));
        let old = base.old.as_ref().map(|o| (&o.0, &o.1, place(self.side_view(), 0.0, 0.0), place(self.main_view(), LEFT, o.2), o.3 * o.3));
        let new = 1.0 - old.as_ref().map_or(0.0, |o| o.4);
        let mut layers: Vec<(&Canvas, (Rect, i32, i32), f32)> = vec![(&base.side, side, new), (&base.main, main, new)];
        if let Some((s, m, a, b, there)) = old {
            layers.extend([(s, a, there), (m, b, there)]);
        }
        let glass = &base.glass;
        c.bands(6, |band, first| {
            let from = (first * band.w) as usize;
            let n = band.px.len();
            band.px.copy_from_slice(&glass.px[from..from + n]);
            if let Some((r, radius, color)) = light {
                band.fill(r.shift(0.0, -(first as f32)), radius, color);
            }
            for (page, (view, x, y), there) in &layers {
                strip(band, page, *view, *x, *y, first, *there);
            }
        });
        let mut b = Brush { c, text, k, origin: (-MARGIN, -MARGIN), ink: colours.ink, groove: colours.line, on: (DONE_BLUE, Rgba::WHITE), there: 1.0 };
        self.paint_field(&mut b, &colours);
        self.paint_foot(&mut b, &colours);
        let (most_side, most_main) = self.most();
        for (scroll, most, view, x) in [(&self.side, most_side, self.side_view(), DIVIDER - 9.5), (&self.main, most_main, self.main_view(), self.rect.w - 9.5)] {
            let there = scroll.light.value();
            if there > 0.0 && most > 0.0 {
                let room = view.h - 24.0;
                let len = (room * view.h / (view.h + most)).max(28.0);
                let y = view.y + 12.0 + (room - len) * scroll.at.value / most;
                b.fill(Rect::new(x, y, 6.2, len), 3.1, if self.dark { Rgba::WHITE.alpha(0.50 * there) } else { Rgba::BLACK.alpha(0.52 * there) });
            }
        }
    }

    /// The light on the chosen category, in pixels of the window.
    fn light(&self, k: f32, corner: (f32, f32), colours: &Colours) -> Option<(Rect, f32, Rgba)> {
        let i = (0..self.side_rows()).find(|i| self.field.is_empty() && self.row(*i) == Some(self.group))?;
        let r = Rect::new(FIELD.x, FIRST + i as f32 * ROW - self.side.at.value, FIELD.w, ROW);
        // Under the field it is cut, like the rows.
        let top = self.side_view().y.max(r.y);
        let cut = Rect::new(r.x, top, r.w, r.bottom() - top);
        (cut.h > 1.0).then(|| (cut.scale(k).shift(corner.0, corner.1), 9.0 * k, colours.chosen))
    }

    fn paint_field(&self, b: &mut Brush, colours: &Colours) {
        // It has the keyboard as long as the gallery is there: the ring says so.
        b.fill(FIELD.grow(2.6), FIELD.h * 0.5 + 2.6, Rgba::hex(0x3b82f7).alpha(0.85));
        if self.dark {
            b.fill(FIELD, FIELD.h * 0.5, Rgba::hex(0x2c2c2e));
        }
        b.fill(FIELD, FIELD.h * 0.5, colours.field);
        b.mark(Mark::Thin(Sign::Search), FIELD.x + 16.0, FIELD.cy(), 0.76, colours.ink.alpha(0.62));
        let (x, room) = (FIELD.x + 28.4, FIELD.w - 28.4 - 28.0);
        let typed = self.field.text();
        if typed.is_empty() {
            b.left(t("Поиск элементов", "Search Controls"), 13.0, Weight::Regular, x, FIELD.cy(), room + 16.0, colours.soft);
        }
        let (from, to) = self.field.selection();
        let mut at = |n: usize| b.width(&typed[..n], 13.0, Weight::Regular);
        let (caret, from, to, all) = (at(self.field.caret()), at(from), at(to), at(typed.len()));
        // A long text is moved so that the caret is seen.
        let off = (caret - room).max(0.0).min((all - room).max(0.0));
        let area = Rect::new(x - 1.0, FIELD.y, room + 2.0, FIELD.h);
        if !typed.is_empty() {
            b.apart(area, 1.0, |b| {
                if to > from {
                    b.fill(Rect::new(x + from - off, FIELD.cy() - 8.5, to - from, 17.0), 2.0, Rgba::hex(0x3b82f7).alpha(0.34));
                }
                b.left(typed, 13.0, Weight::Regular, x - off, FIELD.cy(), 4000.0, colours.ink);
            });
            let (cx, cy) = Gallery::clear_middle();
            let hot = matches!(self.hover, Some(Spot::Clear));
            b.mark(Mark::Thin(Sign::Clear), cx, cy, 1.0, colours.ink.alpha(if hot { 0.75 } else { 0.55 }));
        }
        if self.caret_on() && from == to {
            b.fill(Rect::new(x + caret - off - 0.5, FIELD.cy() - 8.5, 1.6, 17.0), 0.8, Rgba::hex(0x0a6cff));
        }
    }

    fn paint_foot(&self, b: &mut Brush, colours: &Colours) {
        let r = self.done_rect();
        let words = if self.say > 0.0 { t("В Пункте управления больше нет места.", "There is no more room in Control Center.") } else { t("Перетащите элемент в Пункт управления…", "Drag a control to place it in Control Center…") };
        b.left(words, 13.0, Weight::Regular, LEFT + 2.0, r.cy(), r.x - LEFT - 14.0, colours.ink);
        let down = self.pressed == Some(Spot::Done);
        b.fill(r, r.h * 0.5, if down { DONE_BLUE.mix(Rgba::BLACK, 0.14) } else { DONE_BLUE });
        b.centered(t("Готово", "Done"), 13.0, Weight::Medium, r.cx(), r.cy(), r.w - 8.0, Rgba::WHITE);
    }
}

/// Puts the part of a page that is seen in `view` on a band of the window that begins with row `first`. The page has its
/// corner at `x`, `y` of the window. Outside of the round corners there is nothing to draw on.
fn strip(to: &mut Canvas<impl crate::gfx::canvas::Pixels>, page: &Canvas, view: Rect, x: i32, y: i32, first: i32, there: f32) {
    let (x0, x1) = (x.max(view.x.round() as i32).max(0), (x + page.w).min(view.right().round() as i32).min(to.w));
    let (y0, y1) = ((view.y.round() as i32).max(y).max(first), (view.bottom().round() as i32).min(y + page.h).min(first + to.h));
    if x1 <= x0 || there <= 0.0 {
        return;
    }
    let whole = there >= 1.0;
    for row in y0..y1 {
        let src = &page.px[((row - y) * page.w + x0 - x) as usize..][..(x1 - x0) as usize];
        let dst = &mut to.row(row - first)[x0 as usize..x1 as usize];
        for (d, s) in dst.iter_mut().zip(src).filter(|(d, s)| s[3] > 0 && d[3] == 255) {
            if whole && s[3] == 255 {
                *d = *s;
            } else {
                let [b, g, r, a] = s.map(|v| v as f32 * there);
                over(d, b, g, r, a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::net::{Net, Via};
    use super::super::tiles::Size;
    use super::*;

    const SCREEN: (f32, f32) = (1728.0, 1117.0);

    fn state() -> State {
        State {
            net: Net { via: Via::Wifi(2), internet: true },
            wifi: Some((true, "Сеть".into())),
            bluetooth: Some(true),
            focus: Some(false),
            sound: Some(0.5),
            display: Some(0.8),
            mic: Some(true),
            night: Some(false),
            ..State::default()
        }
    }

    fn gallery(text: &mut Text) -> Gallery {
        let mut g = Gallery::new(state(), vec![Kind::Wifi, Kind::Sound], false, (0.0, SCREEN.0), SCREEN.0 - 14.0 - span(4), 1016.0, text);
        run(&mut g, 1.0);
        g
    }

    fn run(g: &mut Gallery, seconds: f32) {
        (0..(seconds * 240.0) as usize).for_each(|_| {
            g.step(1.0 / 240.0);
        });
    }

    fn click(g: &mut Gallery, x: f32, y: f32, text: &mut Text) -> Option<Do> {
        g.press(x, y, text);
        g.release(x, y, text)
    }

    #[test]
    fn it_is_where_the_mac_has_it() {
        let text = &mut Text::new();
        let g = gallery(text);
        // Frame 328, in points of its display: 736 by 899, in the middle, 21 below the bar.
        assert!((g.rect.x - (SCREEN.0 - 736.0) * 0.5).abs() < 1.0 && g.rect.w == 736.0 && (g.rect.h - 899.0).abs() < 1.0, "{:?}", g.rect);
        assert!((g.rect.y - BAR - 21.0).abs() < 0.1 && (g.done_rect().right() - 716.0).abs() < 1.0 && (g.done_rect().y - 852.0).abs() < 1.0);
        // Small displays: it leaves the grid and the Dock alone.
        for screen in [(1280.0, 720.0), (1097.0, 617.0), (1536.0, 864.0)] {
            let grid = screen.0 - 14.0 - span(4);
            let g = Gallery::new(state(), Vec::new(), true, (0.0, screen.0), grid, screen.1 - 80.0, text);
            assert!(g.rect.x >= 6.0 && g.rect.right() < grid - 10.0 && g.rect.bottom() < screen.1 - 80.0, "{screen:?} {:?}", g.rect);
            assert!(g.items.iter().all(|i| i.rect.x >= -1.0 && i.rect.right() <= g.wide() + 1.0), "{screen:?}");
        }
        // Between a Dock at the left edge and the grid.
        let g = Gallery::new(state(), Vec::new(), true, (90.0, 1280.0), 975.0, 720.0, text);
        assert!(g.rect.x >= 96.0 && g.rect.right() < 965.0, "{:?}", g.rect);
    }

    #[test]
    fn a_category_has_two_columns_and_everything_three() {
        let text = &mut Text::new();
        let mut g = gallery(text);
        assert_eq!(g.titles[0].name, t("Предложения", "Suggestions"));
        assert!((g.titles[0].y - 22.2).abs() < 0.1 && (g.items[0].rect.y - 50.8).abs() < 0.2);
        let second = g.titles[1].line.unwrap();
        assert!((g.titles[1].y - second - 20.4).abs() < 0.1);
        g.choose(Some(Group::Windows), text);
        // Frame 497: the middles of the two columns are 376 and 604 points from the left end, the first tiles 57 from above.
        let middle = |i: usize| g.items[i].rect.cx() + LEFT;
        assert!((middle(0) - 376.0).abs() < 1.0 && (middle(1) - 604.0).abs() < 1.0 && (g.items[0].rect.y - 56.4).abs() < 0.8);
        assert_eq!(g.titles.len(), 1);
        // One below the other: 109 points with one line of text, 123 with two.
        let step = g.items[2].rect.y - g.items[0].rect.y;
        assert!((step - 109.5).abs() < 1.0 || (step - 123.5).abs() < 1.0, "{step}");
    }

    #[test]
    fn a_category_is_chosen_and_the_list_scrolls_by_itself() {
        let text = &mut Text::new();
        let mut g = gallery(text);
        let row = |i: usize| FIRST + ROW * (i as f32 + 0.5);
        let (x, y) = (g.rect.x + 90.0, g.rect.y + row(2));
        assert_eq!(click(&mut g, x, y, text), None);
        assert_eq!(g.group, Some(g.groups[1]));
        assert!(g.items.iter().all(|i| Some(i.tile.kind.about().group) == g.group));
        g.choose(None, text);
        g.wheel(g.rect.x + 400.0, -3.0);
        run(&mut g, 2.0);
        assert!((g.main.at.value - 198.0).abs() < 0.1 && g.side.at.value == 0.0 && g.main.light.even() == 0.0);
        g.wheel(g.rect.x + 400.0, -1000.0);
        run(&mut g, 2.0);
        assert!((g.main.at.value - g.most().1).abs() < 0.1);
        g.wheel(g.rect.x + 400.0, 1000.0);
        run(&mut g, 2.0);
        assert_eq!(g.main.at.value, 0.0);
    }

    #[test]
    fn a_search_leaves_only_what_fits_and_ends_with_escape() {
        let text = &mut Text::new();
        let mut g = gallery(text);
        let all = g.items.len();
        "кальк".chars().for_each(|c| g.insert(c.encode_utf8(&mut [0; 4]), text));
        assert_eq!((g.items.len(), g.groups.len(), g.side_rows()), (1, 1, 1));
        assert_eq!(g.key(Key::Enter, Held { ctrl: false, shift: false }, text), Some(Do::Add(Placed { kind: Kind::Calculator, size: Size::Small })));
        g.insert("xyz", text);
        assert!(g.items.is_empty() && g.groups.is_empty());
        assert_eq!(g.key(Key::Escape, Held { ctrl: false, shift: false }, text), None);
        assert!(g.field.is_empty() && g.items.len() == all);
        assert_eq!(g.key(Key::Escape, Held { ctrl: false, shift: false }, text), Some(Do::Done));
    }

    #[test]
    fn tiles_are_added_by_a_click_and_pulled_out() {
        let text = &mut Text::new();
        let mut g = gallery(text);
        let (tile, r) = (g.items[0].tile, g.items[0].rect.shift(g.rect.x + LEFT, g.rect.y));
        assert_eq!(click(&mut g, r.cx(), r.cy(), text), Some(Do::Add(tile)));
        g.press(r.cx(), r.cy(), text);
        assert_eq!(g.point(r.cx() + 2.0, r.cy(), true), None);
        assert_eq!(g.point(r.cx() + 20.0, r.cy(), true), Some(Do::Take(tile, r.shift(20.0, 0.0))));
        assert_eq!(g.release(r.cx() + 20.0, r.cy(), text), None);
        // One that is on the grid stays where it is; a click on it still says which.
        let i = g.items.iter().position(|i| i.tile.kind == Kind::Wifi).unwrap();
        g.main.at = Spring::at(g.items[i].rect.y - 100.0);
        let r = g.items[i].rect.shift(g.rect.x + LEFT, g.rect.y - g.main.at.value);
        assert_eq!(click(&mut g, r.cx(), r.cy(), text), Some(Do::Add(g.items[i].tile)));
        g.press(r.cx(), r.cy(), text);
        assert_eq!(g.point(r.cx() + 20.0, r.cy(), true), None);
        let d = g.done_rect().shift(g.rect.x, g.rect.y);
        assert_eq!(click(&mut g, d.cx(), d.cy(), text), Some(Do::Done));
    }

    #[test]
    fn a_tile_hangs_where_it_was_taken() {
        use super::super::{Center, Layout};
        let text = &mut Text::new();
        let mut g = gallery(text);
        let (r, mut c) = (g.items[0].rect.shift(g.rect.x + LEFT, g.rect.y), Center::new(state(), Layout::default(), SCREEN));
        c.set_editing(true);
        // Taken a little above its middle, and the first step of the mouse is a large one.
        let from = (r.cx(), r.cy() - 10.0);
        g.press(from.0, from.1, text);
        let first = (from.0 + 49.0, from.1 + 17.0);
        let Some(Do::Take(tile, lies)) = g.point(first.0, first.1, true) else { panic!("it stays") };
        c.take_new(tile, lies, first);
        for (x, y) in [first, (1300.0, 160.0)] {
            c.point(x, y, true);
            let h = c.hand().unwrap();
            assert!((h.cx() - x).abs() < 0.01 && (h.cy() - y - 10.0).abs() < 0.01, "{h:?} at {x} {y}");
        }
    }

    #[test]
    fn a_letter_while_a_tile_is_held_is_no_crash() {
        let text = &mut Text::new();
        let mut g = gallery(text);
        let i = g.items.iter().rposition(|i| i.tile.kind == Kind::Settings).unwrap();
        g.main.at = Spring::at(g.items[i].rect.y - 100.0);
        let r = g.items[i].rect.shift(g.rect.x + LEFT, g.rect.y - g.main.at.value);
        g.press(r.cx(), r.cy(), text);
        assert_eq!(g.pressed, Some(Spot::Item(i)));
        g.insert("кальк", text);
        assert_eq!(g.point(r.cx() + 20.0, r.cy(), true), None);
    }

    #[test]
    fn what_the_computer_lacks_is_not_offered() {
        let text = &mut Text::new();
        let g = gallery(text);
        assert!(!g.items.iter().any(|i| matches!(i.tile.kind, Kind::Battery | Kind::Saver)) && !g.groups.is_empty());
        assert!(g.items.iter().any(|i| i.tile.kind == Kind::Mic));
    }

    #[test]
    fn it_is_drawn_and_calms_down() {
        let text = &mut Text::new();
        let (mut g, k) = (gallery(text), 1.0);
        let win = g.window();
        let mut c = Canvas::new((win.w * k).ceil() as i32, (win.h * k).ceil() as i32);
        let mut base = Base::new(&g, &Backdrop::flat([222, 98, 27]), k);
        g.paint(&mut c, text, &mut base, k);
        let at = |c: &Canvas, x: f32, y: f32| c.px[((y + MARGIN) as i32 * c.w + (x + MARGIN) as i32) as usize];
        assert!(at(&c, 300.0, 300.0)[3] == 255 && at(&c, 1.0, 1.0)[3] < 200 && at(&c, 300.0, -30.0)[3] < 20);
        // The title of the first page is not on the second one.
        let before = c.px.clone();
        g.choose(Some(Group::Tools), text);
        g.paint(&mut c, text, &mut base, k);
        assert!(before != c.px);
        g.step(0.001);
        assert!(!g.step(0.01), "only the caret blinks");
        // After a search the old page is still there for a moment.
        g.insert("з", text);
        g.paint(&mut c, text, &mut base, k);
        assert!(base.old.is_some() && base.step(0.1) && base.step(0.2) && !base.step(0.1));
        g.close();
        run(&mut g, 0.2);
        assert!(g.gone() && g.opacity() == 0.0);
    }
}
