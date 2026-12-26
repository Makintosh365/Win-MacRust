//! The panels that some tiles grow into (scenes 110 to 113): a title, perhaps a slider or a switch, and a list.

use std::borrow::Cow;

use super::super::glyph::Glyph;
use super::super::net::Via;
use super::super::sign::Sign;
use super::super::t;
use super::face::{clock_of, sign_of};
use super::tiles::{Kind, Mark};
use super::{Act, Link, MOST_ROWS, Sort, State};

/// A line of the list. One without an act only says something.
pub struct Row<'a> {
    pub mark: Mark,
    pub scale: f32,
    pub on: bool,
    pub name: Cow<'a, str>,
    pub note: Cow<'a, str>,
    /// A network that asks for a password.
    pub locked: bool,
    pub act: Option<Act>,
}

pub struct Sheet<'a> {
    pub title: &'static str,
    /// It has the slider of its tile under the title.
    pub level: bool,
    /// The switch next to the title, and whether it is on.
    pub switch: Option<bool>,
    pub head: &'static str,
    pub rows: Vec<Row<'a>>,
    /// The last line: where there is more.
    pub foot: &'static str,
}

/// How long the timer can run, in minutes.
pub const MINUTES: [u32; 7] = [1, 3, 5, 10, 15, 30, 60];

fn say(text: &'static str) -> Row<'static> {
    Row { mark: Mark::Bold(Glyph::Check), scale: 0.0, on: false, name: text.into(), note: "".into(), locked: false, act: None }
}

fn row<'a>(mark: Mark, scale: f32, on: bool, name: impl Into<Cow<'a, str>>, act: Act) -> Row<'a> {
    Row { mark, scale, on, name: name.into(), note: "".into(), locked: false, act: Some(act) }
}

fn linked(link: Link) -> &'static str {
    match link {
        Link::On => t("Подключено", "Connected"),
        Link::Joining => t("Подключение…", "Connecting…"),
        Link::Off => "",
    }
}

pub fn minutes(n: u32) -> String {
    if n == 60 {
        return t("1 час", "1 hour").into();
    }
    let word = match n {
        1 => t("минута", "minute"),
        3 => t("минуты", "minutes"),
        _ => t("минут", "minutes"),
    };
    format!("{n} {word}")
}

impl State {
    /// Whether a tile grows into a panel when it is clicked.
    pub(super) fn unfolds(&self, kind: Kind) -> bool {
        match kind {
            Kind::Sound => self.sound.is_some(),
            Kind::Display | Kind::Timer => true,
            Kind::Wifi => self.wifi.is_some(),
            Kind::Bluetooth => self.bluetooth.is_some(),
            _ => false,
        }
    }

    /// Whether a click next to its sign leads further, and does not just switch it.
    pub(super) fn leads(&self, kind: Kind) -> bool {
        self.unfolds(kind) || matches!(kind, Kind::Wifi | Kind::Bluetooth | Kind::Share | Kind::Focus | Kind::Night | Kind::Saver)
    }

    pub(super) fn sheet(&self, kind: Kind) -> Sheet<'_> {
        let mut s = Sheet { title: kind.name(), level: false, switch: None, head: "", rows: Vec::new(), foot: "" };
        match kind {
            Kind::Wifi => {
                let on = self.wifi.as_ref().is_some_and(|w| w.0);
                (s.switch, s.head, s.foot) = (Some(on), t("Сети", "Networks"), t("Настройки сети…", "Network Settings…"));
                if self.net.via == Via::Cable {
                    s.rows.push(Row { note: linked(Link::On).into(), ..row(Mark::Bold(super::network_sign(self.net)), 0.74, true, "Ethernet", Act::Details(Kind::Wifi)) });
                }
                match &self.networks {
                    _ if !on => s.rows.push(say(t("Wi‑Fi выключен", "Wi‑Fi is off"))),
                    None => s.rows.push(say(t("Поиск сетей…", "Looking for networks…"))),
                    // Windows gives the names of networks only to programs that may know where the computer is.
                    Some(_) if self.hidden => s.rows.push(row(Mark::Bold(Glyph::WifiLost(2)), 0.7, false, t("Windows не показывает сети…", "Windows hides the networks…"), Act::Reveal)),
                    Some(n) if n.is_empty() => s.rows.push(say(t("Сетей рядом нет", "No networks nearby"))),
                    Some(all) => s.rows.extend(all.iter().enumerate().map(|(i, n)| Row {
                        note: linked(n.link).into(),
                        locked: n.locked,
                        ..row(Mark::Bold(Glyph::Wifi(Some(n.signal))), 0.86, n.link == Link::On, n.name.as_str(), Act::Join(i))
                    })),
                }
            }
            Kind::Bluetooth => {
                let on = self.bluetooth == Some(true);
                (s.switch, s.head, s.foot) = (Some(on), t("Устройства", "Devices"), t("Настройки Bluetooth…", "Bluetooth Settings…"));
                match &self.gadgets {
                    _ if !on => s.rows.push(say(t("Bluetooth выключен", "Bluetooth is off"))),
                    None => s.rows.push(say(t("Поиск устройств…", "Looking for devices…"))),
                    Some(n) if n.is_empty() => s.rows.push(say(t("Связанных устройств нет", "No paired devices"))),
                    Some(all) => s.rows.extend(all.iter().enumerate().map(|(i, g)| {
                        let (mark, scale) = match g.sort {
                            Sort::Headphones => (Mark::Bold(Glyph::Headphones), 0.80),
                            Sort::Speaker => (Mark::Bold(Glyph::Loudspeaker), 0.80),
                            Sort::Mouse => (Mark::Thin(Sign::Mouse), 0.86),
                            Sort::Keyboard => (Mark::Thin(Sign::Keyboard), 0.82),
                            Sort::Phone => (Mark::Thin(Sign::Phone), 0.84),
                            Sort::Gamepad => (Mark::Thin(Sign::Gamepad), 0.82),
                            Sort::Other => (Mark::Bold(Glyph::Bluetooth), 0.78),
                        };
                        Row { note: linked(g.link).into(), ..row(mark, scale, g.link == Link::On, g.name.as_str(), Act::Connect(i)) }
                    })),
                }
            }
            Kind::Display => {
                (s.level, s.head, s.foot) = (self.display.is_some(), t("Оформление", "Appearance"), t("Настройки экрана…", "Display Settings…"));
                s.rows.push(row(Mark::Bold(Glyph::Contrast), 0.86, self.dark, Kind::Dark.name(), Act::Toggle(Kind::Dark)));
                if let Some(on) = self.night {
                    s.rows.push(row(Mark::Thin(Sign::Dusk), 0.86, on, Kind::Night.name(), Act::Details(Kind::Night)));
                }
            }
            Kind::Timer => {
                (s.head, s.foot) = (t("Напомнить через", "Remind me in"), t("Открыть «Часы»…", "Open Clock…"));
                if let Some(left) = self.timer {
                    s.rows.push(Row { note: clock_of(left).into(), ..row(Mark::Thin(Sign::Timer), 0.8, true, t("Остановить", "Stop"), Act::Timer(0)) });
                }
                s.rows.extend(MINUTES.into_iter().map(|n| row(Mark::Thin(Sign::Timer), 0.8, false, minutes(n), Act::Timer(n))));
            }
            _ => {
                (s.level, s.head, s.foot) = (true, t("Вывод", "Output"), t("Настройки звука…", "Sound Settings…"));
                s.rows.extend(self.outputs.iter().enumerate().map(|(i, o)| row(Mark::Bold(sign_of(o.device)), 0.82, o.current, o.name.as_str(), Act::Output(i))));
            }
        }
        s.rows.truncate(MOST_ROWS);
        s
    }
}
