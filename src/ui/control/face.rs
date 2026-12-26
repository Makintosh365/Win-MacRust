//! What is on the tiles, in every size they can have.

use std::borrow::Cow;

use super::super::bar::sign_of as network_sign;
use super::super::glyph::Glyph;
use super::super::net::Via;
use super::super::sign::Sign;
use super::super::slider::Grip;
use super::super::{t, time};
use super::brush::Brush;
use super::tiles::{Does, Kind, Mark, Size};
use super::{Device, Media, RADIUS, State};
use crate::gfx::canvas::{Rect, Rgba};
use crate::gfx::text::Weight;

/// A button of the tile with the music.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Previous,
    Play,
    Next,
}

/// How a tile is at the moment, apart from what it tells.
#[derive(Clone, Copy, Debug)]
pub struct Mood {
    /// 1 while the pointer is on it.
    pub glow: f32,
    pub grip: Grip,
    pub down: Option<Button>,
}

impl Mood {
    pub const CALM: Mood = Mood { glow: 0.0, grip: Grip::STILL, down: None };
}

/// The middle of the sign and the beginning of the words on a tile that is two cells wide.
const DISC: f32 = 31.75;
const DISC_RADIUS: f32 = 17.75;
const WORDS: f32 = 55.5;

/// Where the title and the slider of a tile are, from its corner. Of the slider the first end and the second one, the
/// latter from the right.
#[derive(Clone, Copy, Debug)]
pub struct Marks {
    pub title: (f32, f32),
    pub from: f32,
    pub to: f32,
    pub y: f32,
    /// The middle of the sign in front of the slider.
    pub sign: f32,
}

/// The same for the panel that such a tile grows into.
pub const IN_PANEL: Marks = Marks { title: (14.0, 20.5), from: 31.0, to: 32.0, y: 44.0, sign: 19.0 };

impl Marks {
    pub fn of(kind: Kind, size: Size) -> Option<Marks> {
        match (kind, size) {
            (Kind::Sound, Size::Long) => Some(Marks { title: (15.5, 18.5), from: 30.0, to: 73.0, y: 41.5, sign: 19.0 }),
            (Kind::Display, Size::Long) => Some(Marks { title: (15.5, 18.5), from: 32.0, to: 35.0, y: 41.5, sign: 19.5 }),
            // Scene 110: the sign in front moves its waves, there is none behind.
            (Kind::Sound | Kind::Display, Size::Wide) => Some(Marks { title: (18.5, 18.3), from: 40.5, to: 18.6, y: 41.5, sign: 26.0 }),
            _ => None,
        }
    }

    pub fn mix(self, o: Marks, p: f32) -> Marks {
        let mix = |a: f32, b: f32| a + (b - a) * p;
        Marks { title: (mix(self.title.0, o.title.0), mix(self.title.1, o.title.1)), from: mix(self.from, o.from), to: mix(self.to, o.to), y: mix(self.y, o.y), sign: mix(self.sign, o.sign) }
    }

    /// Both ends of the slider and its height, on a tile in this place.
    pub fn track(&self, r: Rect) -> (f32, f32, f32) {
        (r.x + self.from, r.right() - self.to, r.y + self.y)
    }
}

pub fn switch(on: bool) -> &'static str {
    if on { t("Вкл.", "On") } else { t("Выкл.", "Off") }
}

pub fn sign_of(device: Device) -> Glyph {
    match device {
        Device::Speakers => Glyph::Loudspeaker,
        Device::Headphones => Glyph::Headphones,
        Device::Screen => Glyph::Screen,
    }
}

/// Minutes and seconds, or hours too.
pub fn clock_of(seconds: f32) -> String {
    let s = seconds.max(0.0).ceil() as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The number of waves for a loudness.
pub fn waves(level: f32) -> Option<u8> {
    (level > 0.004).then(|| (level * 3.0).ceil().clamp(1.0, 3.0) as u8)
}

impl State {
    /// The sign of a tile, as things are now.
    fn mark(&self, kind: Kind) -> (Mark, f32) {
        let a = kind.about();
        match kind {
            Kind::Wifi if self.net.via == Via::Cable => (Mark::Bold(network_sign(self.net)), 1.04),
            Kind::Sound => (Mark::Bold(Glyph::Volume(waves(self.sound.unwrap_or(0.0)))), a.scale),
            Kind::Battery => (Mark::Bold(Glyph::Battery(self.battery.map_or(1.0, |b| b.0), self.battery.is_some_and(|b| b.1))), a.scale),
            _ => (a.mark, a.scale),
        }
    }

    pub(super) fn title(&self, kind: Kind) -> &'static str {
        if kind == Kind::Wifi && self.net.via == Via::Cable { "Ethernet" } else { kind.name() }
    }

    /// The words under the name; empty where the sign says it all.
    pub(super) fn note(&self, kind: Kind) -> Cow<'_, str> {
        match kind {
            Kind::Wifi if self.net.via == Via::Cable => if self.net.internet { t("По кабелю", "Connected") } else { t("Нет интернета", "No Internet") }.into(),
            Kind::Wifi => match &self.wifi {
                None => t("Нет адаптера", "No Adapter").into(),
                Some((false, _)) => switch(false).into(),
                Some((true, n)) if n.is_empty() => t("Нет сети", "Not Connected").into(),
                Some((true, n)) => n.as_str().into(),
            },
            Kind::Bluetooth => self.bluetooth.map_or(t("Нет адаптера", "No Adapter"), switch).into(),
            Kind::Share => self.share.as_deref().unwrap_or_else(|| switch(false)).into(),
            Kind::Focus | Kind::Stage => "".into(),
            Kind::Timer => self.timer.map_or(Cow::Borrowed(""), |s| clock_of(s).into()),
            _ => self.on(kind).map_or("", switch).into(),
        }
    }
}

/// Draws everything that is on a tile, but not the tile.
pub fn paint(b: &mut Brush, s: &State, kind: Kind, size: Size, r: Rect, mood: &Mood) {
    let ink = b.ink;
    match (kind, size) {
        (Kind::Sound | Kind::Display, Size::Wide | Size::Long) => {
            if let Some(m) = Marks::of(kind, size) {
                level(b, s, kind, m, r, mood);
                beside(b, s, kind, size, r, mood);
            }
        }
        (Kind::Media, Size::Square) => media(b, s, r, mood),
        (Kind::Media, Size::Wide) => strip(b, s, r, mood),
        (Kind::Media, _) => {
            let playing = s.media.as_ref().is_some_and(|m| m.playing);
            let there = if s.media.is_some() { 1.0 } else { 0.35 };
            b.glyph(if playing { Glyph::Pause } else { Glyph::Play }, r.cx(), r.cy(), 1.1, ink.alpha(there));
        }
        (Kind::Battery, _) => {
            let (part, _) = s.battery.unwrap_or((1.0, false));
            let ((mark, scale), text) = (s.mark(kind), format!("{}%", (part * 100.0).round() as u32));
            if size == Size::Small {
                b.mark(mark, r.cx() + 0.8, r.cy() - 7.0, scale, ink);
                b.centered(&text, 11.0, Weight::SemiBold, r.cx(), r.cy() + 11.0, 50.0, ink);
            } else {
                // Both together are in the middle, as in the gallery of the Mac (scene 104).
                let w = b.width(&text, 13.0, Weight::SemiBold);
                let x = r.cx() - (26.0 + 7.0 + w) * 0.5;
                b.mark(mark, x + 13.0, r.cy(), scale, ink);
                b.left(&text, 13.0, Weight::SemiBold, x + 33.0, r.cy(), 80.0, ink);
            }
        }
        (Kind::Clock, _) => {
            let ((x, y), now) = (corner(b, r), s.now);
            let (x, y) = (x + r.w * 0.5 * b.k, y + r.h * 0.5 * b.k);
            if size == Size::Small {
                return time::dial(b.c, x, y, b.k * 1.85, (now.hour % 12, now.minute), ink.alpha(b.there));
            }
            let clock = time::Clock { ampm: false, weekday: false, ..time::Clock::default() };
            b.left(&clock.text(now, false), 23.0, Weight::Medium, r.x + 20.0, r.y + 25.0, r.w - 34.0, ink);
            // The date alone: the same words with the time cut off.
            let all = time::Clock { weekday: true, ..clock }.text(now, true);
            b.left(all.split("  ").next().unwrap_or(""), 11.0, Weight::Regular, r.x + 20.5, r.y + 44.5, r.w - 34.0, ink.alpha(0.72));
        }
        (_, Size::Small) => {
            let (mark, scale) = s.mark(kind);
            // The whole circle is what the small disc is on a wide tile.
            let on = kind.about().does == Does::Switch && s.on(kind) == Some(true);
            if on {
                let ground = b.on.0;
                b.fill(r, RADIUS, ground);
            }
            let color = if on { sign_ink(b, kind) } else { ink };
            match s.timer.filter(|_| kind == Kind::Timer) {
                Some(left) => b.centered(&clock_of(left), if left > 3599.0 { 12.0 } else { 15.0 }, Weight::SemiBold, r.cx(), r.cy(), 54.0, color),
                None => b.mark(mark, r.cx(), r.cy(), scale, color),
            }
        }
        (_, Size::Square) => {
            sign(b, s, kind, r.x + DISC, r.y + DISC);
            let note = s.note(kind);
            let (lines, size) = b.name(s.title(kind), 12.5, r.w - 26.0);
            let low = if note.is_empty() { r.bottom() - 24.0 } else { r.bottom() - 37.0 };
            let first = low - (lines.len() - 1) as f32 * 15.0;
            for (i, l) in lines.iter().enumerate() {
                b.left(l, size, Weight::SemiBold, r.x + 13.5, first + i as f32 * 15.0, r.w - 24.0, ink);
            }
            b.left(&note, 11.0, Weight::Regular, r.x + 13.5, r.bottom() - 21.0, r.w - 26.0, ink.alpha(0.72));
            lead(b, s, kind, r, r.y + DISC, mood.glow);
        }
        _ => {
            sign(b, s, kind, r.x + DISC, r.cy());
            words(b, s.title(kind), &s.note(kind), r);
            lead(b, s, kind, r, r.cy(), mood.glow);
        }
    }
}

fn corner(b: &Brush, r: Rect) -> (f32, f32) {
    let r = b.px(r);
    (r.x, r.y)
}

/// The sign of something that is on, on its white ground: blue for what connects, black for how things look.
fn sign_ink(b: &Brush, kind: Kind) -> Rgba {
    if matches!(kind, Kind::Dark | Kind::Mic | Kind::Timer | Kind::Stage) && b.on.0.0 > 0.99 { Rgba::BLACK.alpha(0.88) } else { b.on.1 }
}

/// The sign of something that is switched stands on a disc, that of a mere button does not (scene 110).
fn sign(b: &mut Brush, s: &State, kind: Kind, x: f32, y: f32) {
    let ((mark, scale), about) = (s.mark(kind), kind.about());
    if about.does == Does::Switch {
        let usual = b.on.1;
        b.on.1 = sign_ink(b, kind);
        b.disc(x, y, DISC_RADIUS, s.on(kind) == Some(true), mark, if scale > 1.1 && kind != Kind::Wifi { scale * 0.88 } else { scale });
        b.on.1 = usual;
    } else {
        let ink = b.ink;
        b.mark(mark, x, y, scale, ink);
    }
}

/// The name and the note next to the sign.
fn words(b: &mut Brush, title: &str, note: &str, r: Rect) {
    let (x, max, ink) = (r.x + WORDS, r.w - 69.0, b.ink);
    // The first line is the name; without a note the name itself may need more than one.
    let (titles, size) = if note.is_empty() { b.name(title, 12.5, max + 6.0) } else { (vec![title.to_string()], 12.5) };
    let notes = if note.is_empty() { Vec::new() } else { b.lines(note, 11.0, Weight::Regular, max - 5.0, 2) };
    let step = if titles.len() > 2 { 13.0 } else if notes.is_empty() { 16.0 } else { 14.3 };
    let mut y = r.cy() - (titles.len() + notes.len() - 1) as f32 * step * 0.5;
    for s in &titles {
        b.left(s, size, Weight::SemiBold, x, y, max + 6.0, ink);
        y += step;
    }
    for s in &notes {
        b.left(s, 11.0, Weight::Regular, x, y, max - 5.0, ink.alpha(0.72));
        y += step;
    }
}

/// The chevron of a tile that leads further, while the pointer is on it (scene 102).
fn lead(b: &mut Brush, s: &State, kind: Kind, r: Rect, y: f32, glow: f32) {
    if glow > 0.01 && s.leads(kind) {
        let ink = b.ink;
        b.glyph(Glyph::Chevron, r.right() - 11.5, y, 1.0, ink.alpha(glow));
    }
}

/// The title and the slider, wherever they are now.
pub fn level(b: &mut Brush, s: &State, kind: Kind, m: Marks, r: Rect, mood: &Mood) {
    let (ink, now) = (b.ink, if kind == Kind::Sound { s.sound } else { s.display }.unwrap_or(0.0));
    b.left(kind.name(), 12.5, Weight::SemiBold, r.x + m.title.0, r.y + m.title.1, 200.0, ink);
    let track = m.track(r);
    let (x, y) = (r.x + m.sign, track.2);
    // Between the two sizes the plain speaker takes the place of the one with waves.
    let plain = ((26.0 - m.sign) / 6.0).clamp(0.0, 1.0);
    if kind == Kind::Sound {
        b.glyph(Glyph::Speaker, x, y, 0.78, ink.alpha(plain));
        b.glyph(Glyph::Volume(waves(now)), x, y, 0.86, ink.alpha(1.0 - plain));
        b.glyph(Glyph::Volume(Some(3)), track.1 + 15.5, y, 0.86, ink.alpha(plain));
    } else {
        b.mark(Mark::Thin(Sign::Dim), x, y, 0.98, ink.alpha(plain));
        b.glyph(Glyph::Sun, x, y, 0.86, ink.alpha(1.0 - plain));
        b.glyph(Glyph::Sun, track.1 + 15.0, y, 1.0, ink.alpha(plain));
    }
    b.slider(track, now, mood.grip, mood.glow);
}

/// What else is on a tile with a slider and leads into its panel.
pub fn beside(b: &mut Brush, s: &State, kind: Kind, size: Size, r: Rect, mood: &Mood) {
    let (ink, glow) = (b.ink, mood.glow);
    let device = s.outputs.iter().find(|o| o.current).map_or(Device::Speakers, |o| o.device);
    match (kind, size) {
        (Kind::Sound, Size::Long) => {
            let (x, y) = (r.right() - 26.5, r.y + 41.5);
            b.fill(Rect::new(x - 12.7, y - 12.7, 25.4, 25.4), 12.7, ink.alpha(0.18 + 0.14 * glow));
            b.glyph(sign_of(device), x, y, 0.8, ink);
        }
        _ => {
            let (x, y) = (r.right() - 18.0, r.y + 18.3);
            if kind == Kind::Sound {
                b.glyph(sign_of(device), x - 1.0, y, 0.74, ink.alpha(1.0 - glow));
            }
            b.glyph(Glyph::Chevron, x, y, 1.0, ink.alpha(glow));
        }
    }
}

/// The three buttons on the large tile with the music: the middle of each.
pub const BUTTONS: [(f32, Button); 3] = [(33.0, Button::Previous), (70.0, Button::Play), (106.0, Button::Next)];

fn cover(b: &mut Brush, m: &Media, art: Rect) {
    let ink = b.ink;
    match &m.art {
        Some(picture) => b.picture(art, picture),
        None => {
            b.fill(art, art.w * 0.23, ink.alpha(0.16));
            b.glyph(Glyph::Note, art.cx(), art.cy(), art.w / 39.0 * 1.1, ink.alpha(0.8));
        }
    }
}

fn media(b: &mut Brush, s: &State, r: Rect, mood: &Mood) {
    let (ink, none) = (b.ink, Media::default());
    let m = s.media.as_ref().unwrap_or(&none);
    cover(b, m, Rect::new(r.x + 14.0, r.y + 13.0, 39.0, 39.0));
    let title = if m.title.is_empty() { t("Не исполняется", "Not Playing") } else { &m.title };
    b.left(title, 12.5, Weight::SemiBold, r.x + 14.0, r.y + 70.0, r.w - 26.0, ink);
    b.left(&m.artist, 11.0, Weight::Regular, r.x + 14.0, r.y + 86.0, r.w - 26.0, ink.alpha(0.72));
    let there = if s.media.is_some() { 1.0 } else { 0.35 };
    for (x, button) in BUTTONS {
        let sign = match button {
            Button::Previous => Glyph::Previous,
            Button::Next => Glyph::Next,
            Button::Play if m.playing => Glyph::Pause,
            Button::Play => Glyph::Play,
        };
        let at = if mood.down == Some(button) { 0.55 } else { 1.0 };
        b.glyph(sign, r.x + x, r.y + 112.5, 1.0, ink.alpha(there * at));
    }
}

/// The music on a tile of one row: the cover, what plays, and the button that stops it.
fn strip(b: &mut Brush, s: &State, r: Rect, mood: &Mood) {
    let (ink, none) = (b.ink, Media::default());
    let m = s.media.as_ref().unwrap_or(&none);
    cover(b, m, Rect::new(r.x + 14.0, r.cy() - 15.0, 30.0, 30.0));
    let title = if m.title.is_empty() { t("Тишина", "Not Playing") } else { &m.title };
    let y = if m.artist.is_empty() { r.cy() } else { r.cy() - 7.5 };
    b.left(title, 12.0, Weight::SemiBold, r.x + 50.0, y, r.w - 83.0, ink);
    b.left(&m.artist, 11.0, Weight::Regular, r.x + 50.0, r.cy() + 8.0, r.w - 83.0, ink.alpha(0.72));
    let there = if s.media.is_some() { 1.0 } else { 0.35 } * if mood.down.is_some() { 0.55 } else { 1.0 };
    b.glyph(if m.playing { Glyph::Pause } else { Glyph::Play }, r.right() - 21.0, r.cy(), 0.82, ink.alpha(there));
}
