//! All tiles of Control Center. A new one is a name in `Kind` and a line in `ALL`; what it switches is said in
//! `State::on` and `State::flip`, and what else a click on it does in `Desk::control` on the Windows side.

use super::super::glyph::Glyph;
use super::super::sign::Sign;
use super::super::t;
use super::State;
use crate::gfx::canvas::{Canvas, Rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Wifi,
    Bluetooth,
    Share,
    Focus,
    Media,
    Dark,
    Shot,
    Overview,
    Cast,
    Stage,
    Sound,
    Display,
    Mic,
    Night,
    Battery,
    Saver,
    Clock,
    Timer,
    Record,
    Desktop,
    Apps,
    Search,
    Notices,
    Lock,
    Sleep,
    Calculator,
    Notes,
    Tasks,
    Settings,
    Quick,
}

/// How large a tile is, in cells of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    Small,
    Wide,
    Square,
    Long,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Small, Size::Wide, Size::Square, Size::Long];

    pub fn cells(self) -> (usize, usize) {
        match self {
            Size::Small => (1, 1),
            Size::Wide => (2, 1),
            Size::Square => (2, 2),
            Size::Long => (4, 1),
        }
    }

    /// Its name in the file with the arrangement.
    pub fn word(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Wide => "wide",
            Size::Square => "square",
            Size::Long => "long",
        }
    }
}

/// The categories of the gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Power,
    Clock,
    Links,
    Windows,
    Display,
    Focus,
    Lock,
    Media,
    Shots,
    Sound,
    Tools,
}

impl Group {
    pub const ALL: [Group; 11] =
        [Group::Power, Group::Clock, Group::Links, Group::Windows, Group::Display, Group::Focus, Group::Lock, Group::Media, Group::Shots, Group::Sound, Group::Tools];

    pub fn name(self) -> &'static str {
        match self {
            Group::Power => t("Питание", "Power"),
            Group::Clock => t("Часы", "Clock"),
            Group::Links => t("Связь", "Connectivity"),
            Group::Windows => t("Рабочий стол и окна", "Desktop & Windows"),
            Group::Display => t("Экран и яркость", "Display & Brightness"),
            Group::Focus => t("Уведомления", "Notifications"),
            Group::Lock => t("Экран блокировки", "Lock Screen"),
            Group::Media => t("Исполняется", "Now Playing"),
            Group::Shots => t("Снимок экрана", "Screenshot"),
            Group::Sound => t("Звук", "Sounds"),
            Group::Tools => t("Утилиты", "Utilities"),
        }
    }

    /// The colour of its tile in the list, and the sign on that.
    pub fn look(self) -> (u32, Mark) {
        match self {
            Group::Power => (0x34c759, Mark::Bold(Glyph::Battery(1.0, false))),
            Group::Clock => (0x3a3a3c, Mark::Thin(Sign::Dial)),
            Group::Links => (0x0a84ff, Mark::Bold(Glyph::Wifi(Some(2)))),
            Group::Windows => (0x1c1c1e, Mark::Thin(Sign::Desktop)),
            Group::Display => (0x0a84ff, Mark::Bold(Glyph::Sun)),
            Group::Focus => (0x5e5ce6, Mark::Bold(Glyph::Moon)),
            Group::Lock => (0x1c1c1e, Mark::Thin(Sign::Lock)),
            Group::Media => (0xfa3e54, Mark::Bold(Glyph::Note)),
            Group::Shots => (0x6e6e73, Mark::Bold(Glyph::Shot)),
            Group::Sound => (0xff375f, Mark::Bold(Glyph::Volume(Some(3)))),
            Group::Tools => (0x8e8e93, Mark::Bold(Glyph::Gear)),
        }
    }
}

/// The sign on a tile: one of the solid ones that the menu bar has too, or one of the thin ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Bold(Glyph),
    Thin(Sign),
}

impl Mark {
    pub fn draw(self, c: &mut Canvas, x: f32, y: f32, k: f32, color: Rgba) {
        match self {
            Mark::Bold(g) => g.draw(c, x, y, k, color),
            Mark::Thin(s) => s.draw(c, x, y, k, color),
        }
    }
}

/// What a tile does when it is clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Its sign is switched on and off; the rest of it leads further.
    Switch,
    /// Something happens, once.
    Press,
    /// It has a slider.
    Level,
    /// Several buttons, or only something to read.
    Own,
}

pub struct About {
    pub kind: Kind,
    /// Its name in the file with the arrangement.
    pub word: &'static str,
    ru: &'static str,
    en: &'static str,
    pub group: Group,
    pub does: Does,
    /// The sizes it can have, the smallest one first, and the one it has in the gallery and when it is added.
    pub sizes: &'static [Size],
    pub usual: Size,
    pub mark: Mark,
    /// How large the sign is drawn.
    pub scale: f32,
}

const ANY: &[Size] = &[Size::Small, Size::Wide, Size::Square];
const TWO: &[Size] = &[Size::Small, Size::Wide];
const LEVEL: &[Size] = &[Size::Small, Size::Wide, Size::Long];

#[allow(clippy::too_many_arguments)]
const fn tile(kind: Kind, word: &'static str, ru: &'static str, en: &'static str, group: Group, does: Does, sizes: &'static [Size], usual: Size, mark: Mark, scale: f32) -> About {
    About { kind, word, ru, en, group, does, sizes, usual, mark, scale }
}

use Does::*;
use Mark::*;
use Size::*;

/// Every tile there is, in the order of the gallery.
pub const ALL: &[About] = &[
    tile(Kind::Battery, "battery", "Аккумулятор", "Battery", Group::Power, Own, TWO, Wide, Bold(Glyph::Battery(1.0, false)), 1.0),
    tile(Kind::Saver, "saver", "Экономия заряда", "Battery Saver", Group::Power, Switch, ANY, Small, Thin(Sign::Leaf), 1.2),
    tile(Kind::Sleep, "sleep", "Режим сна", "Sleep", Group::Power, Press, ANY, Small, Thin(Sign::Zzz), 1.2),
    tile(Kind::Clock, "clock", "Часы", "Clock", Group::Clock, Press, TWO, Wide, Thin(Sign::Dial), 1.25),
    tile(Kind::Timer, "timer", "Таймер", "Timer", Group::Clock, Switch, ANY, Small, Thin(Sign::Timer), 1.2),
    tile(Kind::Wifi, "wifi", "Wi-Fi", "Wi-Fi", Group::Links, Switch, ANY, Wide, Bold(Glyph::Wifi(Some(2))), 1.22),
    tile(Kind::Bluetooth, "bluetooth", "Bluetooth", "Bluetooth", Group::Links, Switch, ANY, Wide, Bold(Glyph::Bluetooth), 1.0),
    tile(Kind::Share, "share", "Обмен", "Sharing", Group::Links, Switch, ANY, Wide, Bold(Glyph::Share), 1.0),
    tile(Kind::Overview, "overview", "Mission Control", "Mission Control", Group::Windows, Press, ANY, Small, Bold(Glyph::Overview), 1.0),
    tile(Kind::Stage, "stage", "Менеджер сцены", "Stage Manager", Group::Windows, Switch, ANY, Wide, Bold(Glyph::Stage), 1.0),
    tile(Kind::Desktop, "desktop", "Показать рабочий стол", "Show Desktop", Group::Windows, Press, ANY, Small, Thin(Sign::Desktop), 1.25),
    tile(Kind::Apps, "apps", "Приложения", "Apps", Group::Windows, Press, ANY, Small, Bold(Glyph::Apps), 0.95),
    tile(Kind::Search, "search", "Spotlight", "Spotlight", Group::Windows, Press, ANY, Small, Bold(Glyph::Search), 1.3),
    tile(Kind::Display, "display", "Экран", "Display", Group::Display, Level, LEVEL, Wide, Bold(Glyph::Sun), 1.2),
    tile(Kind::Dark, "dark", "Тёмный вид", "Dark Mode", Group::Display, Switch, ANY, Small, Bold(Glyph::Contrast), 1.15),
    tile(Kind::Night, "night", "Ночной свет", "Night Light", Group::Display, Switch, ANY, Small, Thin(Sign::Dusk), 1.2),
    tile(Kind::Cast, "cast", "Беспроводной экран", "Cast Screen", Group::Display, Press, ANY, Small, Bold(Glyph::Cast), 1.0),
    tile(Kind::Focus, "focus", "Не беспокоить", "Do Not Disturb", Group::Focus, Switch, ANY, Wide, Bold(Glyph::Moon), 1.0),
    tile(Kind::Notices, "notices", "Центр уведомлений", "Notification Center", Group::Focus, Press, ANY, Small, Thin(Sign::Bell), 1.2),
    tile(Kind::Lock, "lock", "Заблокировать экран", "Lock Screen", Group::Lock, Press, ANY, Small, Thin(Sign::Lock), 1.2),
    tile(Kind::Media, "media", "Исполняется", "Now Playing", Group::Media, Own, ANY, Square, Bold(Glyph::Note), 1.1),
    tile(Kind::Shot, "screenshot", "Снимок экрана", "Capture Screen", Group::Shots, Press, ANY, Small, Bold(Glyph::Shot), 1.0),
    tile(Kind::Record, "record", "Запись экрана", "Record Screen", Group::Shots, Press, ANY, Small, Thin(Sign::Record), 1.2),
    tile(Kind::Sound, "sound", "Звук", "Sound", Group::Sound, Level, LEVEL, Wide, Bold(Glyph::Volume(Some(3))), 1.15),
    tile(Kind::Mic, "microphone", "Микрофон", "Microphone", Group::Sound, Switch, ANY, Small, Thin(Sign::Mic), 1.2),
    tile(Kind::Calculator, "calculator", "Калькулятор", "Calculator", Group::Tools, Press, ANY, Small, Thin(Sign::Calculator), 1.2),
    tile(Kind::Notes, "notepad", "Блокнот", "Notepad", Group::Tools, Press, ANY, Small, Thin(Sign::Note), 1.2),
    tile(Kind::Tasks, "tasks", "Диспетчер задач", "Task Manager", Group::Tools, Press, ANY, Small, Thin(Sign::Pulse), 1.2),
    tile(Kind::Settings, "settings", "Настройки Windows", "Windows Settings", Group::Tools, Press, ANY, Small, Bold(Glyph::Gear), 1.1),
    tile(Kind::Quick, "quick", "Быстрые настройки Windows", "Windows Quick Settings", Group::Tools, Press, ANY, Small, Bold(Glyph::Controls), 1.3),
];

impl Kind {
    pub fn about(self) -> &'static About {
        // Every kind has its line: a test looks after that.
        ALL.iter().find(|a| a.kind == self).unwrap_or(&ALL[0])
    }

    pub fn name(self) -> &'static str {
        let a = self.about();
        t(a.ru, a.en)
    }

    /// Whether what is typed into the search fits, in either language, also to its category.
    pub fn fits(self, typed: &str) -> bool {
        let (a, typed) = (self.about(), typed.trim().to_lowercase());
        typed.split_whitespace().all(|w| [a.ru, a.en, a.word, a.group.name()].iter().any(|n| n.to_lowercase().contains(w)))
    }

    /// Whether this computer has what the tile is about. One without is not offered.
    pub fn is_there(self, s: &State) -> bool {
        match self {
            Kind::Wifi => s.wifi.is_some() || s.net.via == super::Via::Cable,
            Kind::Bluetooth => s.bluetooth.is_some(),
            Kind::Focus => s.focus.is_some(),
            Kind::Sound => s.sound.is_some(),
            Kind::Display => s.display.is_some(),
            Kind::Mic => s.mic.is_some(),
            Kind::Night => s.night.is_some(),
            Kind::Stage => s.stage.is_some(),
            Kind::Battery | Kind::Saver => s.battery.is_some(),
            _ => true,
        }
    }
}

impl State {
    /// Whether what a tile is about is switched on. `None` for one without a switch, or where nobody knows.
    pub fn on(&self, kind: Kind) -> Option<bool> {
        match kind {
            Kind::Wifi if self.net.via == super::Via::Cable => Some(true),
            Kind::Wifi => self.wifi.as_ref().map(|w| w.0),
            Kind::Bluetooth => self.bluetooth,
            Kind::Share => Some(self.share.is_some()),
            Kind::Focus => self.focus,
            Kind::Dark => Some(self.dark),
            Kind::Mic => self.mic,
            Kind::Stage => self.stage,
            Kind::Night => self.night,
            Kind::Saver => Some(self.saver),
            Kind::Timer => Some(self.timer.is_some()),
            _ => None,
        }
    }

    /// Turns it round. `false` for what cannot be switched from here: that leads to where it can.
    pub(super) fn flip(&mut self, kind: Kind) -> bool {
        let it = match kind {
            Kind::Wifi if self.net.via != super::Via::Cable => self.wifi.as_mut().map(|w| &mut w.0),
            Kind::Bluetooth => self.bluetooth.as_mut(),
            Kind::Focus => self.focus.as_mut(),
            Kind::Dark => Some(&mut self.dark),
            Kind::Mic => self.mic.as_mut(),
            Kind::Stage => self.stage.as_mut(),
            _ => None,
        };
        it.map(|on| *on = !*on).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tile_is_described_once() {
        // `Quick` is the last one of `Kind`.
        assert_eq!(ALL.len(), Kind::Quick as usize + 1);
        for (i, a) in ALL.iter().enumerate() {
            assert!(ALL[..i].iter().all(|b| b.kind != a.kind && b.word != a.word), "{}", a.word);
            assert!(a.sizes.contains(&a.usual) && !a.sizes.is_empty() && a.kind.about().word == a.word);
            assert!(!a.word.contains(|c: char| !c.is_ascii_lowercase()));
        }
        for g in Group::ALL {
            assert!(ALL.iter().any(|a| a.group == g), "{g:?} is empty");
        }
    }

    #[test]
    fn a_tile_is_found_by_its_name_in_both_languages() {
        let found = |typed: &str| ALL.iter().filter(|a| a.kind.fits(typed)).map(|a| a.kind).collect::<Vec<_>>();
        assert_eq!(found("калькул"), [Kind::Calculator]);
        assert_eq!(found("Calculator"), [Kind::Calculator]);
        assert_eq!(found("ЭКРАН запис"), [Kind::Record]);
        assert!(found("таймер") == [Kind::Timer] && found("abracadabra").is_empty() && found("  ").len() == ALL.len());
    }

    #[test]
    fn only_what_the_computer_has_is_offered() {
        let bare = State::default();
        for k in [Kind::Wifi, Kind::Bluetooth, Kind::Sound, Kind::Display, Kind::Battery, Kind::Saver, Kind::Mic] {
            assert!(!k.is_there(&bare), "{k:?}");
        }
        assert!(Kind::Calculator.is_there(&bare) && Kind::Dark.is_there(&bare));
    }
}
