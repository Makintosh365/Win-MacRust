//! What the clock in the menu bar shows, and in which way: scenes 212 to 217.

use tiny_skia::{LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::{is_russian, t};
use crate::gfx::canvas::{Canvas, Rgba};

/// When the date is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Date {
    Always,
    /// As long as it leaves room for the menus and the signs.
    #[default]
    Fits,
    Never,
}

/// How the user wants the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub date: Date,
    pub weekday: bool,
    pub analog: bool,
    /// `None` does what is usual in the language.
    pub hours24: Option<bool>,
    pub ampm: bool,
    pub flash: bool,
    pub seconds: bool,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock { date: Date::Fits, weekday: true, analog: false, hours24: None, ampm: true, flash: false, seconds: false }
    }
}

/// A moment of local time. The weekday counts from Sunday, the month from one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    pub weekday: usize,
    pub day: u32,
    pub month: usize,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// All that can be seen of a moment: as long as it stays the same there is nothing to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// The text, and whether its colons are there now.
    Digits(String, bool),
    /// The hour and the minute.
    Dial(u32, u32),
}

impl Clock {
    pub fn is_24(&self) -> bool {
        self.hours24.unwrap_or_else(is_russian)
    }

    /// The date and the time as the menu bar shows them: "Чт 24 дек.  17:05" or "Thu Dec 24  5:05 PM".
    pub fn text(&self, now: Moment, date: bool) -> String {
        const RU_DAYS: [&str; 7] = ["Вс", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"];
        const EN_DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const RU_MONTHS: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];
        const EN_MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let (w, m) = (now.weekday % 7, now.month.clamp(1, 12) - 1);
        let mut before = Vec::new();
        if self.weekday {
            before.push(t(RU_DAYS[w], EN_DAYS[w]).to_string());
        }
        if date {
            before.push(if is_russian() { format!("{} {}", now.day, RU_MONTHS[m]) } else { format!("{} {}", EN_MONTHS[m], now.day) });
        }
        let hour = if self.is_24() { now.hour } else { (now.hour + 11) % 12 + 1 };
        let mut time = format!("{hour}:{:02}", now.minute);
        if self.seconds {
            time += &format!(":{:02}", now.second);
        }
        if self.ampm && !self.is_24() {
            time += if now.hour < 12 { " AM" } else { " PM" };
        }
        if before.is_empty() { time } else { before.join(" ") + "  " + &time }
    }

    pub fn face(&self, now: Moment, date: bool) -> Face {
        if self.analog {
            return Face::Dial(now.hour % 12, now.minute);
        }
        // Gone every other second. That is once a second to draw, and no more than the seconds themselves need.
        Face::Digits(self.text(now, date), !self.flash || now.second.is_multiple_of(2))
    }
}

/// The dial: its diameter and the width of its lines. In frame 22218 it is 66 by 66 at four times the size of the video,
/// a little larger than all other signs.
pub const DIAL: f32 = 17.6;
const LINE: f32 = 1.15;
/// How long the hands are, as parts of the radius.
const HOUR: f32 = 0.50;
const MINUTE: f32 = 0.74;

/// Draws a clock with hands around a point, in pixels.
pub fn dial(c: &mut Canvas, cx: f32, cy: f32, k: f32, (hour, minute): (u32, u32), color: Rgba) {
    let side = (DIAL * k).ceil() + 2.0;
    let Some(mut map) = Pixmap::new(side as u32, side as u32) else { return };
    let (m, r) = (side * 0.5, (DIAL - LINE) * 0.5 * k);
    let paint = Paint { anti_alias: true, ..Default::default() };
    let mut line = |width: f32, f: &dyn Fn(&mut PathBuilder)| {
        let mut b = PathBuilder::new();
        f(&mut b);
        let stroke = Stroke { width: width * k, line_cap: LineCap::Round, ..Default::default() };
        if let Some(p) = b.finish() {
            map.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    };
    line(LINE, &|b| b.push_circle(m, m, r));
    let turns = minute as f32 / 60.0;
    for (turn, len) in [((hour as f32 + turns) / 12.0, HOUR), (turns, MINUTE)] {
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        line(LINE, &|b| {
            b.move_to(m, m);
            b.line_to(m + sin * r * len, m - cos * r * len);
        });
    }
    let mask: Vec<u8> = map.pixels().iter().map(|p| p.alpha()).collect();
    c.mask((cx - m).round() as i32, (cy - m).round() as i32, side as usize, &mask, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Moment = Moment { weekday: 4, day: 24, month: 12, hour: 17, minute: 5, second: 9 };

    #[test]
    fn it_reads_like_the_macs() {
        let c = Clock::default();
        assert_eq!(c.text(NOW, true), "Чт 24 дек.  17:05");
        assert_eq!(c.text(Moment { weekday: 0, day: 1, month: 5, hour: 0, minute: 30, second: 0 }, true), "Вс 1 мая  0:30");
        assert_eq!(c.text(NOW, false), "Чт  17:05");
        assert_eq!(Clock { weekday: false, ..c }.text(NOW, true), "24 дек.  17:05");
        assert_eq!(Clock { weekday: false, seconds: true, ..c }.text(NOW, false), "17:05:09");
    }

    #[test]
    fn twelve_hours_start_with_twelve() {
        let c = Clock { hours24: Some(false), weekday: false, ..Clock::default() };
        let at = |hour| c.text(Moment { hour, ..NOW }, false);
        assert_eq!([0, 1, 11, 12, 13, 23].map(at), ["12:05 AM", "1:05 AM", "11:05 AM", "12:05 PM", "1:05 PM", "11:05 PM"]);
        assert_eq!(Clock { ampm: false, ..c }.text(NOW, false), "5:05");
        assert_eq!(Clock { hours24: Some(true), ..c }.text(NOW, false), "17:05", "then nobody needs to be told");
    }

    #[test]
    fn only_what_can_be_seen_changes_the_face() {
        let later = |c: Clock, second| c.face(Moment { second, ..NOW }, true) != c.face(NOW, true);
        let c = Clock::default();
        assert!(!later(c, 10) && !later(Clock { analog: true, seconds: true, flash: true, ..c }, 10));
        assert!(later(Clock { seconds: true, ..c }, 10) && later(Clock { flash: true, ..c }, 10));
        assert!(!later(Clock { flash: true, ..c }, 11));
    }

    #[test]
    fn the_hands_point_where_they_should() {
        let mut c = Canvas::new(80, 80);
        // At three o'clock, with four pixels to a point.
        dial(&mut c, 40.0, 40.0, 4.0, (3, 0), Rgba::WHITE);
        let at = |x: usize, y: usize| c.px[y * 80 + x][3];
        assert!(at(52, 40) > 200 && at(40, 20) > 200 && at(28, 40) < 20 && at(40, 55) < 20);
        // The hour hand is the short one, and the ring is where it was measured.
        assert!(at(60, 40) < 20 && at(40, 17) > 200);
        assert!(at(40, 6) > 120 && at(40, 3) < 20);
    }
}
