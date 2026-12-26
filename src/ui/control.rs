//! Control Center: single tiles of glass under the menu bar. Some of them can grow into a panel of their own, and all of
//! them can be arranged: which there are, how large and where.
//!
//! Sizes and times come from frames of macOS 26, not from taste: the grid from one that shows it at rest, the
//! movement from where the edges were in the frames after it. The tests hold both against each other.

mod brush;
mod face;
pub mod gallery;
pub mod layout;
pub mod level;
mod panel;
pub mod tiles;

use std::cell::RefCell;
use std::sync::Arc;

use super::bar::{HEIGHT as BAR, sign_of as network_sign};
use super::motion::{Ramp, Spring};
use super::net::{Net, Via};
use super::prefs::knob::{self, Knob};
use super::sign::Sign;
use super::slider::{CONTROL, Grip};
use super::time::Moment;
use super::{is_russian, t};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Text, Weight};
use brush::Brush;
use face::{BUTTONS, Button, IN_PANEL, Marks, Mood};
use layout::{COLUMNS, GAP, UNIT, rect_of, span};
pub use layout::{Layout, Placed};
use panel::Sheet;
pub use tiles::{Does, Kind, Size};

const RADIUS: f32 = UNIT * 0.5;
/// Room between the grid and the right end of the screen, and the menu bar.
const RIGHT: f32 = 14.0;
const TOP: f32 = 7.0;
/// The button under the grid: its height, how far it is from the last tile, and what stays free below it.
const PILL: f32 = 24.0;
const UNDER: f32 = 16.0;
const FOOT: f32 = 24.0;
/// A panel: a little wider than the grid, to the right as well.
const PANEL: f32 = 303.0;
const PANEL_OUT: f32 = 6.0;
const PANEL_RADIUS: f32 = 22.0;
const ROW: f32 = 32.5;
/// Middle of the first row of the panel for sound, and what comes after the middle of the last one. Without a slider
/// everything is higher.
const FIRST_ROW: f32 = 105.5;
const AFTER_ROWS: f32 = 53.0;
const NO_LEVEL: f32 = 20.0;
/// A panel does not show more than this.
pub const MOST_ROWS: usize = 8;
/// Room around everything for the shadows.
const MARGIN: f32 = 34.0;

/// Everything appears in its place, as a spring; the icons of the Dock swell just as quickly.
const SHOW: f32 = 0.21;
/// When it goes, a part of it is gone at once and the rest evenly within this time.
const HIDE: f32 = 0.20;
const HIDE_FROM: f32 = 0.82;
/// How the tile grows into the panel and back, and how the other tiles make way for it and return.
const GROW: f32 = 0.33;
const YIELD: f32 = 0.40;
const RETURN: f32 = 0.32;
const GLOW: f32 = 0.16;
/// How long the buttons to remove the tiles and the free places take to come (scene 104: within three frames of a
/// twelfth of a second), and a tile that is added or removed.
const EDIT: f32 = 0.20;
const COME: f32 = 0.16;
/// The buttons to remove: how large, and how far their middle is from the corner of the tile.
const MINUS: f32 = 10.0;
const MINUS_AT: f32 = 7.75;
/// So many rows of free places are shown below the last tile.
const FREE: usize = 2;
/// The pointer has to go this far with the button down before a tile goes with it.
const START: f32 = 4.0;
/// So far around the grid a tile in the hand still belongs to it.
const REACH: f32 = 44.0;

const ACCENT: u32 = 0x0a7aff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Speakers,
    Headphones,
    Screen,
}

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub current: bool,
    pub device: Device,
}

#[derive(Clone, Default)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub art: Option<Arc<Bitmap>>,
}

/// Whether something in a list is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Off,
    Joining,
    On,
}

/// A wireless network nearby.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub name: String,
    /// The name under which Windows knows how to join it. Without one it is Windows that asks for the password.
    pub profile: Option<String>,
    /// From 0 to 2.
    pub signal: u8,
    pub locked: bool,
    pub link: Link,
}

/// What a paired device is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    Headphones,
    Speaker,
    Mouse,
    Keyboard,
    Phone,
    Gamepad,
    #[default]
    Other,
}

/// A device that is paired over Bluetooth.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gadget {
    pub id: String,
    pub name: String,
    pub sort: Sort,
    pub link: Link,
    /// Windows lets us connect it: only what plays sound. All others come by themselves when they are used.
    pub ours: bool,
}

/// What the tiles show.
#[derive(Clone, Default)]
pub struct State {
    /// What the connection goes through: a cable takes the place of Wi-Fi on the first tile.
    pub net: Net,
    /// Whether it is on, and the network; `None` without an adapter.
    pub wifi: Option<(bool, String)>,
    pub bluetooth: Option<bool>,
    /// Who may send things to this computer; `None` is nobody.
    pub share: Option<String>,
    /// Whether notifications are held back; `None` when Windows does not say.
    pub focus: Option<bool>,
    pub dark: bool,
    /// Whether Stage Manager is on. Without this its tile is not there.
    pub stage: Option<bool>,
    /// From 0 to 1; `None` where there is nothing to turn up or down.
    pub sound: Option<f32>,
    pub display: Option<f32>,
    pub media: Option<Media>,
    pub outputs: Vec<Output>,
    /// Whether the microphone hears anything; `None` without one.
    pub mic: Option<bool>,
    /// Whether the display is warmer now; `None` when Windows does not say.
    pub night: Option<bool>,
    pub battery: Option<(f32, bool)>,
    pub saver: bool,
    /// What the open panel lists; `None` until it is known.
    pub networks: Option<Vec<Network>>,
    pub gadgets: Option<Vec<Gadget>>,
    /// Windows does not tell which networks there are.
    pub hidden: bool,
    // The rest does not come from Windows, but from Orchard itself.
    /// Seconds until the timer is over.
    pub timer: Option<f32>,
    pub now: Moment,
}

/// What a click asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// The state already shows what it is to become.
    Toggle(Kind),
    /// The page of the settings about it.
    Details(Kind),
    Run(Kind),
    Level(Kind, f32),
    Previous,
    Play,
    Next,
    Output(usize),
    /// A network of the list, or a device.
    Join(usize),
    Connect(usize),
    /// The page on which Windows can be allowed to tell the names of networks.
    Reveal,
    /// Minutes; none stops it.
    Timer(u32),
    /// The last line of a panel.
    More(Kind),
    /// The tiles are to be arranged.
    Edit,
    /// They are now: this is to be remembered.
    Arranged,
    /// Dropped on the menu bar, with the grid left as it was.
    PinToBar(Kind),
}

/// Something under the pointer that can be clicked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Disc(Kind),
    Body(Kind),
    Slider(Kind),
    Button(Button),
    Row(usize),
    /// The switch next to the title of a panel.
    Switch,
    More,
    Edit,
    // while the tiles are arranged
    Remove(Kind),
    Tile(Kind),
}

/// The glass in front of what was on the screen, and the colour that is readable on it.
pub struct Panes {
    tile: Pane,
    white: bool,
    /// The part of a slider that is not filled: a groove, darker than the glass, unless that is dark itself.
    groove: Rgba,
    /// The empty tiles, which are most of the work and only drawn again when one of them is somewhere else.
    ready: RefCell<(Vec<Rect>, Canvas)>,
    /// The same for the panel that is open.
    sheet: RefCell<(Rect, Canvas)>,
}

const SHADOW: (f32, f32, f32) = (0.20, 16.0, 5.0);

impl Panes {
    /// `behind` is a piece of the screen that begins at the pixel `at`.
    pub fn new(behind: &Backdrop, at: (f32, f32)) -> Panes {
        // On a Mac the signs stay white also in the light theme, as long as what lies behind is not bright itself.
        Panes::with(behind, at, behind.light < 0.62)
    }

    /// For signs whose colour is settled already.
    pub fn with(behind: &Backdrop, at: (f32, f32), white: bool) -> Panes {
        let groove = if behind.light < 0.16 { Rgba::WHITE.alpha(0.18) } else { Rgba::BLACK.alpha(0.20) };
        Panes { tile: Pane::new(Glass::tile(white), behind).placed(at.0, at.1), white, groove, ready: RefCell::new((Vec::new(), Canvas::new(0, 0))), sheet: RefCell::new((Rect::default(), Canvas::new(0, 0))) }
    }

    pub fn is_white(&self) -> bool {
        self.white
    }

    fn ink(&self) -> Rgba {
        if self.white { Rgba::WHITE.alpha(0.97) } else { Rgba::BLACK.alpha(0.86) }
    }

    /// One tile with its shadow, in pixels, on a canvas that lies at `origin` on the screen.
    fn plate(&self, c: &mut Canvas, r: Rect, radius: f32, origin: (f32, f32), k: f32) {
        c.shadow(r, radius, SHADOW.1 * k, SHADOW.2 * k, SHADOW.0);
        plate(c, r, radius, &self.tile, origin, k);
    }

    /// The empty panel. It is large: its rows are shared out, and as long as nothing else is on the canvas (`alone`) it is
    /// kept for the next picture.
    fn panel(&self, c: &mut Canvas, r: Rect, radius: f32, origin: (f32, f32), k: f32, alone: bool) {
        let mut kept = self.sheet.borrow_mut();
        if alone && kept.0 == r && (kept.1.w, kept.1.h) == (c.w, c.h) {
            return c.px.copy_from_slice(&kept.1.px);
        }
        let tile = &self.tile;
        c.bands(8, |band, y| {
            let from = y as f32;
            let r = r.shift(0.0, -from);
            band.shadow(r, radius, SHADOW.1 * k, SHADOW.2 * k, SHADOW.0);
            plate(band, r, radius, tile, (origin.0, origin.1 + from), k);
        });
        if alone {
            *kept = (r, Canvas { w: c.w, h: c.h, px: c.px.clone() });
        }
    }

    /// Puts empty tiles on a canvas of their size, `all` being where they are on it.
    fn lay(&self, c: &mut Canvas, all: Vec<Rect>, origin: (f32, f32), k: f32) {
        let mut ready = self.ready.borrow_mut();
        if ready.0 != all || (ready.1.w, ready.1.h) != (c.w, c.h) {
            let mut new = Canvas::new(c.w, c.h);
            // While tiles move this is done for every frame: the rows are shared out.
            let tile = &self.tile;
            new.bands(8, |band, y| {
                let (from, high) = (y as f32, band.h as f32);
                // Between adjacent tiles the darker shadow wins. Adding the two makes seams.
                for r in all.iter().map(|r| r.shift(0.0, -from)) {
                    band.shadow_max(r, RADIUS.min(r.h * 0.5 / k) * k, SHADOW.1 * k, SHADOW.2 * k, SHADOW.0);
                }
                for r in all.iter().map(|r| r.shift(0.0, -from)).filter(|r| r.bottom() > 0.0 && r.y < high) {
                    plate(band, r, RADIUS * k, tile, (origin.0, origin.1 + from), k);
                }
            });
            *ready = (all, new);
        }
        c.px.copy_from_slice(&ready.1.px);
    }
}

/// A place and how far the left, upper, right and lower edge still are from it. Small numbers settle, while those of a
/// place far out on a large display are too coarse for a spring to come to rest.
#[derive(Clone, Copy)]
struct Drift {
    goal: Rect,
    off: [Spring; 4],
}

fn edges(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.right(), r.bottom()]
}

impl Drift {
    fn at(goal: Rect) -> Drift {
        Drift { goal, off: [Spring::at(0.0); 4] }
    }

    fn rect(&self) -> Rect {
        let g = edges(self.goal);
        let [x, y, right, bottom] = std::array::from_fn(|i| g[i] + self.off[i].value);
        Rect::new(x, y, right - x, bottom - y)
    }

    /// Sends it somewhere else, from where it is and with the speed that it has.
    fn aim(&mut self, goal: Rect) {
        let (old, new) = (edges(self.goal), edges(goal));
        (0..4).for_each(|i| self.off[i].value += old[i] - new[i]);
        self.goal = goal;
    }

    /// Returns whether it still moves.
    fn step(&mut self, response: f32, dt: f32) -> bool {
        // All of them, not only the first one that moves.
        let mut busy = false;
        for s in self.off.iter_mut().filter(|s| s.value != 0.0) {
            busy |= s.step(0.0, response, dt);
        }
        busy
    }
}

struct Tile {
    kind: Kind,
    size: Size,
    place: Drift,
    /// 1 while the pointer is on it.
    glow: Spring,
    /// How much of it is there: a new one comes and a removed one goes.
    there: Ramp,
    going: bool,
}

impl Tile {
    fn new(kind: Kind, size: Size, goal: Rect, there: f32) -> Tile {
        Tile { kind, size, place: Drift::at(goal), glow: Spring::at(0.0), there: Ramp::at(there), going: false }
    }

    fn rect(&self) -> Rect {
        self.place.rect()
    }

    /// Where it belongs, wherever it is now.
    fn goal(&self) -> Rect {
        self.place.goal
    }

    fn is_solid(&self) -> bool {
        !self.going && self.there.even() >= 1.0
    }
}

/// Where a tile in the hand is going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Held,
    /// Let go over the grid: it flies to its place.
    Home,
    /// Let go somewhere else, and it was not on the grid before.
    Away,
}

/// A tile in the hand, taken from the grid or from the gallery.
struct Carried {
    tile: Placed,
    /// From its corner to the pointer.
    grab: (f32, f32),
    place: Drift,
    way: Way,
    there: Ramp,
    /// The arrangement before it was taken.
    before: Layout,
    /// Whether it was on the grid then.
    old: bool,
}

pub struct Center {
    state: State,
    layout: Layout,
    /// Right end and top of the grid.
    right: f32,
    top: f32,
    screen: (f32, f32),
    tiles: Vec<Tile>,
    more: Rect,
    /// Only one of the panels, with its left end here: that is what a sign in the menu bar opens.
    alone: Option<f32>,
    shown: Spring,
    /// Seconds since it was told to go, and how much of it was there then.
    closing: Option<(f32, f32)>,
    /// The tile that has grown into its panel, or was the last one to do so.
    unfolded: Kind,
    expanded: bool,
    /// 0 is the tile, 1 the panel.
    page: Spring,
    /// How much of the other tiles is there.
    others: Spring,
    rows: Spring,
    knob: Knob,
    hover: Option<Spot>,
    pressed: Option<Spot>,
    /// The slider in the hand, and how far from the middle of its knob that was taken.
    drag: Option<(Kind, f32)>,
    /// How much of its knob is glass, and the one that was held last.
    grip: (Kind, Grip),
    editing: bool,
    edit: Ramp,
    /// Where the button went down on a tile that may be taken from there.
    from: (f32, f32),
    carried: Option<Carried>,
    /// A tile that draws attention to itself: it was asked for and is there already.
    wink: Option<(Kind, f32)>,
    dirty: bool,
}

impl Center {
    pub fn new(state: State, layout: Layout, screen: (f32, f32)) -> Center {
        let mut c = Center {
            layout,
            right: screen.0 - RIGHT,
            top: BAR + TOP,
            screen,
            tiles: Vec::new(),
            more: Rect::default(),
            alone: None,
            shown: Spring::at(0.0),
            closing: None,
            unfolded: Kind::Sound,
            expanded: false,
            page: Spring::at(0.0),
            others: Spring::at(1.0),
            rows: Spring::at(1.0),
            knob: Knob::new(false),
            hover: None,
            pressed: None,
            drag: None,
            grip: (Kind::Sound, Grip::STILL),
            editing: false,
            edit: Ramp::at(0.0),
            from: (0.0, 0.0),
            carried: None,
            wink: None,
            dirty: true,
            state,
        };
        c.arrange(false);
        c
    }

    /// Only the panel of a tile, under a sign of the menu bar that starts at `x`.
    pub fn panel_of(kind: Kind, state: State, screen: (f32, f32), x: f32) -> Center {
        let last = screen.0 - RIGHT + PANEL_OUT - PANEL;
        let mut c = Center { alone: Some(x.min(last).max(6.0)), page: Spring::at(1.0), others: Spring::at(0.0), ..Center::new(state, Layout(Vec::new()), screen) };
        c.unfold(kind);
        c
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The panel that is open: what it lists has to be looked for.
    pub fn open_panel(&self) -> Option<Kind> {
        (self.expanded && self.closing.is_none()).then_some(self.unfolded)
    }

    /// Takes over news, but not for what the user is just changing.
    pub fn set_state(&mut self, new: State) {
        let row = if let Some(Spot::Row(i)) = self.pressed { Some((i, self.about(i))) } else { None };
        let old = std::mem::replace(&mut self.state, new);
        // The line that was pressed is about something else now: letting go there means nothing.
        if row.is_some_and(|(i, was)| self.about(i) != was) {
            self.pressed = None;
        }
        match self.drag.map(|d| d.0) {
            Some(Kind::Sound) => self.state.sound = old.sound,
            Some(Kind::Display) => self.state.display = old.display,
            _ => {}
        }
        (self.state.timer, self.state.now) = (old.timer, old.now);
        self.arrange(false);
        self.dirty = true;
    }

    /// The glass is another one: everything has to be drawn anew.
    pub fn refresh(&mut self) {
        self.dirty = true;
    }

    /// What Orchard itself knows: the time, and how long the timer still runs.
    pub fn set_clock(&mut self, now: Moment, timer: Option<f32>) {
        let same = |a: Option<f32>, b: Option<f32>| a.map(f32::ceil) == b.map(f32::ceil);
        let minute = |m: Moment| Moment { second: 0, ..m };
        self.dirty |= minute(now) != minute(self.state.now) || !same(timer, self.state.timer);
        (self.state.now, self.state.timer) = (now, timer);
    }

    // ---- the grid

    /// The left end of the grid.
    pub fn left(&self) -> f32 {
        self.right - span(COLUMNS)
    }

    /// How many rows of tiles the display has room for.
    fn most_rows(&self) -> usize {
        (((self.screen.1 - self.top - UNDER - PILL - FOOT + GAP) / (UNIT + GAP)).floor() as usize).clamp(4, 16)
    }

    fn on_grid(&self, r: Rect) -> Rect {
        r.shift(self.left(), self.top)
    }

    /// Whether a tile is shown at all: one that says that there is no adapter is, but not a slider for nothing.
    fn is_seen(state: &State, kind: Kind) -> bool {
        !matches!(kind, Kind::Sound | Kind::Display | Kind::Mic | Kind::Battery | Kind::Saver | Kind::Stage) || kind.is_there(state)
    }

    /// Finds the places of all tiles. With `slowly` new ones appear, and those that are gone fade away.
    fn arrange(&mut self, slowly: bool) {
        let state = &self.state;
        let all = self.layout.pack(self.most_rows(), |k| Center::is_seen(state, k));
        let last = all.iter().map(|s| s.2 + s.0.size.cells().1).max().unwrap_or(0);
        let mut old = std::mem::take(&mut self.tiles);
        for spot in &all {
            let (goal, kind) = (self.on_grid(rect_of(spot)), spot.0.kind);
            let known = old.iter().position(|t| t.kind == kind && !t.going).map(|i| old.swap_remove(i));
            self.tiles.push(match known {
                Some(mut t) => {
                    t.place.aim(goal);
                    Tile { size: spot.0.size, ..t }
                }
                None => Tile::new(kind, spot.0.size, goal, if slowly { 0.0 } else { 1.0 }),
            });
        }
        if slowly {
            self.tiles.extend(old.into_iter().map(|t| Tile { going: true, ..t }));
        } else {
            self.tiles.extend(old.into_iter().filter(|t| t.going));
        }
        // Both hold their words with 11 points on each side (scene 102).
        let w = if is_russian() { 220.0 } else { 93.0 };
        let end = self.on_grid(Rect::new(0.0, 0.0, span(COLUMNS), span(last)));
        self.more = Rect::new(end.cx() - w * 0.5, end.bottom() + UNDER, w, PILL);
    }

    fn find(&self, kind: Kind) -> Option<&Tile> {
        self.tiles.iter().find(|t| t.kind == kind && !t.going)
    }

    /// Screen coordinates of the active part of a tile, also during its opening animation.
    pub fn tile_rect(&self, kind: Kind) -> Option<Rect> {
        self.find(kind).map(Tile::goal)
    }

    /// The cells without a tile that are shown while the tiles are arranged.
    fn free(&self) -> Vec<Rect> {
        let in_hand = self.carried.as_ref().map(|c| c.tile.kind);
        let state = &self.state;
        let all = self.layout.pack(self.most_rows(), |k| Center::is_seen(state, k));
        let last = all.iter().map(|s| s.2 + s.0.size.cells().1).max().unwrap_or(0);
        let mut taken = vec![[false; COLUMNS]; (last + FREE).min(self.most_rows())];
        for (p, column, row) in all.iter().filter(|s| Some(s.0.kind) != in_hand) {
            let (w, h) = p.size.cells();
            taken[*row..*row + h].iter_mut().for_each(|r| r[*column..*column + w].fill(true));
        }
        let cell = |r: usize, c: usize| Rect::new(c as f32 * (UNIT + GAP), r as f32 * (UNIT + GAP), UNIT, UNIT);
        let free = taken.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter(|(_, t)| !**t).map(move |(c, _)| (r, c)));
        free.map(|(r, c)| self.on_grid(cell(r, c))).collect()
    }

    // ---- the panels

    fn unfold(&mut self, kind: Kind) {
        (self.unfolded, self.expanded) = (kind, true);
        let sheet = self.state.sheet(kind);
        (self.rows, self.knob) = (Spring::at(sheet.rows.len() as f32), Knob::new(sheet.switch == Some(true)));
        self.dirty = true;
    }

    fn sheet(&self) -> Sheet<'_> {
        self.state.sheet(self.unfolded)
    }

    /// What a line of the panel is about, wherever it stands in the list.
    fn about(&self, row: usize) -> Option<String> {
        let act = self.sheet().rows.get(row)?.act?;
        Some(match act {
            Act::Join(i) => self.state.networks.as_ref()?.get(i)?.name.clone(),
            Act::Connect(i) => self.state.gadgets.as_ref()?.get(i)?.id.clone(),
            Act::Output(i) => self.state.outputs.get(i)?.id.clone(),
            act => format!("{act:?}"),
        })
    }

    /// How much higher everything below the title is in a panel without a slider.
    fn lift(&self) -> f32 {
        if self.unfolded == Kind::Sound || self.unfolded == Kind::Display && self.state.display.is_some() { 0.0 } else { NO_LEVEL }
    }

    /// Where the panel ends up.
    fn panel_goal(&self) -> Rect {
        let x = self.alone.unwrap_or(self.right + PANEL_OUT - PANEL);
        Rect::new(x, self.top - 1.0, PANEL, FIRST_ROW - self.lift() + (self.rows.value - 1.0) * ROW + AFTER_ROWS)
    }

    /// Where the panel, or the tile that becomes it, is now.
    fn panel(&self) -> Rect {
        let to = self.panel_goal();
        let Some(from) = self.find(self.unfolded).map(Tile::rect) else { return to };
        let mix = |a: f32, b: f32| a + (b - a) * self.page.value;
        let (left, top, right, bottom) = (mix(from.x, to.x), mix(from.y, to.y), mix(from.right(), to.right()), mix(from.bottom(), to.bottom()));
        Rect::new(left, top, right - left, bottom - top)
    }

    fn row_middle(&self, i: usize) -> f32 {
        self.panel().y + FIRST_ROW - self.lift() + i as f32 * ROW
    }

    /// The switch next to the title of a panel.
    fn switch_rect(&self) -> Rect {
        let (r, (w, h)) = (self.panel(), knob::SIZE);
        Rect::new(r.right() - 14.0 - w, r.y + IN_PANEL.title.1 - h * 0.5, w, h)
    }

    /// Where the parts of the slider of a tile are now, and the tile or the panel they are on.
    fn marks(&self, kind: Kind) -> Option<(Marks, Rect)> {
        let small = self.find(kind).and_then(|t| Some((Marks::of(kind, t.size)?, t.rect())));
        if kind != self.unfolded || self.page.value <= 0.0 {
            return small;
        }
        let p = self.page.value;
        Some((small.map_or(IN_PANEL, |(m, _)| m.mix(IN_PANEL, p)), self.panel()))
    }

    /// Ends and height of the track of a slider.
    fn track(&self, kind: Kind) -> Option<(f32, f32, f32)> {
        self.marks(kind).map(|(m, r)| m.track(r))
    }

    /// The part of the screen that can ever be needed while this is open.
    pub fn reach(&self) -> Rect {
        let h = self.top + span(self.most_rows()) + UNDER + PILL + FOOT;
        let w = self.content();
        Rect { h: h.min(self.screen.1).ceil().max(w.bottom()) - w.y, ..w }
    }

    /// The same without the free places.
    fn content(&self) -> Rect {
        let left = (self.right + PANEL_OUT - PANEL).min(self.alone.unwrap_or(f32::MAX)) - MARGIN;
        let tallest = FIRST_ROW + (MOST_ROWS - 1) as f32 * ROW + AFTER_ROWS;
        let bottom = self.more.bottom().max(self.top + tallest) + MARGIN;
        let (x, y) = (left.max(0.0).floor(), BAR);
        Rect::new(x, y, self.screen.0 - x, bottom.min(self.screen.1).ceil() - y)
    }

    /// The part of the screen the window has to cover. It is larger while the tiles are arranged.
    pub fn window(&self) -> Rect {
        if self.edit.even() > 0.0 || self.editing { self.reach() } else { self.content() }
    }

    /// Whether a point is on a tile or the panel, and not between them.
    pub fn inside(&self, x: f32, y: f32) -> bool {
        if self.expanded {
            return self.panel().contains(x, y);
        }
        if self.editing {
            // Between two tiles nobody means the desktop.
            return self.carried.is_some() || self.region().grow(8.0).contains(x, y);
        }
        self.more.contains(x, y) || self.tiles.iter().any(|t| t.goal().contains(x, y))
    }

    /// All rows of the grid, with the free ones.
    fn region(&self) -> Rect {
        let last = self.tiles.iter().filter(|t| !t.going).map(|t| t.goal().bottom()).fold(self.top, f32::max);
        let most = self.top + span(self.most_rows());
        let bottom = (last + FREE as f32 * (UNIT + GAP)).min(most);
        Rect::new(self.left(), self.top, span(COLUMNS), bottom - self.top)
    }

    fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        let on_track = |kind: Kind| self.track(kind).is_some_and(|(a, b, h)| x >= a - 16.0 && x <= b + 20.0 && (y - h).abs() <= 12.0);
        if self.expanded {
            let r = self.panel();
            if !r.contains(x, y) {
                return None;
            }
            let sheet = self.sheet();
            if sheet.level && on_track(self.unfolded) {
                return Some(Spot::Slider(self.unfolded));
            }
            if sheet.switch.is_some() && self.switch_rect().grow(5.0).contains(x, y) {
                return Some(Spot::Switch);
            }
            if y > r.bottom() - 33.0 {
                return Some(Spot::More);
            }
            let i = (0..sheet.rows.len()).find(|&i| (y - self.row_middle(i)).abs() <= ROW * 0.5)?;
            return sheet.rows[i].act.map(|_| Spot::Row(i));
        }
        let mut all = self.tiles.iter().filter(|t| !t.going);
        if self.editing {
            let near = |t: &&Tile| (x - t.goal().x - MINUS_AT).hypot(y - t.goal().y - MINUS_AT) <= MINUS + 2.0;
            let minus = self.tiles.iter().filter(|t| !t.going).find(near).map(|t| Spot::Remove(t.kind));
            return minus.or_else(|| all.find(|t| t.goal().contains(x, y)).map(|t| Spot::Tile(t.kind)));
        }
        if self.more.contains(x, y) {
            return Some(Spot::Edit);
        }
        let t = all.find(|t| t.goal().contains(x, y))?;
        let (dx, dy, kind) = (x - t.goal().x, y - t.goal().y, t.kind);
        Some(match (kind.about().does, t.size) {
            (Does::Switch, Size::Small) => Spot::Disc(kind),
            (Does::Switch, _) if dx < 53.0 && dy < 53.0 + if t.size == Size::Wide { UNIT } else { 0.0 } => Spot::Disc(kind),
            (Does::Level, Size::Wide | Size::Long) if on_track(kind) => Spot::Slider(kind),
            _ if kind == Kind::Media => match t.size {
                Size::Square => Spot::Button(BUTTONS.iter().find(|b| dy > 94.0 && (dx - b.0).abs() <= 18.0)?.1),
                Size::Wide if dx < 100.0 => return None,
                _ => Spot::Button(Button::Play),
            },
            _ => Spot::Body(kind),
        })
    }

    // ---- what the hand does

    fn level_mut(&mut self, kind: Kind) -> &mut Option<f32> {
        if kind == Kind::Display { &mut self.state.display } else { &mut self.state.sound }
    }

    fn set_level(&mut self, kind: Kind, to: f32) -> Option<Act> {
        let to = to.clamp(0.0, 1.0);
        let level = self.level_mut(kind).as_mut()?;
        if (*level - to).abs() < 0.0005 {
            return None;
        }
        *level = to;
        self.dirty = true;
        Some(Act::Level(kind, to))
    }

    fn slide(&mut self, kind: Kind, x: f32) -> Option<Act> {
        let (a, b, _) = self.track(kind)?;
        self.set_level(kind, CONTROL.value((a, b), x))
    }

    /// Follows the pointer, `held` being its left button. A slider follows it also off the tile, and so does a tile.
    pub fn point(&mut self, x: f32, y: f32, held: bool) -> Option<Act> {
        if let Some((kind, off)) = self.drag {
            if held {
                return self.slide(kind, x - off);
            }
            self.drag = None;
            self.dirty = true;
        }
        if self.carried.as_ref().is_some_and(|c| c.way == Way::Held) {
            if held {
                self.carry(x, y);
                return None;
            }
            return self.drop_at(x, y);
        }
        if let Some(Spot::Tile(kind)) = self.pressed
            && held
            && (x - self.from.0).hypot(y - self.from.1) > START
        {
            self.pressed = None;
            self.take(kind, self.from);
            self.carry(x, y);
            return None;
        }
        let at = if self.closing.is_some() { None } else { self.spot(x, y) };
        self.dirty |= at != self.hover;
        self.hover = at;
        None
    }

    pub fn press(&mut self, x: f32, y: f32) -> Option<Act> {
        self.pressed = self.spot(x, y);
        (self.dirty, self.from) = (true, (x, y));
        self.knob.held = self.pressed == Some(Spot::Switch);
        if let Some(Spot::Slider(kind)) = self.pressed {
            let (a, b, _) = self.track(kind)?;
            let off = CONTROL.taken((a, b), (*self.level_mut(kind))?, x);
            if self.grip.0 != kind {
                self.grip = (kind, Grip::STILL);
            }
            self.drag = Some((kind, off));
            return self.slide(kind, x - off);
        }
        None
    }

    pub fn release(&mut self, x: f32, y: f32) -> Option<Act> {
        self.dirty = true;
        self.knob.held = false;
        if self.carried.as_ref().is_some_and(|c| c.way == Way::Held) {
            return self.drop_at(x, y);
        }
        let spot = self.pressed.take().filter(|p| self.spot(x, y) == Some(*p))?;
        match spot {
            Spot::Disc(kind) => self.switch(kind),
            Spot::Body(kind) if self.state.unfolds(kind) => {
                self.unfold(kind);
                None
            }
            Spot::Body(kind) => match kind.about().does {
                Does::Press => Some(Act::Run(kind)),
                Does::Switch if !self.state.leads(kind) => self.switch(kind),
                _ => Some(Act::Details(kind)),
            },
            Spot::Slider(_) | Spot::Tile(_) => None,
            Spot::Button(Button::Previous) => Some(Act::Previous),
            Spot::Button(Button::Play) => {
                let m = self.state.media.as_mut()?;
                m.playing = !m.playing;
                Some(Act::Play)
            }
            Spot::Button(Button::Next) => Some(Act::Next),
            Spot::Row(i) => {
                let act = self.sheet().rows.get(i)?.act?;
                self.choose(act)
            }
            Spot::Switch => self.switch(self.unfolded),
            Spot::More => Some(Act::More(self.unfolded)),
            Spot::Edit => Some(Act::Edit),
            Spot::Remove(kind) => self.remove(kind).then_some(Act::Arranged),
        }
    }

    /// Switches something. What cannot be switched from here leads to where it can.
    fn switch(&mut self, kind: Kind) -> Option<Act> {
        if self.state.flip(kind) {
            if self.expanded && self.unfolded == kind {
                self.knob.set(self.state.on(kind) == Some(true));
            }
            return Some(Act::Toggle(kind));
        }
        if self.state.unfolds(kind) {
            self.unfold(kind);
            return None;
        }
        Some(Act::Details(kind))
    }

    /// A line of a panel was chosen: what it leads to is shown at once.
    fn choose(&mut self, act: Act) -> Option<Act> {
        match act {
            Act::Output(i) => self.state.outputs.iter_mut().enumerate().for_each(|(n, o)| o.current = n == i),
            Act::Join(i) => {
                let n = self.state.networks.as_mut()?.get_mut(i)?;
                match n.link {
                    Link::On | Link::Joining => return None,
                    Link::Off if n.profile.is_some() => n.link = Link::Joining,
                    Link::Off => {}
                }
            }
            Act::Connect(i) => {
                let g = self.state.gadgets.as_mut()?.get_mut(i)?;
                match g.link {
                    Link::Joining => return None,
                    _ if g.ours => g.link = Link::Joining,
                    _ => {}
                }
            }
            Act::Toggle(kind) => {
                self.state.flip(kind);
            }
            // The panel has done what it is for.
            Act::Timer(_) => {
                self.collapse();
            }
            _ => {}
        }
        Some(act)
    }

    /// The mouse wheel over a slider's tile, in notches.
    pub fn wheel(&mut self, x: f32, y: f32, notches: i32) -> Option<Act> {
        if self.editing {
            return None;
        }
        let kind = if self.expanded {
            (self.sheet().level && self.panel().contains(x, y)).then_some(self.unfolded)?
        } else {
            self.tiles.iter().find(|t| !t.going && t.goal().contains(x, y)).map(|t| t.kind).filter(|k| k.about().does == Does::Level)?
        };
        let now = (*self.level_mut(kind))?;
        self.set_level(kind, now + notches as f32 / 16.0)
    }

    /// Takes the panel back into its tile. `false` when there is none to go back to.
    pub fn collapse(&mut self) -> bool {
        let back = self.expanded && self.alone.is_none();
        self.expanded &= !back;
        self.dirty |= back;
        back
    }

    // ---- arranging the tiles

    pub fn is_editing(&self) -> bool {
        self.editing
    }

    pub fn set_editing(&mut self, on: bool) {
        self.let_go(true);
        (self.editing, self.pressed, self.hover, self.dirty) = (on, None, None, true);
    }

    /// The tile at a point and its size, for the menu that opens there.
    pub fn tile_at(&self, x: f32, y: f32) -> Option<Placed> {
        self.tiles.iter().find(|t| self.editing && !t.going && t.goal().contains(x, y)).map(|t| Placed { kind: t.kind, size: t.size })
    }

    fn state_is_seen(&self) -> impl Fn(Kind) -> bool + Copy + use<'_> {
        let state = &self.state;
        move |k| Center::is_seen(state, k)
    }

    /// Whether there is room for one more.
    pub fn has_room(&self, tile: Placed) -> bool {
        self.layout.fits(tile, self.most_rows(), self.state_is_seen())
    }

    /// Adds a tile at the end. One that is there already only draws attention to itself.
    pub fn add(&mut self, tile: Placed) -> bool {
        self.dirty = true;
        if self.layout.has(tile.kind) {
            self.wink = Some((tile.kind, 1.0));
            return false;
        }
        if !self.has_room(tile) {
            return false;
        }
        self.layout.add(tile);
        self.arrange(true);
        true
    }

    pub fn remove(&mut self, kind: Kind) -> bool {
        let there = self.layout.has(kind);
        self.layout.remove(kind);
        self.arrange(true);
        self.dirty = true;
        there
    }

    /// Gives a tile another size, if there is room for that.
    pub fn resize(&mut self, kind: Kind, size: Size) -> bool {
        let mut new = self.layout.clone();
        new.resize(kind, size);
        let rows = self.most_rows();
        let count = |l: &Layout| l.pack(rows, self.state_is_seen()).len();
        if new == self.layout || count(&new) < count(&self.layout) {
            return false;
        }
        self.layout = new;
        self.arrange(true);
        self.dirty = true;
        true
    }

    fn take(&mut self, kind: Kind, at: (f32, f32)) {
        let Some(t) = self.find(kind) else { return };
        let (r, tile) = (t.rect(), Placed { kind, size: t.size });
        self.pick(tile, r, at, true);
    }

    /// Takes a tile that lies at `r` in the gallery into the hand.
    pub fn take_new(&mut self, tile: Placed, r: Rect, at: (f32, f32)) {
        // In its usual size, with the pointer at the same part of it.
        let (w, h) = tile.size.cells();
        let (w, h) = (span(w), span(h));
        let r = Rect::new(at.0 - (at.0 - r.x) / r.w * w, at.1 - (at.1 - r.y) / r.h * h, w, h);
        self.pick(tile, r, at, false);
    }

    fn pick(&mut self, tile: Placed, r: Rect, at: (f32, f32), old: bool) {
        self.carried = Some(Carried { tile, grab: (at.0 - r.x, at.1 - r.y), place: Drift::at(r), way: Way::Held, there: Ramp::at(1.0), before: self.layout.clone(), old });
        (self.hover, self.pressed, self.dirty) = (None, None, true);
    }

    fn carry(&mut self, x: f32, y: f32) {
        let Some(c) = &mut self.carried else { return };
        let (w, h) = c.tile.size.cells();
        let r = Rect::new(x - c.grab.0, y - c.grab.1, span(w), span(h));
        if c.place.goal == r {
            return;
        }
        c.place = Drift::at(r);
        let (tile, old, corner) = (c.tile, c.old, (self.left(), self.top));
        self.dirty = true;
        let over = self.region().grow(REACH).contains(r.cx(), r.cy());
        let rows = self.most_rows();
        let mut layout = self.layout.clone();
        let moved = if over {
            layout.bring(tile, (r.cx() - corner.0, r.cy() - corner.1), rows, self.state_is_seen())
        } else {
            let there = !old && layout.has(tile.kind);
            layout.remove(if there { tile.kind } else { return });
            there
        };
        // Nothing falls out of a grid that is full.
        let count = |l: &Layout| l.pack(rows, self.state_is_seen()).len();
        if moved && (over && count(&layout) < count(&self.layout) + usize::from(!self.layout.has(tile.kind))) {
            return;
        }
        if moved {
            self.layout = layout;
            self.arrange(true);
        }
    }

    fn bar_target(&self, x: f32, y: f32) -> Option<Kind> {
        let c = self.carried.as_ref().filter(|c| c.way == Way::Held)?;
        if !self.editing || !(0.0..self.screen.0).contains(&x) || !(0.0..BAR).contains(&y) {
            return None;
        }
        let kind = c.tile.kind;
        matches!(kind, Kind::Wifi | Kind::Sound | Kind::Search | Kind::Battery).then_some(kind)
    }

    fn drop_at(&mut self, x: f32, y: f32) -> Option<Act> {
        if let Some(kind) = self.bar_target(x, y) {
            // Moving through the grid may have displaced several other tiles.
            self.let_go(true);
            return Some(Act::PinToBar(kind));
        }
        self.let_go(false)
    }

    /// Lets go of the tile in the hand; with `cancel` everything is as it was before. Returns whether that is a new
    /// arrangement to remember.
    pub fn let_go(&mut self, cancel: bool) -> Option<Act> {
        let c = self.carried.as_mut().filter(|c| c.way == Way::Held)?;
        if cancel {
            self.layout = c.before.clone();
        }
        c.way = if self.layout.has(c.tile.kind) { Way::Home } else { Way::Away };
        let new = self.layout != c.before;
        self.arrange(true);
        self.dirty = true;
        new.then_some(Act::Arranged)
    }

    pub fn is_carrying(&self) -> bool {
        self.carried.as_ref().is_some_and(|c| c.way == Way::Held)
    }

    /// The part of the screen that the tile in the hand needs, with its shadow.
    pub fn hand(&self) -> Option<Rect> {
        self.carried.as_ref().map(|c| c.place.rect().grow(SHADOW.1 * 1.5 + SHADOW.2 + 4.0))
    }

    /// Draws the tile in the hand on a canvas that begins at this point.
    pub fn paint_hand(&self, c: &mut Canvas, text: &mut Text, panes: &Panes, origin: (f32, f32), k: f32) {
        c.clear();
        let Some(h) = &self.carried else { return };
        let (r, mut b) = (h.place.rect(), Brush::new(c, text, panes, origin, k));
        b.plate(panes, r, RADIUS);
        face::paint(&mut b, &self.state, h.tile.kind, h.tile.size, r, &Mood::CALM);
        if self.bar_target(r.x + h.grab.0, r.y + h.grab.1).is_some() {
            let (x, y) = (r.right() - 9.0, r.bottom() - 7.0);
            let disc = Rect::new(x - 10.0, y - 10.0, 20.0, 20.0);
            b.fill(disc, 10.0, Rgba::hex(0x20b654));
            b.stroke(disc, 10.0, 1.5, Rgba::WHITE);
            b.mark(tiles::Mark::Thin(Sign::Plus), x, y, 0.9, Rgba::WHITE);
        }
        c.fade(h.there.value());
    }

    // ---- time

    pub fn close(&mut self) {
        self.let_go(true);
        self.closing = Some((0.0, self.shown.value));
        (self.drag, self.pressed, self.hover) = (None, None, None);
    }

    pub fn gone(&self) -> bool {
        self.closing.is_some_and(|c| c.0 >= HIDE)
    }

    fn opacity(&self) -> f32 {
        self.closing.map_or(self.shown.value, |(t, from)| if t > 0.0 { from * HIDE_FROM * (1.0 - t / HIDE).max(0.0) } else { from })
    }

    /// Moves everything on. Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut busy = std::mem::take(&mut self.dirty);
        match &mut self.closing {
            Some(c) => {
                c.0 += dt;
                busy = true;
            }
            None => busy |= self.shown.step(1.0, SHOW, dt),
        }
        busy |= self.page.step(if self.expanded { 1.0 } else { 0.0 }, GROW, dt);
        let others = if self.expanded { (0.0, YIELD) } else { (1.0, RETURN) };
        busy |= self.others.step(others.0, others.1, dt);
        if self.page.value > 0.0 {
            let (rows, on) = (self.sheet().rows.len() as f32, self.sheet().switch == Some(true));
            busy |= self.rows.step(rows, GROW, dt);
            self.knob.set(on);
            busy |= self.knob.step(dt);
        }
        busy |= self.edit.step(self.editing, EDIT, dt);
        busy |= self.grip.1.step(self.drag.is_some(), dt);
        let on = match self.hover {
            Some(Spot::Disc(k) | Spot::Body(k) | Spot::Slider(k)) => Some(k),
            _ => None,
        };
        let on = self.drag.map(|d| d.0).or(on);
        for t in &mut self.tiles {
            busy |= t.glow.step(if on == Some(t.kind) { 1.0 } else { 0.0 }, GLOW, dt);
            busy |= t.there.step(!t.going, COME, dt);
            if !t.going {
                busy |= t.place.step(RETURN, dt);
            }
        }
        self.tiles.retain(|t| !t.going || t.there.even() > 0.0);
        if let Some((_, left)) = &mut self.wink {
            *left -= dt / 0.45;
            busy = true;
            if *left <= 0.0 {
                self.wink = None;
            }
        }
        let goal = self.carried.as_ref().and_then(|c| self.find(c.tile.kind)).map(|t| t.goal());
        if let Some(c) = &mut self.carried {
            let done = match (c.way, goal) {
                (Way::Held, _) => false,
                (Way::Home, Some(goal)) => {
                    c.place.aim(goal);
                    !c.place.step(RETURN * 0.8, dt)
                }
                _ => !c.there.step(false, COME, dt),
            };
            busy |= c.way != Way::Held;
            if done {
                // From here on it is one of the others again.
                let kind = c.tile.kind;
                self.carried = None;
                self.tiles.iter_mut().filter(|t| t.kind == kind).for_each(|t| (t.place, t.there) = (Drift::at(t.goal()), Ramp::at(1.0)));
            }
        }
        busy
    }

    // ---- drawing

    fn mood(&self, t: &Tile) -> Mood {
        let down = if let Some(Spot::Button(b)) = self.pressed { Some(b) } else { None };
        Mood { glow: t.glow.value, grip: if self.grip.0 == t.kind { self.grip.1 } else { Grip::STILL }, down }
    }

    /// Draws everything on a canvas that covers `window()` at `k` pixels per point.
    pub fn paint(&self, c: &mut Canvas, text: &mut Text, panes: &Panes, k: f32) {
        let win = self.window();
        let mut b = Brush::new(c, text, panes, (win.x, win.y), k);
        // Only a tile that grows is a thing of its own.
        let grows = (self.page.value > 0.0).then_some(self.unfolded);
        if self.alone.is_some() || self.others.value <= 0.004 {
            b.c.clear();
        } else {
            self.paint_grid(&mut b, panes, grows);
            b.c.fade(self.others.value);
        }
        if grows.is_some() {
            self.paint_panel(&mut b, panes);
        }
        b.c.fade(self.opacity());
        if self.editing && self.closing.is_none() {
            // A click between two tiles would reach the window behind, and that would come to the front.
            let region = b.px(self.region());
            b.c.catch_clicks(region);
        }
    }

    fn paint_grid(&self, b: &mut Brush, panes: &Panes, grows: Option<Kind>) {
        let (edit, ink) = (self.edit.value(), b.ink);
        let in_hand = self.carried.as_ref().map(|c| c.tile.kind);
        let here = || self.tiles.iter().filter(|t| Some(t.kind) != grows && Some(t.kind) != in_hand);
        let pill = (edit <= 0.0).then_some(self.more);
        let still = here().filter(|t| t.is_solid()).map(Tile::rect).chain(pill).map(|r| b.px(r)).collect();
        panes.lay(b.c, still, (b.origin.0 * b.k, b.origin.1 * b.k), b.k);
        if edit > 0.0 {
            let place = if panes.white { Rgba::WHITE.alpha(0.17 * edit) } else { Rgba::BLACK.alpha(0.10 * edit) };
            for r in self.free() {
                let (r, radius) = (b.px(r), RADIUS * b.k);
                brush::under(b.c, r, radius, place);
            }
        }
        for t in here().filter(|t| t.is_solid()) {
            self.paint_tile(b, t);
        }
        for t in here().filter(|t| !t.is_solid()) {
            let r = t.rect();
            b.apart(r.grow(SHADOW.1 * 1.5 + SHADOW.2), t.there.value(), |b| {
                b.plate(panes, r, RADIUS);
                self.paint_tile(b, t);
            });
        }
        if edit < 1.0 {
            let r = self.more;
            let hot = self.hover == Some(Spot::Edit);
            let words = |b: &mut Brush| {
                if hot {
                    b.fill(r, PILL * 0.5, ink.alpha(0.12));
                }
                b.centered(t("Изменить элементы управления", "Edit Controls"), 12.5, Weight::Medium, r.cx(), r.cy(), r.w - 14.0, ink.alpha(0.86));
            };
            if edit <= 0.0 {
                words(b);
            } else {
                b.apart(r.grow(SHADOW.1 * 1.5 + SHADOW.2), 1.0 - edit, |b| {
                    b.plate(panes, r, PILL * 0.5);
                    words(b);
                });
            }
        }
        if edit > 0.0 {
            for t in here().filter(|t| !t.going) {
                let (x, y) = (t.rect().x + MINUS_AT, t.rect().y + MINUS_AT);
                let (hot, there) = (self.hover == Some(Spot::Remove(t.kind)), edit * t.there.value());
                b.fill(Rect::new(x - MINUS, y - MINUS, 2.0 * MINUS, 2.0 * MINUS), MINUS, Rgba::hex(0xe4edf5).alpha(there * if hot { 0.94 } else { 0.74 }));
                b.mark(tiles::Mark::Thin(Sign::Minus), x, y, 0.80, Rgba::hex(0x1c2733).alpha(0.88 * there));
            }
        }
    }

    fn paint_tile(&self, b: &mut Brush, t: &Tile) {
        let (r, ink, mood) = (t.rect(), b.ink, self.mood(t));
        if mood.glow > 0.01 && t.kind != Kind::Media {
            b.fill(r, RADIUS, ink.alpha(0.07 * mood.glow));
        }
        face::paint(b, &self.state, t.kind, t.size, r, &mood);
        if let Some((_, left)) = self.wink.filter(|w| w.0 == t.kind) {
            b.fill(r, RADIUS, ink.alpha(0.34 * left * left));
        }
    }

    /// The tile and the panel it becomes are one and the same thing.
    fn paint_panel(&self, b: &mut Brush, panes: &Panes) {
        let (r, p, ink) = (self.panel(), self.page.value.clamp(0.0, 1.0), b.ink);
        let radius = RADIUS + (PANEL_RADIUS - RADIUS) * p;
        let (area, k) = (b.px(r), b.k);
        let alone = p >= 1.0 && (self.alone.is_some() || self.others.value <= 0.004);
        panes.panel(b.c, area, radius * k, (b.origin.0 * k, b.origin.1 * k), k, alone);
        let tile = self.find(self.unfolded);
        let mood = tile.map_or(Mood { glow: 0.0, grip: self.grip.1, down: None }, |t| self.mood(t));
        if p < 0.99 && mood.glow > 0.01 {
            b.fill(r, radius, ink.alpha(0.07 * mood.glow * (1.0 - p)));
        }
        let (sheet, small) = (self.sheet(), tile.and_then(|t| Some((Marks::of(t.kind, t.size)?, t.size))));
        // What only the tile has is gone before what only the panel has is there.
        let (before, after) = ((1.0 - 2.5 * p).max(0.0), ((p - 0.25) / 0.75).max(0.0));
        if sheet.level {
            let m = small.map_or(IN_PANEL, |(m, _)| m.mix(IN_PANEL, p));
            b.there = if small.is_some() { 1.0 } else { after };
            face::level(b, &self.state, self.unfolded, m, r, &Mood { glow: mood.glow.max(p), ..mood });
            if let Some((_, size)) = small {
                b.there = 1.0 - p;
                face::beside(b, &self.state, self.unfolded, size, r, &mood);
            }
        }
        if let Some(t) = tile.filter(|_| small.is_none() && before > 0.0) {
            b.there = before;
            face::paint(b, &self.state, t.kind, t.size, Rect::new(r.x, r.y, t.rect().w, t.rect().h), &mood);
        }
        b.there = 1.0;
        if p < 0.02 {
            return;
        }
        if !sheet.level {
            b.left(sheet.title, 13.0, Weight::SemiBold, r.x + IN_PANEL.title.0, r.y + IN_PANEL.title.1, 200.0, ink.alpha(after));
        }
        if sheet.switch.is_some() && after > 0.0 {
            let track = self.switch_rect().shift(-b.origin.0, -b.origin.1);
            self.knob.paint(b.c, track, (b.groove.alpha(1.3 * after), Rgba::hex(ACCENT).alpha(after)), after, b.k);
        }
        // The last line keeps to the lower edge while the panel grows; the rows come out from behind it.
        let up = self.lift();
        let line = |b: &mut Brush, y: f32| {
            let h = (1.0 / b.k).max(0.67);
            b.fill(Rect::new(r.x + 14.0, y, r.w - 28.0, h), 0.0, ink.alpha(0.16 * p));
        };
        line(b, r.y + 61.0 - up);
        let end_of_rows = r.bottom() - 33.0;
        let room = |middle: f32| ((end_of_rows - middle - 6.0) / 10.0).clamp(0.0, 1.0) * p;
        b.left(sheet.head, 12.0, Weight::SemiBold, r.x + 14.0, r.y + 78.0 - up, 200.0, ink.alpha(0.72 * room(r.y + 78.0 - up)));
        for (i, row) in sheet.rows.iter().enumerate() {
            let (y, there) = (self.row_middle(i), room(self.row_middle(i)));
            if there <= 0.0 {
                continue;
            }
            if self.hover == Some(Spot::Row(i)) {
                b.fill(Rect::new(r.x + 5.0, y - 14.5, r.w - 10.0, 29.0), 9.0, ink.alpha(0.12 * there));
            }
            b.there = there;
            if row.act.is_none() {
                b.left(&row.name, 13.0, Weight::Regular, r.x + 14.0, y, r.w - 28.0, ink.alpha(0.6));
                b.there = 1.0;
                continue;
            }
            b.disc(r.x + 26.5, y, 13.2, row.on, row.mark, row.scale);
            let mut end = r.right() - 14.0;
            if row.locked {
                b.mark(tiles::Mark::Thin(Sign::Lock), end - 5.0, y, 0.66, ink.alpha(0.72));
                end -= 16.0;
            }
            if !row.note.is_empty() {
                end -= b.right(&row.note, 11.0, end, y, 110.0, ink.alpha(0.6)) + 8.0;
            }
            b.left(&row.name, 13.0, Weight::Regular, r.x + 48.0, y, end - r.x - 48.0, ink);
            b.there = 1.0;
        }
        line(b, r.bottom() - 33.0);
        if self.hover == Some(Spot::More) {
            b.fill(Rect::new(r.x + 5.0, r.bottom() - 28.5, r.w - 10.0, 24.0), 9.0, ink.alpha(0.12 * p));
        }
        b.left(sheet.foot, 13.0, Weight::Regular, r.x + 14.0, r.bottom() - 16.5, r.w - 28.0, ink.alpha(p));
    }
}

#[cfg(test)]
mod tests;
