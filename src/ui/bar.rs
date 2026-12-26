//! The menu bar along the top of the screen.

use std::sync::Arc;

use super::glyph::Glyph;
use super::lights::{self, Lights};
use super::motion::{Ramp, Spring};
use super::net::{Net, Via};
use super::time::{self, Clock, Date, Face, Moment};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::glass::{Backdrop, Glass, Pane, plate};
use crate::gfx::text::{Line, Text, Weight};

pub const HEIGHT: f32 = 26.0;
const TEXT: f32 = 13.0;
/// The buttons for the window in front, as on the small titles of a Mac: how large, and from one to the next (scene 146:
/// 24 and 40 pixels with two to a point).
const LIGHT: f32 = 12.0;
const LIGHT_STEP: f32 = 20.0;
/// How long the signs take to make room for a new one and to close the gap of one that is gone: a spring of 12.2 radians
/// a second in both ways, from where they are on the frames of scenes 208 and 209.
const ROOM: f32 = std::f32::consts::TAU / 12.2;
/// A new sign waits until there is some room, and then comes evenly. One that goes is gone within a frame of the
/// recording, before the others have moved.
const WAIT: f32 = 0.09;
const COME: f32 = 0.38;
const GO: f32 = 0.035;
/// The ground of the bar is there from one frame of scene 206 to the next.
const PAPER: f32 = 0.04;
/// How long the titles of a program take to come in place of the fixed ones, when it was slow to name them.
const TURN: f32 = 0.12;
/// The title for those that have no room.
const MORE: &str = "»";

/// What can be clicked on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Logo,
    Close,
    Minimize,
    Zoom,
    App,
    File,
    Edit,
    View,
    /// Only the finder has it.
    Go,
    Window,
    Help,
    /// One of the titles that the program in front has given itself.
    Own(u8),
    /// All those that have no room.
    More,
    Volume,
    Battery,
    Network,
    Search,
    Controls,
    Clock,
}

impl Part {
    /// Which of the three buttons for the window in front it is.
    pub fn light(self) -> Option<usize> {
        [Part::Close, Part::Minimize, Part::Zoom].iter().position(|p| *p == self)
    }

    /// Whether it opens a menu; the others act at once.
    pub fn has_menu(self) -> bool {
        matches!(self, Part::Logo | Part::App | Part::File | Part::Edit | Part::View | Part::Go | Part::Window | Part::Help | Part::Own(_) | Part::More)
    }
}

/// A title that the program in front has given its menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub text: String,
    /// A menu opens from it. Without one a click does something at once.
    pub opens: bool,
    /// It can be read and nothing more.
    pub dead: bool,
}

/// Which signs the user wants to see on the right. One without its device is not there in any case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signs {
    pub search: bool,
    pub network: bool,
    pub battery: bool,
    pub sound: bool,
    pub controls: bool,
}

impl Signs {
    pub const ALL: Signs = Signs { search: true, network: true, battery: true, sound: true, controls: true };
}

#[derive(Clone, Default, PartialEq)]
pub struct Status {
    pub app: String,
    pub now: Moment,
    /// Charge from 0 to 1 and whether it is charging; `None` without a battery.
    pub battery: Option<(f32, bool)>,
    /// `None` until it is known.
    pub net: Option<Net>,
    /// `None` without a sound output, `Some(None)` when it is muted.
    pub volume: Option<Option<u8>>,
}

/// The place of one sign on the right, whether there is a sign in it or not.
struct Slot {
    part: Part,
    width: f32,
    on: bool,
    /// How much of its place the others leave it.
    room: Spring,
    /// Seconds since it was told to come, and how much of it is there.
    since: f32,
    there: f32,
}

impl Slot {
    /// Returns whether it moved.
    fn step(&mut self, dt: f32) -> bool {
        let want = if self.on { 1.0 } else { 0.0 };
        if self.room.value == want && self.there == want {
            return false;
        }
        self.room.step(want, ROOM, dt);
        self.since = if self.on { self.since + dt } else { 0.0 };
        self.there = if self.on { self.there.max(((self.since - WAIT) / COME).min(1.0)) } else { (self.there - dt / GO).max(0.0) };
        true
    }
}

pub struct Bar {
    pub status: Status,
    /// What the user wants to see.
    pub signs: Signs,
    pub clock: Clock,
    /// Whether it has a ground of its own over the wallpaper, and that: the wallpaper without its pattern.
    pub grounded: bool,
    pub paper: Option<Arc<Canvas>>,
    ground: Ramp,
    pub width: f32,
    /// White text, for a dark picture behind the bar.
    pub light_text: bool,
    /// How much of a ground of its own it stands on, from 0 to 1: over a window in full screen there is no wallpaper.
    pub strip: f32,
    /// The colour of that ground.
    pub dark: bool,
    pub logo: Option<Arc<Bitmap>>,
    /// The part whose menu is open.
    pub open: Option<Part>,
    /// Orchard's own finder is in front: its menus have one more title.
    pub go: bool,
    /// The titles of the program in front, in place of the fixed ones. Empty when it does not name any.
    own: Vec<Title>,
    /// All titles after the name of the program, and how many of them have room.
    titles: Vec<(Part, String)>,
    fit: usize,
    /// The ones that were there before, where they were, and how far the new ones have taken their place.
    before: Vec<(Rect, String)>,
    turn: Ramp,
    /// What the buttons can do for the window in front; `None` leaves them out.
    pub lights: Option<Lights>,
    /// The pointer is on one of them, and the one that is held down.
    hot: bool,
    down: Option<usize>,
    /// A part that was just clicked, lit for a moment.
    flash: Option<(Part, Spring)>,
    parts: Vec<(Part, Rect)>,
    /// From the right to the left, next to the clock.
    slots: Vec<Slot>,
    /// Where the menus end and how wide the clock is, what it shows, and whether the date had room.
    end: f32,
    clock_width: f32,
    face: Face,
    dated: bool,
}

impl Bar {
    pub fn new(width: f32) -> Bar {
        let slot = |part| Slot { part, width: 0.0, on: false, room: Spring::at(0.0), since: 0.0, there: 0.0 };
        Bar {
            status: Status::default(),
            signs: Signs::ALL,
            clock: Clock::default(),
            grounded: false,
            paper: None,
            ground: Ramp::at(0.0),
            width,
            light_text: true,
            strip: 0.0,
            dark: true,
            logo: None,
            open: None,
            go: false,
            own: Vec::new(),
            titles: Vec::new(),
            fit: 0,
            before: Vec::new(),
            turn: Ramp::at(1.0),
            lights: None,
            hot: false,
            down: None,
            flash: None,
            parts: Vec::new(),
            slots: [Part::Controls, Part::Search, Part::Network, Part::Battery, Part::Volume].map(slot).into(),
            end: 0.0,
            clock_width: 0.0,
            face: Face::Dial(0, 0),
            dated: true,
        }
    }

    /// Works out where everything is. To be called when the status or the width changed.
    pub fn arrange(&mut self, text: &mut Text) {
        let mut parts: Vec<(Part, Rect)> = Vec::new();
        let end = |parts: &Vec<(Part, Rect)>| parts.last().map_or(8.0, |p| p.1.right());
        let left = |parts: &mut Vec<(Part, Rect)>, part: Part, w: f32| parts.push((part, Rect::new(end(parts), 0.0, w, HEIGHT)));
        left(&mut parts, Part::Logo, 36.0);
        if self.lights.is_some() {
            [Part::Close, Part::Minimize, Part::Zoom].into_iter().for_each(|p| left(&mut parts, p, LIGHT_STEP));
        }
        let app = text.line_within(&self.status.app, TEXT, Weight::Bold, 260.0).width;
        left(&mut parts, Part::App, app + 20.0);
        let begin = end(&parts);
        self.titles = self.all_titles();
        let wide: Vec<f32> = self.titles.iter().map(|(_, name)| text.line_within(name, TEXT, Weight::Medium, 260.0).width + 20.0).collect();
        let all: f32 = wide.iter().sum();
        for i in 0..self.slots.len() {
            let part = self.slots[i].part;
            self.slots[i].on = self.is_wanted(part);
            self.slots[i].width = match (part, self.status.battery) {
                (Part::Controls | Part::Network, _) => 34.0,
                (Part::Search, _) => 32.0,
                (Part::Battery, Some((charge, _))) => text.line(&percent(charge), 12.0, Weight::Medium).width + 26.0 + 5.0 + 16.0,
                // Without a battery the gap still has to close.
                (Part::Battery, None) => self.slots[i].width,
                _ => 35.0,
            };
        }
        let wanted: f32 = self.slots.iter().filter(|s| s.on).map(|s| s.width).sum();
        let mut clock = |date: bool| match self.clock.face(self.status.now, date) {
            Face::Dial(..) => time::DIAL + 20.0,
            Face::Digits(s, _) => self.pieces(&s).iter().map(|p| self.figures(text, p, 1.0).width).sum::<f32>() + 20.0,
        };
        let room = self.width - 6.0 - 10.0 - begin;
        let dated = match self.clock.date {
            Date::Always => true,
            Date::Fits => clock(true) + wanted + all <= room,
            Date::Never => false,
        };
        self.clock_width = clock(dated);
        // Where there is no room for all titles, the last ones go into one.
        let (space, more) = (room - self.clock_width - wanted, text.line(MORE, TEXT, Weight::Medium).width + 20.0);
        let fits = |n: &usize| wide[..*n].iter().sum::<f32>() + more <= space;
        self.fit = if all <= space { wide.len() } else { (0..wide.len()).rev().find(fits).unwrap_or(0) };
        self.titles[..self.fit].iter().zip(&wide).for_each(|(t, w)| left(&mut parts, t.0, *w));
        if self.fit < wide.len() {
            left(&mut parts, Part::More, more);
        }
        self.end = end(&parts);
        self.parts = parts;
        (self.dated, self.face) = (dated, self.clock.face(self.status.now, dated));
        // On a very narrow screen the signs make way for what is left of the menus.
        let mut left = self.width - 6.0 - 10.0 - self.end - self.clock_width;
        for s in self.slots.iter_mut().filter(|s| s.on) {
            left -= s.width;
            s.on = left > 0.0;
        }
        self.place_signs();
    }

    /// Every title after the name of the program, whether it has room or not. A program with titles of its own gets the
    /// menu with its windows as well, before the one for help, as every program on a Mac has it.
    fn all_titles(&self) -> Vec<(Part, String)> {
        if self.own.is_empty() {
            return titles().into_iter().filter(|t| t.0 != Part::Go || self.go).map(|t| (t.0, t.1.into())).collect();
        }
        let mut all: Vec<(Part, String)> = self.own.iter().take(100).enumerate().map(|(i, t)| (Part::Own(i as u8), t.text.clone())).collect();
        let is = |t: &str, names: &[&str]| names.iter().any(|n| t.to_lowercase() == *n);
        if !all.iter().any(|t| is(&t.1, &["окно", "окна", "window", "windows"])) {
            let helps = all.last().is_some_and(|t| is(&t.1, &["справка", "помощь", "help", "?"]));
            all.insert(all.len() - helps as usize, (Part::Window, super::t("Окно", "Window").into()));
        }
        all
    }

    /// The titles of the program in front, or none for the fixed ones. If it took it a while to name them, they come
    /// `softly`. Returns whether they are others than before.
    pub fn set_own(&mut self, own: Vec<Title>, softly: bool, text: &mut Text) -> bool {
        if self.own == own {
            return false;
        }
        let shown = |b: &Bar| b.parts.iter().filter_map(|(p, r)| Some((*r, b.title(*p)?.to_string()))).collect();
        self.before = if softly { shown(self) } else { Vec::new() };
        self.turn = Ramp::at(if softly { 0.0 } else { 1.0 });
        self.own = own;
        self.arrange(text);
        true
    }

    /// What is written on the title of a menu.
    fn title(&self, part: Part) -> Option<&str> {
        if part == Part::More {
            return Some(MORE);
        }
        self.titles.iter().find(|t| t.0 == part).map(|t| t.1.as_str())
    }

    /// The titles that are behind the last one.
    pub fn hidden(&self) -> &[(Part, String)] {
        &self.titles[self.fit.min(self.titles.len())..]
    }

    /// Whether a menu opens from a part. A program can have titles that do something at once, or nothing now.
    pub fn opens(&self, part: Part) -> bool {
        match part {
            Part::Own(i) => self.own.get(i as usize).is_some_and(|t| t.opens && !t.dead),
            _ => part.has_menu(),
        }
    }

    fn is_wanted(&self, part: Part) -> bool {
        match part {
            Part::Controls => self.signs.controls,
            Part::Search => self.signs.search,
            Part::Network => self.signs.network && self.status.net.is_some(),
            Part::Battery => self.signs.battery && self.status.battery.is_some(),
            _ => self.signs.sound && self.status.volume.is_some(),
        }
    }

    /// Puts the clock and the signs where they are now. The right end of each stays with its neighbour.
    fn place_signs(&mut self) {
        let mine = |p: Part| p == Part::Clock || self.slots.iter().any(|s| s.part == p);
        let mut parts = std::mem::take(&mut self.parts);
        parts.retain(|p| !mine(p.0));
        let mut x = self.width - 6.0;
        if x - self.clock_width > self.end + 10.0 {
            parts.push((Part::Clock, Rect::new(x - self.clock_width, 0.0, self.clock_width, HEIGHT)));
        }
        x -= self.clock_width;
        for s in &self.slots {
            if s.on || s.there > 0.0 {
                parts.push((s.part, Rect::new(x - s.width, 0.0, s.width, HEIGHT)));
            }
            x -= s.width * s.room.value;
        }
        self.parts = parts;
    }

    /// Everything is where it belongs at once, for the first time that it is known what there is.
    pub fn settle(&mut self) {
        for s in &mut self.slots {
            let there = if s.on { 1.0 } else { 0.0 };
            (s.room, s.there, s.since) = (Spring::at(there), there, there * (WAIT + COME));
        }
        self.ground = Ramp::at(if self.grounded { 1.0 } else { 0.0 });
        self.place_signs();
    }

    /// Another moment has come. Returns whether that can be seen.
    pub fn tick(&mut self, now: Moment, text: &mut Text) -> bool {
        self.status.now = now;
        let new = self.clock.face(now, self.dated) != self.face;
        if new {
            self.arrange(text);
        }
        new
    }

    /// The text of the clock in one piece, or cut at its colons when those come and go: the rest must not move then.
    fn pieces<'a>(&self, s: &'a str) -> Vec<&'a str> {
        if !self.clock.flash {
            return vec![s];
        }
        let mut all: Vec<&str> = s.split(':').flat_map(|p| [":", p]).collect();
        all.remove(0);
        all
    }

    fn figures(&self, text: &mut Text, s: &str, k: f32) -> std::rc::Rc<Line> {
        if self.clock.seconds { text.figures(s, TEXT * k, Weight::Medium) } else { text.line(s, TEXT * k, Weight::Medium) }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<(Part, Rect)> {
        // Not one that is about to go.
        let there = |p: Part| self.slots.iter().all(|s| s.part != p || s.on);
        self.parts.iter().find(|(p, r)| r.contains(x, y) && there(*p)).copied()
    }

    /// The pointer is there, or not on the bar at all. Returns whether the buttons look different now.
    pub fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        let hot = at.and_then(|(x, y)| self.hit(x, y)).is_some_and(|(p, _)| p.light().is_some());
        std::mem::replace(&mut self.hot, hot) != hot
    }

    pub fn is_hot(&self) -> bool {
        self.hot || self.down.is_some()
    }

    /// Holds one of the buttons down, if it can do anything, or lets go of it. Returns the one that was down.
    pub fn press(&mut self, part: Option<Part>) -> Option<Part> {
        let alive = |i: &usize| self.lights.is_some_and(|l| l.alive(*i));
        let next = part.and_then(Part::light).filter(alive);
        std::mem::replace(&mut self.down, next).map(|i| [Part::Close, Part::Minimize, Part::Zoom][i])
    }

    /// Where a part is.
    pub fn place(&self, part: Part) -> Option<Rect> {
        self.parts.iter().find(|p| p.0 == part).map(|p| p.1)
    }

    /// The round button itself, in its place.
    pub fn light_rect(&self, part: Part) -> Option<Rect> {
        self.place(part).map(|r| Rect::new(r.cx() - LIGHT * 0.5, r.cy() - LIGHT * 0.5, LIGHT, LIGHT))
    }

    pub fn flash(&mut self, part: Part) {
        self.flash = Some((part, Spring::at(1.0)));
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut busy = self.flash.as_mut().is_some_and(|(_, s)| s.step(0.0, 0.45, dt));
        if !busy {
            self.flash = None;
        }
        if self.slots.iter_mut().fold(false, |b, s| s.step(dt) | b) {
            self.place_signs();
            busy = true;
        }
        busy | self.ground.step(self.grounded, PAPER, dt) | self.turn.step(true, TURN, dt)
    }

    pub fn paint(&self, c: &mut Canvas, text: &mut Text, k: f32) {
        c.clear();
        if let Some(p) = self.paper.as_ref().filter(|p| self.ground.even() > 0.0 && p.px.len() == c.px.len()) {
            c.px.copy_from_slice(&p.px);
            c.fade(self.ground.even());
        }
        let on = |light: bool, white: f32, black: f32| if light { Rgba::WHITE.alpha(white) } else { Rgba::BLACK.alpha(black) };
        let (mut ink, mut lift) = (on(self.light_text, 0.97, 0.84), on(self.light_text, 0.24, 0.13));
        if self.strip > 0.0 {
            c.fill(Rect::new(0.0, 0.0, c.w as f32, c.h as f32), 0.0, ground(self.dark).alpha(self.strip));
            (ink, lift) = (ink.mix(on(self.dark, 0.97, 0.84), self.strip), lift.mix(on(self.dark, 0.24, 0.10), self.strip));
            if !self.dark {
                let line = (k * 0.5).round().max(1.0);
                c.fill(Rect::new(0.0, c.h as f32 - line, c.w as f32, line), 0.0, Rgba::BLACK.alpha(0.12 * self.strip));
            }
        }
        let write = |c: &mut Canvas, text: &mut Text, line: &Line, x: f32, cy: f32, there: f32| {
            if self.light_text && self.strip < 0.5 {
                // White letters keep a trace of a shadow: the wallpaper may be light right under them.
                for (dy, a) in [(1.0, 0.16), (2.0, 0.07)] {
                    text.draw_centered(c, line, x, cy + dy * k.round().max(1.0) * 0.75, Rgba::BLACK.alpha(a * there));
                }
            }
            text.draw_centered(c, line, x, cy, ink.alpha(there));
        };
        let soft = |c: &mut Canvas, text: &mut Text, s: &str, size: f32, w: Weight, x: f32, cy: f32, there: f32| {
            let line = text.line_within(s, size * k, w, 260.0 * k);
            write(c, text, &line, x, cy, there);
        };
        // First the old ones go and then the new ones come: one over the other nobody could read either.
        let (old, new) = ((1.0 - 2.0 * self.turn.even()).max(0.0), (2.0 * self.turn.even() - 1.0).max(0.0));
        for (r, name) in self.before.iter().filter(|_| old > 0.0) {
            // One that stays where it was does not change at all.
            if !self.parts.iter().any(|(p, now)| now.x == r.x && self.title(*p) == Some(name)) {
                soft(c, text, name, TEXT, Weight::Medium, (r.x + 10.0) * k, r.cy() * k, old);
            }
        }
        for &(part, r) in &self.parts {
            let p = r.scale(k);
            let there = self.slots.iter().find(|s| s.part == part).map_or(1.0, |s| s.there);
            let glow = if self.open == Some(part) { 1.0 } else { self.flash.filter(|f| f.0 == part).map_or(0.0, |f| f.1.value) };
            if glow > 0.01 {
                let r = Rect::new(p.x + 1.0 * k, p.y + 2.0 * k, p.w - 2.0 * k, p.h - 4.0 * k);
                c.fill(r, r.h * 0.5, lift.alpha(glow));
            }
            let (cx, cy) = (p.cx(), p.cy());
            match part {
                Part::Logo => match &self.logo {
                    Some(b) => {
                        let (w, h) = (b.full().w as f32, b.full().h as f32);
                        let s = 16.0 * k / w.max(h);
                        c.image(Rect::new(cx - w * s * 0.5, cy - h * s * 0.5, w * s, h * s), b, 1.0, 0.0);
                    }
                    None => Glyph::Logo.draw(c, cx, cy - 0.5 * k, k, ink),
                },
                Part::Close | Part::Minimize | Part::Zoom => {
                    let (i, all) = (part.light().unwrap_or(0), self.lights.unwrap_or_default());
                    let r = Rect::new(cx - LIGHT * 0.5 * k, cy - LIGHT * 0.5 * k, LIGHT * k, LIGHT * k);
                    // One that can do nothing is grey, and all are while there is no window.
                    if !all.alive(i) {
                        c.fill(r, r.w * 0.5, ink.alpha(if ink.0 > 0.5 { 0.34 } else { 0.26 }));
                        continue;
                    }
                    c.fill(r, r.w * 0.5, lights::colour(i, self.down == Some(i)));
                    if self.hot {
                        lights::sign(i, all.full).draw(c, r.cx(), r.cy(), k * 0.80, Rgba::BLACK.alpha(0.62));
                    }
                }
                Part::App => soft(c, text, &self.status.app, TEXT, Weight::Bold, p.x + 10.0 * k, cy, 1.0),
                Part::Clock => match &self.face {
                    Face::Dial(hour, minute) => time::dial(c, cx, cy, k, (*hour, *minute), ink),
                    Face::Digits(s, colons) => {
                        let mut x = p.x + 10.0 * k;
                        for piece in self.pieces(s) {
                            let line = self.figures(text, piece, k);
                            if piece != ":" || *colons {
                                write(c, text, &line, x, cy, 1.0);
                            }
                            x += line.width;
                        }
                    }
                },
                Part::Search => Glyph::Search.draw(c, cx, cy, k, ink.alpha(there)),
                Part::Controls => Glyph::Controls.draw(c, cx, cy, k, ink.alpha(there)),
                Part::Network => {
                    if let Some(net) = self.status.net {
                        sign_of(net).draw(c, cx, cy - 0.5 * k, k, ink.alpha(there));
                    }
                }
                Part::Volume => Glyph::Volume(self.status.volume.flatten()).draw(c, cx, cy, k, ink.alpha(there)),
                Part::Battery => {
                    let (charge, charging) = self.status.battery.unwrap_or((1.0, false));
                    soft(c, text, &percent(charge), 12.0, Weight::Medium, p.x + 8.0 * k, cy, there);
                    let low = charge <= 0.10 && !charging;
                    let color = if low { Rgba::hex(0xff453a) } else { ink };
                    Glyph::Battery(charge, charging).draw(c, p.right() - (8.0 + 13.0) * k, cy, k, color.alpha(there));
                }
                _ => {
                    if let Some(name) = self.title(part) {
                        let dead = matches!(part, Part::Own(i) if self.own.get(i as usize).is_none_or(|t| t.dead));
                        let stays = self.before.iter().any(|b| b.0.x == r.x && b.1 == name);
                        let there = if stays { 1.0 } else { new } * if dead { 0.4 } else { 1.0 };
                        soft(c, text, name, TEXT, Weight::Medium, p.x + 10.0 * k, cy, there);
                    }
                }
            }
        }
        // The empty middle belongs to the bar too.
        c.catch_clicks(Rect::new(0.0, 0.0, c.w as f32, HEIGHT * k));
    }
}

/// The ground of the bar in full screen: black as on the frames. In light colours there is none on any of them.
pub fn ground(dark: bool) -> Rgba {
    Rgba::hex(if dark { 0x000000 } else { 0xf6f6f8 })
}

/// The sign for a connection, in the menu bar and in Control Center.
pub fn sign_of(net: Net) -> Glyph {
    match (net.via, net.internet) {
        (Via::Cable, online) => Glyph::Wired(online),
        (Via::Wifi(level), true) => Glyph::Wifi(Some(level)),
        (Via::Wifi(level), false) => Glyph::WifiLost(level),
        (Via::Idle, _) => Glyph::Wifi(None),
        (Via::Nothing, _) => Glyph::Unwired,
    }
}

/// The ground for `Bar::paper`, `w` pixels wide: what lies behind the bar without its pattern and a trace lighter, as in
/// scene 206. In dark colours there is none on any frame; there it is a trace darker.
pub fn paper(behind: &Backdrop, dark: bool, w: i32, k: f32) -> Canvas {
    let plain = Glass { bend: 0.0, depth: 1.0, saturation: 1.0, range: (0.0, 1.0), body: 0.0, limit: 1.0, rim: 0.0, shadow: 0.0, shadow_blur: 0.0, shadow_y: 0.0 };
    let mut c = Canvas::new(w, (HEIGHT * k).round() as i32);
    // Larger than the canvas, so that nothing is seen of its edges.
    let whole = Rect::new(-40.0, -40.0, c.w as f32 + 80.0, c.h as f32 + 80.0);
    plate(&mut c, whole, 1.0, &Pane::new(plain, behind), (0.0, 0.0), k);
    c.fill(whole, 0.0, if dark { Rgba::BLACK.alpha(0.10) } else { Rgba::WHITE.alpha(0.06) });
    c
}

fn percent(charge: f32) -> String {
    format!("{} %", (charge * 100.0).round() as i32)
}

fn titles() -> [(Part, &'static str); 6] {
    use super::t;
    [
        (Part::File, t("Файл", "File")),
        (Part::Edit, t("Правка", "Edit")),
        (Part::View, t("Вид", "View")),
        (Part::Go, t("Переход", "Go")),
        (Part::Window, t("Окно", "Window")),
        (Part::Help, t("Справка", "Help")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Moment = Moment { weekday: 4, day: 24, month: 12, hour: 17, minute: 5, second: 0 };
    const CABLE: Net = Net { via: Via::Cable, internet: true };

    fn full(width: f32) -> Bar {
        let mut b = Bar::new(width);
        b.status = Status { app: "Finder".into(), now: NOW, battery: Some((0.8, false)), net: Some(CABLE), volume: Some(Some(1)) };
        b.arrange(&mut Text::new());
        b.settle();
        b
    }

    #[test]
    fn nothing_on_the_bar_overlaps() {
        let mut text = Text::new();
        for width in [900.0, 1280.0, 2560.0] {
            let mut b = full(width);
            b.status.app = "Очень длинное название программы, которое не помещается в строку меню целиком".into();
            b.arrange(&mut text);
            b.settle();
            let mut r: Vec<Rect> = b.parts.iter().map(|p| p.1).collect();
            r.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert!(r.windows(2).all(|w| w[0].right() <= w[1].x + 0.01), "{width}: {r:?}");
            assert!(r.last().unwrap().right() <= width);
        }
    }

    #[test]
    fn in_full_screen_it_stands_on_a_ground_of_its_own() {
        let mut text = Text::new();
        let mut b = Bar::new(1440.0);
        b.status.app = "Finder".into();
        b.arrange(&mut text);
        let mut c = Canvas::new(1440, HEIGHT as i32);
        let brightest = |c: &Canvas| c.px.iter().map(|p| p[1]).max().unwrap();
        for (dark, light_text) in [(true, false), (true, true), (false, true), (false, false)] {
            (b.strip, b.dark, b.light_text) = (1.0, dark, light_text);
            b.paint(&mut c, &mut text, 1.0);
            let empty = c.px[10 * 1440 + 900];
            assert_eq!(empty, if dark { [0, 0, 0, 255] } else { [0xf8, 0xf6, 0xf6, 255] });
            assert!(c.px.iter().all(|p| p[3] == 255), "nothing of the window is seen through it");
            // The letters go by the strip and not by the wallpaper.
            assert!(brightest(&c) > 230 && c.px.iter().map(|p| p[1]).min().unwrap() < 60);
        }
        b.strip = 0.0;
        b.paint(&mut c, &mut text, 1.0);
        assert!(c.px[10 * 1440 + 900][3] <= 1, "elsewhere it is as clear as before");
    }

    fn titles_of(names: &[&str]) -> Vec<Title> {
        names.iter().map(|n| Title { text: n.to_string(), opens: true, dead: false }).collect()
    }

    fn seen(b: &Bar) -> Vec<String> {
        b.parts.iter().filter_map(|p| b.title(p.0)).map(String::from).collect()
    }

    #[test]
    fn a_program_has_its_own_titles() {
        let (mut b, mut text) = (full(1440.0), Text::new());
        assert_eq!(seen(&b), ["Файл", "Правка", "Вид", "Окно", "Справка"]);
        let (clock, sound) = (b.place(Part::Clock), b.place(Part::Volume));
        b.set_own(titles_of(&["Файл", "Правка", "Поиск", "Справка"]), false, &mut text);
        assert_eq!(seen(&b), ["Файл", "Правка", "Поиск", "Окно", "Справка"]);
        assert_eq!((b.place(Part::Clock), b.place(Part::Volume)), (clock, sound), "the right end stays as it is");
        assert!(b.opens(Part::Own(2)) && b.opens(Part::Window) && !b.opens(Part::Own(9)));
        // One that has such a menu keeps it where it is, and one without help gets it at the end.
        b.set_own(titles_of(&["File", "Window", "Help"]), false, &mut text);
        assert_eq!(seen(&b), ["File", "Window", "Help"]);
        b.set_own(titles_of(&["File", "Tools"]), false, &mut text);
        assert_eq!(seen(&b), ["File", "Tools", "Окно"]);
        b.set_own(vec![Title { text: "О программе".into(), opens: false, dead: false }], false, &mut text);
        assert!(!b.opens(Part::Own(0)) && Part::Own(0).has_menu());
        b.set_own(Vec::new(), false, &mut text);
        assert_eq!(seen(&b).len(), 5);
    }

    #[test]
    fn titles_without_room_go_into_the_last_one() {
        let mut text = Text::new();
        let names: Vec<String> = (0..24).map(|i| format!("Меню {i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for width in [360.0, 700.0, 900.0, 1100.0, 1440.0, 2560.0] {
            let mut b = full(width);
            b.set_own(titles_of(&names), false, &mut text);
            b.settle();
            let mut r: Vec<(Part, Rect)> = b.parts.clone();
            r.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
            assert!(r.windows(2).all(|w| w[0].1.right() <= w[1].1.x + 0.01), "{width}: {r:?}");
            let (shown, hidden) = (seen(&b), b.hidden().len());
            assert_eq!(hidden > 0, width < 2000.0, "{width}");
            assert_eq!(shown.len() + hidden, 25 + (hidden > 0) as usize, "{width}: {shown:?}");
            assert_eq!(b.place(Part::More).is_some(), hidden > 0);
            // The signs do not give way, unless there is no room for anything.
            assert!(width < 500.0 || b.place(Part::Volume).is_some() && b.place(Part::Battery).is_some(), "{width}");
        }
        // The fixed ones do the same.
        let mut b = full(560.0);
        b.arrange(&mut text);
        assert_eq!((b.hidden().last().map(|t| t.0), b.place(Part::More).is_some()), (Some(Part::Help), true));
    }

    #[test]
    fn slow_titles_come_softly_and_nothing_jumps() {
        let (mut b, mut text) = (full(1440.0), Text::new());
        let shot = |b: &Bar, text: &mut Text| {
            let mut c = Canvas::new(1440, HEIGHT as i32);
            b.paint(&mut c, text, 1.0);
            c.px
        };
        let before = shot(&b, &mut text);
        b.set_own(titles_of(&["Файл", "Поиск"]), true, &mut text);
        assert_eq!(shot(&b, &mut text), before, "the first frame is the old one");
        assert!(b.step(0.06));
        let middle = shot(&b, &mut text);
        // What both have in common stands still.
        let file = b.place(Part::Own(0)).unwrap();
        let of = |px: &[[u8; 4]], r: Rect| (0..HEIGHT as usize).flat_map(|y| px[y * 1440 + r.x as usize..y * 1440 + r.right() as usize].to_vec()).collect::<Vec<_>>();
        assert_eq!(of(&middle, file), of(&before, file));
        assert!(of(&middle, b.place(Part::Own(1)).unwrap()) != of(&before, b.place(Part::Own(1)).unwrap()));
        assert!(b.step(0.07) && !b.step(0.01));
        let mut other = full(1440.0);
        other.set_own(titles_of(&["Файл", "Поиск"]), false, &mut text);
        assert_eq!(shot(&b, &mut text), shot(&other, &mut text));
    }

    fn with_lights(l: Lights) -> Bar {
        let mut b = Bar::new(1440.0);
        (b.status.app, b.lights) = ("Калькулятор".into(), Some(l));
        b.arrange(&mut Text::new());
        b
    }

    const ALL: Lights = Lights { close: true, minimize: true, zoom: true, full: false };

    #[test]
    fn the_buttons_stand_between_the_logo_and_the_name() {
        let b = with_lights(ALL);
        let x = |p: Part| b.light_rect(p).unwrap().cx();
        assert_eq!((x(Part::Minimize) - x(Part::Close), x(Part::Zoom) - x(Part::Minimize)), (20.0, 20.0));
        assert!(b.place(Part::Logo).unwrap().right() <= x(Part::Close) - 6.0 && x(Part::Zoom) + 6.0 <= b.place(Part::App).unwrap().x);
        // Without them everything is where it was.
        let mut without = Bar::new(1440.0);
        without.status.app = "Калькулятор".into();
        without.arrange(&mut Text::new());
        assert!(without.place(Part::Close).is_none() && b.place(Part::App).unwrap().x - without.place(Part::App).unwrap().x == 60.0);
    }

    #[test]
    fn all_three_answer_to_the_pointer_and_only_one_to_the_button() {
        let mut b = with_lights(ALL);
        let mut c = Canvas::new(1440, HEIGHT as i32);
        let mut text = Text::new();
        let mut look = |b: &Bar| {
            b.paint(&mut c, &mut text, 1.0);
            // A spot next to the sign, and the middle, which has the sign.
            [Part::Close, Part::Minimize, Part::Zoom].map(|p| {
                let r = b.light_rect(p).unwrap();
                let at = |x: f32, y: f32| c.px[y as usize * 1440 + x as usize];
                (at(r.x + 1.5, r.cy()), at(r.cx(), r.cy()))
            })
        };
        let rest = look(&b);
        assert!(rest.iter().all(|(side, middle)| side == middle), "there are no signs yet");
        assert!(rest[0].0[2] > 240 && rest[2].0[1] > 180);
        let r = b.light_rect(Part::Zoom).unwrap();
        assert!(b.point(Some((r.cx(), r.cy()))) && !b.point(Some((r.cx() - 20.0, r.cy()))) && b.is_hot());
        let hot = look(&b);
        assert!(hot.iter().zip(&rest).all(|(h, r)| h.0 == r.0) && hot[0].1 != rest[0].1 && hot[1].1 != rest[1].1);
        // Scene 147: only the one that is held gets darker, from 253 to 185.
        assert_eq!(b.press(Some(Part::Close)), None);
        let held = look(&b);
        assert!((180..192).contains(&held[0].0[2]) && held[1] == hot[1] && held[2] == hot[2], "{held:?}");
        assert_eq!((b.press(None), b.press(None)), (Some(Part::Close), None));
        assert!(b.point(None) && !b.is_hot() && look(&b) == rest);
    }

    #[test]
    fn what_can_do_nothing_is_grey_and_deaf() {
        let mut b = with_lights(Lights { close: true, ..Lights::default() });
        let mut c = Canvas::new(1440, HEIGHT as i32);
        b.paint(&mut c, &mut Text::new(), 1.0);
        let at = |p: Part| b.light_rect(p).map(|r| c.px[r.cy() as usize * 1440 + r.cx() as usize]).unwrap();
        assert!(at(Part::Close)[2] > 240 && at(Part::Minimize)[1] == at(Part::Minimize)[2] && at(Part::Minimize) == at(Part::Zoom));
        b.press(Some(Part::Zoom));
        assert_eq!(b.press(Some(Part::File)), None);
    }

    #[test]
    fn signs_without_hardware_are_left_out() {
        let mut b = Bar::new(1440.0);
        b.arrange(&mut Text::new());
        b.settle();
        assert!(!b.parts.iter().any(|p| matches!(p.0, Part::Network | Part::Battery | Part::Volume)));
        assert!(b.place(Part::Search).is_some() && b.place(Part::Controls).is_some());
    }

    /// Runs up to a moment that is counted from the change.
    fn run(b: &mut Bar, from: &mut f32, to: f32) {
        (0..((to - *from) * 1000.0).round() as usize).for_each(|_| {
            b.step(0.001);
        });
        *from = to;
    }

    #[test]
    fn a_new_sign_waits_until_the_others_have_made_room() {
        // Scene 208, seconds after frame 15387: how far the others had moved of 28.25 pixels, and how much of the sign was
        // there, from its red, green and blue.
        let moved = [(0.033, 0.062), (0.1, 0.354), (0.2, 0.673), (0.4, 0.965)];
        let there = [(0.1, 0.03), (0.2, 0.32), (0.4, 0.81)];
        let (mut b, mut text) = (full(1440.0), Text::new());
        b.signs.network = false;
        b.arrange(&mut text);
        b.settle();
        let (from, clock) = (b.place(Part::Battery).unwrap().x, b.place(Part::Clock));
        b.signs.network = true;
        b.arrange(&mut text);
        assert_eq!(b.place(Part::Battery).unwrap().x, from, "nothing jumps");
        let (mut now, mut n) = (0.0, there.iter());
        for (at, part) in moved {
            run(&mut b, &mut now, at);
            let gone = (from - b.place(Part::Battery).unwrap().x) / 34.0;
            assert!((gone - part).abs() < 0.035, "at {at}: {gone}, seen {part}");
            if at > 0.05 {
                let (seen, is) = (n.next().unwrap().1, b.slots.iter().find(|s| s.part == Part::Network).unwrap().there);
                assert!((is - seen).abs() < 0.06, "at {at}: {is}, seen {seen}");
            }
        }
        assert_eq!(b.place(Part::Clock), clock, "the clock keeps to the right end");
        run(&mut b, &mut now, 1.5);
        assert!(!b.step(0.01) && b.place(Part::Battery).unwrap().right() == b.place(Part::Network).unwrap().x);
    }

    #[test]
    fn a_sign_that_goes_is_gone_before_the_gap_closes() {
        // Scene 209, seconds after the sign began to go, a little before frame 15437: the part of the gap that was closed.
        let closed = [(0.025, 0.035), (0.058, 0.15), (0.158, 0.575), (0.325, 0.894)];
        let (mut b, mut text) = (full(1440.0), Text::new());
        let (from, place) = (b.place(Part::Battery).unwrap().x, b.place(Part::Network).unwrap());
        b.signs.network = false;
        b.arrange(&mut text);
        assert!(b.hit(place.cx(), 10.0).is_none(), "it cannot be clicked any more");
        let mut now = 0.0;
        for (at, part) in closed {
            run(&mut b, &mut now, at);
            let gone = (b.place(Part::Battery).unwrap().x - from) / 34.0;
            assert!((gone - part).abs() < 0.03, "at {at}: {gone}, seen {part}");
            assert_eq!(b.place(Part::Network).is_none(), at > 0.04, "at {at}");
        }
        // And back in the middle of it, without a jump.
        let here = b.place(Part::Battery).unwrap().x;
        b.signs.network = true;
        b.arrange(&mut text);
        b.step(0.001);
        assert!((b.place(Part::Battery).unwrap().x - here).abs() < 0.3);
    }

    #[test]
    fn the_date_makes_way_before_the_signs_do() {
        let mut text = Text::new();
        let wide = |b: &Bar| b.place(Part::Clock).unwrap().w;
        let (large, mut small) = (full(1440.0), full(720.0));
        assert!(wide(&small) < wide(&large) - 40.0 && small.place(Part::Volume).is_some());
        small.clock.date = Date::Always;
        small.arrange(&mut text);
        small.settle();
        assert!(wide(&small) == wide(&large) && small.place(Part::Volume).is_some(), "it was asked for");
        assert!(small.place(Part::More).is_some(), "now the menus have less room");
        small.clock.analog = true;
        small.arrange(&mut text);
        assert_eq!(wide(&small), time::DIAL + 20.0);
    }

    #[test]
    fn a_clock_with_seconds_moves_nothing() {
        let (mut b, mut text) = (full(1440.0), Text::new());
        assert!(!b.tick(Moment { second: 1, ..NOW }, &mut text), "nobody can see that");
        (b.clock.seconds, b.clock.flash) = (true, true);
        b.arrange(&mut text);
        let places = b.parts.clone();
        for second in 2..60 {
            assert!(b.tick(Moment { second, ..NOW }, &mut text));
            assert_eq!(b.parts, places, "{second}");
        }
        // The colons are there every other second; the digits stay where they are.
        let shot = |b: &mut Bar, text: &mut Text, second| {
            b.tick(Moment { second, ..NOW }, text);
            let mut c = Canvas::new(1440, HEIGHT as i32);
            b.paint(&mut c, text, 1.0);
            c.px
        };
        b.clock.seconds = false;
        b.arrange(&mut text);
        let (with, without) = (shot(&mut b, &mut text, 0), shot(&mut b, &mut text, 1));
        let other: Vec<usize> = (0..with.len()).filter(|i| with[*i] != without[*i]).map(|i| i % 1440).collect();
        assert!(!other.is_empty() && other.iter().max().unwrap() - other.iter().min().unwrap() < 5);
    }

    #[test]
    fn its_ground_is_the_wallpaper_without_the_pattern() {
        // Scene 206: the mean of a green pattern before and after, and how much its red varies.
        let pattern: Vec<[u8; 4]> = (0..400 * 60).map(|i| if (i % 400 / 5 + i / 400 / 5) % 2 == 0 { [98, 210, 171, 255] } else { [119, 228, 190, 255] }).collect();
        let p = paper(&Backdrop::new(400, 60, &pattern, 11.0), false, 400, 1.0);
        for (i, want) in [116.5, 222.6, 185.2].into_iter().enumerate() {
            let all: Vec<f32> = p.px.iter().map(|p| p[i] as f32).collect();
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            let spread = (all.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / all.len() as f32).sqrt();
            assert!((mean - want).abs() < 2.5 && spread < 1.4, "{i}: {mean} and not {want}, {spread}");
        }
        assert!(p.px.iter().all(|p| p[3] == 255));
        // It is there within two frames of a display with 60, and nothing is drawn after that.
        let mut b = full(400.0);
        (b.paper, b.grounded) = (Some(Arc::new(p)), true);
        assert!(b.step(0.017) && b.step(0.017) && b.step(0.017) && !b.step(0.017));
        let mut c = Canvas::new(400, 26);
        b.paint(&mut c, &mut Text::new(), 1.0);
        assert!(c.px.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn every_kind_of_network_has_its_own_sign() {
        let all = [(Via::Cable, true), (Via::Cable, false), (Via::Wifi(2), true), (Via::Wifi(0), true), (Via::Wifi(2), false), (Via::Idle, false), (Via::Nothing, false)];
        let pictures: Vec<Vec<[u8; 4]>> = all
            .iter()
            .map(|(via, internet)| {
                let mut c = Canvas::new(60, 60);
                sign_of(Net { via: *via, internet: *internet }).draw(&mut c, 30.0, 30.0, 2.0, Rgba::WHITE);
                // As high as each other, give or take a point.
                let rows: Vec<usize> = (0..60).filter(|y| c.px[y * 60..(y + 1) * 60].iter().any(|p| p[3] > 60)).collect();
                assert!((19..=28).contains(&(rows.last().unwrap() - rows[0] + 1)), "{via:?} {rows:?}");
                c.px
            })
            .collect();
        for (i, a) in pictures.iter().enumerate() {
            assert!(pictures[..i].iter().all(|b| a != b), "{:?}", all[i]);
        }
    }
}
