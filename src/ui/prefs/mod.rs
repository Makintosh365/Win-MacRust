//! The window with the settings of the menu bar, and those settings themselves. What it looks like and how it moves
//! follows scenes 203 to 217: there it is a page of the System Settings, here a window of its own.
//!
//! One pixel of that video is 1.081 points: the buttons of its window are 21.3 apart, and those are 23 points.

pub(super) mod knob;
mod paint;

use knob::Knob;
pub use paint::Base;

use super::bar::Signs;
pub use super::finder::RADIUS;
use super::motion::{Ramp, Spring};
use super::net::{Net, Via};
use super::t;
use super::time::{Clock, Date};
use crate::gfx::canvas::Rect;
use crate::gfx::text::{Text, Weight};

/// Where the menu bar hides until the pointer comes to the upper edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hide {
    Always,
    Desktop,
    #[default]
    FullScreen,
    Never,
}

impl Hide {
    /// In the order of the menu.
    pub const ALL: [Hide; 4] = [Hide::Always, Hide::Desktop, Hide::FullScreen, Hide::Never];

    pub fn on_desktop(self) -> bool {
        matches!(self, Hide::Always | Hide::Desktop)
    }

    pub fn in_full_screen(self) -> bool {
        matches!(self, Hide::Always | Hide::FullScreen)
    }

    fn name(self) -> &'static str {
        match self {
            Hide::Always => t("Всегда", "Always"),
            Hide::Desktop => t("Только на рабочем столе", "On Desktop Only"),
            Hide::FullScreen => t("Только в полном экране", "In Full Screen Only"),
            Hide::Never => t("Никогда", "Never"),
        }
    }
}

impl Date {
    const ALL: [Date; 3] = [Date::Fits, Date::Always, Date::Never];

    fn name(self) -> &'static str {
        match self {
            Date::Fits => t("Когда хватает места", "When Space Allows"),
            Date::Always => t("Всегда", "Always"),
            Date::Never => t("Никогда", "Never"),
        }
    }
}

/// Everything about the menu bar that the user can choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub hide: Hide,
    /// Whether the bar has a ground over the wallpaper.
    pub ground: bool,
    pub signs: Signs,
    pub clock: Clock,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { hide: Hide::default(), ground: false, signs: Signs::ALL, clock: Clock::default() }
    }
}

const HIDE: [(&str, Hide); 4] = [("always", Hide::Always), ("desktop", Hide::Desktop), ("fullscreen", Hide::FullScreen), ("never", Hide::Never)];
const DATE: [(&str, Date); 3] = [("always", Date::Always), ("fits", Date::Fits), ("never", Date::Never)];

fn yes(value: &str) -> Option<bool> {
    match value {
        "yes" | "1" | "true" | "да" => Some(true),
        "no" | "0" | "false" | "нет" => Some(false),
        _ => None,
    }
}

impl Prefs {
    /// Takes over a line of the settings. What makes no sense changes nothing.
    pub fn take(&mut self, key: &str, value: &str) {
        let flag = match key {
            "bar_background" => &mut self.ground,
            "bar_spotlight" => &mut self.signs.search,
            "bar_network" => &mut self.signs.network,
            "bar_battery" => &mut self.signs.battery,
            "bar_sound" => &mut self.signs.sound,
            "bar_control_center" => &mut self.signs.controls,
            "clock_weekday" => &mut self.clock.weekday,
            "clock_ampm" => &mut self.clock.ampm,
            "clock_flash" => &mut self.clock.flash,
            "clock_seconds" => &mut self.clock.seconds,
            "bar_hide" => return self.hide = HIDE.iter().find(|h| h.0 == value).map_or(self.hide, |h| h.1),
            "clock_date" => return self.clock.date = DATE.iter().find(|d| d.0 == value).map_or(self.clock.date, |d| d.1),
            "clock_style" => return self.clock.analog = value == "analog" || value != "digital" && self.clock.analog,
            "clock_24h" => return self.clock.hours24 = if value == "auto" { None } else { yes(value).or(self.clock.hours24) },
            _ => return,
        };
        *flag = yes(value).unwrap_or(*flag);
    }

    /// The same as lines: the key and the value of each.
    pub fn lines(&self) -> [(&'static str, &'static str); 14] {
        let flag = |on: bool| if on { "yes" } else { "no" };
        let (s, c) = (&self.signs, &self.clock);
        [
            ("bar_hide", HIDE.iter().find(|h| h.1 == self.hide).map_or("", |h| h.0)),
            ("bar_background", flag(self.ground)),
            ("bar_spotlight", flag(s.search)),
            ("bar_network", flag(s.network)),
            ("bar_battery", flag(s.battery)),
            ("bar_sound", flag(s.sound)),
            ("bar_control_center", flag(s.controls)),
            ("clock_date", DATE.iter().find(|d| d.1 == c.date).map_or("", |d| d.0)),
            ("clock_weekday", flag(c.weekday)),
            ("clock_style", if c.analog { "analog" } else { "digital" }),
            ("clock_24h", c.hours24.map_or("auto", flag)),
            ("clock_ampm", flag(c.ampm)),
            ("clock_flash", flag(c.flash)),
            ("clock_seconds", flag(c.seconds)),
        ]
    }

    /// The lines that are other than in `old`.
    pub fn changes(&self, old: &Prefs) -> Vec<(&'static str, &'static str)> {
        self.lines().into_iter().zip(old.lines()).filter(|(new, old)| new != old).map(|(new, _)| new).collect()
    }
}

/// What this computer has: the window says so next to the signs that have nothing to show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub battery: bool,
    pub sound: bool,
    pub net: Net,
}

// ---- where everything is, in points from the corner of the window

/// Its width, and the height of the row with the buttons and the title.
const WIDTH: f32 = 620.0;
const TITLE: f32 = 52.0;
/// The buttons of the window as in the finder: the middle of the first one, from one to the next, and their size.
const LIGHTS: (f32, f32) = (25.5, 26.0);
const LIGHT_STEP: f32 = 23.0;
const LIGHT: f32 = 14.0;
/// From the end of the window to the cards, and from the end of a card to what is in it.
const SIDE: f32 = 20.0;
const IN: f32 = 9.0;
/// From one row to the next, and by how much a card is lower than all of its rows.
const ROW: f32 = 37.0;
const TRIM: f32 = 1.3;
/// The same for the rows with the signs.
const SIGN_ROW: f32 = 42.4;
/// From a card to the middle of the title of the next one, and from there to that card.
const BEFORE: f32 = 36.8;
const AFTER: f32 = 18.5;
/// The card with the words about the signs.
const NOTE: f32 = 50.0;
const CHECK: f32 = 15.0;
/// The button at the end of a row, and the round one of a choice.
const BUTTON: f32 = 23.8;
const DISC: f32 = 17.6;

/// The sheet with the options of the clock: its width, from its end to the cards, from its upper edge to the first title, and
/// the strip with the
/// button at its lower edge.
const SHEET: f32 = 460.0;
const SHEET_SIDE: f32 = 21.0;
const SHEET_TOP: f32 = 28.0;
const SHEET_FOOT: f32 = 62.7;
const DONE: (f32, f32) = (76.0, 23.8);

/// How far the sheet is from its place, by seconds after the last frame without it: the upper edge of its button on
/// frames 21358 to 21367. It comes from above, goes too far and returns.
const DROP: [(f32, f32); 8] = [(0.0, -20.0), (0.033, -14.1), (0.067, -7.6), (0.1, -1.1), (0.133, 3.2), (0.2, 9.7), (0.267, 1.1), (0.333, 0.0)];
const APPEAR: f32 = 0.045;
const DIM: f32 = 0.20;
/// When it goes: the button is blue for a moment after it was let go, then everything rises evenly, so many points a
/// second, and a part of it is gone at once (frames 23163 to 23172).
const LINGER: f32 = 0.067;
const RISE: f32 = 176.0;
const LEAVE: (f32, f32) = (0.86, 3.25);
const CLEAR: (f32, f32) = (0.82, 4.0);

/// The bar that tells how far one has scrolled goes in this time (scene 211); the wheel has its way in the other.
const BAR_GO: f32 = 0.225;
const BAR_STAY: f32 = 0.65;
const GLIDE: f32 = 0.22;
const NOTCH: f32 = 66.0;

/// One of the two choices with a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Hide(Hide),
    Date(Date),
}

/// A sign in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Search,
    Network,
    Battery,
    Sound,
    Controls,
}

const SIGNS: [Sign; 5] = [Sign::Search, Sign::Network, Sign::Battery, Sign::Sound, Sign::Controls];

/// Something that has a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    Ground,
    Weekday,
    Hours24,
    AmPm,
    Flash,
    Seconds,
}

const SWITCHES: [Switch; 6] = [Switch::Ground, Switch::Weekday, Switch::Hours24, Switch::AmPm, Switch::Flash, Switch::Seconds];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Light(usize),
    Title,
    Hide,
    Date,
    Switch(Switch),
    Sign(Sign),
    Options,
    /// Hands or digits.
    Analog(bool),
    Done,
}

/// What the window asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Close,
    /// The title was pressed: the window goes with the pointer until that is let go.
    Grab,
    /// The menu of a choice is to open.
    Open(Menu),
    /// The settings are others now.
    Changed,
}

/// What the menu of a choice has and where it belongs: the row that is chosen lies over the button, and both end at
/// `right`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Menu {
    pub now: Choice,
    pub right: f32,
    pub middle: f32,
}

impl Menu {
    pub fn rows(&self) -> Vec<(&'static str, Choice)> {
        match self.now {
            Choice::Hide(_) => Hide::ALL.map(|h| (h.name(), Choice::Hide(h))).into(),
            Choice::Date(_) => Date::ALL.map(|d| (d.name(), Choice::Date(d))).into(),
        }
    }
}

struct Sheet {
    /// Seconds since it came, and since it was told to go.
    came: f32,
    going: Option<f32>,
}

/// How much of the sheet there is now: how far it is from its place, how solid it is and how dark it makes the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    drop: f32,
    there: f32,
    dim: f32,
}

impl Sheet {
    fn way(&self) -> Way {
        match self.going.filter(|t| *t > 0.0) {
            Some(t) => Way { drop: -RISE * t, there: (LEAVE.0 - LEAVE.1 * t).max(0.0), dim: (CLEAR.0 - CLEAR.1 * t).max(0.0) },
            None => Way { drop: through(&DROP, self.came), there: (self.came / APPEAR).min(1.0), dim: (self.came / DIM).min(1.0).powf(0.62) },
        }
    }

    fn gone(&self) -> bool {
        self.going.is_some_and(|t| t > LEAVE.0 / LEAVE.1)
    }
}

/// A smooth line through measured points.
fn through(points: &[(f32, f32)], at: f32) -> f32 {
    let last = points.len() - 1;
    let i = points.iter().rposition(|p| p.0 <= at).unwrap_or(0);
    if i >= last {
        return points[last].1;
    }
    let slope = |i: usize| {
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(last)]);
        if i == last { 0.0 } else { (b.1 - a.1) / (b.0 - a.0) }
    };
    let ((t0, a), (t1, b)) = (points[i], points[i + 1]);
    let (d, s) = (t1 - t0, ((at - t0) / (t1 - t0)).max(0.0));
    let (s2, s3) = (s * s, s * s * s);
    a * (2.0 * s3 - 3.0 * s2 + 1.0) + b * (3.0 * s2 - 2.0 * s3) + slope(i) * d * (s3 - 2.0 * s2 + s) + slope(i + 1) * d * (s3 - s2)
}

pub struct Window {
    pub prefs: Prefs,
    pub facts: Facts,
    pub dark: bool,
    /// It has the keyboard.
    active: bool,
    height: f32,
    /// The width of the button for the options and of the two styles, which follows from their words.
    words: [f32; 3],
    hover: Option<Spot>,
    pressed: Option<Spot>,
    knobs: [Knob; 6],
    /// Whose menu is open, and how much of the grey under that button is still there.
    open: Option<Spot>,
    glow: (Spot, Ramp),
    sheet: Option<Sheet>,
    scroll: Spring,
    goal: f32,
    /// How much of the bar at the side is there, and for how long nothing has moved.
    light: Ramp,
    calm: f32,
    dirty: bool,
}

impl Window {
    /// `room` is the height that there is on the display.
    pub fn new(prefs: Prefs, facts: Facts, dark: bool, room: f32, text: &mut Text) -> Window {
        let mut wide = |s: &str| text.line(s, 13.0, Weight::Regular).width.ceil();
        let mut w = Window {
            words: [wide(options()) + 20.0, wide(style(false)) + CHECK + 5.0, wide(style(true)) + CHECK + 5.0],
            prefs,
            facts,
            dark,
            active: true,
            height: 0.0,
            hover: None,
            pressed: None,
            knobs: SWITCHES.map(|s| Knob::new(is_on(&prefs, s))),
            open: None,
            glow: (Spot::Hide, Ramp::at(0.0)),
            sheet: None,
            scroll: Spring::at(0.0),
            goal: 0.0,
            light: Ramp::at(0.0),
            calm: BAR_STAY,
            dirty: true,
        };
        w.height = w.whole().ceil().min(room.max(TITLE + 3.0 * ROW).floor());
        w
    }

    pub fn size(&self) -> (f32, f32) {
        (WIDTH, self.height)
    }

    // ---- where things are

    fn general(&self) -> Rect {
        Rect::new(SIDE, TITLE + 2.0 - self.scroll.value, WIDTH - 2.0 * SIDE, 2.0 * ROW - 2.0 * TRIM)
    }

    fn note(&self) -> Rect {
        let g = self.general();
        Rect { y: g.bottom() + BEFORE + AFTER, h: NOTE, ..g }
    }

    fn list(&self) -> Rect {
        let n = self.note();
        Rect { y: n.bottom() + 12.0, h: SIGN_ROW * (SIGNS.len() + 1) as f32, ..n }
    }

    /// The height with all of it.
    fn whole(&self) -> f32 {
        self.list().bottom() + self.scroll.value + SIDE
    }

    fn most(&self) -> f32 {
        self.whole().ceil() - self.height
    }

    /// The middle of a row in the first card.
    fn row(card: Rect, i: usize) -> f32 {
        card.y - TRIM + ROW * (i as f32 + 0.5)
    }

    fn sign_row(&self, i: usize) -> f32 {
        self.list().y + SIGN_ROW * (i as f32 + 0.5)
    }

    fn sheet_rect(&self) -> Rect {
        let h = SHEET_TOP + 2.0 * AFTER + BEFORE + 7.0 * ROW - 4.0 * TRIM + 20.0 + SHEET_FOOT;
        Rect::new((WIDTH - SHEET) * 0.5, ((self.height - h) * 0.5).max(8.0).round(), SHEET, h.round())
    }

    /// The two cards on the sheet.
    fn cards(&self) -> [Rect; 2] {
        let s = self.sheet_rect();
        let first = Rect::new(s.x + SHEET_SIDE, s.y + SHEET_TOP + AFTER, s.w - 2.0 * SHEET_SIDE, 2.0 * ROW - 2.0 * TRIM);
        [first, Rect { y: first.bottom() + BEFORE + AFTER, h: 5.0 * ROW - 2.0 * TRIM, ..first }]
    }

    fn light_rect(&self, i: usize) -> Rect {
        Rect::new(LIGHTS.0 + LIGHT_STEP * i as f32 - LIGHT * 0.5, LIGHTS.1 - LIGHT * 0.5, LIGHT, LIGHT)
    }

    fn switch_rect(&self, s: Switch) -> Rect {
        let [date, time] = self.cards();
        let (card, i) = match s {
            Switch::Ground => (self.general(), 1),
            Switch::Weekday => (date, 1),
            Switch::Hours24 => (time, 1),
            Switch::AmPm => (time, 2),
            Switch::Flash => (time, 3),
            Switch::Seconds => (time, 4),
        };
        let (w, h) = knob::SIZE;
        Rect::new(card.right() - IN - w, Self::row(card, i) - h * 0.5, w, h)
    }

    /// The round button of a choice; its value stands in front of it.
    fn disc(&self, spot: Spot) -> Rect {
        let card = if spot == Spot::Hide { self.general() } else { self.cards()[0] };
        Rect::new(card.right() - IN - 2.4 - DISC, Self::row(card, 0) - DISC * 0.5, DISC, DISC)
    }

    fn check_rect(&self, i: usize) -> Rect {
        let l = self.list();
        Rect::new(l.x + 19.4 - CHECK * 0.5, self.sign_row(i + 1) - CHECK * 0.5, CHECK, CHECK)
    }

    fn options_rect(&self) -> Rect {
        let l = self.list();
        Rect::new(l.right() - IN - self.words[0], self.sign_row(0) - BUTTON * 0.5, self.words[0], BUTTON)
    }

    /// The round button in front of one of the two styles, and its words.
    fn style_rect(&self, analog: bool) -> Rect {
        let card = self.cards()[1];
        let (last, w) = (card.right() - IN - self.words[2], self.words[if analog { 2 } else { 1 }]);
        let x = if analog { last } else { last - 14.0 - w };
        Rect::new(x, Self::row(card, 0) - CHECK * 0.5, w, CHECK)
    }

    fn done_rect(&self) -> Rect {
        let s = self.sheet_rect();
        Rect::new(s.right() - 19.5 - DONE.0, s.bottom() - 18.5 - DONE.1, DONE.0, DONE.1)
    }

    // ---- what can be done

    /// Whether a switch can be used. Hands show neither a date nor seconds, and with 24 hours nobody asks for AM and PM.
    fn lives(&self, s: Switch) -> bool {
        let c = &self.prefs.clock;
        s == Switch::Ground || !c.analog && !(s == Switch::AmPm && c.is_24())
    }

    /// Whether the sheet lies over the window: then nothing under it answers.
    fn covered(&self) -> bool {
        self.sheet.is_some()
    }

    fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        let near = |r: Rect, d: f32| r.grow(d).contains(x, y);
        if let Some(s) = &self.sheet {
            if s.going.is_some() {
                return None;
            }
            let on_sheet = [Switch::Weekday, Switch::Hours24, Switch::AmPm, Switch::Flash, Switch::Seconds].into_iter().find(|s| self.lives(*s) && near(self.switch_rect(*s), 4.0));
            let style = [false, true].into_iter().find(|a| near(self.style_rect(*a), 5.0));
            return match () {
                _ if self.done_rect().contains(x, y) => Some(Spot::Done),
                _ if !self.prefs.clock.analog && self.over_choice(Spot::Date, x, y) => Some(Spot::Date),
                _ => on_sheet.map(Spot::Switch).or(style.map(Spot::Analog)),
            }
            .or((y < TITLE && !self.sheet_rect().contains(x, y)).then_some(Spot::Title));
        }
        if y < TITLE {
            return Some((0..3).find(|i| near(self.light_rect(*i), 3.0)).map_or(Spot::Title, Spot::Light));
        }
        if self.over_choice(Spot::Hide, x, y) {
            return Some(Spot::Hide);
        }
        if near(self.switch_rect(Switch::Ground), 4.0) {
            return Some(Spot::Switch(Switch::Ground));
        }
        if self.options_rect().contains(x, y) {
            return Some(Spot::Options);
        }
        // The name of a sign belongs to its box.
        SIGNS.into_iter().enumerate().find(|(i, _)| near(self.check_rect(*i), 6.0) || (y - self.sign_row(i + 1)).abs() < 10.0 && (self.list().x + 9.0..self.list().x + 200.0).contains(&x)).map(|(_, s)| Spot::Sign(s))
    }

    fn over_choice(&self, spot: Spot, x: f32, y: f32) -> bool {
        let d = self.disc(spot);
        Rect::new(d.x - 172.0, d.cy() - BUTTON * 0.5, 172.0 + DISC + 3.0, BUTTON).contains(x, y)
    }

    pub fn point(&mut self, at: Option<(f32, f32)>) {
        let hover = at.and_then(|(x, y)| self.spot(x, y));
        self.dirty |= std::mem::replace(&mut self.hover, hover) != hover;
    }

    /// Something looks different while the pointer is where it is: it has to be told when that goes.
    pub fn is_hot(&self) -> bool {
        self.pressed.is_some() || matches!(self.hover, Some(Spot::Light(_) | Spot::Hide | Spot::Date))
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed.is_some()
    }

    pub fn press(&mut self, x: f32, y: f32) -> Option<Act> {
        self.pressed = self.spot(x, y);
        self.hover = self.pressed;
        self.dirty = true;
        self.hold(true);
        (self.pressed == Some(Spot::Title)).then_some(Act::Grab)
    }

    fn hold(&mut self, held: bool) {
        let what = if let Some(Spot::Switch(s)) = self.pressed { Some(s) } else { None };
        for (k, s) in self.knobs.iter_mut().zip(SWITCHES) {
            k.held = held && what == Some(s);
        }
    }

    /// The button of the mouse was let go; without a point it was taken away, and nothing happens.
    pub fn release(&mut self, at: Option<(f32, f32)>) -> Option<Act> {
        self.hold(false);
        self.dirty = true;
        let pressed = self.pressed.take()?;
        let (x, y) = at?;
        if self.spot(x, y) != Some(pressed) {
            return None;
        }
        self.act(pressed)
    }

    fn act(&mut self, spot: Spot) -> Option<Act> {
        let (signs, clock) = (&mut self.prefs.signs, &mut self.prefs.clock);
        match spot {
            Spot::Light(0) => return Some(Act::Close),
            Spot::Light(_) | Spot::Title => return None,
            Spot::Hide | Spot::Date => return Some(Act::Open(self.open(spot))),
            Spot::Options => {
                self.sheet = Some(Sheet { came: 0.0, going: None });
                return None;
            }
            Spot::Done => {
                self.close_sheet();
                return None;
            }
            Spot::Switch(s) => {
                let on = !is_on(&self.prefs, s);
                let clock = &mut self.prefs.clock;
                match s {
                    Switch::Ground => self.prefs.ground = on,
                    Switch::Weekday => clock.weekday = on,
                    Switch::Hours24 => clock.hours24 = Some(on),
                    Switch::AmPm => clock.ampm = on,
                    Switch::Flash => clock.flash = on,
                    Switch::Seconds => clock.seconds = on,
                }
            }
            Spot::Sign(s) => {
                let on = match s {
                    Sign::Search => &mut signs.search,
                    Sign::Network => &mut signs.network,
                    Sign::Battery => &mut signs.battery,
                    Sign::Sound => &mut signs.sound,
                    Sign::Controls => &mut signs.controls,
                };
                *on = !*on;
            }
            Spot::Analog(on) if clock.analog == on => return None,
            Spot::Analog(on) => clock.analog = on,
        }
        self.follow();
        Some(Act::Changed)
    }

    /// The switches go to where the settings are.
    fn follow(&mut self) {
        for (k, s) in self.knobs.iter_mut().zip(SWITCHES) {
            k.set(is_on(&self.prefs, s));
        }
        self.dirty = true;
    }

    fn open(&mut self, spot: Spot) -> Menu {
        self.open = Some(spot);
        self.glow = (spot, Ramp::at(1.0));
        let d = self.disc(spot);
        let now = if spot == Spot::Hide { Choice::Hide(self.prefs.hide) } else { Choice::Date(self.prefs.clock.date) };
        Menu { now, right: d.right(), middle: d.cy() }
    }

    /// The menu is closed, perhaps with something chosen. Returns whether that changes anything.
    pub fn chosen(&mut self, what: Option<Choice>) -> bool {
        self.open = None;
        self.dirty = true;
        let old = self.prefs;
        match what {
            Some(Choice::Hide(h)) => self.prefs.hide = h,
            Some(Choice::Date(d)) => self.prefs.clock.date = d,
            None => {}
        }
        self.prefs != old
    }

    /// Takes the sheet away. `false` when there is none.
    pub fn close_sheet(&mut self) -> bool {
        let Some(s) = self.sheet.as_mut().filter(|s| s.going.is_none()) else { return false };
        s.going = Some(-LINGER);
        self.dirty = true;
        true
    }

    pub fn has_sheet(&self) -> bool {
        self.sheet.as_ref().is_some_and(|s| s.going.is_none())
    }

    pub fn set_active(&mut self, on: bool) {
        self.dirty |= std::mem::replace(&mut self.active, on) != on;
    }

    pub fn set_facts(&mut self, new: Facts, dark: bool) {
        self.dirty |= (self.facts, self.dark) != (new, dark);
        (self.facts, self.dark) = (new, dark);
    }

    /// Notches away from the user.
    pub fn wheel(&mut self, notches: f32) {
        if !self.covered() {
            let to = (self.goal - notches * NOTCH).clamp(0.0, self.most().max(0.0));
            if to != self.goal {
                (self.goal, self.calm) = (to, 0.0);
                // As in scene 210 the bar is there at once.
                self.light = Ramp::at(1.0);
            }
        }
    }

    /// Moves everything on. Returns whether it has to be drawn again.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut busy = std::mem::take(&mut self.dirty);
        busy = self.knobs.iter_mut().fold(busy, |b, k| k.step(dt) | b);
        if self.open != Some(self.glow.0) {
            busy |= self.glow.1.step(false, 0.12, dt);
        }
        if let Some(s) = &mut self.sheet {
            busy |= s.going.is_some() || s.came < DROP[DROP.len() - 1].0;
            s.came += dt;
            s.going = s.going.map(|t| t + dt);
            if s.gone() {
                self.sheet = None;
            }
        }
        if self.scroll.value != self.goal {
            self.scroll.step(self.goal, GLIDE, dt);
            (self.calm, busy) = (0.0, true);
        } else {
            self.calm += dt;
        }
        busy | self.light.step(self.calm < BAR_STAY && self.light.even() > 0.0, BAR_GO, dt) | (self.light.even() > 0.0)
    }

    /// The words next to a sign that has nothing to show, or what the network goes through.
    fn note_of(&self, s: Sign) -> &'static str {
        match s {
            Sign::Battery if !self.facts.battery => t("Нет аккумулятора", "No battery"),
            Sign::Sound if !self.facts.sound => t("Нет устройства", "No device"),
            Sign::Network => said(self.facts.net),
            _ => "",
        }
    }
}

fn options() -> &'static str {
    t("Параметры часов…", "Clock Options…")
}

fn style(analog: bool) -> &'static str {
    if analog { t("Аналоговые", "Analog") } else { t("Цифровые", "Digital") }
}

/// A connection in a word.
pub fn said(net: Net) -> &'static str {
    match net.via {
        Via::Nothing => t("Нет сети", "No network"),
        Via::Idle => t("Не подключено", "Not connected"),
        _ if !net.internet => t("Без интернета", "No internet"),
        Via::Cable => "Ethernet",
        Via::Wifi(_) => "Wi‑Fi",
    }
}

fn is_on(p: &Prefs, s: Switch) -> bool {
    match s {
        Switch::Ground => p.ground,
        Switch::Weekday => p.clock.weekday,
        Switch::Hours24 => p.clock.is_24(),
        Switch::AmPm => p.clock.ampm,
        Switch::Flash => p.clock.flash,
        Switch::Seconds => p.clock.seconds,
    }
}

#[cfg(test)]
mod tests;
